//! Cross-script author-year citation fallback matcher (`Latin <-> Arabic` transliterated names).
//!
//! Only inspects still-unmatched [`CitationKind::AuthorYear`] citations whose `year` matches
//! `1..=max_year_candidates` (default `1..=10`) bibliography entries in `doc.reference_sections`,
//! embedding cited author strings vs candidate bibliography author strings with
//! [`PromptKind::SentenceSimilarity`] @ 256d MRL.

use std::collections::HashMap;
use std::sync::OnceLock;

use maktab_ir::{BibEntryIr, CitationKind, DocumentIr};
use regex::Regex;
use serde::{Deserialize, Serialize};

use crate::backend::{DEFAULT_MRL_DIM, PromptKind, TextEmbedder, cosine_similarity};
use crate::error::EmbedError;

/// Configuration for cross-script author-year fallback resolution.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CrossScriptOptions {
    /// Minimum 256d `SentenceSimilarity` cosine threshold for accepting the top-1 match.
    ///
    /// Calibrated on EmbeddingGemma-2 `SentenceSimilarity` @ 256d where unrelated author pairs
    /// sit around `0.78-0.84` and true Latin<->Arabic transliterations (`Young -> جي يونغ`,
    /// `Goodman, Rowe -> جودمان س, رو ل`, `Stephens -> ستيفنز م`) score `0.897-0.915`.
    pub min_similarity: f32,
    /// Minimum cosine gap `(top1_sim - top2_sim)` required when multiple same-year candidates exist.
    pub min_margin: f32,
    /// Maximum number of same-year bibliography entries eligible for fallback comparison (`1..=10`).
    pub max_year_candidates: usize,
    /// When `true` (default), only accepts a match when the cited author and candidate bibliography
    /// author use opposite scripts (Latin vs Arabic), preventing same-script wrong-author matches.
    pub require_opposite_script: bool,
    /// MRL embedding dimension (default `256`).
    pub dim: usize,
}

impl Default for CrossScriptOptions {
    fn default() -> Self {
        Self {
            min_similarity: 0.86,
            min_margin: 0.035,
            max_year_candidates: 10,
            require_opposite_script: true,
            dim: DEFAULT_MRL_DIM,
        }
    }
}

/// Detail record for a single citation resolved by [`resolve_unmatched_cross_script`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CrossScriptMatch {
    pub citation_index: usize,
    pub citation_raw: String,
    pub matched_key: String,
    pub similarity: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margin: Option<f32>,
}

/// Summary report returned by [`resolve_unmatched_cross_script`].
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CrossScriptReport {
    pub inspected: usize,
    pub resolved: usize,
    pub skipped_no_candidates: usize,
    pub skipped_too_many_candidates: usize,
    pub matches: Vec<CrossScriptMatch>,
}

#[derive(Debug, Clone)]
struct BibCandidate {
    key: String,
    author_text: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DominantScript {
    Arabic,
    Latin,
    MixedOrOther,
}

fn year_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b(1[34]\d{2}|1[89]\d{2}|20\d{2})\b").expect("valid regex"))
}

fn fold_digits(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{0660}'..='\u{0669}' => char::from(b'0' + (c as u32 - 0x0660) as u8),
            '\u{06F0}'..='\u{06F9}' => char::from(b'0' + (c as u32 - 0x06F0) as u8),
            _ => c,
        })
        .collect()
}

fn is_arabic_letter(c: char) -> bool {
    matches!(
        c,
        '\u{0621}'..='\u{063A}' | '\u{0641}'..='\u{064A}' | '\u{0671}'..='\u{06D3}'
    )
}

fn dominant_script(text: &str) -> DominantScript {
    let mut ar = 0usize;
    let mut lat = 0usize;
    for c in text.chars() {
        if is_arabic_letter(c) {
            ar += 1;
        } else if c.is_ascii_alphabetic() {
            lat += 1;
        }
    }
    if ar == 0 && lat == 0 {
        return DominantScript::MixedOrOther;
    }
    if ar >= lat.saturating_mul(2) {
        DominantScript::Arabic
    } else if lat >= ar.saturating_mul(2) {
        DominantScript::Latin
    } else {
        DominantScript::MixedOrOther
    }
}

