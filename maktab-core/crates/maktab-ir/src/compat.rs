//! Nassila 2.2.0 compatibility projection (`MaktabExtractionResult` & `SourcePageBoundary`),
//! language profile computation, and SHA-256 hashing helpers.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    BlockIr, BlockKind, DocumentIr, LanguageProfile, PageRoute, PrimaryScript, Provenance,
    WarningSeverity,
};

/// Language codes matching `MaktabLanguage` in Nassila (`'eng' | 'fra' | 'ara'`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MaktabLanguage {
    Eng,
    Fra,
    Ara,
}

/// Extraction tier matching `MaktabExtractionTier` in Nassila (`'embedded_text' | 'ocr'`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MaktabExtractionTier {
    EmbeddedText,
    Ocr,
}

/// Character-offset page boundary matching `SourcePageBoundary` in `src/shared/source-artifact.ts`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourcePageBoundary {
    /// 1-indexed page number (`> 0`).
    pub page: u32,
    /// Unicode character start offset in `LegacyExtractionView::text`.
    pub start: usize,
    /// Unicode character end offset (exclusive) in `LegacyExtractionView::text`.
    pub end: usize,
}

/// Exact camelCase JSON projection matching `MaktabExtractionResult` in
/// `E:\Cursor Projects\Nassila\src\engine\maktab\types.ts`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LegacyExtractionView {
    pub text: String,
    pub page_count: usize,
    pub page_boundaries: Vec<SourcePageBoundary>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_confidences: Option<Vec<f32>>,
    pub warnings: Vec<String>,
    pub tier: MaktabExtractionTier,
    pub languages: Vec<MaktabLanguage>,
    pub needs_review: bool,
}

/// Computes lowercase 64-char hex SHA-256 digest matching `isSha256` in `source-artifact.ts`.
#[must_use]
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

/// Computes Arabic vs. Latin letter counts, Arabic ratio, and dominant script for `text`.
#[must_use]
pub fn compute_language_profile(text: &str) -> LanguageProfile {
    let mut ar_chars = 0usize;
    let mut en_chars = 0usize;

    for ch in text.chars() {
        if is_arabic_letter(ch) {
            ar_chars += 1;
        } else if is_latin_letter(ch) {
            en_chars += 1;
        }
    }

    let total = ar_chars + en_chars;
    let ar_ratio = if total == 0 {
        0.0
    } else {
        ar_chars as f32 / total as f32
    };

    let primary_script = if total == 0 {
        PrimaryScript::Unknown
    } else if ar_ratio >= 0.70 {
        PrimaryScript::Arabic
    } else if ar_ratio <= 0.15 {
        PrimaryScript::Latin
    } else {
        PrimaryScript::Mixed
    };

    LanguageProfile {
        ar_chars,
        en_chars,
        ar_ratio,
        primary_script,
    }
}

/// Returns `true` for Arabic alphabetic letters (basic, extended, and presentation forms),
/// excluding digits, diacritics, tatweel, and punctuation.
#[must_use]
fn is_arabic_letter(ch: char) -> bool {
    matches!(
        ch,
        '\u{0621}'..='\u{063A}'
            | '\u{0641}'..='\u{064A}'
            | '\u{0671}'..='\u{06D3}'
            | '\u{06D5}'
            | '\u{06FA}'..='\u{06FC}'
            | '\u{0750}'..='\u{077F}'
            | '\u{08A0}'..='\u{08FF}'
            | '\u{FB50}'..='\u{FDFF}'
            | '\u{FE70}'..='\u{FEFF}'
    )
}

/// Returns `true` for ASCII and Latin-Extended alphabetic letters.
#[must_use]
fn is_latin_letter(ch: char) -> bool {
    ch.is_ascii_alphabetic()
        || matches!(
            ch,
            '\u{00C0}'..='\u{00D6}' | '\u{00D8}'..='\u{00F6}' | '\u{00F8}'..='\u{024F}'
        )
}

