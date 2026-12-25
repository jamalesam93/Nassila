//! Unified Document Intermediate Representation (`maktab-ir-v1`) shared across
//! DOCX, PDF, OCR, Citation Analysis, Embedding Retrieval, and future Tauri 2 IPC.

pub mod compat;

use serde::{Deserialize, Serialize};

pub use compat::{
    LegacyExtractionView, MaktabExtractionTier, MaktabLanguage, SourcePageBoundary,
    compute_language_profile, sha256_hex,
};

/// Canonical IR schema identifier.
pub const SCHEMA_VERSION: &str = "maktab-ir-v1";

/// Unified representation of an ingested manuscript or source document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DocumentIr {
    pub schema_version: String,
    pub source_format: SourceFormat,
    pub sha256: String,
    pub language_profile: LanguageProfile,
    pub pages: Vec<PageIr>,
    pub blocks: Vec<BlockIr>,
    pub footnotes: Vec<NoteIr>,
    pub endnotes: Vec<NoteIr>,
    pub topology: DocumentTopology,
    pub reference_sections: Vec<ReferenceSectionIr>,
    pub citations: Vec<InTextCitationIr>,
    pub citation_mappings: Vec<CitationMappingIr>,
    pub warnings: Vec<DocumentWarning>,
}

impl DocumentIr {
    /// Creates an empty `DocumentIr` initialized to [`SCHEMA_VERSION`].
    #[must_use]
    pub fn new(source_format: SourceFormat, sha256: impl Into<String>) -> Self {
        Self {
            schema_version: SCHEMA_VERSION.to_owned(),
            source_format,
            sha256: sha256.into(),
            language_profile: LanguageProfile::default(),
            pages: Vec::new(),
            blocks: Vec::new(),
            footnotes: Vec::new(),
            endnotes: Vec::new(),
            topology: DocumentTopology::None,
            reference_sections: Vec::new(),
            citations: Vec::new(),
            citation_mappings: Vec::new(),
            warnings: Vec::new(),
        }
    }

    /// Recomputes `language_profile` from all block texts currently stored in the IR.
    pub fn recompute_language_profile(&mut self) {
        let mut combined = String::new();
        for block in &self.blocks {
            if !combined.is_empty() {
                combined.push('\n');
            }
            combined.push_str(&block.text);
        }
        self.language_profile = compute_language_profile(&combined);
    }

    /// Projects this structured `DocumentIr` to Nassila 2.2.0's legacy
    /// `MaktabExtractionResult` JSON shape.
    #[must_use]
    pub fn to_legacy_view(&self) -> LegacyExtractionView {
        compat::project_legacy_view(self)
    }
}

/// Source file container format.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SourceFormat {
    Docx,
    Pdf,
    Markdown,
    PlainText,
}

/// Dominant script classification for a document or block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrimaryScript {
    Arabic,
    Latin,
    Mixed,
    #[default]
    Unknown,
}

/// Script/language character counts and Arabic ratio computed over extracted text.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct LanguageProfile {
    pub ar_chars: usize,
    pub en_chars: usize,
    pub ar_ratio: f32,
    pub primary_script: PrimaryScript,
}

/// Per-page routing decision and layout summary.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PageIr {
    /// 1-indexed page number (or `1` for a logical DOCX document page).
    pub page: u32,
    pub route: PageRoute,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width_pt: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height_pt: Option<f32>,
    #[serde(default)]
    pub block_ids: Vec<usize>,
    /// Optional normalized extraction confidence in `0.0..=1.0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f32>,
}

/// Processing route assigned to a page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PageRoute {
    DigitalClean,
    RouteToOcr { reasons: Vec<String> },
    OcrCompleted,
    DocxLogical,
}

/// A single reading-order structural block (heading, paragraph, list item, table, etc.).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlockIr {
    pub id: usize,
    /// 1-indexed page number (populated for PDF pages; optional for DOCX).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    pub kind: BlockKind,
    pub role: SemanticRole,
    pub text: String,
    #[serde(default)]
    pub spans: Vec<InlineSpan>,
    /// Optional PDF/OCR bounding box `[x0, y0, x1, y1]`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bbox: Option<[f32; 4]>,
    pub provenance: Provenance,
    /// Optional extraction confidence in `0.0..=1.0`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub confidence: Option<f32>,
    pub rtl: bool,
}

