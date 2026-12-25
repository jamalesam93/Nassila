//! Hybrid digital PDF inspection, per-page quality gate, and on-demand pure-Rust
//! rasterization (Phase 3 of `maktab-core`).

pub mod gate;
pub mod inspector;
pub mod raster;

use std::fs;
use std::path::Path;

use maktab_ir::{
    BlockIr, BlockKind, DocumentIr, DocumentWarning, HeadingMeta, HeadingSource, ListFormat,
    ListMeta, PageIr, PageRoute, PrimaryScript, Provenance, SemanticRole, SourceFormat, TableIr,
    WarningSeverity, compute_language_profile, sha256_hex,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

pub use gate::{
    ARABIC_RARE_LETTER_RATIO_WARN, CLEAN_PROSE_OVERRIDE_MIN_ALPHA, CMAP_GAP_RATIO_WARN,
    MIN_ARABIC_CHARS_FOR_GATE, MIN_ARABIC_CHARS_FOR_SHORT_REVERSAL,
    MIN_ARABIC_CHARS_FOR_SHORT_STOPWORD_REVERSAL, OcrScriptHint, PageGateInput,
    REPLACEMENT_CHAR_HIGH_RATIO_MIN_COUNT, REPLACEMENT_CHAR_HIGH_RATIO_WARN,
    REPLACEMENT_CHAR_MIN_COUNT, REPLACEMENT_CHAR_RATIO_WARN, SPARSE_PAGE_MIN_CHARS,
    evaluate_page_gate, has_excessive_replacement_chars, is_clean_prose_overriding_garbled_flag,
    replacement_char_stats,
};
pub use inspector::{
    CmapGapEntry, DocumentMetadata, InspectedPage, PdfDocumentType, PdfInspection, inspect_pdf,
};
#[cfg(feature = "raster-hayro")]
pub use raster::HayroRasterizer;
pub use raster::{PdfRasterizer, RasterizedPage};

/// Default rasterization DPI matching `ocr-ab` Waraqa/PDF benchmarks.
pub const DEFAULT_OCR_DPI: u32 = 200;

/// Options controlling PDF extraction and optional on-demand rasterization of failed pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PdfOptions {
    /// Target DPI for rasterizing pages routed to OCR (default: `200`).
    pub ocr_dpi: u32,
    /// When `true`, rasterizes every page flagged [`PageRoute::RouteToOcr`] into
    /// [`PdfExtractionOutput::rasterized_pages`]. Defaults to `false`.
    pub rasterize_failed_pages: bool,
}

impl Default for PdfOptions {
    fn default() -> Self {
        Self {
            ocr_dpi: DEFAULT_OCR_DPI,
            rasterize_failed_pages: false,
        }
    }
}

/// Combined output of [`extract_pdf_bytes`] / [`extract_pdf_file`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PdfExtractionOutput {
    /// Unified Document IR populated with per-page routing decisions and digital blocks.
    pub document: DocumentIr,
    /// On-demand PNG rasters for pages routed to OCR (populated only when
    /// `opts.rasterize_failed_pages == true`).
    pub rasterized_pages: Vec<RasterizedPage>,
}

/// Errors raised while inspecting or rasterizing a PDF document.
#[derive(Debug, Error)]
pub enum PdfError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("PDF inspection failed: {0}")]
    Inspect(String),
    #[error("PDF rasterization failed: {0}")]
    Rasterize(String),
    #[error("no PDF rasterizer feature enabled (enable `raster-hayro`)")]
    RasterizerUnavailable,
}

/// Extracts a PDF from memory into a [`DocumentIr`] with per-page quality-gate routing
/// and optional pure-Rust rasterization of failed pages.
pub fn extract_pdf_bytes(
    bytes: &[u8],
    opts: &PdfOptions,
) -> Result<PdfExtractionOutput, PdfError> {
    extract_pdf_bytes_with_name(bytes, None, opts)
}

fn is_boilerplate_latin_metadata(text: &str) -> bool {
    let lower = text.trim().to_ascii_lowercase();
    if lower.is_empty() {
        return true;
    }
    const BOILERPLATE_SUBSTRINGS: &[&str] = &[
        "camscanner",
        "new doc",
        "untitled",
        "microsoft word",
        "microsoft office",
        "adobe acrobat",
        "compress pdf",
        "http://",
        "https://",
        "www.",
        ".com",
        ".pdf",
        ".docx",
    ];
    BOILERPLATE_SUBSTRINGS
        .iter()
        .any(|needle| lower.contains(needle))
}

