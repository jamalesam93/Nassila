//! Zero-training 256d EmbeddingGemma-2 heading classifier with structural and positional priors.
//!
//! Uses calibrated 256d L2-normalized prototype centroids (`assets/heading_centroids_256d.json`,
//! <10 KB) embedded directly into the binary via `include_str!`. Stamps
//! [`SemanticRole::ReferenceHeader`], [`SemanticRole::CvAppendix`], and
//! [`SemanticRole::GlossaryDecoy`] onto [`BlockKind::Heading`] blocks (both styled and
//! `VisualInferred`) so `maktab-cite::analyze_document` picks them up seamlessly.

use std::sync::OnceLock;

use maktab_ir::{BlockKind, DocumentIr, SemanticRole};
use regex::Regex;
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::backend::{DEFAULT_MRL_DIM, PromptKind, TextEmbedder, cosine_similarity};
use crate::error::EmbedError;

const EMBEDDED_CENTROIDS_JSON: &str = include_str!("../assets/heading_centroids_256d.json");

/// Heading prototype classes represented in `assets/heading_centroids_256d.json`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeadingClass {
    ReferenceHeader,
    CvAppendix,
    BodyHeading,
    GlossaryDecoy,
}

impl HeadingClass {
    const ALL: [Self; 4] = [
        Self::ReferenceHeader,
        Self::CvAppendix,
        Self::BodyHeading,
        Self::GlossaryDecoy,
    ];

    /// Maps a prototype class to the corresponding [`SemanticRole`].
    #[must_use]
    pub const fn to_semantic_role(self) -> SemanticRole {
        match self {
            Self::ReferenceHeader => SemanticRole::ReferenceHeader,
            Self::CvAppendix => SemanticRole::CvAppendix,
            Self::BodyHeading => SemanticRole::Body,
            Self::GlossaryDecoy => SemanticRole::GlossaryDecoy,
        }
    }
}

/// Calibrated 256d L2-normalized prototype centroids loaded from `assets/heading_centroids_256d.json`.
#[derive(Debug, Clone)]
pub struct HeadingCentroids {
    pub model: String,
    pub dim: usize,
    pub reference_header: Vec<f32>,
    pub cv_appendix: Vec<f32>,
    pub body_heading: Vec<f32>,
    pub glossary_decoy: Vec<f32>,
}

#[derive(Deserialize)]
struct CentroidAssetFile {
    model: String,
    dim: usize,
    centroids: CentroidVectors,
}

#[derive(Deserialize)]
struct CentroidVectors {
    reference_header: Vec<f32>,
    cv_appendix: Vec<f32>,
    body_heading: Vec<f32>,
    glossary_decoy: Vec<f32>,
}

impl HeadingCentroids {
    /// Returns the embedded calibrated 256d EmbeddingGemma-2 centroids (`assets/heading_centroids_256d.json`).
    pub fn embedded() -> Result<&'static Self, EmbedError> {
        static CACHE: OnceLock<Result<HeadingCentroids, String>> = OnceLock::new();
        let res = CACHE.get_or_init(|| {
            Self::from_json(EMBEDDED_CENTROIDS_JSON).map_err(|e| e.to_string())
        });
        match res {
            Ok(c) => Ok(c),
            Err(msg) => Err(EmbedError::CentroidAsset(msg.clone())),
        }
    }

    /// Parses and validates a centroid JSON asset.
    pub fn from_json(json: &str) -> Result<Self, EmbedError> {
        let parsed: CentroidAssetFile = serde_json::from_str(json)?;
        if parsed.dim == 0 {
            return Err(EmbedError::CentroidAsset("centroid dim must be > 0".to_owned()));
        }
        for (name, vec) in [
            ("reference_header", &parsed.centroids.reference_header),
            ("cv_appendix", &parsed.centroids.cv_appendix),
            ("body_heading", &parsed.centroids.body_heading),
            ("glossary_decoy", &parsed.centroids.glossary_decoy),
        ] {
            if vec.len() != parsed.dim {
                return Err(EmbedError::CentroidAsset(format!(
                    "centroid `{name}` has length {}, expected {}",
                    vec.len(),
                    parsed.dim
                )));
            }
            if !vec.iter().all(|v| v.is_finite()) {
                return Err(EmbedError::CentroidAsset(format!(
                    "centroid `{name}` contains non-finite floats"
                )));
            }
        }
        Ok(Self {
            model: parsed.model,
            dim: parsed.dim,
            reference_header: parsed.centroids.reference_header,
            cv_appendix: parsed.centroids.cv_appendix,
            body_heading: parsed.centroids.body_heading,
            glossary_decoy: parsed.centroids.glossary_decoy,
        })
    }

    fn vector(&self, class: HeadingClass) -> &[f32] {
        match class {
            HeadingClass::ReferenceHeader => &self.reference_header,
            HeadingClass::CvAppendix => &self.cv_appendix,
            HeadingClass::BodyHeading => &self.body_heading,
            HeadingClass::GlossaryDecoy => &self.glossary_decoy,
        }
    }
}