fn render_block_text(block: &BlockIr) -> String {
    match &block.kind {
        BlockKind::Table(table) if !table.markdown.is_empty() => table.markdown.clone(),
        BlockKind::ListItem(meta)
            if !meta.prefix.is_empty() && !block.text.starts_with(&meta.prefix) =>
        {
            format!("{}{}", meta.prefix, block.text)
        }
        _ => block.text.clone(),
    }
}

pub(crate) fn project_legacy_view(doc: &DocumentIr) -> LegacyExtractionView {
    let block_by_id: HashMap<usize, &BlockIr> = doc.blocks.iter().map(|b| (b.id, b)).collect();

    let mut text = String::new();
    let mut char_cursor = 0usize;
    let mut page_boundaries = Vec::new();

    if doc.pages.is_empty() {
        if !doc.blocks.is_empty() {
            let page_text = join_blocks(doc.blocks.iter());
            let len_chars = page_text.chars().count();
            text.push_str(&page_text);
            page_boundaries.push(SourcePageBoundary {
                page: 1,
                start: 0,
                end: len_chars,
            });
        }
    } else {
        let single_page = doc.pages.len() == 1;
        for page in &doc.pages {
            let page_num = page.page.max(1);
            let page_blocks: Vec<&BlockIr> = if !page.block_ids.is_empty() {
                page.block_ids
                    .iter()
                    .filter_map(|id| block_by_id.get(id).copied())
                    .collect()
            } else {
                doc.blocks
                    .iter()
                    .filter(|b| {
                        b.page == Some(page_num) || (single_page && b.page.is_none())
                    })
                    .collect()
            };

            let page_text = join_blocks(page_blocks.into_iter());
            if !text.is_empty() && !page_text.is_empty() {
                text.push_str("\n\n");
                char_cursor += 2;
            }
            let start = char_cursor;
            let page_chars = page_text.chars().count();
            text.push_str(&page_text);
            char_cursor += page_chars;
            let end = char_cursor;

            page_boundaries.push(SourcePageBoundary {
                page: page_num,
                start,
                end,
            });
        }
    }

    let has_ocr_page = doc
        .pages
        .iter()
        .any(|p| matches!(p.route, PageRoute::OcrCompleted));
    let has_ocr_block = doc.blocks.iter().any(|b| {
        matches!(
            b.provenance,
            Provenance::WaraqaOcr | Provenance::LatinOcr | Provenance::HybridTableRepaired
        )
    });
    let tier = if has_ocr_page || has_ocr_block {
        MaktabExtractionTier::Ocr
    } else {
        MaktabExtractionTier::EmbeddedText
    };

    let page_confidences = if tier == MaktabExtractionTier::Ocr
        && doc.pages.iter().any(|p| p.confidence.is_some())
    {
        Some(
            doc.pages
                .iter()
                .map(|p| {
                    let raw = p.confidence.unwrap_or(0.0);
                    let pct = if raw <= 1.0 { raw * 100.0 } else { raw };
                    pct.clamp(0.0, 100.0)
                })
                .collect(),
        )
    } else {
        None
    };

    let mut warnings: Vec<String> = doc
        .warnings
        .iter()
        .map(|w| format!("[{}] {}", w.code, w.message))
        .collect();

    let mut has_pending_ocr = false;
    for page in &doc.pages {
        if let PageRoute::RouteToOcr { reasons } = &page.route {
            has_pending_ocr = true;
            warnings.push(format!(
                "[route_to_ocr] Page {} requires OCR ({})",
                page.page,
                reasons.join(", ")
            ));
        }
    }

    let profile = if doc.language_profile.ar_chars == 0 && doc.language_profile.en_chars == 0 {
        compute_language_profile(&text)
    } else {
        doc.language_profile.clone()
    };

    let mut languages = Vec::new();
    if profile.ar_chars >= profile.en_chars {
        if profile.ar_chars > 0 {
            languages.push(MaktabLanguage::Ara);
        }
        if profile.en_chars > 0 {
            languages.push(MaktabLanguage::Eng);
        }
    } else {
        if profile.en_chars > 0 {
            languages.push(MaktabLanguage::Eng);
        }
        if profile.ar_chars > 0 {
            languages.push(MaktabLanguage::Ara);
        }
    }

    let has_severe_warning = doc
        .warnings
        .iter()
        .any(|w| matches!(w.severity, WarningSeverity::Warning | WarningSeverity::Error));
    let has_low_confidence = doc.pages.iter().any(|p| {
        p.confidence.is_some_and(|c| {
            let norm = if c > 1.0 { c / 100.0 } else { c };
            norm < 0.70
        })
    });
    let needs_review =
        has_pending_ocr || has_severe_warning || has_low_confidence || text.trim().is_empty();

    LegacyExtractionView {
        text,
        page_count: page_boundaries.len(),
        page_boundaries,
        page_confidences,
        warnings,
        tier,
        languages,
        needs_review,
    }
}