fn has_meaningful_latin_title(text: &str) -> bool {
    const GENERIC_TOKENS: &[&str] = &[
        "scan",
        "scanned",
        "img",
        "image",
        "doc",
        "document",
        "pdf",
        "file",
        "book",
        "page",
        "pages",
        "copy",
        "final",
        "draft",
        "plain",
        "paper",
        "untitled",
        "new",
        "vol",
        "doi",
        "org",
        "com",
        "net",
        "http",
        "https",
        "www",
        "ocr",
        "part",
        "ch",
    ];

    let mut meaningful_words = 0usize;
    let mut meaningful_letters = 0usize;

    for token in text.split(|ch: char| !ch.is_ascii_alphabetic()) {
        if token.len() < 3 {
            continue;
        }
        let lower = token.to_ascii_lowercase();
        if GENERIC_TOKENS.contains(&lower.as_str()) {
            continue;
        }
        meaningful_words += 1;
        meaningful_letters += token.len();
    }

    meaningful_words >= 2 && meaningful_letters >= 10
}

/// Infers a fallback document-level [`PrimaryScript`] for scanned or invisible-layer PDFs
/// that produced no visible text layer, inspecting PDF metadata and optional filename stem.
#[must_use]
pub fn infer_fallback_document_script(
    metadata: &DocumentMetadata,
    filename_hint: Option<&str>,
) -> PrimaryScript {
    // 1. Arabic characters in filename or document metadata are an unambiguous Arabic signal
    //    (takes precedence over English scanner boilerplate such as CamScanner's "New Doc 6").
    let arabic_sources = [
        filename_hint,
        metadata.title.as_deref(),
        metadata.subject.as_deref(),
        metadata.author.as_deref(),
        metadata.keywords.as_deref(),
    ];
    for src in arabic_sources.into_iter().flatten() {
        let ar_chars = src
            .chars()
            .filter(|ch| ('\u{0600}'..='\u{06FF}').contains(ch))
            .count();
        if ar_chars >= 2 {
            return PrimaryScript::Arabic;
        }
    }

    // 2. Meaningful non-boilerplate Latin title/subject in PDF metadata (e.g. Wiley 1981).
    for meta_field in [metadata.title.as_deref(), metadata.subject.as_deref()]
        .into_iter()
        .flatten()
    {
        if !is_boilerplate_latin_metadata(meta_field) && has_meaningful_latin_title(meta_field) {
            return PrimaryScript::Latin;
        }
    }

    // 3. Meaningful multi-word Latin title in filename stem (e.g. "History of The Arabs - Philip K. Hitti").
    if let Some(name) = filename_hint
        && !is_boilerplate_latin_metadata(name)
        && has_meaningful_latin_title(name)
    {
        return PrimaryScript::Latin;
    }

    PrimaryScript::Unknown
}

