//! Streaming OOXML `word/document.xml` parser built on `quick-xml` 0.43.
//!
//! Handles paragraphs, tables (`TableIr` + Markdown pipe tables), content controls (`w:sdt`),
//! nested textboxes (`w:txbxContent` without parent run double-counting and with
//! `mc:AlternateContent` Choice/Fallback deduplication), superscripts, footnote/endnote
//! references, hyperlinks, Word field codes (Zotero / EndNote / Mendeley), and two-pass
//! visual heading inference (`HeadingSource::VisualInferred`).

use std::borrow::Cow;
use std::collections::HashMap;

use maktab_ir::{
    BlockIr, BlockKind, DocumentWarning, HeadingMeta, HeadingSource, InlineSpan, InlineSpanKind,
    ListMeta, Provenance, SemanticRole, TableIr,
};
use quick_xml::Reader;
use quick_xml::events::Event;

use crate::DocxError;
use crate::numbering::NumberingRegistry;
use crate::styles::{StyleSheet, compute_median_body_font_size};
use crate::xml_util::{attr_val, count_script_letters, infer_rtl, parse_w_bool, resolve_general_ref};

#[derive(Debug, Clone)]
struct PendingSpan {
    start: usize,
    end: usize,
    kind: InlineSpanKind,
}

#[derive(Debug, Clone)]
struct FieldFrame {
    instr: String,
    in_result: bool,
    result_start: Option<usize>,
}

#[derive(Debug, Clone)]
struct SimpleFieldFrame {
    instr: String,
    start: usize,
}

#[derive(Debug, Clone, Default)]
struct RunProps {
    is_sup: bool,
    bold: Option<bool>,
    bold_cs: Option<bool>,
    sz: Option<u32>,
    sz_cs: Option<u32>,
    r_style: Option<String>,
}

#[derive(Debug, Clone)]
struct ParagraphState {
    style_id: Option<String>,
    direct_outline_lvl: Option<u8>,
    num_id: Option<String>,
    ilvl: Option<u8>,
    explicit_bidi: Option<bool>,
    text: String,
    spans: Vec<PendingSpan>,
    /// Tracks active contiguous superscript span `(open_byte_offset, content_start)` so adjacent
    /// superscript runs merge cleanly into a single `<sup>...</sup>` token.
    open_sup_start: Option<usize>,
    visible_chars: usize,
    bold_chars: usize,
    size_weights: Vec<(u32, usize)>,
    hyperlink_stack: Vec<(usize, String)>,
    field_stack: Vec<FieldFrame>,
    simple_field_stack: Vec<SimpleFieldFrame>,
    /// Textbox blocks extracted from nested `<w:txbxContent>` inside this paragraph.
    extracted_textboxes: Vec<DraftBlock>,
}

impl ParagraphState {
    fn new() -> Self {
        Self {
            style_id: None,
            direct_outline_lvl: None,
            num_id: None,
            ilvl: None,
            explicit_bidi: None,
            text: String::new(),
            spans: Vec::new(),
            open_sup_start: None,
            visible_chars: 0,
            bold_chars: 0,
            size_weights: Vec::new(),
            hyperlink_stack: Vec::new(),
            field_stack: Vec::new(),
            simple_field_stack: Vec::new(),
            extracted_textboxes: Vec::new(),
        }
    }

    fn close_open_superscript(&mut self) {
        if let Some(start) = self.open_sup_start.take() {
            self.text.push_str("</sup>");
            let end = self.text.len();
            self.spans.push(PendingSpan {
                start,
                end,
                kind: InlineSpanKind::Superscript,
            });
        }
    }

    fn push_sup_text(&mut self, s: &str) {
        if self.open_sup_start.is_none() {
            let start = self.text.len();
            self.text.push_str("<sup>");
            self.open_sup_start = Some(start);
        }
        self.text.push_str(s);
    }

    fn push_plain_text(&mut self, s: &str) {
        self.close_open_superscript();
        self.text.push_str(s);
    }

    fn push_note_ref(&mut self, id: String, is_endnote: bool) {
        self.close_open_superscript();
        let start = self.text.len();
        self.text.push_str("<sup>");
        self.text.push_str(&id);
        self.text.push_str("</sup>");
        let end = self.text.len();
        let kind = if is_endnote {
            InlineSpanKind::EndnoteRef { id }
        } else {
            InlineSpanKind::FootnoteRef { id }
        };
        self.spans.push(PendingSpan { start, end, kind });
    }

    fn dominant_font_size(&self) -> Option<u32> {
        if self.size_weights.is_empty() {
            return None;
        }
        let mut counts: HashMap<u32, usize> = HashMap::new();
        for &(sz, weight) in &self.size_weights {
            *counts.entry(sz).or_insert(0) += weight;
        }
        counts
            .into_iter()
            .max_by(|(sz_a, w_a), (sz_b, w_b)| w_a.cmp(w_b).then_with(|| sz_a.cmp(sz_b)))
            .map(|(sz, _)| sz)
    }

    fn is_all_bold(&self) -> bool {
        self.visible_chars > 0 && self.bold_chars == self.visible_chars
    }
}

#[derive(Debug, Clone, Default)]
struct TableCell {
    text: String,
    spans: Vec<PendingSpan>,
}

#[derive(Debug, Clone)]
struct TableState {
    rows: Vec<Vec<TableCell>>,
    current_row: Option<Vec<TableCell>>,
    current_cell_parts: Vec<TableCell>,
    in_cell: bool,
    cell_has_bidi: bool,
}

impl TableState {
    fn new() -> Self {
        Self {
            rows: Vec::new(),
            current_row: None,
            current_cell_parts: Vec::new(),
            in_cell: false,
            cell_has_bidi: false,
        }
    }
}

#[derive(Debug, Clone)]
struct AltContentFrame {
    saw_choice: bool,
    skipping_fallback: bool,
}

#[derive(Debug, Clone)]
struct DraftBlock {
    kind: BlockKind,
    text: String,
    spans: Vec<InlineSpan>,
    rtl: bool,
    style_id: Option<String>,
    effective_font_size: Option<u32>,
    is_all_bold: bool,
}