/// Structural type of a [`BlockIr`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BlockKind {
    Heading(HeadingMeta),
    Paragraph,
    ListItem(ListMeta),
    Table(TableIr),
    TextBox,
    Caption,
    Code,
    FootnoteDef { id: String },
}

/// Heading metadata including how the heading level was determined.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeadingMeta {
    /// Heading depth (`1..=6` typically).
    pub level: u8,
    pub source: HeadingSource,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style_id: Option<String>,
}

/// Signal source that established a heading block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeadingSource {
    Styled,
    OutlineLvl,
    VisualInferred,
}

/// Word/Markdown list item numbering metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListMeta {
    pub num_id: String,
    pub level: u8,
    pub format: ListFormat,
    /// Rendered prefix (e.g. `"1. "`, `"- "`, `"أ. "`).
    pub prefix: String,
}

/// List numbering format extracted from OOXML `w:numFmt` or Markdown syntax.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ListFormat {
    Decimal,
    Bullet,
    LowerLetter,
    UpperLetter,
    LowerRoman,
    UpperRoman,
    ArabicAlpha,
    ArabicAbjad,
    Other(String),
}

/// Structured table payload preserving both cell grid and Markdown rendering.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TableIr {
    pub rows: Vec<Vec<String>>,
    pub markdown: String,
}

/// Inline span anchored within a block's or note's `text`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InlineSpan {
    /// UTF-8 byte start offset within `text`.
    pub start: usize,
    /// UTF-8 byte end offset (exclusive) within `text`.
    pub end: usize,
    /// Optional Unicode character start offset within `text`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub char_start: Option<usize>,
    /// Optional Unicode character end offset (exclusive) within `text`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub char_end: Option<usize>,
    pub kind: InlineSpanKind,
}

impl InlineSpan {
    /// Constructs an [`InlineSpan`] with UTF-8 byte offsets.
    #[must_use]
    pub fn new(start: usize, end: usize, kind: InlineSpanKind) -> Self {
        Self {
            start,
            end,
            char_start: None,
            char_end: None,
            kind,
        }
    }

    /// Constructs an [`InlineSpan`] from UTF-8 byte offsets into `text`, automatically
    /// populating `char_start` and `char_end`.
    #[must_use]
    pub fn from_byte_range(text: &str, start: usize, end: usize, kind: InlineSpanKind) -> Self {
        let clamped_start = start.min(text.len());
        let clamped_end = end.min(text.len()).max(clamped_start);
        let char_start = text.get(..clamped_start).map(|s| s.chars().count());
        let char_end = text.get(..clamped_end).map(|s| s.chars().count());
        Self {
            start: clamped_start,
            end: clamped_end,
            char_start,
            char_end,
            kind,
        }
    }
}

/// Semantic kind and metadata of an [`InlineSpan`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InlineSpanKind {
    Superscript,
    FootnoteRef { id: String },
    EndnoteRef { id: String },
    Hyperlink { url: String },
    FieldCode { instruction: String },
}

/// Isolated footnote or endnote entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteIr {
    pub id: String,
    pub text: String,
    #[serde(default)]
    pub spans: Vec<InlineSpan>,
}

/// High-level semantic role of a block inside an academic document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SemanticRole {
    Body,
    ReferenceHeader,
    ReferenceEntry,
    CvAppendix,
    GlossaryDecoy,
    Toc,
    #[default]
    Unknown,
}

/// Extraction engine provenance for a block.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Provenance {
    Ooxml,
    PdfDigital,
    WaraqaOcr,
    LatinOcr,
    HybridTableRepaired,
}

/// Detected reference organization pattern across the document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentTopology {
    MonolithicRefs,
    PerChapterRefs,
    InterleavedMdFootnotes,
    WordFootnotes,
    #[default]
    None,
}

/// Scoped bibliography / reference section detected in the document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReferenceSectionIr {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header_block_id: Option<usize>,
    pub header_text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading_level: Option<u8>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chapter_hint: Option<String>,
    #[serde(default)]
    pub entries: Vec<BibEntryIr>,
}

/// A single bibliography entry inside a [`ReferenceSectionIr`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BibEntryIr {
    pub key: String,
    pub raw: String,
    pub block_id: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub csl: Option<CslEntryIr>,
}

/// Parsed CSL author name (supports both personal family/given and institutional literal names).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CslAuthor {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub given: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub literal: Option<String>,
}