fn extract_pdf_bytes_with_name(
    bytes: &[u8],
    filename_hint: Option<&str>,
    opts: &PdfOptions,
) -> Result<PdfExtractionOutput, PdfError> {
    let inspection = inspect_pdf(bytes)?;
    let mut doc = DocumentIr::new(SourceFormat::Pdf, sha256_hex(bytes));

    // Aggregate document-wide text once for fallback script & document-wide mojibake/reversal signals.
    let mut combined_raw = String::new();
    for page in &inspection.pages {
        if !page.markdown.is_empty() {
            if !combined_raw.is_empty() {
                combined_raw.push('\n');
            }
            combined_raw.push_str(&page.markdown);
        }
    }
    let doc_profile = compute_language_profile(&combined_raw);
    let doc_primary_script = if doc_profile.primary_script == PrimaryScript::Unknown {
        infer_fallback_document_script(&inspection.metadata, filename_hint)
    } else {
        doc_profile.primary_script
    };
    let doc_has_mojibake = gate::looks_like_arabic_mojibake(&combined_raw);
    let doc_has_reversed_arabic = gate::looks_like_reversed_arabic(&combined_raw);

    // Emit document-level structural warnings.
    if inspection.cmap_gap_ratio > CMAP_GAP_RATIO_WARN {
        doc.warnings.push(DocumentWarning {
            code: "cmap_gap".to_owned(),
            message: format!(
                "PDF ToUnicode CMap unmapped ratio {:.2}% exceeds {:.0}% threshold",
                inspection.cmap_gap_ratio * 100.0,
                CMAP_GAP_RATIO_WARN * 100.0
            ),
            severity: WarningSeverity::Warning,
            page: None,
            block_id: None,
        });
    }
    if !inspection.pages_with_invisible_text_layer.is_empty() {
        doc.warnings.push(DocumentWarning {
            code: "invisible_text_layer".to_owned(),
            message: format!(
                "Invisible text layer detected on {} page(s)",
                inspection.pages_with_invisible_text_layer.len()
            ),
            severity: WarningSeverity::Warning,
            page: None,
            block_id: None,
        });
    }
    if doc_has_mojibake {
        doc.warnings.push(DocumentWarning {
            code: "arabic_mojibake".to_owned(),
            message: "Legacy non-Unicode Arabic font encoding detected; pages routed to OCR"
                .to_owned(),
            severity: WarningSeverity::Warning,
            page: None,
            block_id: None,
        });
    }
    if doc_has_reversed_arabic {
        doc.warnings.push(DocumentWarning {
            code: "reversed_arabic".to_owned(),
            message: "Character-reversed Arabic text layer detected; pages routed to OCR".to_owned(),
            severity: WarningSeverity::Warning,
            page: None,
            block_id: None,
        });
    }

    let mut failed_pages: Vec<u32> = Vec::new();
    let mut next_block_id = 0usize;

    for inspected in &inspection.pages {
        let gate_input = PageGateInput {
            page: inspected.page,
            pdf_type: inspection.pdf_type,
            text: &inspected.markdown,
            inspector_needs_ocr: inspected.inspector_needs_ocr,
            inspector_ocr_reasons: &inspected.inspector_ocr_reasons,
            has_invisible_text_layer: inspected.has_invisible_text_layer,
            cmap_gap_ratio: inspection.cmap_gap_ratio,
            doc_primary_script,
            doc_has_mojibake,
            doc_has_reversed_arabic,
        };

        let route = evaluate_page_gate(&gate_input);
        let mut block_ids = Vec::new();

        match &route {
            PageRoute::DigitalClean => {
                let page_blocks = markdown_to_blocks(&inspected.markdown, inspected.page, &mut next_block_id);
                for block in page_blocks {
                    block_ids.push(block.id);
                    doc.blocks.push(block);
                }
            }
            PageRoute::RouteToOcr { .. } => {
                failed_pages.push(inspected.page);
            }
            PageRoute::OcrCompleted | PageRoute::DocxLogical => {}
        }

        let confidence = match &route {
            PageRoute::DigitalClean => Some(inspection.confidence.clamp(0.0, 1.0)),
            PageRoute::RouteToOcr { .. } => Some(0.0),
            PageRoute::OcrCompleted | PageRoute::DocxLogical => None,
        };

        doc.pages.push(PageIr {
            page: inspected.page,
            route,
            width_pt: inspected.width_pt,
            height_pt: inspected.height_pt,
            block_ids,
            confidence,
        });
    }

    doc.recompute_language_profile();

    let rasterized_pages = if opts.rasterize_failed_pages && !failed_pages.is_empty() {
        rasterize_with_default_backend(bytes, &failed_pages, opts.ocr_dpi)?
    } else {
        Vec::new()
    };

    Ok(PdfExtractionOutput {
        document: doc,
        rasterized_pages,
    })
}

/// Reads a PDF file from disk and runs [`extract_pdf_bytes`], supplying the file stem
/// as a fallback script hint for pure-image scanned PDFs with empty metadata.
pub fn extract_pdf_file(
    path: &Path,
    opts: &PdfOptions,
) -> Result<PdfExtractionOutput, PdfError> {
    let bytes = fs::read(path)?;
    let filename_hint = path.file_stem().and_then(|stem| stem.to_str());
    extract_pdf_bytes_with_name(&bytes, filename_hint, opts)
}

/// Inspects a PDF payload in memory and returns its [`DocumentIr`] with per-page routing
/// (convenience wrapper used by `maktab-cli`).
pub fn inspect_pdf_bytes(bytes: &[u8]) -> Result<DocumentIr, PdfError> {
    extract_pdf_bytes(bytes, &PdfOptions::default()).map(|out| out.document)
}