fn is_opposite_script(cite_author: &str, cand_author: &str) -> bool {
    matches!(
        (dominant_script(cite_author), dominant_script(cand_author)),
        (DominantScript::Latin, DominantScript::Arabic)
            | (DominantScript::Arabic, DominantScript::Latin)
    )
}

fn extract_bib_year(entry: &BibEntryIr) -> Option<u32> {
    if let Some(ref csl) = entry.csl
        && let Some(ref y) = csl.year
        && let Ok(parsed) = fold_digits(y.trim()).parse::<u32>()
    {
        return Some(parsed);
    }
    let folded = fold_digits(&entry.raw);
    year_re()
        .captures(&folded)
        .and_then(|caps| caps[1].parse::<u32>().ok())
}

fn format_bib_author_text(entry: &BibEntryIr) -> String {
    if let Some(ref csl) = entry.csl
        && !csl.authors.is_empty()
    {
        let mut parts = Vec::with_capacity(csl.authors.len());
        for author in &csl.authors {
            if let Some(ref lit) = author.literal
                && !lit.trim().is_empty()
            {
                parts.push(lit.trim().to_owned());
                continue;
            }
            let fam = author.family.as_deref().map(str::trim).unwrap_or("");
            let giv = author.given.as_deref().map(str::trim).unwrap_or("");
            let combined = match (fam.is_empty(), giv.is_empty()) {
                (false, false) => format!("{fam} {giv}"),
                (false, true) => fam.to_owned(),
                (true, false) => giv.to_owned(),
                (true, true) => String::new(),
            };
            if !combined.is_empty() {
                parts.push(combined);
            }
        }
        if !parts.is_empty() {
            return parts.join(", ");
        }
    }

    // Fallback when CSL authors are empty: take prefix of raw entry before year (up to 80 chars).
    let trimmed = entry.raw.trim();
    if let Some(paren_idx) = trimmed.find('(')
        && paren_idx >= 3
    {
        let prefix = trimmed[..paren_idx].trim();
        if !prefix.is_empty() {
            return prefix.chars().take(80).collect();
        }
    }
    trimmed.chars().take(80).collect()
}