/// Normalized CSL-like bibliographic metadata for a [`BibEntryIr`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct CslEntryIr {
    pub entry_type: String,
    #[serde(default)]
    pub authors: Vec<CslAuthor>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<String>,
    #[serde(default)]
    pub is_hijri: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub container_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doi: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub issue: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pages: Option<String>,
}

/// Syntactic category of an in-text citation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CitationKind {
    NumericBracket,
    NumericSuperscript,
    NumericParen,
    MarkdownFootnote,
    WordFootnote,
    Endnote,
    AuthorYear,
}

/// An in-text citation mention extracted from a body block.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InTextCitationIr {
    pub kind: CitationKind,
    pub raw: String,
    pub block_id: usize,
    /// UTF-8 byte start offset in the block's `text`.
    pub start: usize,
    /// UTF-8 byte end offset (exclusive) in the block's `text`.
    pub end: usize,
    #[serde(default)]
    pub numbers: Vec<u32>,
    #[serde(default)]
    pub authors: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub year: Option<u32>,
    #[serde(default)]
    pub is_hijri: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locator: Option<String>,
}

/// Resolution result linking an [`InTextCitationIr`] to bibliography keys.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CitationMappingIr {
    pub citation_index: usize,
    #[serde(default)]
    pub matched_keys: Vec<String>,
    #[serde(default)]
    pub ambiguous_candidates: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warning: Option<String>,
}

/// Diagnostic severity for a [`DocumentWarning`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WarningSeverity {
    Info,
    #[default]
    Warning,
    Error,
}

