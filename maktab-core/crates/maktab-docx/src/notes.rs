//! OOXML `word/footnotes.xml` and `word/endnotes.xml` parser into isolated `Vec<NoteIr>`.
//!
//! Skips Word's `separator` and `continuationSeparator` entries while preserving
//! internal hyperlinks and superscripts.

use std::collections::HashMap;

use maktab_ir::{InlineSpan, InlineSpanKind, NoteIr};
use quick_xml::Reader;
use quick_xml::events::Event;

use crate::DocxError;
use crate::xml_util::{attr_val, resolve_general_ref};

/// Parses `word/footnotes.xml` into isolated [`NoteIr`] items.
pub(crate) fn parse_footnotes(
    xml: &str,
    rels: &HashMap<String, String>,
) -> Result<Vec<NoteIr>, DocxError> {
    parse_notes_xml(xml, "footnote", rels)
}

/// Parses `word/endnotes.xml` into isolated [`NoteIr`] items.
pub(crate) fn parse_endnotes(
    xml: &str,
    rels: &HashMap<String, String>,
) -> Result<Vec<NoteIr>, DocxError> {
    parse_notes_xml(xml, "endnote", rels)
}

struct PendingSpan {
    start: usize,
    end: usize,
    kind: InlineSpanKind,
}

fn parse_notes_xml(
    xml: &str,
    note_tag: &str,
    rels: &HashMap<String, String>,
) -> Result<Vec<NoteIr>, DocxError> {
    let mut reader = Reader::from_str(xml);
    let mut notes = Vec::new();

    let mut cur_id: Option<String> = None;
    let mut skip_note = false;

    let mut note_text = String::new();
    let mut note_spans: Vec<PendingSpan> = Vec::new();

    let mut in_p = false;
    let mut p_text = String::new();
    let mut p_spans: Vec<PendingSpan> = Vec::new();

    let mut del_depth: usize = 0;
    let mut in_r = false;
    let mut in_rpr = false;
    let mut in_t = false;
    let mut run_is_sup = false;
    let mut run_text = String::new();

    let mut hyperlink_stack: Vec<(usize, String)> = Vec::new();

    loop {
        match reader.read_event()? {
            Event::Start(e) => {
                let tag = e.local_name();
                let tag_str = tag.as_ref();

                if tag_str == note_tag {
                    let ntype = attr_val(&e, "type").unwrap_or_default();
                    skip_note = matches!(
                        ntype.as_str(),
                        "separator" | "continuationSeparator" | "continuationNotice"
                    );
                    cur_id = if skip_note { None } else { attr_val(&e, "id") };
                    note_text.clear();
                    note_spans.clear();
                    continue;
                }

                if cur_id.is_none() || skip_note {
                    continue;
                }

                if tag_str == "del" {
                    del_depth += 1;
                    continue;
                }
                if del_depth > 0 {
                    continue;
                }

                match tag_str {
                    "p" => {
                        in_p = true;
                        p_text.clear();
                        p_spans.clear();
                        hyperlink_stack.clear();
                    }
                    "hyperlink" if in_p => {
                        let url = attr_val(&e, "id")
                            .and_then(|rid| rels.get(&rid).cloned())
                            .or_else(|| attr_val(&e, "anchor").map(|a| format!("#{a}")))
                            .unwrap_or_default();
                        hyperlink_stack.push((p_text.len(), url));
                    }
                    "r" if in_p => {
                        in_r = true;
                        in_rpr = false;
                        in_t = false;
                        run_is_sup = false;
                        run_text.clear();
                    }
                    "rPr" if in_r => in_rpr = true,
                    "vertAlign" if in_rpr => {
                        if attr_val(&e, "val").as_deref() == Some("superscript") {
                            run_is_sup = true;
                        }
                    }
                    "t" if in_r => in_t = true,
                    _ => {}
                }
            }
            Event::Empty(e) => {
                if cur_id.is_none() || skip_note || del_depth > 0 {
                    continue;
                }
                match e.local_name().as_ref() {
                    "vertAlign" if in_rpr => {
                        if attr_val(&e, "val").as_deref() == Some("superscript") {
                            run_is_sup = true;
                        }
                    }
                    "tab" if in_r => run_text.push('\t'),
                    "br" | "cr" if in_r => run_text.push('\n'),
                    "noBreakHyphen" if in_r => run_text.push('-'),
                    _ => {}
                }
            }
            Event::Text(e) => {
                if in_t && del_depth == 0 {
                    run_text.push_str(&e.xml10_content());
                }
            }
            Event::CData(e) => {
                if in_t && del_depth == 0 {
                    run_text.push_str(e.as_ref());
                }
            }
            Event::GeneralRef(e) => {
                if in_t && del_depth == 0 {
                    run_text.push_str(&resolve_general_ref(&e));
                }
            }
            Event::End(e) => {
                let tag = e.local_name();
                let tag_str = tag.as_ref();

                if tag_str == note_tag {
                    if let Some(id) = cur_id.take()
                        && !skip_note
                    {
                        let trimmed_start = note_text.len() - note_text.trim_start().len();
                        let trimmed = note_text.trim();
                        if !trimmed.is_empty() {
                            let spans = finalize_spans(trimmed, trimmed_start, &note_spans);
                            notes.push(NoteIr {
                                id,
                                text: trimmed.to_owned(),
                                spans,
                            });
                        }
                    }
                    skip_note = false;
                    in_p = false;
                    in_r = false;
                    in_rpr = false;
                    in_t = false;
                    del_depth = 0;
                    continue;
                }

                if cur_id.is_none() || skip_note {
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
                    "t" if in_r => in_t = false,
                    "rPr" if in_r => in_rpr = false,
                    "r" if in_r => {
                        if !run_text.is_empty() {
                            if run_is_sup && !run_text.trim().is_empty() {
                                let start = p_text.len();
                                p_text.push_str("<sup>");
                                p_text.push_str(&run_text);
                                p_text.push_str("</sup>");
                                let end = p_text.len();
                                p_spans.push(PendingSpan {
                                    start,
                                    end,
                                    kind: InlineSpanKind::Superscript,
                                });
                            } else {
                                p_text.push_str(&run_text);
                            }
                        }
                        in_r = false;
                        in_rpr = false;
                        in_t = false;
                        run_is_sup = false;
                        run_text.clear();
                    }
                    "hyperlink" if in_p => {
                        if let Some((start, url)) = hyperlink_stack.pop() {
                            let end = p_text.len();
                            if !url.is_empty() && end > start {
                                p_spans.push(PendingSpan {
                                    start,
                                    end,
                                    kind: InlineSpanKind::Hyperlink { url },
                                });
                            }
                        }
                    }
                    "p" if in_p => {
                        let leading = p_text.len() - p_text.trim_start().len();
                        let trimmed = p_text.trim();
                        if !trimmed.is_empty() {
                            if !note_text.is_empty() {
                                note_text.push('\n');
                            }
                            let base = note_text.len();
                            note_text.push_str(trimmed);
                            for sp in &p_spans {
                                let adj_start = sp.start.saturating_sub(leading).min(trimmed.len());
                                let adj_end = sp.end.saturating_sub(leading).min(trimmed.len());
                                if adj_end > adj_start {
                                    note_spans.push(PendingSpan {
                                        start: base + adj_start,
                                        end: base + adj_end,
                                        kind: sp.kind.clone(),
                                    });
                                }
                            }
                        }
                        in_p = false;
                        p_text.clear();
                        p_spans.clear();
                        hyperlink_stack.clear();
                    }
                    _ => {}
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }

    Ok(notes)
}

fn finalize_spans(trimmed: &str, trim_start: usize, pending: &[PendingSpan]) -> Vec<InlineSpan> {
    let mut out = Vec::with_capacity(pending.len());
    for sp in pending {
        let start = sp.start.saturating_sub(trim_start).min(trimmed.len());
        let end = sp.end.saturating_sub(trim_start).min(trimmed.len());
        if end > start {
            out.push(InlineSpan::from_byte_range(
                trimmed,
                start,
                end,
                sp.kind.clone(),
            ));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_footnotes_skipping_separators_and_preserving_links_and_superscripts() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <w:footnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
                     xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
          <w:footnote w:type="separator" w:id="-1">
            <w:p><w:r><w:separator/></w:r></w:p>
          </w:footnote>
          <w:footnote w:type="continuationSeparator" w:id="0">
            <w:p><w:r><w:continuationSeparator/></w:r></w:p>
          </w:footnote>
          <w:footnote w:id="1">
            <w:p>
              <w:r><w:footnoteRef/></w:r>
              <w:r><w:t xml:space="preserve">انظر التقرير </w:t></w:r>
              <w:hyperlink r:id="rId1"><w:r><w:t>هنا</w:t></w:r></w:hyperlink>
              <w:r><w:rPr><w:vertAlign w:val="superscript"/></w:rPr><w:t>2</w:t></w:r>
            </w:p>
          </w:footnote>
        </w:footnotes>"#;

        let mut rels = HashMap::new();
        rels.insert("rId1".to_owned(), "https://example.org/report".to_owned());

        let notes = parse_footnotes(xml, &rels).expect("parse footnotes");
        assert_eq!(notes.len(), 1);
        assert_eq!(notes[0].id, "1");
        assert_eq!(notes[0].text, "انظر التقرير هنا<sup>2</sup>");
        assert_eq!(notes[0].spans.len(), 2);
        assert!(matches!(
            &notes[0].spans[0].kind,
            InlineSpanKind::Hyperlink { url } if url == "https://example.org/report"
        ));
        assert_eq!(notes[0].spans[1].kind, InlineSpanKind::Superscript);
    }
}