fn join_blocks<'a>(blocks: impl Iterator<Item = &'a BlockIr>) -> String {
    let mut out = String::new();
    for block in blocks {
        let rendered = render_block_text(block);
        if rendered.is_empty() {
            continue;
        }
        if !out.is_empty() {
            out.push_str("\n\n");
        }
        out.push_str(&rendered);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        BlockIr, BlockKind, DocumentIr, DocumentWarning, PageIr, PageRoute, Provenance,
        SemanticRole, SourceFormat, TableIr,
    };

    #[test]
    fn sha256_hex_matches_known_vector() {
        let digest = sha256_hex(b"hello world");
        assert_eq!(
            digest,
            "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"
        );
        assert_eq!(digest.len(), 64);
    }

    #[test]
    fn language_profile_classifies_arabic_english_mixed_and_empty() {
        let ar = compute_language_profile("تقرير التنمية الاقتصادية في اليمن ٢٠٢٤");
        assert_eq!(ar.primary_script, PrimaryScript::Arabic);
        assert!(ar.ar_chars > 20);
        assert_eq!(ar.en_chars, 0);
        assert!((ar.ar_ratio - 1.0).abs() < f32::EPSILON);

        let en = compute_language_profile("Economic development report 2024.");
        assert_eq!(en.primary_script, PrimaryScript::Latin);
        assert_eq!(en.ar_chars, 0);
        assert!(en.en_chars > 20);
        assert!((en.ar_ratio - 0.0).abs() < f32::EPSILON);

        let mixed = compute_language_profile("التنمية الاقتصادية Economic development");
        assert_eq!(mixed.primary_script, PrimaryScript::Mixed);
        assert!(mixed.ar_ratio > 0.15 && mixed.ar_ratio < 0.70);

        let empty = compute_language_profile("12345 — ٠١٢٣٤");
        assert_eq!(empty.primary_script, PrimaryScript::Unknown);
        assert_eq!(empty.ar_chars, 0);
        assert_eq!(empty.en_chars, 0);
        assert!((empty.ar_ratio - 0.0).abs() < f32::EPSILON);
    }

    #[test]
    fn legacy_view_serializes_exact_camel_case_shape_and_char_offsets() {
        let mut doc = DocumentIr::new(SourceFormat::Pdf, sha256_hex(b"pdf-bytes"));
        doc.pages = vec![
            PageIr {
                page: 1,
                route: PageRoute::DigitalClean,
                width_pt: Some(595.0),
                height_pt: Some(842.0),
                block_ids: vec![0],
                confidence: None,
            },
            PageIr {
                page: 2,
                route: PageRoute::DigitalClean,
                width_pt: Some(595.0),
                height_pt: Some(842.0),
                block_ids: vec![1],
                confidence: None,
            },
        ];
        doc.blocks = vec![
            BlockIr {
                id: 0,
                page: Some(1),
                kind: BlockKind::Paragraph,
                role: SemanticRole::Body,
                text: "مرحبا".to_owned(),
                spans: vec![],
                bbox: None,
                provenance: Provenance::PdfDigital,
                confidence: None,
                rtl: true,
            },
            BlockIr {
                id: 1,
                page: Some(2),
                kind: BlockKind::Table(TableIr {
                    rows: vec![vec!["A".to_owned(), "B".to_owned()]],
                    markdown: "| A | B |".to_owned(),
                }),
                role: SemanticRole::Body,
                text: "A B".to_owned(),
                spans: vec![],
                bbox: None,
                provenance: Provenance::PdfDigital,
                confidence: None,
                rtl: false,
            },
        ];
        doc.recompute_language_profile();

        let view = doc.to_legacy_view();
        assert_eq!(view.text, "مرحبا\n\n| A | B |");
        assert_eq!(view.page_count, 2);
        assert_eq!(view.page_boundaries.len(), 2);
        // Character offsets (not UTF-8 byte offsets!): "مرحبا" is 5 chars, "\n\n" is 2 chars
        assert_eq!(
            view.page_boundaries[0],
            SourcePageBoundary {
                page: 1,
                start: 0,
                end: 5
            }
        );
        assert_eq!(
            view.page_boundaries[1],
            SourcePageBoundary {
                page: 2,
                start: 7,
                end: 16
            }
        );
        assert_eq!(view.tier, MaktabExtractionTier::EmbeddedText);
        assert_eq!(view.languages, vec![MaktabLanguage::Ara, MaktabLanguage::Eng]);
        assert!(!view.needs_review);
        assert!(view.page_confidences.is_none());

        let val = serde_json::to_value(&view).expect("serialize LegacyExtractionView");
        let obj = val.as_object().expect("JSON object");
        assert!(obj.contains_key("text"));
        assert!(obj.contains_key("pageCount"));
        assert!(obj.contains_key("pageBoundaries"));
        assert!(obj.contains_key("warnings"));
        assert!(obj.contains_key("tier"));
        assert!(obj.contains_key("languages"));
        assert!(obj.contains_key("needsReview"));
        assert!(!obj.contains_key("pageConfidences"));
        assert_eq!(obj["tier"], "embedded_text");
        assert_eq!(obj["pageCount"], 2);
        assert_eq!(obj["needsReview"], false);
        assert_eq!(obj["languages"], serde_json::json!(["ara", "eng"]));
    }

    #[test]
    fn legacy_view_marks_ocr_tier_and_needs_review_when_routed_or_warned() {
        let mut doc = DocumentIr::new(SourceFormat::Pdf, sha256_hex(b"scanned"));
        doc.pages = vec![
            PageIr {
                page: 1,
                route: PageRoute::OcrCompleted,
                width_pt: None,
                height_pt: None,
                block_ids: vec![0],
                confidence: Some(0.92),
            },
            PageIr {
                page: 2,
                route: PageRoute::RouteToOcr {
                    reasons: vec!["mojibake".to_owned()],
                },
                width_pt: None,
                height_pt: None,
                block_ids: vec![],
                confidence: Some(0.40),
            },
        ];
        doc.blocks = vec![BlockIr {
            id: 0,
            page: Some(1),
            kind: BlockKind::Paragraph,
            role: SemanticRole::Body,
            text: "نص عربي مستخرج".to_owned(),
            spans: vec![],
            bbox: None,
            provenance: Provenance::WaraqaOcr,
            confidence: Some(0.92),
            rtl: true,
        }];
        doc.warnings.push(DocumentWarning {
            code: "sparse_page".to_owned(),
            message: "Page 2 had sparse glyphs".to_owned(),
            severity: WarningSeverity::Warning,
            page: Some(2),
            block_id: None,
        });
        doc.recompute_language_profile();

        let view = doc.to_legacy_view();
        assert_eq!(view.tier, MaktabExtractionTier::Ocr);
        assert!(view.needs_review);
        assert_eq!(view.page_confidences, Some(vec![92.0, 40.0]));
        assert_eq!(view.warnings.len(), 2);

        let val = serde_json::to_value(&view).unwrap();
        assert_eq!(val["tier"], "ocr");
        assert_eq!(val["needsReview"], true);
        assert!(val.as_object().unwrap().contains_key("pageConfidences"));
    }
}
