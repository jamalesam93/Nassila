//! Pure-Rust PDF inspection wrapper around [`pdf_inspector`] (`1.27.2`).
//!
//! Extracts per-page markdown/text, structural OCR signals (`pages_needing_ocr`,
//! `ocr_reasons_by_page`, invisible text layer), font CMap gap statistics, layout
//! complexity (`pages_with_tables`, `pages_with_columns`), and document metadata.

use std::collections::{BTreeMap, HashSet};
use std::sync::OnceLock;

use pdf_inspector::{
    FontCMapGaps, MarkdownOptions, OCR_REASON_INVISIBLE_TEXT_LAYER,
    PdfOptions as InspectorOptions, PdfType,
};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::PdfError;

/// High-level document classification reported by `pdf-inspector`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PdfDocumentType {
    TextBased,
    Scanned,
    ImageBased,
    Mixed,
}

impl From<PdfType> for PdfDocumentType {
    fn from(value: PdfType) -> Self {
        match value {
            PdfType::TextBased => Self::TextBased,
            PdfType::Scanned => Self::Scanned,
            PdfType::ImageBased => Self::ImageBased,
            PdfType::Mixed => Self::Mixed,
        }
    }
}

/// PDF document information dictionary metadata.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentMetadata {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keywords: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub producer: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub creation_date: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mod_date: Option<String>,
}

/// Per-font ToUnicode CMap coverage gap reported by `pdf-inspector`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CmapGapEntry {
    pub font: String,
    pub codes: u32,
    pub interpolated: u32,
    pub unmapped: u32,
}

impl From<FontCMapGaps> for CmapGapEntry {
    fn from(gap: FontCMapGaps) -> Self {
        Self {
            font: gap.font,
            codes: gap.codes,
            interpolated: gap.interpolated,
            unmapped: gap.unmapped,
        }
    }
}

/// Extracted text/markdown and structural signals for a single 1-indexed PDF page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InspectedPage {
    /// 1-indexed page number.
    pub page: u32,
    /// Per-page markdown/text extracted by `pdf-inspector` (empty if scanned/suppressed).
    pub markdown: String,
    /// Whether `pdf-inspector` flagged this page in `pages_needing_ocr`.
    pub inspector_needs_ocr: bool,
    /// Upstream machine-readable OCR reasons reported for this page.
    pub inspector_ocr_reasons: Vec<String>,
    /// True when upstream reported `invisible_text_layer` on this page.
    pub has_invisible_text_layer: bool,
    /// True when `pdf-inspector` detected tables on this page.
    pub has_table: bool,
    /// True when `pdf-inspector` detected multi-column layout on this page.
    pub has_columns: bool,
    /// Optional page width in PDF points (1 pt = 1/72 inch).
    pub width_pt: Option<f32>,
    /// Optional page height in PDF points (1 pt = 1/72 inch).
    pub height_pt: Option<f32>,
}

/// Complete structural inspection output for a PDF buffer.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PdfInspection {
    pub pdf_type: PdfDocumentType,
    pub page_count: u32,
    pub pages: Vec<InspectedPage>,
    pub cmap_gaps: Vec<CmapGapEntry>,
    /// `sum(unmapped) / sum(codes)` across all fonts with CMap gaps; `0.0` when clean.
    pub cmap_gap_ratio: f32,
    pub has_encoding_issues: bool,
    /// 1-indexed pages flagged by `pdf-inspector` as needing OCR.
    pub pages_needing_ocr: Vec<u32>,
    /// 1-indexed pages where tables were detected.
    pub pages_with_tables: Vec<u32>,
    /// 1-indexed pages where multi-column layout was detected.
    pub pages_with_columns: Vec<u32>,
    /// 1-indexed pages carrying an invisible (fabricated OCR) text layer.
    pub pages_with_invisible_text_layer: Vec<u32>,
    pub confidence: f32,
    pub processing_time_ms: u64,
    pub metadata: DocumentMetadata,
}

