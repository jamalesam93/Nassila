//! Citation-to-bibliography / footnote / endnote mapping with normalized Arabic `الـ`/Alef
//! family matching, chapter-scoped resolution for [`DocumentTopology::PerChapterRefs`],
//! and duplicate-entry aliasing.

use std::collections::{HashMap, HashSet};

use maktab_ir::{
    BibEntryIr, CitationKind, CitationMappingIr, DocumentIr, DocumentTopology, InTextCitationIr,
};

use crate::normalize::{family_stem_variants, fold_digits, normalize_arabic};

struct IndexedBib {
    canonical_key: String,
    sec_idx: usize,
    norm_raw: String,
    year: Option<u32>,
    first_author_stems: HashSet<String>,
    family_stems: HashSet<String>,
}

struct MappingIndex {
    entries: Vec<IndexedBib>,
    /// `(sec_idx, num) -> canonical_key` for chapter-scoped lookup.
    scoped_num: HashMap<(usize, u32), String>,
    /// Global `num -> canonical_key` (first occurrence wins).
    global_num: HashMap<u32, String>,
    /// Footnote `num -> "fn-{id}"` + normalized text for fallback author-year matching.
    footnotes_by_num: HashMap<u32, String>,
    footnotes_norm: Vec<(String, String)>,
    /// Endnote `num -> "en-{id}"`.
    endnotes_by_num: HashMap<u32, String>,
    /// Ordered `(header_block_id, sec_idx)` for chapter-scoped resolution.
    section_headers: Vec<(usize, usize)>,
    is_per_chapter: bool,
}

impl MappingIndex {
    fn build(doc: &DocumentIr) -> Self {
        let mut entries = Vec::new();
        let mut scoped_num = HashMap::new();
        let mut global_num = HashMap::new();
        let mut section_headers = Vec::new();

        // Deduplication aliasing per section (identical normalized raw or same title+year -> canonical key).
        let mut dedupe_signatures: HashMap<(usize, String), String> = HashMap::new();

        for (sec_idx, sec) in doc.reference_sections.iter().enumerate() {
            if let Some(hid) = sec.header_block_id {
                section_headers.push((hid, sec_idx));
            }

            for (entry_idx, entry) in sec.entries.iter().enumerate() {
                let norm_raw = normalize_arabic(&entry.raw);
                let sig = build_dedupe_signature(entry, &norm_raw);
                let canonical_key = dedupe_signatures
                    .entry((sec_idx, sig))
                    .or_insert_with(|| entry.key.clone())
                    .clone();

                let ordinal_num = extract_key_ordinal(&entry.key)
                    .or(Some((entry_idx + 1) as u32));

                if let Some(n) = ordinal_num {
                    scoped_num
                        .entry((sec_idx, n))
                        .or_insert_with(|| canonical_key.clone());
                    global_num
                        .entry(n)
                        .or_insert_with(|| canonical_key.clone());
                }

                let year = entry
                    .csl
                    .as_ref()
                    .and_then(|c| c.year.as_deref())
                    .and_then(|y| y.parse::<u32>().ok());

                let mut first_author_stems = HashSet::new();
                let mut family_stems = HashSet::new();
                if let Some(ref csl) = entry.csl {
                    for (author_idx, author) in csl.authors.iter().enumerate() {
                        if let Some(ref fam) = author.family {
                            for v in family_stem_variants(fam) {
                                if author_idx == 0 {
                                    first_author_stems.insert(v.clone());
                                }
                                family_stems.insert(v);
                            }
                        }
                        if let Some(ref lit) = author.literal {
                            for v in family_stem_variants(lit) {
                                if author_idx == 0 {
                                    first_author_stems.insert(v.clone());
                                }
                                family_stems.insert(v);
                            }
                        }
                    }
                }

                entries.push(IndexedBib {
                    canonical_key,
                    sec_idx,
                    norm_raw,
                    year,
                    first_author_stems,
                    family_stems,
                });
            }
        }

        section_headers.sort_by_key(|&(hid, _)| hid);

        let mut footnotes_by_num = HashMap::new();
        let mut footnotes_norm = Vec::with_capacity(doc.footnotes.len());
        for note in &doc.footnotes {
            let key = format!("fn-{}", note.id);
            if let Ok(n) = fold_digits(note.id.trim()).parse::<u32>() {
                footnotes_by_num.entry(n).or_insert_with(|| key.clone());
            }
            footnotes_norm.push((key, normalize_arabic(&note.text)));
        }

        let mut endnotes_by_num = HashMap::new();
        for note in &doc.endnotes {
            let key = format!("en-{}", note.id);
            if let Ok(n) = fold_digits(note.id.trim()).parse::<u32>() {
                endnotes_by_num.entry(n).or_insert_with(|| key.clone());
            }
        }

        Self {
            entries,
            scoped_num,
            global_num,
            footnotes_by_num,
            footnotes_norm,
            endnotes_by_num,
            section_headers,
            is_per_chapter: doc.topology == DocumentTopology::PerChapterRefs,
        }
    }