#[cfg(feature = "raster-hayro")]
fn rasterize_with_default_backend(
    bytes: &[u8],
    pages: &[u32],
    dpi: u32,
) -> Result<Vec<RasterizedPage>, PdfError> {
    HayroRasterizer::new().rasterize_pages(bytes, pages, dpi)
}

#[cfg(not(feature = "raster-hayro"))]
fn rasterize_with_default_backend(
    _bytes: &[u8],
    _pages: &[u32],
    _dpi: u32,
) -> Result<Vec<RasterizedPage>, PdfError> {
    Err(PdfError::RasterizerUnavailable)
}

/// Parses per-page Markdown output from `pdf-inspector` into typed [`BlockIr`] items.
fn markdown_to_blocks(markdown: &str, page: u32, next_id: &mut usize) -> Vec<BlockIr> {
    let lines: Vec<&str> = markdown.lines().collect();
    let mut blocks = Vec::new();
    let mut i = 0usize;

    while i < lines.len() {
        let trimmed = lines[i].trim();
        if trimmed.is_empty() {
            i += 1;
            continue;
        }

        // Skip standalone image placeholder lines synthesized by pdf-inspector.
        if trimmed.starts_with("[Image:") && trimmed.ends_with(']') {
            i += 1;
            continue;
        }

        // Fenced code block.
        if trimmed.starts_with("```") {
            let mut code_lines = Vec::new();
            i += 1;
            while i < lines.len() && !lines[i].trim().starts_with("```") {
                code_lines.push(lines[i]);
                i += 1;
            }
            if i < lines.len() {
                i += 1;
            }
            let text = code_lines.join("\n");
            if !text.trim().is_empty() {
                blocks.push(make_block(next_id, page, BlockKind::Code, text));
            }
            continue;
        }

        // ATX Heading (# .. ######).
        if let Some((level, heading_text)) = parse_atx_heading(trimmed) {
            if !heading_text.is_empty() {
                blocks.push(make_block(
                    next_id,
                    page,
                    BlockKind::Heading(HeadingMeta {
                        level,
                        source: HeadingSource::VisualInferred,
                        style_id: None,
                    }),
                    heading_text.to_owned(),
                ));
            }
            i += 1;
            continue;
        }

        // Markdown pipe table (header row + separator row).
        if is_table_row(trimmed) && i + 1 < lines.len() && is_table_separator(lines[i + 1].trim()) {
            let mut raw_table_lines = vec![lines[i].trim()];
            let mut rows = vec![parse_table_cells(lines[i].trim())];
            raw_table_lines.push(lines[i + 1].trim());
            i += 2;
            while i < lines.len() && is_table_row(lines[i].trim()) {
                let row_line = lines[i].trim();
                raw_table_lines.push(row_line);
                rows.push(parse_table_cells(row_line));
                i += 1;
            }
            let table_md = raw_table_lines.join("\n");
            let plain_text = rows
                .iter()
                .map(|r| r.join(" | "))
                .collect::<Vec<_>>()
                .join("\n");
            blocks.push(make_block(
                next_id,
                page,
                BlockKind::Table(TableIr {
                    rows,
                    markdown: table_md,
                }),
                plain_text,
            ));
            continue;
        }

        // List item (bullet or numbered).
        if let Some((meta, item_text)) = parse_list_item(trimmed) {
            blocks.push(make_block(
                next_id,
                page,
                BlockKind::ListItem(meta),
                item_text.to_owned(),
            ));
            i += 1;
            continue;
        }

        // Regular paragraph: gather contiguous prose lines until blank line or structural break.
        let mut para_lines = vec![trimmed];
        i += 1;
        while i < lines.len() {
            let next_trimmed = lines[i].trim();
            if next_trimmed.is_empty()
                || next_trimmed.starts_with("```")
                || (next_trimmed.starts_with("[Image:") && next_trimmed.ends_with(']'))
                || parse_atx_heading(next_trimmed).is_some()
                || parse_list_item(next_trimmed).is_some()
                || (is_table_row(next_trimmed)
                    && i + 1 < lines.len()
                    && is_table_separator(lines[i + 1].trim()))
            {
                break;
            }
            para_lines.push(next_trimmed);
            i += 1;
        }
        let text = para_lines.join(" ");
        if !text.is_empty() {
            blocks.push(make_block(next_id, page, BlockKind::Paragraph, text));
        }
    }

    blocks
}