/// Computes `sum(unmapped) / sum(codes)` across font CMap gaps (matching
/// `computeCmapGapRatio` in Nassila's `native-pdf-inspector.ts`).
#[must_use]
pub fn compute_cmap_gap_ratio(gaps: &[CmapGapEntry]) -> f32 {
    let mut codes: u64 = 0;
    let mut unmapped: u64 = 0;
    for gap in gaps {
        codes += u64::from(gap.codes);
        unmapped += u64::from(gap.unmapped);
    }
    if codes == 0 {
        0.0
    } else {
        (unmapped as f64 / codes as f64).min(1.0) as f32
    }
}

/// Splits `pdf-inspector` markdown emitted with `include_page_numbers: true`
/// (`<!-- Page N -->`) into a 1-indexed `page -> markdown` map.
#[must_use]
pub fn split_markdown_by_page_markers(markdown: &str, page_count: u32) -> BTreeMap<u32, String> {
    static PAGE_MARKER_RE: OnceLock<Regex> = OnceLock::new();
    let re = PAGE_MARKER_RE.get_or_init(|| {
        Regex::new(r"(?i)<!--\s*Page\s+(\d+)\s*-->").expect("valid page marker regex")
    });

    let mut matches: Vec<(u32, usize, usize)> = Vec::new();
    for cap in re.captures_iter(markdown) {
        let Some(full) = cap.get(0) else {
            continue;
        };
        let Some(num_match) = cap.get(1) else {
            continue;
        };
        if let Ok(page_num) = num_match.as_str().parse::<u32>()
            && page_num >= 1
        {
            matches.push((page_num, full.start(), full.end()));
        }
    }

    let mut by_page = BTreeMap::new();
    if matches.is_empty() {
        let trimmed = markdown.trim();
        if !trimmed.is_empty() && page_count >= 1 {
            by_page.insert(1, trimmed.to_owned());
        }
        return by_page;
    }

    for (idx, &(page_num, _start, end)) in matches.iter().enumerate() {
        let slice_end = matches
            .get(idx + 1)
            .map_or(markdown.len(), |&(_, next_start, _)| next_start);
        let chunk = markdown[end..slice_end].trim();
        if !chunk.is_empty() {
            by_page
                .entry(page_num)
                .and_modify(|existing: &mut String| {
                    existing.push_str("\n\n");
                    existing.push_str(chunk);
                })
                .or_insert_with(|| chunk.to_owned());
        }
    }

    by_page
}

/// Best-effort lookup of `(width_pt, height_pt)` per 1-indexed page using `hayro_syntax`
/// when `raster-hayro` is enabled (reads xref + page boxes only; does not rasterize).
#[cfg(feature = "raster-hayro")]
fn read_page_dimensions_pt(bytes: &[u8]) -> Vec<(f32, f32)> {
    let Ok(pdf) = hayro::hayro_syntax::Pdf::new(bytes.to_vec()) else {
        return Vec::new();
    };
    pdf.pages()
        .iter()
        .map(hayro::hayro_syntax::page::Page::render_dimensions)
        .collect()
}

#[cfg(not(feature = "raster-hayro"))]
fn read_page_dimensions_pt(_bytes: &[u8]) -> Vec<(f32, f32)> {
    Vec::new()
}