    /// Finds the owning reference section index for a citation located in `block_id`
    /// under [`DocumentTopology::PerChapterRefs`]: the first reference section whose
    /// `header_block_id > block_id`.
    fn local_section_for_block(&self, block_id: usize) -> Option<usize> {
        if !self.is_per_chapter {
            return None;
        }
        self.section_headers
            .iter()
            .find(|&&(hid, _)| hid > block_id)
            .map(|&(_, sec_idx)| sec_idx)
    }

    fn resolve_numeric(&self, cite: &InTextCitationIr) -> CitationMappingIr {
        let local_sec = self.local_section_for_block(cite.block_id);
        let mut matched_keys = Vec::new();
        let mut missing = Vec::new();

        for &n in &cite.numbers {
            let found = match cite.kind {
                CitationKind::MarkdownFootnote | CitationKind::WordFootnote => self
                    .footnotes_by_num
                    .get(&n)
                    .or_else(|| self.lookup_bib_num(local_sec, n))
                    .cloned(),
                CitationKind::Endnote => self
                    .endnotes_by_num
                    .get(&n)
                    .or_else(|| self.footnotes_by_num.get(&n))
                    .or_else(|| self.lookup_bib_num(local_sec, n))
                    .cloned(),
                CitationKind::NumericSuperscript => self
                    .lookup_bib_num(local_sec, n)
                    .or_else(|| self.footnotes_by_num.get(&n))
                    .or_else(|| self.endnotes_by_num.get(&n))
                    .cloned(),
                CitationKind::NumericBracket | CitationKind::NumericParen => self
                    .lookup_bib_num(local_sec, n)
                    .or_else(|| {
                        if self.global_num.is_empty() {
                            self.footnotes_by_num
                                .get(&n)
                                .or_else(|| self.endnotes_by_num.get(&n))
                        } else {
                            None
                        }
                    })
                    .cloned(),
                CitationKind::AuthorYear => None,
            };

            match found {
                Some(k) => {
                    if !matched_keys.contains(&k) {
                        matched_keys.push(k);
                    }
                }
                None => missing.push(n),
            }
        }

        let warning = if missing.is_empty() {
            None
        } else {
            let nums_str: Vec<String> = missing.iter().map(u32::to_string).collect();
            Some(format!("unmatched_numeric_citation: {}", nums_str.join(",")))
        };

        CitationMappingIr {
            citation_index: 0,
            matched_keys,
            ambiguous_candidates: Vec::new(),
            warning,
        }
    }

    fn lookup_bib_num(&self, local_sec: Option<usize>, n: u32) -> Option<&String> {
        if let Some(sec) = local_sec
            && let Some(k) = self.scoped_num.get(&(sec, n))
        {
            return Some(k);
        }
        self.global_num.get(&n)
    }

    fn resolve_author_year(&self, cite: &InTextCitationIr) -> CitationMappingIr {
        let Some(year) = cite.year else {
            return CitationMappingIr {
                citation_index: 0,
                matched_keys: Vec::new(),
                ambiguous_candidates: Vec::new(),
                warning: Some("missing_year".to_owned()),
            };
        };

        let mut cite_stems: Vec<String> = Vec::new();
        let mut cite_first_stems: Vec<String> = Vec::new();
        for (author_idx, author) in cite.authors.iter().enumerate() {
            for v in family_stem_variants(author) {
                if author_idx == 0 && !cite_first_stems.contains(&v) {
                    cite_first_stems.push(v.clone());
                }
                if !cite_stems.contains(&v) {
                    cite_stems.push(v);
                }
            }
        }
        if cite_stems.is_empty() {
            return CitationMappingIr {
                citation_index: 0,
                matched_keys: Vec::new(),
                ambiguous_candidates: Vec::new(),
                warning: Some("missing_author".to_owned()),
            };
        }

        let year_str = year.to_string();
        let local_sec = self.local_section_for_block(cite.block_id);

        // Try chapter-scoped match first for PerChapterRefs, then global fallback.
        if let Some(sec) = local_sec
            && let Some(mapping) = self.score_author_year_candidates(
                &cite_stems,
                &cite_first_stems,
                year,
                &year_str,
                Some(sec),
            )
        {
            return mapping;
        }
        if let Some(mapping) = self.score_author_year_candidates(
            &cite_stems,
            &cite_first_stems,
            year,
            &year_str,
            None,
        ) {
            return mapping;
        }

        // Footnote fallback when document uses footnotes without a formal bibliography.
        if self.entries.is_empty() {
            let mut fn_matches = Vec::new();
            for (fk, fnorm) in &self.footnotes_norm {
                if fnorm.contains(&year_str) && cite_stems.iter().any(|s| fnorm.contains(s.as_str())) {
                    fn_matches.push(fk.clone());
                }
            }
            if fn_matches.len() == 1 {
                return CitationMappingIr {
                    citation_index: 0,
                    matched_keys: fn_matches,
                    ambiguous_candidates: Vec::new(),
                    warning: None,
                };
            }
        }

        CitationMappingIr {
            citation_index: 0,
            matched_keys: Vec::new(),
            ambiguous_candidates: Vec::new(),
            warning: Some("unmatched_author_year_citation".to_owned()),
        }
    }