fn make_block(next_id: &mut usize, page: u32, kind: BlockKind, text: String) -> BlockIr {
    let id = *next_id;
    *next_id += 1;
    let profile = compute_language_profile(&text);
    let rtl = matches!(
        profile.primary_script,
        PrimaryScript::Arabic | PrimaryScript::Mixed
    ) && profile.ar_chars >= profile.en_chars;

    BlockIr {
        id,
        page: Some(page),
        kind,
        role: SemanticRole::Body,
        text,
        spans: Vec::new(),
        bbox: None,
        provenance: Provenance::PdfDigital,
        confidence: None,
        rtl,
    }
}

fn parse_atx_heading(line: &str) -> Option<(u8, &str)> {
    let hashes = line.bytes().take_while(|&b| b == b'#').count();
    if !(1..=6).contains(&hashes) {
        return None;
    }
    let rest = line[hashes..].strip_prefix(' ')?;
    Some((hashes as u8, rest.trim()))
}

fn is_table_row(line: &str) -> bool {
    line.starts_with('|') && line.ends_with('|') && line.len() >= 3
}

fn is_table_separator(line: &str) -> bool {
    if !is_table_row(line) {
        return false;
    }
    let inner = &line[1..line.len() - 1];
    !inner.is_empty()
        && inner
            .chars()
            .all(|ch| matches!(ch, '-' | ':' | '|' | ' ' | '\t'))
        && inner.contains('-')
}

fn parse_table_cells(line: &str) -> Vec<String> {
    let trimmed = line.trim().trim_start_matches('|').trim_end_matches('|');
    trimmed
        .split('|')
        .map(|cell| cell.trim().to_owned())
        .collect()
}