/// Thresholds and structural-prior settings for [`classify_document_headings_with_options`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ClassifierOptions {
    pub ref_min_sim: f32,
    pub ref_min_margin: f32,
    pub ref_early_pos_threshold: f32,
    pub cv_min_sim: f32,
    pub cv_min_margin: f32,
    pub cv_min_pos_ratio: f32,
    pub decoy_min_sim: f32,
    pub decoy_min_margin: f32,
}

impl Default for ClassifierOptions {
    fn default() -> Self {
        Self {
            ref_min_sim: 0.895,
            ref_min_margin: 0.016,
            ref_early_pos_threshold: 0.50,
            cv_min_sim: 0.880,
            cv_min_margin: 0.018,
            cv_min_pos_ratio: 0.65,
            decoy_min_sim: 0.890,
            decoy_min_margin: 0.022,
        }
    }
}

/// Per-heading classification detail emitted inside [`HeadingClassificationReport`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeadingClassification {
    pub block_id: usize,
    pub block_index: usize,
    pub heading_level: u8,
    pub pos_ratio: f32,
    pub text: String,
    pub raw_class: HeadingClass,
    pub assigned_role: SemanticRole,
    pub top1_sim: f32,
    pub margin: f32,
    pub stamped: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prior_note: Option<String>,
}

/// Summary report returned by [`classify_document_headings`].
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct HeadingClassificationReport {
    pub total_headings: usize,
    pub reference_headers: usize,
    pub cv_appendices: usize,
    pub glossary_decoys: usize,
    pub body_headings: usize,
    pub headings: Vec<HeadingClassification>,
}

fn ref_cue_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)(?:\breferences?\b|\bbibliography\b|\bworks?\s+cited\b|\bliterature\s+cited\b|(?:ال)?مراجع|(?:ال)?مصادر)",
        )
        .expect("valid regex")
    })
}

fn body_section_marker_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?iu)(?:^|\s)(?:المبحث|الفصل|الباب|المحور|chapter\s+\d+|section\s+\d+)")
            .expect("valid regex")
    })
}

fn glossary_decoy_cue_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)(?:المصطلحات|الاختصارات|اختصارات|glossary|abbreviations|جدول\s+المحتويات|table\s+of\s+contents|تسلسل\s+المصادر|source\s+hierarchy)",
        )
        .expect("valid regex")
    })
}

fn normalize_for_cues(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.nfkc() {
        if c == '\u{0640}'
            || matches!(
                c,
                '\u{0610}'..='\u{061A}'
                    | '\u{064B}'..='\u{065F}'
                    | '\u{0670}'
                    | '\u{06D6}'..='\u{06ED}'
            )
        {
            continue;
        }
        let mapped = match c {
            '\u{0622}' | '\u{0623}' | '\u{0625}' | '\u{0671}' => '\u{0627}',
            '\u{0649}' => '\u{064A}',
            '\u{0629}' => '\u{0647}',
            other => other,
        };
        for lc in mapped.to_lowercase() {
            out.push(lc);
        }
    }
    out
}