/// Structured warning emitted during ingestion, routing, OCR, or citation resolution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DocumentWarning {
    pub code: String,
    pub message: String,
    pub severity: WarningSeverity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub block_id: Option<usize>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_document_ir() -> DocumentIr {
        let sha = sha256_hex(b"sample-manuscript");
        let mut doc = DocumentIr::new(SourceFormat::Docx, sha);
        let p0_text = "شهدت التنمية الاقتصادية في اليمن تحولات كبيرة[1]".to_owned();
        let ref_span_start = p0_text.find("[1]").expect("citation marker present");
        let ref_span_end = p0_text.len();

        doc.pages.push(PageIr {
            page: 1,
            route: PageRoute::DocxLogical,
            width_pt: None,
            height_pt: None,
            block_ids: vec![0, 1, 2, 3],
            confidence: None,
        });

        doc.blocks = vec![
            BlockIr {
                id: 0,
                page: Some(1),
                kind: BlockKind::Heading(HeadingMeta {
                    level: 1,
                    source: HeadingSource::Styled,
                    style_id: Some("Heading1".to_owned()),
                }),
                role: SemanticRole::Body,
                text: "المقدمة".to_owned(),
                spans: vec![],
                bbox: None,
                provenance: Provenance::Ooxml,
                confidence: None,
                rtl: true,
            },
            BlockIr {
                id: 1,
                page: Some(1),
                kind: BlockKind::Paragraph,
                role: SemanticRole::Body,
                text: p0_text.clone(),
                spans: vec![InlineSpan::from_byte_range(
                    &p0_text,
                    ref_span_start,
                    ref_span_end,
                    InlineSpanKind::Superscript,
                )],
                bbox: None,
                provenance: Provenance::Ooxml,
                confidence: None,
                rtl: true,
            },
            BlockIr {
                id: 2,
                page: Some(1),
                kind: BlockKind::Heading(HeadingMeta {
                    level: 1,
                    source: HeadingSource::VisualInferred,
                    style_id: None,
                }),
                role: SemanticRole::ReferenceHeader,
                text: "المصادر والمراجع".to_owned(),
                spans: vec![],
                bbox: None,
                provenance: Provenance::Ooxml,
                confidence: None,
                rtl: true,
            },
            BlockIr {
                id: 3,
                page: Some(1),
                kind: BlockKind::ListItem(ListMeta {
                    num_id: "1".to_owned(),
                    level: 0,
                    format: ListFormat::Decimal,
                    prefix: "1. ".to_owned(),
                }),
                role: SemanticRole::ReferenceEntry,
                text: "الغيلي، عبدالمجيد (2021). اقتصاد اليمن. دار الفكر.".to_owned(),
                spans: vec![],
                bbox: None,
                provenance: Provenance::Ooxml,
                confidence: None,
                rtl: true,
            },
        ];

        doc.footnotes.push(NoteIr {
            id: "1".to_owned(),
            text: "انظر التقرير السنوي للبنك المركزي.".to_owned(),
            spans: vec![InlineSpan::new(
                0,
                8,
                InlineSpanKind::Hyperlink {
                    url: "https://example.org/report".to_owned(),
                },
            )],
        });

        doc.topology = DocumentTopology::MonolithicRefs;
        doc.reference_sections.push(ReferenceSectionIr {
            header_block_id: Some(2),
            header_text: "المصادر والمراجع".to_owned(),
            heading_level: Some(1),
            chapter_hint: None,
            entries: vec![BibEntryIr {
                key: "ref-1".to_owned(),
                raw: "الغيلي، عبدالمجيد (2021). اقتصاد اليمن. دار الفكر.".to_owned(),
                block_id: 3,
                csl: Some(CslEntryIr {
                    entry_type: "book".to_owned(),
                    authors: vec![CslAuthor {
                        family: Some("الغيلي".to_owned()),
                        given: Some("عبدالمجيد".to_owned()),
                        literal: None,
                    }],
                    year: Some("2021".to_owned()),
                    is_hijri: false,
                    title: Some("اقتصاد اليمن".to_owned()),
                    container_title: None,
                    publisher: Some("دار الفكر".to_owned()),
                    doi: None,
                    url: None,
                    volume: None,
                    issue: None,
                    pages: None,
                }),
            }],
        });

        doc.citations.push(InTextCitationIr {
            kind: CitationKind::NumericBracket,
            raw: "[1]".to_owned(),
            block_id: 1,
            start: ref_span_start,
            end: ref_span_end,
            numbers: vec![1],
            authors: vec![],
            year: None,
            is_hijri: false,
            locator: None,
        });

        doc.citation_mappings.push(CitationMappingIr {
            citation_index: 0,
            matched_keys: vec!["ref-1".to_owned()],
            ambiguous_candidates: vec![],
            warning: None,
        });

        doc.recompute_language_profile();
        doc
    }

    #[test]
    fn document_ir_json_roundtrip() {
        let doc = sample_document_ir();
        assert_eq!(doc.schema_version, SCHEMA_VERSION);
        assert_eq!(doc.sha256.len(), 64);

        let json = serde_json::to_string_pretty(&doc).expect("serialize DocumentIr");
        let parsed: DocumentIr = serde_json::from_str(&json).expect("deserialize DocumentIr");
        assert_eq!(doc, parsed);
    }

    #[test]
    fn inline_span_char_offsets_handle_multibyte_arabic() {
        let text = "مرحبا[1]";
        let start = text.find('[').unwrap();
        let end = text.len();
        let span = InlineSpan::from_byte_range(text, start, end, InlineSpanKind::Superscript);
        assert_eq!(span.start, 10); // 5 Arabic chars * 2 bytes
        assert_eq!(span.end, 13);
        assert_eq!(span.char_start, Some(5));
        assert_eq!(span.char_end, Some(8));
    }

    #[test]
    fn page_route_and_block_kind_variants_roundtrip() {
        let route = PageRoute::RouteToOcr {
            reasons: vec!["cmap_gap".to_owned(), "mojibake".to_owned()],
        };
        let route_json = serde_json::to_string(&route).unwrap();
        let decoded_route: PageRoute = serde_json::from_str(&route_json).unwrap();
        assert_eq!(route, decoded_route);

        let table_kind = BlockKind::Table(TableIr {
            rows: vec![
                vec!["السنة".to_owned(), "النسبة".to_owned()],
                vec!["2024".to_owned(), "12.5%".to_owned()],
            ],
            markdown: "| السنة | النسبة |\n| --- | --- |\n| 2024 | 12.5% |".to_owned(),
        });
        let kind_json = serde_json::to_string(&table_kind).unwrap();
        let decoded_kind: BlockKind = serde_json::from_str(&kind_json).unwrap();
        assert_eq!(table_kind, decoded_kind);

        let fn_kind = BlockKind::FootnoteDef {
            id: "12".to_owned(),
        };
        let fn_json = serde_json::to_string(&fn_kind).unwrap();
        let decoded_fn: BlockKind = serde_json::from_str(&fn_json).unwrap();
        assert_eq!(fn_kind, decoded_fn);
    }
}