    fn score_author_year_candidates(
        &self,
        cite_stems: &[String],
        cite_first_stems: &[String],
        year: u32,
        year_str: &str,
        scope_sec: Option<usize>,
    ) -> Option<CitationMappingIr> {
        let mut best_score: usize = 0;
        let mut best_keys: Vec<String> = Vec::new();

        for ent in &self.entries {
            if let Some(sec) = scope_sec
                && ent.sec_idx != sec
            {
                continue;
            }
            let year_matches = ent.year == Some(year) || ent.norm_raw.contains(year_str);
            if !year_matches {
                continue;
            }

            // Tier 1: Exact normalized CSL family stem hits (weighted 3x).
            let exact_hits = cite_stems
                .iter()
                .filter(|s| ent.family_stems.contains(s.as_str()))
                .count();

            // Tier 1B: First-author match bonus — strictly prefers entries where the cited
            // lead author matches `authors[0]` over entries where it only matches a co-author
            // (e.g. `Gagnier et al., 2025` vs `de Arruda et al., 2025`).
            let first_author_bonus = if cite_first_stems
                .iter()
                .any(|s| ent.first_author_stems.contains(s.as_str()))
            {
                6
            } else {
                0
            };

            // Tier 2: Substring hits inside normalized raw bibliography entry (weighted 1x).
            let raw_hits = cite_stems
                .iter()
                .filter(|s| s.chars().count() >= 3 && ent.norm_raw.contains(s.as_str()))
                .count();

            let score = exact_hits * 3 + first_author_bonus + raw_hits;
            if score == 0 {
                continue;
            }

            if score > best_score {
                best_score = score;
                best_keys.clear();
                best_keys.push(ent.canonical_key.clone());
            } else if score == best_score && !best_keys.contains(&ent.canonical_key) {
                best_keys.push(ent.canonical_key.clone());
            }
        }

        if best_keys.is_empty() {
            return None;
        }
        if best_keys.len() == 1 {
            Some(CitationMappingIr {
                citation_index: 0,
                matched_keys: best_keys,
                ambiguous_candidates: Vec::new(),
                warning: None,
            })
        } else {
            Some(CitationMappingIr {
                citation_index: 0,
                matched_keys: Vec::new(),
                ambiguous_candidates: best_keys,
                warning: Some("ambiguous_author_year_match".to_owned()),
            })
        }
    }
}

fn build_dedupe_signature(entry: &BibEntryIr, norm_raw: &str) -> String {
    if let Some(ref csl) = entry.csl
        && let (Some(title), Some(year)) = (&csl.title, &csl.year)
    {
        let nt = normalize_arabic(title);
        if nt.chars().count() >= 10 {
            return format!("{nt}::{year}");
        }
    }
    norm_raw.to_owned()
}

fn extract_key_ordinal(key: &str) -> Option<u32> {
    let tail = key.rsplit('-').next()?;
    tail.parse::<u32>().ok()
}

/// Resolves every citation in `doc.citations` against `doc.reference_sections`,
/// `doc.footnotes`, and `doc.endnotes`, populating `doc.citation_mappings`.
pub fn map_citations(doc: &mut DocumentIr) {
    doc.citation_mappings.clear();
    let index = MappingIndex::build(doc);

    for (citation_index, cite) in doc.citations.iter().enumerate() {
        let mut mapping = match cite.kind {
            CitationKind::AuthorYear => index.resolve_author_year(cite),
            _ => index.resolve_numeric(cite),
        };
        mapping.citation_index = citation_index;
        doc.citation_mappings.push(mapping);
    }
}