/// Resolves still-unmatched [`CitationKind::AuthorYear`] citations whose cited author is
/// transliterated across scripts (`Latin <-> Arabic`) relative to a same-year bibliography entry.
///
/// Updates matching entries in `doc.citation_mappings` in place and returns a [`CrossScriptReport`].
pub fn resolve_unmatched_cross_script(
    doc: &mut DocumentIr,
    embedder: &dyn TextEmbedder,
    opts: &CrossScriptOptions,
) -> Result<CrossScriptReport, EmbedError> {
    let mut report = CrossScriptReport::default();

    let mut bib_by_year: HashMap<u32, Vec<BibCandidate>> = HashMap::new();
    for sec in &doc.reference_sections {
        for entry in &sec.entries {
            if let Some(year) = extract_bib_year(entry) {
                let author_text = format_bib_author_text(entry);
                if !author_text.is_empty() {
                    bib_by_year.entry(year).or_default().push(BibCandidate {
                        key: entry.key.clone(),
                        author_text,
                    });
                }
            }
        }
    }

    if bib_by_year.is_empty() || doc.citation_mappings.is_empty() {
        return Ok(report);
    }

    // Collect eligible unmatched AuthorYear citations and deduplicate all strings to embed in 1 batch.
    struct PendingCite {
        mapping_idx: usize,
        citation_index: usize,
        citation_raw: String,
        cite_author_str: String,
        year: u32,
    }

    let mut pending: Vec<PendingCite> = Vec::new();
    let mut unique_texts: Vec<String> = Vec::new();
    let mut text_to_idx: HashMap<String, usize> = HashMap::new();

    let intern = |s: &str, unique_texts: &mut Vec<String>, text_to_idx: &mut HashMap<String, usize>| {
        if !text_to_idx.contains_key(s) {
            let idx = unique_texts.len();
            unique_texts.push(s.to_owned());
            text_to_idx.insert(s.to_owned(), idx);
        }
    };

    for (mapping_idx, mapping) in doc.citation_mappings.iter().enumerate() {
        if !mapping.matched_keys.is_empty() {
            continue;
        }
        let Some(cite) = doc.citations.get(mapping.citation_index) else {
            continue;
        };
        if cite.kind != CitationKind::AuthorYear {
            continue;
        }
        let Some(year) = cite.year else {
            continue;
        };
        if cite.authors.is_empty() {
            continue;
        }

        report.inspected += 1;
        let Some(cands) = bib_by_year.get(&year) else {
            report.skipped_no_candidates += 1;
            continue;
        };
        if cands.is_empty() {
            report.skipped_no_candidates += 1;
            continue;
        }
        if cands.len() > opts.max_year_candidates {
            report.skipped_too_many_candidates += 1;
            continue;
        }

        let cite_author_str = cite.authors.join(", ");
        intern(&cite_author_str, &mut unique_texts, &mut text_to_idx);
        for cand in cands {
            intern(&cand.author_text, &mut unique_texts, &mut text_to_idx);
        }

        pending.push(PendingCite {
            mapping_idx,
            citation_index: mapping.citation_index,
            citation_raw: cite.raw.clone(),
            cite_author_str,
            year,
        });
    }

    if pending.is_empty() {
        return Ok(report);
    }

    let text_refs: Vec<&str> = unique_texts.iter().map(String::as_str).collect();
    let embeddings = embedder.embed(PromptKind::SentenceSimilarity, &text_refs, opts.dim)?;
    if embeddings.len() != unique_texts.len() {
        return Err(EmbedError::CountMismatch {
            expected: unique_texts.len(),
            actual: embeddings.len(),
        });
    }

    for item in pending {
        let q_idx = text_to_idx[&item.cite_author_str];
        let q_emb = &embeddings[q_idx];
        let cands = &bib_by_year[&item.year];

        let mut scored: Vec<(&BibCandidate, f32)> = cands
            .iter()
            .map(|cand| {
                let c_idx = text_to_idx[&cand.author_text];
                let sim = cosine_similarity(q_emb, &embeddings[c_idx]);
                (cand, sim)
            })
            .collect();

        scored.sort_by(|a, b| {
            b.1.total_cmp(&a.1)
                .then_with(|| a.0.key.cmp(&b.0.key))
        });

        let (best_cand, top1_sim) = scored[0];
        let margin = scored.get(1).map(|(_, top2_sim)| top1_sim - top2_sim);

        if opts.require_opposite_script
            && !is_opposite_script(&item.cite_author_str, &best_cand.author_text)
        {
            continue;
        }

        let clears_sim = top1_sim >= opts.min_similarity;
        let clears_margin = margin.is_none_or(|m| m >= opts.min_margin);

        if clears_sim && clears_margin {
            let mapping = &mut doc.citation_mappings[item.mapping_idx];
            mapping.matched_keys = vec![best_cand.key.clone()];
            mapping.ambiguous_candidates.clear();
            mapping.warning = None;

            report.resolved += 1;
            report.matches.push(CrossScriptMatch {
                citation_index: item.citation_index,
                citation_raw: item.citation_raw,
                matched_key: best_cand.key.clone(),
                similarity: top1_sim,
                margin,
            });
        }
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::truncate_and_l2_normalize;
    use maktab_ir::{
        CitationMappingIr, CslAuthor, CslEntryIr, InTextCitationIr, ReferenceSectionIr,
        SourceFormat,
    };

    struct CrossScriptMockEmbedder;

    impl TextEmbedder for CrossScriptMockEmbedder {
        fn embed(
            &self,
            prompt: PromptKind,
            texts: &[&str],
            dim: usize,
        ) -> Result<Vec<Vec<f32>>, EmbedError> {
            assert_eq!(prompt, PromptKind::SentenceSimilarity);
            texts
                .iter()
                .map(|t| {
                    let mut v = vec![0.1_f32; dim.max(8)];
                    if t.contains("Young") || t.contains("يونغ") {
                        v[0] = 1.0;
                    } else if t.contains("Goodman") || t.contains("جودمان") {
                        v[1] = 1.0;
                    } else if t.contains("أفيلا") {
                        v[2] = 1.0;
                    } else if t.contains("روبرتس") {
                        v[3] = 1.0;
                    } else {
                        v[4] = 1.0;
                    }
                    truncate_and_l2_normalize(&v, dim)
                })
                .collect()
        }
    }

    #[test]
    fn resolves_opposite_script_transliterations_and_rejects_same_script_or_missing() {
        let mut doc = DocumentIr::new(SourceFormat::Docx, "c".repeat(64));
        doc.reference_sections.push(ReferenceSectionIr {
            header_block_id: Some(10),
            header_text: "المراجع".to_owned(),
            heading_level: Some(1),
            chapter_hint: None,
            entries: vec![
                BibEntryIr {
                    key: "ref-young".to_owned(),
                    raw: "يونغ جي (2018) سياسة المعرفة.".to_owned(),
                    block_id: 11,
                    csl: Some(CslEntryIr {
                        authors: vec![CslAuthor {
                            family: Some("جي".to_owned()),
                            given: Some("يونغ".to_owned()),
                            literal: None,
                        }],
                        year: Some("2018".to_owned()),
                        ..Default::default()
                    }),
                },
                BibEntryIr {
                    key: "ref-hudson".to_owned(),
                    raw: "Hudson O (2018) Net neutrality.".to_owned(),
                    block_id: 12,
                    csl: Some(CslEntryIr {
                        authors: vec![CslAuthor {
                            family: Some("Hudson".to_owned()),
                            given: Some("O".to_owned()),
                            literal: None,
                        }],
                        year: Some("2018".to_owned()),
                        ..Default::default()
                    }),
                },
                BibEntryIr {
                    key: "ref-roberts".to_owned(),
                    raw: "روبرتس إي (2017) دراسة.".to_owned(),
                    block_id: 13,
                    csl: Some(CslEntryIr {
                        authors: vec![CslAuthor {
                            family: Some("روبرتس".to_owned()),
                            given: Some("إي".to_owned()),
                            literal: None,
                        }],
                        year: Some("2017".to_owned()),
                        ..Default::default()
                    }),
                },
            ],
        });

        doc.citations = vec![
            InTextCitationIr {
                kind: CitationKind::AuthorYear,
                raw: "(Young, 2018)".to_owned(),
                block_id: 1,
                start: 0,
                end: 13,
                numbers: Vec::new(),
                authors: vec!["Young".to_owned()],
                year: Some(2018),
                is_hijri: false,
                locator: None,
            },
            InTextCitationIr {
                kind: CitationKind::AuthorYear,
                raw: "(ريناتا أفيلا، 2017)".to_owned(),
                block_id: 2,
                start: 0,
                end: 20,
                numbers: Vec::new(),
                authors: vec!["ريناتا أفيلا".to_owned()],
                year: Some(2017),
                is_hijri: false,
                locator: None,
            },
            InTextCitationIr {
                kind: CitationKind::AuthorYear,
                raw: "(Davenport, 2015)".to_owned(),
                block_id: 3,
                start: 0,
                end: 17,
                numbers: Vec::new(),
                authors: vec!["Davenport".to_owned()],
                year: Some(2015),
                is_hijri: false,
                locator: None,
            },
        ];

        doc.citation_mappings = vec![
            CitationMappingIr {
                citation_index: 0,
                matched_keys: Vec::new(),
                ambiguous_candidates: Vec::new(),
                warning: Some("unmatched_author_year_citation".to_owned()),
            },
            CitationMappingIr {
                citation_index: 1,
                matched_keys: Vec::new(),
                ambiguous_candidates: Vec::new(),
                warning: Some("unmatched_author_year_citation".to_owned()),
            },
            CitationMappingIr {
                citation_index: 2,
                matched_keys: Vec::new(),
                ambiguous_candidates: Vec::new(),
                warning: Some("unmatched_author_year_citation".to_owned()),
            },
        ];

        let opts = CrossScriptOptions {
            dim: 8,
            ..CrossScriptOptions::default()
        };
        let report =
            resolve_unmatched_cross_script(&mut doc, &CrossScriptMockEmbedder, &opts).unwrap();
        assert_eq!(report.inspected, 3);
        assert_eq!(report.resolved, 1);
        assert_eq!(report.skipped_no_candidates, 1);
        assert_eq!(doc.citation_mappings[0].matched_keys, vec!["ref-young"]);
        assert!(doc.citation_mappings[0].warning.is_none());
        assert!(doc.citation_mappings[1].matched_keys.is_empty());
        assert!(doc.citation_mappings[2].matched_keys.is_empty());
    }
}