/// Parses `word/document.xml` into reading-order [`BlockIr`]s and diagnostics.
pub(crate) fn parse_document(
    xml: &str,
    styles: &StyleSheet,
    numbering: &mut NumberingRegistry,
    doc_rels: &HashMap<String, String>,
) -> Result<(Vec<BlockIr>, Vec<DocumentWarning>), DocxError> {
    let mut reader = Reader::from_str(xml);

    let mut in_body = false;
    let mut del_depth: usize = 0;
    let mut alt_stack: Vec<AltContentFrame> = Vec::new();
    let mut txbx_depth: usize = 0;

    // Paragraph stack: nesting occurs when `<w:txbxContent>` contains inner `<w:p>` elements.
    let mut p_stack: Vec<ParagraphState> = Vec::new();
    // Table stack: nesting occurs for nested tables inside `<w:tc>`.
    let mut tbl_stack: Vec<TableState> = Vec::new();

    // Paragraph / run sub-element flags for the active (topmost) paragraph.
    let mut in_ppr = false;
    let mut in_ppr_rpr = false;
    let mut in_num_pr = false;
    let mut in_r = false;
    let mut in_rpr = false;
    let mut in_t = false;
    let mut in_instr_text = false;
    let mut run_props = RunProps::default();
    let mut run_text = String::new();
    let mut run_instr = String::new();

    // Saved run state when entering `<w:txbxContent>` inside a parent `<w:r>`.
    let mut saved_run_flags: Vec<(bool, bool, bool, bool, RunProps, String, String)> = Vec::new();

    let mut drafts: Vec<DraftBlock> = Vec::new();
    let warnings: Vec<DocumentWarning> = Vec::new();

    loop {
        match reader.read_event()? {
            Event::Start(e) => {
                let tag = e.local_name();
                let tag_str = tag.as_ref();

                if tag_str == "body" {
                    in_body = true;
                    continue;
                }
                if !in_body {
                    continue;
                }

                // Track mc:AlternateContent Choice/Fallback deduplication.
                if tag_str == "AlternateContent" {
                    alt_stack.push(AltContentFrame {
                        saw_choice: false,
                        skipping_fallback: false,
                    });
                    continue;
                }
                if is_skipping_alt(&alt_stack) {
                    continue;
                }
                if tag_str == "Choice"
                    && let Some(top) = alt_stack.last_mut()
                {
                    top.saw_choice = true;
                    continue;
                }
                if tag_str == "Fallback"
                    && let Some(top) = alt_stack.last_mut()
                {
                    if top.saw_choice {
                        top.skipping_fallback = true;
                    }
                    continue;
                }

                // Skip tracked deletions (`<w:del>`).
                if tag_str == "del" {
                    del_depth += 1;
                    continue;
                }
                if del_depth > 0 {
                    continue;
                }

                match tag_str {
                    "txbxContent" => {
                        txbx_depth += 1;
                        saved_run_flags.push((
                            in_r,
                            in_rpr,
                            in_t,
                            in_instr_text,
                            std::mem::take(&mut run_props),
                            std::mem::take(&mut run_text),
                            std::mem::take(&mut run_instr),
                        ));
                        in_r = false;
                        in_rpr = false;
                        in_t = false;
                        in_instr_text = false;
                    }
                    "tbl" => {
                        tbl_stack.push(TableState::new());
                    }
                    "tr" if !tbl_stack.is_empty() => {
                        if let Some(tbl) = tbl_stack.last_mut() {
                            tbl.current_row = Some(Vec::new());
                        }
                    }
                    "tc" if !tbl_stack.is_empty() => {
                        if let Some(tbl) = tbl_stack.last_mut() {
                            tbl.in_cell = true;
                            tbl.current_cell_parts.clear();
                        }
                    }
                    "p" => {
                        p_stack.push(ParagraphState::new());
                        in_ppr = false;
                        in_ppr_rpr = false;
                        in_num_pr = false;
                    }
                    "pPr" if !p_stack.is_empty() => in_ppr = true,
                    "rPr" if in_ppr => in_ppr_rpr = true,
                    "numPr" if in_ppr => in_num_pr = true,
                    "hyperlink" if !p_stack.is_empty() => {
                        if let Some(p) = p_stack.last_mut() {
                            p.close_open_superscript();
                            let url = attr_val(&e, "id")
                                .and_then(|rid| doc_rels.get(&rid).cloned())
                                .or_else(|| attr_val(&e, "anchor").map(|a| format!("#{a}")))
                                .unwrap_or_default();
                            p.hyperlink_stack.push((p.text.len(), url));
                        }
                    }
                    "fldSimple" if !p_stack.is_empty() => {
                        if let Some(p) = p_stack.last_mut() {
                            p.close_open_superscript();
                            let instr = attr_val(&e, "instr").unwrap_or_default();
                            p.simple_field_stack.push(SimpleFieldFrame {
                                instr,
                                start: p.text.len(),
                            });
                        }
                    }
                    "r" if !p_stack.is_empty() => {
                        in_r = true;
                        in_rpr = false;
                        in_t = false;
                        in_instr_text = false;
                        run_props = RunProps::default();
                        run_text.clear();
                        run_instr.clear();
                    }
                    "rPr" if in_r => in_rpr = true,
                    "t" if in_r => in_t = true,
                    "instrText" if in_r => in_instr_text = true,
                    _ => {
                        handle_leaf_element(
                            tag_str,
                            &e,
                            p_stack.last_mut(),
                            in_ppr,
                            in_ppr_rpr,
                            in_num_pr,
                            in_r,
                            in_rpr,
                            &mut run_props,
                            &mut run_text,
                        );
                    }
                }
            }
            Event::Empty(e) => {
                if !in_body || del_depth > 0 || is_skipping_alt(&alt_stack) {
                    continue;
                }
                handle_leaf_element(
                    e.local_name().as_ref(),
                    &e,
                    p_stack.last_mut(),
                    in_ppr,
                    in_ppr_rpr,
                    in_num_pr,
                    in_r,
                    in_rpr,
                    &mut run_props,
                    &mut run_text,
                );
            }
            Event::Text(e) => {
                if !in_body || del_depth > 0 || is_skipping_alt(&alt_stack) {
                    continue;
                }
                if in_t {
                    run_text.push_str(&e.xml10_content());
                } else if in_instr_text {
                    run_instr.push_str(&e.xml10_content());
                }
            }
            Event::CData(e) => {
                if !in_body || del_depth > 0 || is_skipping_alt(&alt_stack) {
                    continue;
                }
                if in_t {
                    run_text.push_str(e.as_ref());
                } else if in_instr_text {
                    run_instr.push_str(e.as_ref());
                }
            }
            Event::GeneralRef(e) => {
                if !in_body || del_depth > 0 || is_skipping_alt(&alt_stack) {
                    continue;
                }
                if in_t {
                    run_text.push_str(&resolve_general_ref(&e));
                } else if in_instr_text {
                    run_instr.push_str(&resolve_general_ref(&e));
                }
            }
            Event::End(e) => {
                let tag = e.local_name();
                let tag_str = tag.as_ref();

                if tag_str == "body" {
                    break;
                }
                if !in_body {
                    continue;
                }

                if tag_str == "AlternateContent" {
                    alt_stack.pop();
                    continue;
                }
                if tag_str == "Fallback"
                    && let Some(top) = alt_stack.last_mut()
                {
                    top.skipping_fallback = false;
                    continue;
                }
                if is_skipping_alt(&alt_stack) {
                    continue;
                }

                if tag_str == "del" {
                    del_depth = del_depth.saturating_sub(1);
                    continue;
                }
                if del_depth > 0 {
                    continue;
                }

                match tag_str {
                    "txbxContent" => {
                        txbx_depth = txbx_depth.saturating_sub(1);
                        if let Some((r, rpr, t, instr, props, txt, itxt)) = saved_run_flags.pop() {
                            in_r = r;
                            in_rpr = rpr;
                            in_t = t;
                            in_instr_text = instr;
                            run_props = props;
                            run_text = txt;
                            run_instr = itxt;
                        }
                    }
                    "t" if in_r => in_t = false,
                    "instrText" if in_r => in_instr_text = false,
                    "rPr" if in_r => in_rpr = false,
                    "rPr" if in_ppr_rpr => in_ppr_rpr = false,
                    "numPr" => in_num_pr = false,
                    "pPr" => {
                        in_ppr = false;
                        in_ppr_rpr = false;
                        in_num_pr = false;
                    }
                    "r" if in_r => {
                        if let Some(p) = p_stack.last_mut() {
                            if !run_instr.is_empty()
                                && let Some(frame) = p.field_stack.last_mut()
                            {
                                frame.instr.push_str(&run_instr);
                            }
                            if !run_text.is_empty() {
                                commit_run_text(p, &run_props, &run_text, styles);
                            }
                        }
                        in_r = false;
                        in_rpr = false;
                        in_t = false;
                        in_instr_text = false;
                        run_props = RunProps::default();
                        run_text.clear();
                        run_instr.clear();
                    }
                    "hyperlink" if !p_stack.is_empty() => {
                        if let Some(p) = p_stack.last_mut() {
                            p.close_open_superscript();
                            if let Some((start, url)) = p.hyperlink_stack.pop() {
                                let end = p.text.len();
                                if !url.is_empty() && end > start {
                                    p.spans.push(PendingSpan {
                                        start,
                                        end,
                                        kind: InlineSpanKind::Hyperlink { url },
                                    });
                                }
                            }
                        }
                    }
                    "fldSimple" if !p_stack.is_empty() => {
                        if let Some(p) = p_stack.last_mut() {
                            p.close_open_superscript();
                            if let Some(frame) = p.simple_field_stack.pop() {
                                record_field_span(p, &frame.instr, frame.start, p.text.len());
                            }
                        }
                    }
                    "p" => {
                        if let Some(mut p) = p_stack.pop() {
                            p.close_open_superscript();
                            if txbx_depth > 0 {
                                // Paragraph inside `<w:txbxContent>`: attach to parent paragraph if
                                // nested inside one, or directly to `drafts` if top-level.
                                if let Some(tb) = finalize_textbox_paragraph(&p) {
                                    if let Some(parent_p) = p_stack.last_mut() {
                                        parent_p.extracted_textboxes.push(tb);
                                    } else {
                                        drafts.push(tb);
                                    }
                                }
                                for tb in p.extracted_textboxes {
                                    if let Some(parent_p) = p_stack.last_mut() {
                                        parent_p.extracted_textboxes.push(tb);
                                    } else {
                                        drafts.push(tb);
                                    }
                                }
                            } else if let Some(tbl) = tbl_stack.last_mut()
                                && tbl.in_cell
                            {
                                // Paragraph inside a table cell: collapse whitespace while keeping
                                // `PendingSpan` byte offsets aligned to the normalized text.
                                let (norm_text, norm_spans) =
                                    collapse_whitespace_with_spans(&p.text, &p.spans);
                                if !norm_text.is_empty() || !norm_spans.is_empty() {
                                    tbl.current_cell_parts.push(TableCell {
                                        text: norm_text,
                                        spans: norm_spans,
                                    });
                                }
                                if p.explicit_bidi == Some(true) {
                                    tbl.cell_has_bidi = true;
                                }
                                // Any textbox embedded inside a table cell still emits cleanly.
                                drafts.extend(p.extracted_textboxes);
                            } else {
                                let txbxs = std::mem::take(&mut p.extracted_textboxes);
                                if let Some(block) =
                                    finalize_body_paragraph(&p, styles, numbering)
                                {
                                    drafts.push(block);
                                }
                                drafts.extend(txbxs);
                            }
                        }
                        in_ppr = false;
                        in_ppr_rpr = false;
                        in_num_pr = false;
                    }
                    "tc" if !tbl_stack.is_empty() => {
                        if let Some(tbl) = tbl_stack.last_mut() {
                            let cell = join_cell_parts(&tbl.current_cell_parts);
                            if let Some(row) = tbl.current_row.as_mut() {
                                row.push(cell);
                            }
                            tbl.current_cell_parts.clear();
                            tbl.in_cell = false;
                        }
                    }
                    "tr" if !tbl_stack.is_empty() => {
                        if let Some(tbl) = tbl_stack.last_mut()
                            && let Some(row) = tbl.current_row.take()
                            && !row.is_empty()
                        {
                            tbl.rows.push(row);
                        }
                    }
                    "tbl" => {
                        if let Some(tbl) = tbl_stack.pop() {
                            if let Some(outer_tbl) = tbl_stack.last_mut()
                                && outer_tbl.in_cell
                            {
                                // Nested table inside a cell: flatten cleanly into parent cell,
                                // preserving inner inline spans.
                                if tbl.cell_has_bidi {
                                    outer_tbl.cell_has_bidi = true;
                                }
                                let flat = flatten_nested_table(&tbl.rows);
                                if !flat.text.is_empty() || !flat.spans.is_empty() {
                                    outer_tbl.current_cell_parts.push(flat);
                                }
                            } else if let Some(block) = finalize_table(tbl) {
                                drafts.push(block);
                            }
                        }
                    }
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }

    // Pass 2: Infer visual headings (`HeadingSource::VisualInferred`) using document body median size.
    apply_visual_heading_inference(&mut drafts, styles);

    let blocks = drafts
        .into_iter()
        .enumerate()
        .map(|(id, d)| BlockIr {
            id,
            page: Some(1),
            kind: d.kind,
            role: SemanticRole::Unknown,
            text: d.text,
            spans: d.spans,
            bbox: None,
            provenance: Provenance::Ooxml,
            confidence: None,
            rtl: d.rtl,
        })
        .collect();

    Ok((blocks, warnings))
}

fn is_skipping_alt(alt_stack: &[AltContentFrame]) -> bool {
    alt_stack.iter().any(|f| f.skipping_fallback)
}

#[allow(clippy::too_many_arguments)]
fn handle_leaf_element(
    tag: &str,
    e: &quick_xml::events::BytesStart<'_>,
    p: Option<&mut ParagraphState>,
    in_ppr: bool,
    in_ppr_rpr: bool,
    in_num_pr: bool,
    in_r: bool,
    in_rpr: bool,
    run_props: &mut RunProps,
    run_text: &mut String,
) {
    if in_num_pr {
        if let Some(p) = p {
            match tag {
                "numId" => p.num_id = attr_val(e, "val"),
                "ilvl" => {
                    if let Some(v) = attr_val(e, "val").and_then(|s| s.parse::<u8>().ok()) {
                        p.ilvl = Some(v);
                    }
                }
                _ => {}
            }
        }
        return;
    }

    if in_ppr && !in_ppr_rpr {
        if let Some(p) = p {
            match tag {
                "pStyle" => p.style_id = attr_val(e, "val"),
                "outlineLvl" => {
                    if let Some(v) = attr_val(e, "val").and_then(|s| s.parse::<u8>().ok()) {
                        p.direct_outline_lvl = Some(v);
                    }
                }
                "bidi" => p.explicit_bidi = Some(parse_w_bool(e)),
                _ => {}
            }
        }
        return;
    }

    if in_rpr {
        match tag {
            "vertAlign" => {
                if attr_val(e, "val").as_deref() == Some("superscript") {
                    run_props.is_sup = true;
                }
            }
            "b" => run_props.bold = Some(parse_w_bool(e)),
            "bCs" => run_props.bold_cs = Some(parse_w_bool(e)),
            "sz" => {
                if let Some(v) = attr_val(e, "val").and_then(|s| s.parse::<u32>().ok()) {
                    run_props.sz = Some(v);
                }
            }
            "szCs" => {
                if let Some(v) = attr_val(e, "val").and_then(|s| s.parse::<u32>().ok()) {
                    run_props.sz_cs = Some(v);
                }
            }
            "rStyle" => run_props.r_style = attr_val(e, "val"),
            _ => {}
        }
        return;
    }

    if in_r {
        match tag {
            "tab" => run_text.push('\t'),
            "br" | "cr" => run_text.push('\n'),
            "noBreakHyphen" => run_text.push('-'),
            "footnoteReference" => {
                if let (Some(p), Some(id)) = (p, attr_val(e, "id"))
                    && !id.is_empty()
                {
                    p.push_note_ref(id, false);
                }
            }
            "endnoteReference" => {
                if let (Some(p), Some(id)) = (p, attr_val(e, "id"))
                    && !id.is_empty()
                {
                    p.push_note_ref(id, true);
                }
            }
            "fldChar" => {
                if let (Some(p), Some(ftype)) = (p, attr_val(e, "fldCharType")) {
                    match ftype.as_str() {
                        "begin" => {
                            p.close_open_superscript();
                            p.field_stack.push(FieldFrame {
                                instr: String::new(),
                                in_result: false,
                                result_start: None,
                            });
                        }
                        "separate" => {
                            p.close_open_superscript();
                            if let Some(frame) = p.field_stack.last_mut() {
                                frame.in_result = true;
                                frame.result_start = Some(p.text.len());
                            }
                        }
                        "end" => {
                            p.close_open_superscript();
                            if let Some(frame) = p.field_stack.pop() {
                                let start = frame.result_start.unwrap_or(p.text.len());
                                let end = p.text.len();
                                record_field_span(p, &frame.instr, start, end);
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }
}

fn commit_run_text(
    p: &mut ParagraphState,
    run_props: &RunProps,
    run_text: &str,
    styles: &StyleSheet,
) {
    // Ignore visible text emitted inside a complex field before `<w:fldChar w:fldCharType="separate"/>`.
    if let Some(frame) = p.field_stack.last()
        && !frame.in_result
    {
        return;
    }

    let r_style = run_props.r_style.as_deref().and_then(|id| styles.get(id));
    let p_style = p.style_id.as_deref().and_then(|id| styles.get(id));

    let is_sup = run_props.is_sup || r_style.is_some_and(|s| s.vert_align_sup);
    let non_ws_count = run_text.chars().filter(|c| !c.is_whitespace()).count();

    if non_ws_count > 0 {
        let (ar, en) = count_script_letters(run_text);
        let prefer_cs = ar > 0 || (en == 0 && p.explicit_bidi == Some(true));

        let is_bold = if prefer_cs {
            run_props
                .bold_cs
                .or(run_props.bold)
                .or_else(|| r_style.and_then(|s| s.bold_cs.or(s.bold)))
                .or_else(|| p_style.and_then(|s| s.bold_cs.or(s.bold)))
                .unwrap_or(false)
        } else {
            run_props
                .bold
                .or(run_props.bold_cs)
                .or_else(|| r_style.and_then(|s| s.bold.or(s.bold_cs)))
                .or_else(|| p_style.and_then(|s| s.bold.or(s.bold_cs)))
                .unwrap_or(false)
        };

        let (style_sz, style_sz_cs) = styles.style_font_sizes(p.style_id.as_deref());
        let eff_sz = if prefer_cs {
            run_props
                .sz_cs
                .or(run_props.sz)
                .or_else(|| r_style.and_then(|s| s.sz_cs.or(s.sz)))
                .or(style_sz_cs)
                .or(style_sz)
                .unwrap_or_else(|| styles.default_font_size(true))
        } else {
            run_props
                .sz
                .or(run_props.sz_cs)
                .or_else(|| r_style.and_then(|s| s.sz.or(s.sz_cs)))
                .or(style_sz)
                .or(style_sz_cs)
                .unwrap_or_else(|| styles.default_font_size(false))
        };

        p.visible_chars += non_ws_count;
        if is_bold {
            p.bold_chars += non_ws_count;
        }
        p.size_weights.push((eff_sz, non_ws_count));
    }

    if is_sup && non_ws_count > 0 {
        p.push_sup_text(run_text);
    } else {
        p.push_plain_text(run_text);
    }
}

fn record_field_span(p: &mut ParagraphState, raw_instr: &str, start: usize, end: usize) {
    let instr = raw_instr.trim();
    if instr.is_empty() {
        return;
    }

    let upper = instr.to_ascii_uppercase();
    // Detect Word field-code hyperlinks (`HYPERLINK "https://..."`).
    if let Some(url) = extract_hyperlink_field_url(instr) {
        if end > start {
            p.spans.push(PendingSpan {
                start,
                end,
                kind: InlineSpanKind::Hyperlink { url },
            });
        }
        return;
    }

    // Preserve bibliographic & reference-manager field codes (Zotero, EndNote, Mendeley, Word CITATION/BIBLIOGRAPHY).
    let is_bib_field = upper.contains("ADDIN ZOTERO_ITEM")
        || upper.contains("ADDIN ZOTERO_BIBL")
        || upper.contains("ADDIN EN.CITE")
        || upper.contains("ADDIN EN.REFLIST")
        || upper.contains("ADDIN CSL_CITATION")
        || upper.contains("ADDIN MENDELEY")
        || upper.starts_with("ADDIN ")
        || upper.starts_with("CITATION ")
        || upper.starts_with("BIBLIOGRAPHY");

    if is_bib_field {
        p.spans.push(PendingSpan {
            start,
            end,
            kind: InlineSpanKind::FieldCode {
                instruction: instr.to_owned(),
            },
        });
    }
}

fn extract_hyperlink_field_url(instr: &str) -> Option<String> {
    let trimmed = instr.trim();
    let rest = trimmed
        .strip_prefix("HYPERLINK")
        .or_else(|| trimmed.strip_prefix("hyperlink"))?
        .trim_start();
    if let Some(quoted) = rest.strip_prefix('"') {
        let end = quoted.find('"')?;
        let url = quoted[..end].trim();
        if !url.is_empty() {
            return Some(url.to_owned());
        }
    }
    None
}

fn finalize_textbox_paragraph(p: &ParagraphState) -> Option<DraftBlock> {
    let trim_start = p.text.len() - p.text.trim_start().len();
    let trimmed = p.text.trim();
    if trimmed.is_empty() {
        return None;
    }
    let spans = finalize_spans(trimmed, trim_start, 0, &p.spans);
    let rtl = infer_rtl(p.explicit_bidi, trimmed);
    Some(DraftBlock {
        kind: BlockKind::TextBox,
        text: trimmed.to_owned(),
        spans,
        rtl,
        style_id: p.style_id.clone(),
        effective_font_size: p.dominant_font_size(),
        is_all_bold: p.is_all_bold(),
    })
}

fn finalize_body_paragraph(
    p: &ParagraphState,
    styles: &StyleSheet,
    numbering: &mut NumberingRegistry,
) -> Option<DraftBlock> {
    let trim_start = p.text.len() - p.text.trim_start().len();
    let trimmed = p.text.trim();
    if trimmed.is_empty() {
        return None;
    }

    let resolved_style = p.style_id.as_deref().and_then(|id| styles.get(id));

    // Resolve heading level from style or direct paragraph `<w:outlineLvl>`.
    let heading_meta = if let Some((lvl, source)) =
        resolved_style.and_then(|s| s.heading_level)
    {
        Some(HeadingMeta {
            level: lvl,
            source,
            style_id: p.style_id.clone(),
        })
    } else if let Some(ol) = p.direct_outline_lvl
        && ol <= 8
    {
        Some(HeadingMeta {
            level: ol + 1,
            source: HeadingSource::OutlineLvl,
            style_id: p.style_id.clone(),
        })
    } else {
        None
    };

    // Resolve numbering (direct `<w:numPr>` takes precedence over style `<w:numPr>`).
    let effective_num_id = p
        .num_id
        .as_deref()
        .or_else(|| resolved_style.and_then(|s| s.num_id.as_deref()));
    let effective_ilvl = p
        .ilvl
        .or_else(|| resolved_style.and_then(|s| s.ilvl))
        .unwrap_or(0);

    let list_meta: Option<ListMeta> = effective_num_id
        .and_then(|nid| numbering.next_list_meta(nid, effective_ilvl));

    let (kind, final_text, prefix_len) = match (heading_meta, list_meta) {
        (Some(hmeta), Some(lmeta)) => {
            let text = format!("{}{}", lmeta.prefix, trimmed);
            let plen = lmeta.prefix.len();
            (BlockKind::Heading(hmeta), text, plen)
        }
        (Some(hmeta), None) => (BlockKind::Heading(hmeta), trimmed.to_owned(), 0),
        (None, Some(lmeta)) => {
            let text = format!("{}{}", lmeta.prefix, trimmed);
            let plen = lmeta.prefix.len();
            (BlockKind::ListItem(lmeta), text, plen)
        }
        (None, None) => (BlockKind::Paragraph, trimmed.to_owned(), 0),
    };

    let spans = finalize_spans(&final_text, trim_start, prefix_len, &p.spans);
    let explicit_bidi = p
        .explicit_bidi
        .or_else(|| resolved_style.and_then(|s| s.bidi));
    let rtl = infer_rtl(explicit_bidi, &final_text);

    Some(DraftBlock {
        kind,
        text: final_text,
        spans,
        rtl,
        style_id: p.style_id.clone(),
        effective_font_size: p.dominant_font_size(),
        is_all_bold: p.is_all_bold(),
    })
}

fn finalize_spans(
    final_text: &str,
    trim_start: usize,
    prefix_len: usize,
    pending: &[PendingSpan],
) -> Vec<InlineSpan> {
    let body_len = final_text.len().saturating_sub(prefix_len);
    let mut out = Vec::with_capacity(pending.len());
    for sp in pending {
        let adj_start = sp.start.saturating_sub(trim_start).min(body_len);
        let adj_end = sp.end.saturating_sub(trim_start).min(body_len);
        let is_field = matches!(sp.kind, InlineSpanKind::FieldCode { .. });
        if adj_end > adj_start || is_field {
            out.push(InlineSpan::from_byte_range(
                final_text,
                prefix_len + adj_start,
                prefix_len + adj_end,
                sp.kind.clone(),
            ));
        }
    }
    out
}

/// Trims leading/trailing whitespace and collapses internal runs of Unicode whitespace
/// (including `\r`, `\n`, `\t`) to single ASCII spaces while remapping `PendingSpan` UTF-8 byte
/// offsets to exact char boundaries in the normalized string.
fn collapse_whitespace_with_spans(
    raw: &str,
    pending: &[PendingSpan],
) -> (String, Vec<PendingSpan>) {
    if pending.is_empty() {
        let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
        return (collapsed, Vec::new());
    }

    let mut out = String::with_capacity(raw.len());
    let mut byte_map = vec![0usize; raw.len() + 1];

    let mut in_ws_run = false;
    let mut seen_non_ws = false;
    let mut pending_ws_start: Option<usize> = None;

    for (idx, ch) in raw.char_indices() {
        let ch_len = ch.len_utf8();
        if ch.is_whitespace() {
            if !in_ws_run {
                in_ws_run = true;
                if seen_non_ws {
                    pending_ws_start = Some(idx);
                }
            }
            for slot in &mut byte_map[idx..idx + ch_len] {
                *slot = out.len();
            }
        } else {
            if let Some(ws_start) = pending_ws_start.take() {
                let before_space = out.len();
                out.push(' ');
                let after_space = out.len();
                byte_map[ws_start] = before_space;
                for slot in &mut byte_map[ws_start + 1..idx] {
                    *slot = after_space;
                }
            }
            in_ws_run = false;
            seen_non_ws = true;
            let mapped = out.len();
            out.push(ch);
            for slot in &mut byte_map[idx..idx + ch_len] {
                *slot = mapped;
            }
        }
    }
    byte_map[raw.len()] = out.len();

    let mut mapped_spans = Vec::with_capacity(pending.len());
    for sp in pending {
        let start = byte_map[sp.start.min(raw.len())];
        let end = byte_map[sp.end.min(raw.len())].max(start);
        let is_field = matches!(sp.kind, InlineSpanKind::FieldCode { .. });
        if end > start || is_field {
            mapped_spans.push(PendingSpan {
                start,
                end,
                kind: sp.kind.clone(),
            });
        }
    }

    (out, mapped_spans)
}

/// Joins already-normalized paragraph/nested-table parts within a single `<w:tc>` cell using
/// single spaces, shifting each part's `PendingSpan` byte offsets accordingly.
fn join_cell_parts(parts: &[TableCell]) -> TableCell {
    let mut text = String::new();
    let mut spans = Vec::new();
    for part in parts {
        if part.text.is_empty() {
            let offset = text.len();
            for sp in &part.spans {
                spans.push(PendingSpan {
                    start: offset + sp.start,
                    end: offset + sp.end,
                    kind: sp.kind.clone(),
                });
            }
            continue;
        }
        if !text.is_empty() {
            text.push(' ');
        }
        let offset = text.len();
        text.push_str(&part.text);
        for sp in &part.spans {
            spans.push(PendingSpan {
                start: offset + sp.start,
                end: offset + sp.end,
                kind: sp.kind.clone(),
            });
        }
    }
    TableCell { text, spans }
}

fn flatten_nested_table(rows: &[Vec<TableCell>]) -> TableCell {
    let mut raw_text = String::new();
    let mut raw_spans = Vec::new();

    for row in rows {
        let mut row_text = String::new();
        let mut row_spans = Vec::new();
        for (c_idx, cell) in row.iter().enumerate() {
            if c_idx > 0 {
                row_text.push_str(" | ");
            }
            let cell_offset = row_text.len();
            row_text.push_str(&cell.text);
            for sp in &cell.spans {
                row_spans.push(PendingSpan {
                    start: cell_offset + sp.start,
                    end: cell_offset + sp.end,
                    kind: sp.kind.clone(),
                });
            }
        }
        if row_text.trim().is_empty() && row_spans.is_empty() {
            continue;
        }
        if !raw_text.is_empty() {
            raw_text.push_str("; ");
        }
        let row_offset = raw_text.len();
        raw_text.push_str(&row_text);
        for sp in row_spans {
            raw_spans.push(PendingSpan {
                start: row_offset + sp.start,
                end: row_offset + sp.end,
                kind: sp.kind,
            });
        }
    }

    let (text, spans) = collapse_whitespace_with_spans(&raw_text, &raw_spans);
    TableCell { text, spans }
}

/// Escapes Markdown pipe characters (`|` -> `\|`) in a cell string while remapping `PendingSpan`
/// UTF-8 byte offsets to exact char boundaries in the escaped text.
fn escape_pipes_with_spans<'a>(
    cell_text: &'a str,
    spans: &[PendingSpan],
) -> (Cow<'a, str>, Vec<PendingSpan>) {
    if !cell_text.contains('|') {
        return (Cow::Borrowed(cell_text), spans.to_vec());
    }
    if spans.is_empty() {
        return (Cow::Owned(cell_text.replace('|', "\\|")), Vec::new());
    }

    let mut escaped = String::with_capacity(cell_text.len() + 4);
    let mut byte_map = vec![0usize; cell_text.len() + 1];

    for (idx, ch) in cell_text.char_indices() {
        let mapped = escaped.len();
        let ch_len = ch.len_utf8();
        for slot in &mut byte_map[idx..idx + ch_len] {
            *slot = mapped;
        }
        if ch == '|' {
            escaped.push_str("\\|");
        } else {
            escaped.push(ch);
        }
    }
    byte_map[cell_text.len()] = escaped.len();

    let mut mapped_spans = Vec::with_capacity(spans.len());
    for sp in spans {
        let start = byte_map[sp.start.min(cell_text.len())];
        let end = byte_map[sp.end.min(cell_text.len())].max(start);
        let is_field = matches!(sp.kind, InlineSpanKind::FieldCode { .. });
        if end > start || is_field {
            mapped_spans.push(PendingSpan {
                start,
                end,
                kind: sp.kind.clone(),
            });
        }
    }
    (Cow::Owned(escaped), mapped_spans)
}

fn finalize_table(tbl: TableState) -> Option<DraftBlock> {
    let has_content = tbl
        .rows
        .iter()
        .any(|row| row.iter().any(|cell| !cell.text.trim().is_empty()));
    if !has_content {
        return None;
    }

    let max_cols = tbl.rows.iter().map(Vec::len).max().unwrap_or(0);
    if max_cols == 0 {
        return None;
    }

    let mut markdown = String::new();
    let mut raw_rows: Vec<Vec<String>> = Vec::with_capacity(tbl.rows.len());
    let mut table_pending_spans: Vec<PendingSpan> = Vec::new();

    for (idx, row) in tbl.rows.into_iter().enumerate() {
        if idx > 0 {
            markdown.push('\n');
        }
        markdown.push_str("| ");
        for c in 0..max_cols {
            if c > 0 {
                markdown.push_str(" | ");
            }
            if let Some(cell) = row.get(c) {
                let cell_offset = markdown.len();
                let (escaped, mapped_spans) = escape_pipes_with_spans(&cell.text, &cell.spans);
                markdown.push_str(&escaped);
                for mut sp in mapped_spans {
                    sp.start += cell_offset;
                    sp.end += cell_offset;
                    table_pending_spans.push(sp);
                }
            }
        }
        markdown.push_str(" |");

        raw_rows.push(row.into_iter().map(|c| c.text).collect());

        if idx == 0 {
            markdown.push('\n');
            markdown.push_str("| ");
            for c in 0..max_cols {
                if c > 0 {
                    markdown.push_str(" | ");
                }
                markdown.push_str("---");
            }
            markdown.push_str(" |");
        }
    }

    let spans = finalize_spans(&markdown, 0, 0, &table_pending_spans);
    let rtl = infer_rtl(tbl.cell_has_bidi.then_some(true), &markdown);

    Some(DraftBlock {
        kind: BlockKind::Table(TableIr {
            rows: raw_rows,
            markdown: markdown.clone(),
        }),
        text: markdown,
        spans,
        rtl,
        style_id: None,
        effective_font_size: None,
        is_all_bold: false,
    })
}

/// Promotes short, standalone, visually emphasized paragraphs to `HeadingSource::VisualInferred`.
fn apply_visual_heading_inference(drafts: &mut [DraftBlock], styles: &StyleSheet) {
    let body_sizes: Vec<u32> = drafts
        .iter()
        .filter(|d| matches!(d.kind, BlockKind::Paragraph))
        .filter_map(|d| d.effective_font_size)
        .collect();

    let rtl_doc = drafts.iter().filter(|d| d.rtl).count() * 2 >= drafts.len().max(1);
    let fallback_sz = styles.default_font_size(rtl_doc);
    let body_median_sz = compute_median_body_font_size(&body_sizes, fallback_sz);

    let has_styled_headings = drafts
        .iter()
        .any(|d| matches!(d.kind, BlockKind::Heading(_)));

    for d in drafts.iter_mut() {
        if !matches!(d.kind, BlockKind::Paragraph) {
            continue;
        }
        // Skip styles that are explicitly non-heading structural elements (TOC, captions, notes).
        if let Some(sid) = d.style_id.as_deref()
            && let Some(sname) = styles.style_name(sid)
        {
            let lower = sname.trim().to_ascii_lowercase();
            if lower.starts_with("toc")
                || lower.contains("caption")
                || lower.contains("footnote")
                || lower.contains("endnote")
                || lower.contains("header")
                || lower.contains("footer")
            {
                continue;
            }
        }
        if !is_visual_heading_candidate_text(&d.text) {
            continue;
        }

        let sz = d.effective_font_size.unwrap_or(body_median_sz);
        // Require at least +2 half-points (+1 pt) above median body size to treat font size as larger.
        let is_larger = sz >= body_median_sz + 2;

        if !(d.is_all_bold || is_larger) {
            continue;
        }

        let level = if sz >= body_median_sz + 8 {
            1
        } else if sz >= body_median_sz + 4 {
            if has_styled_headings { 2 } else { 1 }
        } else if has_styled_headings {
            2
        } else {
            1
        };

        d.kind = BlockKind::Heading(HeadingMeta {
            level,
            source: HeadingSource::VisualInferred,
            style_id: d.style_id.clone(),
        });
    }
}

/// Checks whether paragraph text satisfies the structural rules for a visual heading candidate:
/// short (`<= 120` chars), standalone (single line), contains letters, and does not end with
/// sentence-terminating punctuation (trailing `:` is permitted for Arabic headings like `قائمة المراجع:`).
fn is_visual_heading_candidate_text(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.contains('\n') {
        return false;
    }

    let char_len = trimmed.chars().count();
    if !(2..=120).contains(&char_len) {
        return false;
    }

    let (ar, en) = count_script_letters(trimmed);
    if ar + en < 2 {
        return false;
    }

    // Reject Markdown footnote definitions (`[^1]: ...`) or URLs.
    if trimmed.starts_with("[^")
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
    {
        return false;
    }

    // Reject sentence-ending punctuation (note: `:` is allowed for headings like `قائمة المراجع:`).
    if let Some(last) = trimmed.chars().last()
        && matches!(last, '.' | '؟' | '?' | '!' | '،' | ',' | ';' | '؛')
    {
        return false;
    }

    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collapse_whitespace_and_pipe_escape_remap_multibyte_spans() {
        let raw = "  مرجع\u{00A0}\n\t(أحمد، 2024)   نص  ";
        let cite_start = raw.find("(أحمد، 2024)").expect("cite present");
        let cite_end = cite_start + "(أحمد، 2024)".len();
        let pending = vec![PendingSpan {
            start: cite_start,
            end: cite_end,
            kind: InlineSpanKind::FieldCode {
                instruction: "ADDIN EN.CITE".to_owned(),
            },
        }];

        let (norm, norm_spans) = collapse_whitespace_with_spans(raw, &pending);
        assert_eq!(norm, "مرجع (أحمد، 2024) نص");
        assert_eq!(norm_spans.len(), 1);
        assert_eq!(&norm[norm_spans[0].start..norm_spans[0].end], "(أحمد، 2024)");

        // Pipe before and inside text shifts subsequent span offsets by +1 per pipe.
        let piped = "أ|ب (أحمد، 2024)";
        let p_start = piped.find("(أحمد، 2024)").expect("cite present");
        let p_end = p_start + "(أحمد، 2024)".len();
        let pipe_pending = vec![PendingSpan {
            start: p_start,
            end: p_end,
            kind: InlineSpanKind::Hyperlink {
                url: "https://example.org/ar".to_owned(),
            },
        }];

        let (escaped, esc_spans) = escape_pipes_with_spans(piped, &pipe_pending);
        assert_eq!(escaped, "أ\\|ب (أحمد، 2024)");
        assert_eq!(esc_spans.len(), 1);
        assert_eq!(
            &escaped[esc_spans[0].start..esc_spans[0].end],
            "(أحمد، 2024)"
        );
    }

    #[test]
    fn table_preserves_inline_spans_with_accurate_utf8_offsets() {
        let doc_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
        <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
                    xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
          <w:body>
            <w:tbl>
              <w:tr>
                <w:tc>
                  <w:p>
                    <w:pPr><w:bidi/></w:pPr>
                    <w:r><w:t>المصدر </w:t></w:r>
                    <w:hyperlink r:id="rId1">
                      <w:r><w:t>الرابط</w:t></w:r>
                    </w:hyperlink>
                  </w:p>
                </w:tc>
                <w:tc>
                  <w:p><w:r><w:t>التفاصيل</w:t></w:r></w:p>
                </w:tc>
              </w:tr>
              <w:tr>
                <w:tc>
                  <w:p>
                    <w:r><w:t xml:space="preserve">  دراسة   مهمة </w:t></w:r>
                    <w:r><w:fldChar w:fldCharType="begin"/></w:r>
                    <w:r><w:instrText> ADDIN EN.CITE &lt;EndNote/&gt; </w:instrText></w:r>
                    <w:r><w:fldChar w:fldCharType="separate"/></w:r>
                    <w:r><w:t>(Smith, 2024)</w:t></w:r>
                    <w:r><w:fldChar w:fldCharType="end"/></w:r>
                    <w:r><w:footnoteReference w:id="1"/></w:r>
                  </w:p>
                  <w:p>
                    <w:r><w:t>فقرة ثانية</w:t></w:r>
                    <w:r><w:endnoteReference w:id="2"/></w:r>
                    <w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:t>3</w:t></w:r>
                  </w:p>
                </w:tc>
                <w:tc>
                  <w:p>
                    <w:r><w:t xml:space="preserve">A|B </w:t></w:r>
                    <w:r><w:fldChar w:fldCharType="begin"/></w:r>
                    <w:r><w:instrText> HYPERLINK "https://example.org/ref" </w:instrText></w:r>
                    <w:r><w:fldChar w:fldCharType="separate"/></w:r>
                    <w:r><w:t>Reference Link</w:t></w:r>
                    <w:r><w:fldChar w:fldCharType="end"/></w:r>
                  </w:p>
                </w:tc>
              </w:tr>
              <w:tr>
                <w:tc>
                  <w:tbl>
                    <w:tr>
                      <w:tc>
                        <w:p>
                          <w:r><w:t xml:space="preserve">Nested </w:t></w:r>
                          <w:r><w:fldChar w:fldCharType="begin"/></w:r>
                          <w:r><w:instrText> ADDIN ZOTERO_ITEM {"id":"n1"} </w:instrText></w:r>
                          <w:r><w:fldChar w:fldCharType="separate"/></w:r>
                          <w:r><w:t>(Doe, 2023)</w:t></w:r>
                          <w:r><w:fldChar w:fldCharType="end"/></w:r>
                        </w:p>
                      </w:tc>
                    </w:tr>
                  </w:tbl>
                </w:tc>
                <w:tc>
                  <w:p><w:r><w:t>ok</w:t></w:r></w:p>
                </w:tc>
              </w:tr>
            </w:tbl>
          </w:body>
        </w:document>"#;

        let styles = StyleSheet::default();
        let mut numbering = NumberingRegistry::default();
        let mut rels = HashMap::new();
        rels.insert("rId1".to_owned(), "https://example.org/docs".to_owned());

        let (blocks, _warnings) =
            parse_document(doc_xml, &styles, &mut numbering, &rels).expect("parse table doc");
        assert_eq!(blocks.len(), 1);
        let blk = &blocks[0];
        let BlockKind::Table(ref tbl) = blk.kind else {
            panic!("expected Table block, got {:?}", blk.kind);
        };
        assert_eq!(blk.text, tbl.markdown);
        assert!(!blk.text.contains("ADDIN"));
        assert!(blk.text.contains("A\\|B Reference Link"));

        // Every span must be on valid UTF-8 boundaries with populated char offsets.
        for sp in &blk.spans {
            assert!(sp.start <= sp.end && sp.end <= blk.text.len());
            assert!(blk.text.is_char_boundary(sp.start));
            assert!(blk.text.is_char_boundary(sp.end));
            assert_eq!(sp.char_start, Some(blk.text[..sp.start].chars().count()));
            assert_eq!(sp.char_end, Some(blk.text[..sp.end].chars().count()));
        }

        // Verify each span kind and its exact slice in `blk.text`.
        let link_docs = blk
            .spans
            .iter()
            .find(|s| {
                s.kind
                    == InlineSpanKind::Hyperlink {
                        url: "https://example.org/docs".to_owned(),
                    }
            })
            .expect("header hyperlink span");
        assert_eq!(&blk.text[link_docs.start..link_docs.end], "الرابط");

        let endnote_fc = blk
            .spans
            .iter()
            .find(|s| {
                matches!(
                    &s.kind,
                    InlineSpanKind::FieldCode { instruction } if instruction.contains("ADDIN EN.CITE")
                )
            })
            .expect("EndNote FieldCode span");
        assert_eq!(&blk.text[endnote_fc.start..endnote_fc.end], "(Smith, 2024)");

        let fn_ref = blk
            .spans
            .iter()
            .find(|s| s.kind == InlineSpanKind::FootnoteRef { id: "1".to_owned() })
            .expect("FootnoteRef span");
        assert_eq!(&blk.text[fn_ref.start..fn_ref.end], "<sup>1</sup>");

        let en_ref = blk
            .spans
            .iter()
            .find(|s| s.kind == InlineSpanKind::EndnoteRef { id: "2".to_owned() })
            .expect("EndnoteRef span");
        assert_eq!(&blk.text[en_ref.start..en_ref.end], "<sup>2</sup>");

        let sup = blk
            .spans
            .iter()
            .find(|s| s.kind == InlineSpanKind::Superscript)
            .expect("Superscript span");
        assert_eq!(&blk.text[sup.start..sup.end], "<sup>3</sup>");

        let link_ref = blk
            .spans
            .iter()
            .find(|s| {
                s.kind
                    == InlineSpanKind::Hyperlink {
                        url: "https://example.org/ref".to_owned(),
                    }
            })
            .expect("pipe-cell field hyperlink span");
        assert_eq!(&blk.text[link_ref.start..link_ref.end], "Reference Link");

        let nested_fc = blk
            .spans
            .iter()
            .find(|s| {
                matches!(
                    &s.kind,
                    InlineSpanKind::FieldCode { instruction } if instruction.contains("ADDIN ZOTERO_ITEM")
                )
            })
            .expect("nested table Zotero FieldCode span");
        assert_eq!(&blk.text[nested_fc.start..nested_fc.end], "(Doe, 2023)");
    }
}