/// Runs `pdf-inspector 1.27.2` on an in-memory PDF buffer and collects per-page text
/// alongside all structural CMap, encoding, invisible-layer, and layout signals.
pub fn inspect_pdf(bytes: &[u8]) -> Result<PdfInspection, PdfError> {
    let md_opts = MarkdownOptions {
        include_page_numbers: true,
        ..MarkdownOptions::default()
    };
    let opts = InspectorOptions::new().markdown(md_opts);
    let result = pdf_inspector::process_pdf_mem_with_options(bytes, opts)
        .map_err(|err| PdfError::Inspect(err.to_string()))?;

    let pdf_type = PdfDocumentType::from(result.pdf_type);
    let page_count = result.page_count;

    let mut reasons_by_page: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    let mut invisible_pages_set: HashSet<u32> = HashSet::new();
    for entry in result.ocr_reasons_by_page {
        if entry
            .reasons
            .iter()
            .any(|r| r == OCR_REASON_INVISIBLE_TEXT_LAYER)
        {
            invisible_pages_set.insert(entry.page);
        }
        reasons_by_page.insert(entry.page, entry.reasons);
    }

    let mut pages_needing_ocr = result.pages_needing_ocr;
    if matches!(
        pdf_type,
        PdfDocumentType::Scanned | PdfDocumentType::ImageBased
    ) && pages_needing_ocr.is_empty()
        && page_count > 0
    {
        pages_needing_ocr = (1..=page_count).collect();
    }
    pages_needing_ocr.sort_unstable();
    pages_needing_ocr.dedup();

    let needs_ocr_set: HashSet<u32> = pages_needing_ocr.iter().copied().collect();
    let tables_set: HashSet<u32> = result.layout.pages_with_tables.iter().copied().collect();
    let columns_set: HashSet<u32> = result.layout.pages_with_columns.iter().copied().collect();

    let cmap_gaps: Vec<CmapGapEntry> = result
        .cmap_gaps
        .into_iter()
        .map(CmapGapEntry::from)
        .collect();
    let cmap_gap_ratio = compute_cmap_gap_ratio(&cmap_gaps);

    let mut page_markdown_map: BTreeMap<u32, String> = result
        .markdown
        .as_deref()
        .map(|md| split_markdown_by_page_markers(md, page_count))
        .unwrap_or_default();

    // Recover per-page markdown whenever a multi-page non-scanned PDF has pages
    // missing from `split_markdown_by_page_markers`.
    //
    // Why this happens in `pdf-inspector 1.27.2`:
    // 1. In `markdown/convert.rs`, table-only or image-only intermediate/trailing pages
    //    are flushed without emitting `<!-- Page N -->` (and continuation tables across
    //    consecutive table-only pages are merged onto the earlier page), leaving page N
    //    absent from `page_markdown_map` while bloating the preceding page.
    // 2. Rarely, whole-document markdown omits page markers altogether (`len <= 1`).
    if page_count > 1 && !matches!(pdf_type, PdfDocumentType::Scanned | PdfDocumentType::ImageBased)
    {
        let missing_all_markers = result
            .markdown
            .as_deref()
            .is_some_and(|m| !m.trim().is_empty())
            && page_markdown_map.len() <= 1;

        if missing_all_markers {
            if let Ok(per_page) = pdf_inspector::extract_pages_markdown_mem(bytes, None) {
                for p in per_page.pages {
                    let trimmed = p.markdown.trim();
                    if !trimmed.is_empty() {
                        page_markdown_map.insert(p.page + 1, trimmed.to_owned());
                    }
                }
            }
        } else {
            let missing_pages: Vec<u32> = (1..=page_count)
                .filter(|pg| {
                    !needs_ocr_set.contains(pg)
                        && !invisible_pages_set.contains(pg)
                        && page_markdown_map
                            .get(pg)
                            .is_none_or(|md| md.trim().is_empty())
                })
                .collect();

            if !missing_pages.is_empty() {
                // Also refresh the nearest earlier present page before each missing page
                // so tables flushed onto it by `convert.rs` are not duplicated.
                let mut refresh_set: HashSet<u32> = missing_pages.iter().copied().collect();
                for &pg in &missing_pages {
                    if let Some((&prev_pg, _)) = page_markdown_map.range(..pg).next_back() {
                        refresh_set.insert(prev_pg);
                    }
                }
                let mut refresh_pages_1idx: Vec<u32> = refresh_set.into_iter().collect();
                refresh_pages_1idx.sort_unstable();
                let refresh_pages_0idx: Vec<u32> =
                    refresh_pages_1idx.iter().map(|&pg| pg - 1).collect();

                let mut refreshed_cleanly: HashSet<u32> = HashSet::new();
                if let Ok(per_page) =
                    pdf_inspector::extract_pages_markdown_mem(bytes, Some(&refresh_pages_0idx))
                {
                    for p in per_page.pages {
                        let pg = p.page + 1;
                        let trimmed = p.markdown.trim();
                        if !trimmed.is_empty() {
                            page_markdown_map.insert(pg, trimmed.to_owned());
                            refreshed_cleanly.insert(pg);
                        }
                    }
                }

                // `extract_pages_markdown_mem` suppresses a page's entire markdown whenever
                // it sees even 1 `U+FFFD` or a punctuation-heavy span (`detect_encoding_issues`
                // / `is_garbage_text`), even though whole-document `process_pdf_mem_with_options`
                // did not flag that page in `pages_needing_ocr`. Fall back to targeted per-page
                // item extraction for any page still missing after `extract_pages_markdown_mem`.
                let still_missing: HashSet<u32> = refresh_pages_1idx
                    .into_iter()
                    .filter(|pg| !refreshed_cleanly.contains(pg))
                    .collect();

                if !still_missing.is_empty()
                    && let Ok(items) =
                        pdf_inspector::extractor::extract_text_with_positions_mem_pages(
                            bytes,
                            Some(&still_missing),
                        )
                {
                    let mut items_by_page: BTreeMap<u32, Vec<pdf_inspector::TextItem>> =
                        BTreeMap::new();
                    for item in items {
                        if still_missing.contains(&item.page) {
                            items_by_page.entry(item.page).or_default().push(item);
                        }
                    }
                    let fallback_md_opts = MarkdownOptions {
                        include_page_numbers: false,
                        ..MarkdownOptions::default()
                    };
                    for (pg, page_items) in items_by_page {
                        let md = pdf_inspector::to_markdown_from_items(
                            page_items,
                            fallback_md_opts.clone(),
                        );
                        let trimmed = md.trim();
                        if !trimmed.is_empty() {
                            page_markdown_map.insert(pg, trimmed.to_owned());
                        }
                    }
                }
            }
        }
    }

    let dims = read_page_dimensions_pt(bytes);

    let mut pages = Vec::with_capacity(page_count as usize);
    for page_num in 1..=page_count {
        let markdown = page_markdown_map.remove(&page_num).unwrap_or_default();
        let inspector_ocr_reasons = reasons_by_page.remove(&page_num).unwrap_or_default();
        let has_invisible_text_layer = invisible_pages_set.contains(&page_num);
        let inspector_needs_ocr = needs_ocr_set.contains(&page_num) || has_invisible_text_layer;
        let (width_pt, height_pt) = dims
            .get((page_num - 1) as usize)
            .map_or((None, None), |&(w, h)| (Some(w), Some(h)));

        pages.push(InspectedPage {
            page: page_num,
            markdown,
            inspector_needs_ocr,
            inspector_ocr_reasons,
            has_invisible_text_layer,
            has_table: tables_set.contains(&page_num),
            has_columns: columns_set.contains(&page_num),
            width_pt,
            height_pt,
        });
    }

    let mut pages_with_invisible_text_layer: Vec<u32> =
        invisible_pages_set.into_iter().collect();
    pages_with_invisible_text_layer.sort_unstable();

    let metadata = DocumentMetadata {
        title: result.title.filter(|s| !s.is_empty()),
        author: result.author.filter(|s| !s.is_empty()),
        subject: result.subject.filter(|s| !s.is_empty()),
        keywords: result.keywords.filter(|s| !s.is_empty()),
        creator: result.creator.filter(|s| !s.is_empty()),
        producer: result.producer.filter(|s| !s.is_empty()),
        creation_date: result.creation_date.filter(|s| !s.is_empty()),
        mod_date: result.mod_date.filter(|s| !s.is_empty()),
    };

    Ok(PdfInspection {
        pdf_type,
        page_count,
        pages,
        cmap_gaps,
        cmap_gap_ratio,
        has_encoding_issues: result.has_encoding_issues,
        pages_needing_ocr,
        pages_with_tables: result.layout.pages_with_tables,
        pages_with_columns: result.layout.pages_with_columns,
        pages_with_invisible_text_layer,
        confidence: result.confidence,
        processing_time_ms: result.processing_time_ms,
        metadata,
    })
}