fn parse_list_item(line: &str) -> Option<(ListMeta, &str)> {
    for bullet in ["- ", "* ", "• ", "● ", "▪ "] {
        if let Some(rest) = line.strip_prefix(bullet) {
            return Some((
                ListMeta {
                    num_id: "pdf-bullet".to_owned(),
                    level: 0,
                    format: ListFormat::Bullet,
                    prefix: "- ".to_owned(),
                },
                rest.trim(),
            ));
        }
    }

    let digit_len = line.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=4).contains(&digit_len) {
        let after_digits = &line[digit_len..];
        if let Some(rest) = after_digits
            .strip_prefix(". ")
            .or_else(|| after_digits.strip_prefix(") "))
        {
            let prefix_len = digit_len + 2;
            return Some((
                ListMeta {
                    num_id: "pdf-decimal".to_owned(),
                    level: 0,
                    format: ListFormat::Decimal,
                    prefix: line[..prefix_len].to_owned(),
                },
                rest.trim(),
            ));
        }
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inspector::{CmapGapEntry, compute_cmap_gap_ratio, split_markdown_by_page_markers};

    #[test]
    fn pdf_options_defaults_match_spec() {
        let opts = PdfOptions::default();
        assert_eq!(opts.ocr_dpi, 200);
        assert!(!opts.rasterize_failed_pages);
    }

    #[test]
    fn split_markdown_parses_page_markers() {
        let md = "<!-- Page 1 -->\n\n# العنوان\n\nفقرة أولى.\n\n<!-- Page 3 -->\n\nفقرة ثالثة.";
        let map = split_markdown_by_page_markers(md, 3);
        assert_eq!(map.len(), 2);
        assert_eq!(map.get(&1).map(String::as_str), Some("# العنوان\n\nفقرة أولى."));
        assert!(!map.contains_key(&2));
        assert_eq!(map.get(&3).map(String::as_str), Some("فقرة ثالثة."));
    }

    #[test]
    fn cmap_gap_ratio_computes_unmapped_over_codes() {
        assert!((compute_cmap_gap_ratio(&[]) - 0.0).abs() < f32::EPSILON);
        let gaps = vec![
            CmapGapEntry {
                font: "F1".to_owned(),
                codes: 1000,
                interpolated: 5,
                unmapped: 15,
            },
            CmapGapEntry {
                font: "F2".to_owned(),
                codes: 1000,
                interpolated: 0,
                unmapped: 35,
            },
        ];
        assert!((compute_cmap_gap_ratio(&gaps) - 0.025).abs() < 1e-6);
    }

    #[test]
    fn markdown_to_blocks_extracts_headings_tables_lists_code_and_paragraphs() {
        let md = "# المقدمة\n\n\
            فقرة عربية أولى\nتستمر في السطر الثاني.\n\n\
            [Image: figure1]\n\n\
            - عنصر أول\n\
            1. عنصر مرقم\n\n\
            | السنة | النسبة |\n\
            | --- | --- |\n\
            | 2024 | 12.5% |\n\n\
            ```text\n\
            code sample\n\
            ```";
        let mut next_id = 0;
        let blocks = markdown_to_blocks(md, 2, &mut next_id);
        assert_eq!(blocks.len(), 6);
        assert!(matches!(blocks[0].kind, BlockKind::Heading(ref h) if h.level == 1));
        assert!(blocks[0].rtl);
        assert_eq!(blocks[0].page, Some(2));
        assert!(matches!(blocks[1].kind, BlockKind::Paragraph));
        assert!(blocks[1].text.contains("فقرة عربية أولى تستمر"));
        assert!(matches!(blocks[2].kind, BlockKind::ListItem(ref l) if l.format == ListFormat::Bullet));
        assert!(matches!(blocks[3].kind, BlockKind::ListItem(ref l) if l.format == ListFormat::Decimal));
        assert!(matches!(blocks[4].kind, BlockKind::Table(ref t) if t.rows.len() == 2));
        assert!(matches!(blocks[5].kind, BlockKind::Code));
        assert!(!blocks[5].rtl);
    }

    #[test]
    fn extraction_output_json_roundtrip() {
        let out = PdfExtractionOutput {
            document: DocumentIr::new(SourceFormat::Pdf, sha256_hex(b"dummy")),
            rasterized_pages: vec![RasterizedPage {
                page: 1,
                width: 100,
                height: 200,
                png_bytes: vec![0x89, b'P', b'N', b'G'],
            }],
        };
        let json = serde_json::to_string(&out).expect("serialize");
        let parsed: PdfExtractionOutput = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(out, parsed);
    }

    #[test]
    fn infer_fallback_document_script_handles_arabic_latin_boilerplate_and_unknown() {
        let empty = DocumentMetadata::default();

        // Arabic filename with empty metadata (e.g. ألموت.pdf)
        assert_eq!(
            infer_fallback_document_script(&empty, Some("ألموت")),
            PrimaryScript::Arabic
        );

        // Arabic filename overrides English CamScanner boilerplate metadata
        let camscanner = DocumentMetadata {
            title: Some("New Doc 6".to_owned()),
            author: Some("CamScanner".to_owned()),
            subject: Some("New Doc 6".to_owned()),
            ..DocumentMetadata::default()
        };
        assert_eq!(
            infer_fallback_document_script(&camscanner, Some("(mktbtypdf.com)-بالطو-وفانله-وتاب")),
            PrimaryScript::Arabic
        );

        // Meaningful Latin metadata title (e.g. Wiley 1981 with DOI filename)
        let wiley = DocumentMetadata {
            title: Some("History of Clinical Pharmacy and Clinical Pharmacology".to_owned()),
            ..DocumentMetadata::default()
        };
        assert_eq!(
            infer_fallback_document_script(
                &wiley,
                Some("03_plain-2_10.1002_j.1552-4604.1981.tb05699.x")
            ),
            PrimaryScript::Latin
        );
        assert_eq!(
            infer_fallback_document_script(&wiley, None),
            PrimaryScript::Latin
        );

        // Meaningful Latin filename with empty metadata (e.g. History of The Arabs)
        assert_eq!(
            infer_fallback_document_script(&empty, Some("History of The Arabs - Philip K. Hitti")),
            PrimaryScript::Latin
        );

        // Generic scanner filename / empty metadata stays Unknown
        assert_eq!(
            infer_fallback_document_script(&empty, Some("scan_001")),
            PrimaryScript::Unknown
        );
        assert_eq!(
            infer_fallback_document_script(&camscanner, Some("IMG_20260101")),
            PrimaryScript::Unknown
        );
        assert_eq!(
            infer_fallback_document_script(&empty, None),
            PrimaryScript::Unknown
        );
    }
}