/// Classifies all [`BlockKind::Heading`] blocks (both styled and `VisualInferred`) in `doc`
/// using the embedded calibrated 256d EmbeddingGemma-2 centroids + structural/positional priors.
///
/// Stamps [`SemanticRole::ReferenceHeader`], [`SemanticRole::CvAppendix`], or
/// [`SemanticRole::GlossaryDecoy`] onto matching heading blocks so `maktab-cite::analyze_document`
/// picks them up cleanly.
pub fn classify_document_headings(
    doc: &mut DocumentIr,
    embedder: &dyn TextEmbedder,
) -> Result<HeadingClassificationReport, EmbedError> {
    let centroids = HeadingCentroids::embedded()?;
    classify_document_headings_with_options(doc, embedder, centroids, &ClassifierOptions::default())
}

/// Configurable version of [`classify_document_headings`] accepting custom centroids and thresholds.
pub fn classify_document_headings_with_options(
    doc: &mut DocumentIr,
    embedder: &dyn TextEmbedder,
    centroids: &HeadingCentroids,
    opts: &ClassifierOptions,
) -> Result<HeadingClassificationReport, EmbedError> {
    let total_blocks = doc.blocks.len();
    let heading_indices: Vec<(usize, usize, u8)> = doc
        .blocks
        .iter()
        .enumerate()
        .filter_map(|(idx, block)| match &block.kind {
            BlockKind::Heading(meta) if !block.text.trim().is_empty() => {
                Some((idx, block.id, meta.level))
            }
            _ => None,
        })
        .collect();

    if heading_indices.is_empty() {
        return Ok(HeadingClassificationReport::default());
    }

    let heading_texts: Vec<String> = heading_indices
        .iter()
        .map(|&(idx, _, _)| doc.blocks[idx].text.trim().to_owned())
        .collect();
    let text_refs: Vec<&str> = heading_texts.iter().map(String::as_str).collect();

    let dim = if centroids.dim > 0 {
        centroids.dim
    } else {
        DEFAULT_MRL_DIM
    };
    let embeddings = embedder.embed(PromptKind::Classification, &text_refs, dim)?;
    if embeddings.len() != heading_indices.len() {
        return Err(EmbedError::CountMismatch {
            expected: heading_indices.len(),
            actual: embeddings.len(),
        });
    }

    let mut report = HeadingClassificationReport {
        total_headings: heading_indices.len(),
        ..Default::default()
    };

    let denom = total_blocks.saturating_sub(1).max(1) as f32;
    let mut in_cv_appendix = false;

    for (h_pos, &(block_idx, block_id, level)) in heading_indices.iter().enumerate() {
        let text = &heading_texts[h_pos];
        let emb = &embeddings[h_pos];
        let pos_ratio = (block_idx as f32) / denom;

        let mut scores: [(HeadingClass, f32); 4] = HeadingClass::ALL.map(|cls| {
            let sim = cosine_similarity(emb, centroids.vector(cls));
            (cls, sim)
        });
        scores.sort_by(|a, b| b.1.total_cmp(&a.1));

        let (raw_class, top1_sim) = scores[0];
        let margin = top1_sim - scores[1].1;
        let norm_text = normalize_for_cues(text);

        let mut prior_note: Option<String> = None;
        let assigned_role = match raw_class {
            HeadingClass::ReferenceHeader => {
                let has_ref_cue = ref_cue_re().is_match(&norm_text);
                let has_body_marker = body_section_marker_re().is_match(&norm_text);
                let has_decoy_cue = glossary_decoy_cue_re().is_match(&norm_text);

                if in_cv_appendix {
                    prior_note = Some("suppressed_inside_cv_appendix".to_owned());
                    SemanticRole::CvAppendix
                } else if has_decoy_cue {
                    prior_note = Some("reclassified_glossary_decoy".to_owned());
                    SemanticRole::GlossaryDecoy
                } else if top1_sim < opts.ref_min_sim || margin < opts.ref_min_margin {
                    prior_note = Some("below_ref_threshold_or_margin".to_owned());
                    SemanticRole::Body
                } else if has_body_marker && !has_ref_cue {
                    // Reject mid-body section headings (e.g. `المبحث الأول: ... مستشفى ... المرجعي`)
                    // while allowing per-chapter `References — Chapter N` which carry `References`.
                    prior_note = Some("rejected_mid_body_section_marker".to_owned());
                    SemanticRole::Body
                } else if pos_ratio < opts.ref_early_pos_threshold && !has_ref_cue {
                    prior_note = Some("rejected_early_position_without_ref_cue".to_owned());
                    SemanticRole::Body
                } else {
                    SemanticRole::ReferenceHeader
                }
            }
            HeadingClass::CvAppendix => {
                if pos_ratio < opts.cv_min_pos_ratio {
                    prior_note = Some("rejected_early_position_cv".to_owned());
                    SemanticRole::Body
                } else if top1_sim < opts.cv_min_sim || margin < opts.cv_min_margin {
                    prior_note = Some("below_cv_threshold_or_margin".to_owned());
                    SemanticRole::Body
                } else {
                    in_cv_appendix = true;
                    SemanticRole::CvAppendix
                }
            }
            HeadingClass::GlossaryDecoy => {
                if top1_sim < opts.decoy_min_sim || margin < opts.decoy_min_margin {
                    prior_note = Some("below_decoy_threshold_or_margin".to_owned());
                    SemanticRole::Body
                } else {
                    SemanticRole::GlossaryDecoy
                }
            }
            HeadingClass::BodyHeading => SemanticRole::Body,
        };

        let stamped = matches!(
            assigned_role,
            SemanticRole::ReferenceHeader | SemanticRole::CvAppendix | SemanticRole::GlossaryDecoy
        );
        if stamped {
            doc.blocks[block_idx].role = assigned_role;
        }

        match assigned_role {
            SemanticRole::ReferenceHeader => report.reference_headers += 1,
            SemanticRole::CvAppendix => report.cv_appendices += 1,
            SemanticRole::GlossaryDecoy => report.glossary_decoys += 1,
            _ => report.body_headings += 1,
        }

        report.headings.push(HeadingClassification {
            block_id,
            block_index: block_idx,
            heading_level: level,
            pos_ratio,
            text: text.clone(),
            raw_class,
            assigned_role,
            top1_sim,
            margin,
            stamped,
            prior_note,
        });
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::truncate_and_l2_normalize;
    use maktab_ir::{BlockIr, HeadingMeta, HeadingSource, Provenance, SourceFormat};

    #[test]
    fn embedded_centroids_asset_is_valid_256d_and_under_20kb() {
        assert!(
            EMBEDDED_CENTROIDS_JSON.len() < 20_480,
            "centroid asset should be < 20 KB, got {} bytes",
            EMBEDDED_CENTROIDS_JSON.len()
        );
        let c = HeadingCentroids::embedded().expect("embedded centroids load");
        assert_eq!(c.dim, DEFAULT_MRL_DIM);
        for cls in HeadingClass::ALL {
            let v = c.vector(cls);
            assert_eq!(v.len(), DEFAULT_MRL_DIM);
            let norm: f32 = v.iter().map(|x| x * x).sum::<f32>().sqrt();
            assert!(
                (norm - 1.0).abs() < 1e-3,
                "centroid {cls:?} norm should be ~1.0, got {norm}"
            );
        }
    }

    struct StructuralPriorMockEmbedder;

    impl TextEmbedder for StructuralPriorMockEmbedder {
        fn embed(
            &self,
            prompt: PromptKind,
            texts: &[&str],
            dim: usize,
        ) -> Result<Vec<Vec<f32>>, EmbedError> {
            assert_eq!(prompt, PromptKind::Classification);
            let c = HeadingCentroids::embedded().expect("centroids");
            texts
                .iter()
                .map(|t| {
                    // Simulate raw centroid similarity even on the hard false positive
                    // `المبحث الأول ... المرجعي` to prove the structural prior rejects it!
                    let v = if t.contains("المراجع")
                        || t.contains("References")
                        || t.contains("المرجعي")
                    {
                        c.reference_header.clone()
                    } else if t.contains("السيرة الذاتية") || t.contains("ملحق") {
                        c.cv_appendix.clone()
                    } else if t.contains("المصطلحات") {
                        c.glossary_decoy.clone()
                    } else {
                        c.body_heading.clone()
                    };
                    truncate_and_l2_normalize(&v, dim)
                })
                .collect()
        }
    }

    fn heading_block(id: usize, level: u8, text: &str) -> BlockIr {
        BlockIr {
            id,
            page: Some(1),
            kind: BlockKind::Heading(HeadingMeta {
                level,
                source: HeadingSource::Styled,
                style_id: Some(format!("Heading{level}")),
            }),
            role: SemanticRole::Unknown,
            text: text.to_owned(),
            spans: Vec::new(),
            bbox: None,
            provenance: Provenance::Ooxml,
            confidence: None,
            rtl: true,
        }
    }

    fn filler_para(id: usize) -> BlockIr {
        BlockIr {
            id,
            page: Some(1),
            kind: BlockKind::Paragraph,
            role: SemanticRole::Unknown,
            text: "فقرة نصية عادية.".to_owned(),
            spans: Vec::new(),
            bbox: None,
            provenance: Provenance::Ooxml,
            confidence: None,
            rtl: true,
        }
    }

    #[test]
    fn structural_and_positional_prior_blocks_hospital_fp_and_early_cv() {
        let mut doc = DocumentIr::new(SourceFormat::Docx, "d".repeat(64));
        // Put decoy and early CV at the start, hospital heading in the middle, real refs + CV at tail.
        doc.blocks.push(heading_block(0, 1, "قائمة المصطلحات والاختصارات"));
        doc.blocks.push(heading_block(1, 2, "ملحق تعريفي مبكر"));
        for i in 2..15 {
            doc.blocks.push(filler_para(i));
        }
        doc.blocks.push(heading_block(
            15,
            2,
            "المبحث الأول: قطاع الصحة والتأهيل الهيكلي لمستشفى الأمير محمد بن سلمان المرجعي",
        ));
        doc.blocks.push(heading_block(16, 2, "References — Chapter 1"));
        for i in 17..25 {
            doc.blocks.push(filler_para(i));
        }
        doc.blocks.push(heading_block(25, 1, "المراجع الأساسية"));
        doc.blocks.push(filler_para(26));
        doc.blocks.push(heading_block(27, 1, "ملحق السيرة الذاتية الأكاديمية"));
        doc.blocks.push(heading_block(28, 3, "أوراق منشورة والمراجع الشخصية"));

        let report =
            classify_document_headings(&mut doc, &StructuralPriorMockEmbedder).expect("classify");

        // Decoy stamped
        assert_eq!(doc.blocks[0].role, SemanticRole::GlossaryDecoy);
        // Early CV rejected by position prior
        assert_eq!(doc.blocks[1].role, SemanticRole::Unknown);
        // Hospital mid-body heading rejected by `المبحث` structural prior!
        assert_eq!(doc.blocks[15].role, SemanticRole::Unknown);
        // Per-chapter References allowed despite early-ish position (has explicit `References` cue)
        assert_eq!(doc.blocks[16].role, SemanticRole::ReferenceHeader);
        // True tail ReferenceHeader stamped
        assert_eq!(doc.blocks[25].role, SemanticRole::ReferenceHeader);
        // True tail CvAppendix stamped
        assert_eq!(doc.blocks[27].role, SemanticRole::CvAppendix);
        // Heading inside CV appendix stays CvAppendix rather than ReferenceHeader
        assert_eq!(doc.blocks[28].role, SemanticRole::CvAppendix);
        assert_eq!(report.reference_headers, 2);
        assert_eq!(report.glossary_decoys, 1);
    }
}
