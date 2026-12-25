//! Hybrid Sanad Grounding Excerpt Retriever (256d MRL `FactChecking` + AR/EN lexical overlap).
//!
//! Respects real [`BlockIr`] paragraph, heading, list, and table boundaries without ever
//! collapsing `\n\n`, preserving page and block provenance for exact `page_hint` reporting.

use std::collections::{BTreeMap, HashSet};
use std::fs;
use std::path::Path;

use maktab_ir::{BlockKind, DocumentIr};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::backend::{DEFAULT_MRL_DIM, PromptKind, TextEmbedder, cosine_similarity};
use crate::error::EmbedError;

/// Default maximum character budget packed into a Sanad grounding excerpt (`grounding-llm.ts`).
pub const DEFAULT_MAX_EXCERPT_CHARS: usize = 4200;

/// Default chunk size when chunking a [`DocumentIr`] for dense retrieval.
pub const DEFAULT_MAX_CHUNK_CHARS: usize = 900;

/// Default dense semantic weight in the hybrid score (`0.85 * dense + 0.15 * lexical`).
pub const DEFAULT_DENSE_WEIGHT: f32 = 0.85;

/// A structure-aware chunk derived from a [`DocumentIr`] preserving heading, page, and block provenance.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SourceChunk {
    pub chunk_index: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_start: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_end: Option<u32>,
    pub block_ids: Vec<usize>,
    pub char_start: usize,
    pub char_end: usize,
    pub text: String,
}

/// A single indexed chunk paired with its L2-normalized MRL embedding vector.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct IndexedChunk {
    pub chunk: SourceChunk,
    pub embedding: Vec<f32>,
}

/// Serializable dense chunk index for `SourceArtifact` caching.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChunkIndex {
    pub doc_sha256: String,
    pub dim: usize,
    pub chunks: Vec<IndexedChunk>,
}

impl ChunkIndex {
    /// Serializes the index to JSON for `SourceArtifact` caching.
    pub fn to_json(&self) -> Result<String, EmbedError> {
        Ok(serde_json::to_string(self)?)
    }

    /// Deserializes a cached [`ChunkIndex`] from JSON.
    pub fn from_json(json: &str) -> Result<Self, EmbedError> {
        Ok(serde_json::from_str(json)?)
    }

    /// Writes the index to disk as JSON.
    pub fn save_to_file(&self, path: &Path) -> Result<(), EmbedError> {
        let json = self.to_json()?;
        fs::write(path, json)?;
        Ok(())
    }

    /// Loads a cached [`ChunkIndex`] from disk.
    pub fn load_from_file(path: &Path) -> Result<Self, EmbedError> {
        let json = fs::read_to_string(path)?;
        Self::from_json(&json)
    }
}

/// Options controlling hybrid Sanad excerpt retrieval and packing.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RetrieveOptions {
    /// Weight assigned to dense cosine similarity (`1.0 - dense_weight` goes to normalized lexical overlap).
    pub dense_weight: f32,
    /// Maximum character budget for the packed `excerpt` string (default `4200`).
    pub max_excerpt_chars: usize,
    /// Maximum number of ranked hits returned in `ranked_hits`.
    pub top_k: usize,
}

impl Default for RetrieveOptions {
    fn default() -> Self {
        Self {
            dense_weight: DEFAULT_DENSE_WEIGHT,
            max_excerpt_chars: DEFAULT_MAX_EXCERPT_CHARS,
            top_k: 10,
        }
    }
}

/// A single ranked retrieval hit with component scores and provenance.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RankedChunkHit {
    pub chunk_index: usize,
    pub score: f32,
    pub dense_score: f32,
    pub lexical_score: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub heading_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_start: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_end: Option<u32>,
    pub block_ids: Vec<usize>,
    pub text: String,
}

/// Packed Sanad grounding excerpt ready for prompt injection alongside page hint and ranked hits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GroundingExcerptResult {
    pub excerpt: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub page_hint: Option<String>,
    pub ranked_hits: Vec<RankedChunkHit>,
}

/// Chunks a [`DocumentIr`] respecting real paragraph, heading, list, and table boundaries.
///
/// Never collapses `\n\n` paragraph separators; carries active heading title, page range,
/// contributing `block_ids`, and character offsets (`char_start..char_end`).
#[must_use]
pub fn chunk_document(doc: &DocumentIr, max_chunk_chars: usize) -> Vec<SourceChunk> {
    let limit = max_chunk_chars.max(64);
    let mut chunks: Vec<SourceChunk> = Vec::new();
    let mut active_heading: Option<String> = None;

    let mut cur_text = String::new();
    let mut cur_chars: usize = 0;
    let mut cur_block_ids: Vec<usize> = Vec::new();
    let mut cur_page_start: Option<u32> = None;
    let mut cur_page_end: Option<u32> = None;
    let mut cur_char_start: usize = 0;
    let mut cur_heading_for_chunk: Option<String> = None;

    let mut running_char_cursor: usize = 0;

    let flush = |chunks: &mut Vec<SourceChunk>,
                 cur_text: &mut String,
                 cur_chars: &mut usize,
                 cur_block_ids: &mut Vec<usize>,
                 cur_page_start: &mut Option<u32>,
                 cur_page_end: &mut Option<u32>,
                 cur_char_start: &mut usize,
                 cur_heading_for_chunk: &mut Option<String>| {
        if cur_text.is_empty() {
            return;
        }
        let idx = chunks.len();
        let text = std::mem::take(cur_text);
        let char_len = *cur_chars;
        *cur_chars = 0;
        chunks.push(SourceChunk {
            chunk_index: idx,
            heading_title: cur_heading_for_chunk.take(),
            page_start: cur_page_start.take(),
            page_end: cur_page_end.take(),
            block_ids: std::mem::take(cur_block_ids),
            char_start: *cur_char_start,
            char_end: *cur_char_start + char_len,
            text,
        });
    };

    for block in &doc.blocks {
        let block_text_owned = match &block.kind {
            BlockKind::Table(tbl) if !tbl.markdown.trim().is_empty() => tbl.markdown.trim().to_owned(),
            _ => block.text.trim().to_owned(),
        };
        if block_text_owned.is_empty() {
            continue;
        }

        let block_char_start = running_char_cursor;
        let block_char_len = block_text_owned.chars().count();
        // Account for `\n\n` separator between blocks in the logical document stream.
        running_char_cursor += block_char_len + 2;

        if matches!(block.kind, BlockKind::Heading(_)) {
            flush(
                &mut chunks,
                &mut cur_text,
                &mut cur_chars,
                &mut cur_block_ids,
                &mut cur_page_start,
                &mut cur_page_end,
                &mut cur_char_start,
                &mut cur_heading_for_chunk,
            );
            active_heading = Some(block_text_owned.clone());
            cur_heading_for_chunk = active_heading.clone();
            cur_char_start = block_char_start;
            cur_text.push_str(&block_text_owned);
            cur_chars = block_char_len;
            cur_block_ids.push(block.id);
            cur_page_start = block.page;
            cur_page_end = block.page;
            continue;
        }

        // Flush on page boundary when the current chunk is already reasonably populated,
        // keeping page provenance tight for PDFs.
        let page_changed = block.page.is_some()
            && cur_page_end.is_some()
            && block.page != cur_page_end
            && cur_chars >= limit / 2;
        if page_changed {
            flush(
                &mut chunks,
                &mut cur_text,
                &mut cur_chars,
                &mut cur_block_ids,
                &mut cur_page_start,
                &mut cur_page_end,
                &mut cur_char_start,
                &mut cur_heading_for_chunk,
            );
        }

        // If a single block exceeds `limit`, flush any active buffer and split the oversized
        // block cleanly on paragraph/line/word boundaries.
        if block_char_len > limit {
            flush(
                &mut chunks,
                &mut cur_text,
                &mut cur_chars,
                &mut cur_block_ids,
                &mut cur_page_start,
                &mut cur_page_end,
                &mut cur_char_start,
                &mut cur_heading_for_chunk,
            );
            let pieces = split_oversized_block(&block_text_owned, limit);
            let mut local_offset = 0usize;
            for piece in pieces {
                let plen = piece.chars().count();
                let idx = chunks.len();
                chunks.push(SourceChunk {
                    chunk_index: idx,
                    heading_title: active_heading.clone(),
                    page_start: block.page,
                    page_end: block.page,
                    block_ids: vec![block.id],
                    char_start: block_char_start + local_offset,
                    char_end: block_char_start + local_offset + plen,
                    text: piece,
                });
                local_offset += plen;
            }
            continue;
        }

        let sep_len = if cur_text.is_empty() { 0 } else { 2 };
        if !cur_text.is_empty() && cur_chars + sep_len + block_char_len > limit {
            flush(
                &mut chunks,
                &mut cur_text,
                &mut cur_chars,
                &mut cur_block_ids,
                &mut cur_page_start,
                &mut cur_page_end,
                &mut cur_char_start,
                &mut cur_heading_for_chunk,
            );
        }

        if cur_text.is_empty() {
            cur_char_start = block_char_start;
            cur_heading_for_chunk = active_heading.clone();
            cur_page_start = block.page;
            cur_page_end = block.page;
        } else {
            cur_text.push_str("\n\n");
            cur_chars += 2;
            if let Some(p) = block.page {
                cur_page_start = Some(cur_page_start.map_or(p, |cur| cur.min(p)));
                cur_page_end = Some(cur_page_end.map_or(p, |cur| cur.max(p)));
            }
        }

        cur_text.push_str(&block_text_owned);
        cur_chars += block_char_len;
        cur_block_ids.push(block.id);
    }

    flush(
        &mut chunks,
        &mut cur_text,
        &mut cur_chars,
        &mut cur_block_ids,
        &mut cur_page_start,
        &mut cur_page_end,
        &mut cur_char_start,
        &mut cur_heading_for_chunk,
    );

    chunks
}

fn split_oversized_block(text: &str, limit: usize) -> Vec<String> {
    // Prefer preserving internal `\n\n` paragraphs or `\n` lines (important for Markdown tables).
    let raw_units: Vec<&str> = if text.contains("\n\n") {
        text.split("\n\n").collect()
    } else if text.contains('\n') {
        text.split('\n').collect()
    } else {
        vec![text]
    };
    let joiner = if text.contains("\n\n") { "\n\n" } else { "\n" };

    let mut out = Vec::new();
    let mut buf = String::new();
    let mut buf_chars = 0usize;

    for unit in raw_units {
        let u = unit.trim();
        if u.is_empty() {
            continue;
        }
        let u_chars = u.chars().count();
        if u_chars > limit {
            if !buf.is_empty() {
                out.push(std::mem::take(&mut buf));
                buf_chars = 0;
            }
            for sub in split_long_line_by_words(u, limit) {
                out.push(sub);
            }
            continue;
        }
        let sep = if buf.is_empty() { 0 } else { joiner.len() };
        if !buf.is_empty() && buf_chars + sep + u_chars > limit {
            out.push(std::mem::take(&mut buf));
            buf_chars = 0;
        }
        if !buf.is_empty() {
            buf.push_str(joiner);
            buf_chars += joiner.len();
        }
        buf.push_str(u);
        buf_chars += u_chars;
    }
    if !buf.is_empty() {
        out.push(buf);
    }
    out
}

fn split_long_line_by_words(line: &str, limit: usize) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut cur_chars = 0usize;

    for word in line.split_whitespace() {
        let wlen = word.chars().count();
        if wlen > limit {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
                cur_chars = 0;
            }
            let mut slice = String::new();
            let mut slen = 0usize;
            for ch in word.chars() {
                if slen >= limit {
                    out.push(std::mem::take(&mut slice));
                    slen = 0;
                }
                slice.push(ch);
                slen += 1;
            }
            if !slice.is_empty() {
                out.push(slice);
            }
            continue;
        }
        let sep = usize::from(!cur.is_empty());
        if !cur.is_empty() && cur_chars + sep + wlen > limit {
            out.push(std::mem::take(&mut cur));
            cur_chars = 0;
        }
        if !cur.is_empty() {
            cur.push(' ');
            cur_chars += 1;
        }
        cur.push_str(word);
        cur_chars += wlen;
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

/// Builds a dense [`ChunkIndex`] for `doc` by chunking blocks and embedding each chunk with
/// [`PromptKind::Document`] at MRL dimension `dim` (recommended: [`DEFAULT_MRL_DIM`] = `256`).
pub fn build_chunk_index(
    doc: &DocumentIr,
    embedder: &dyn TextEmbedder,
    max_chunk_chars: usize,
    dim: usize,
) -> Result<ChunkIndex, EmbedError> {
    let chunks = chunk_document(doc, max_chunk_chars);
    build_chunk_index_from_chunks(doc.sha256.clone(), chunks, embedder, dim)
}

/// Builds a [`ChunkIndex`] from pre-constructed [`SourceChunk`]s (useful for benchmarks or
/// custom chunking pipelines).
pub fn build_chunk_index_from_chunks(
    doc_sha256: impl Into<String>,
    chunks: Vec<SourceChunk>,
    embedder: &dyn TextEmbedder,
    dim: usize,
) -> Result<ChunkIndex, EmbedError> {
    if dim == 0 {
        return Err(EmbedError::InvalidDimension(dim));
    }
    if chunks.is_empty() {
        return Ok(ChunkIndex {
            doc_sha256: doc_sha256.into(),
            dim,
            chunks: Vec::new(),
        });
    }

    // Group chunk indices by heading_title so each unique `PromptKind::Document { title }`
    // is embedded in a single batched call while preserving exact original ordering.
    let mut groups: BTreeMap<Option<String>, Vec<usize>> = BTreeMap::new();
    for (idx, ch) in chunks.iter().enumerate() {
        groups.entry(ch.heading_title.clone()).or_default().push(idx);
    }

    let mut embeddings: Vec<Option<Vec<f32>>> = vec![None; chunks.len()];
    for (title, indices) in groups {
        let texts: Vec<&str> = indices.iter().map(|&i| chunks[i].text.as_str()).collect();
        let vecs = embedder.embed(PromptKind::Document { title }, &texts, dim)?;
        if vecs.len() != indices.len() {
            return Err(EmbedError::CountMismatch {
                expected: indices.len(),
                actual: vecs.len(),
            });
        }
        for (idx, emb) in indices.into_iter().zip(vecs) {
            embeddings[idx] = Some(emb);
        }
    }

    let indexed_chunks = chunks
        .into_iter()
        .zip(embeddings)
        .map(|(chunk, emb)| IndexedChunk {
            chunk,
            embedding: emb.unwrap_or_default(),
        })
        .collect();

    Ok(ChunkIndex {
        doc_sha256: doc_sha256.into(),
        dim,
        chunks: indexed_chunks,
    })
}

/// Retrieves and packs the top grounding excerpts for `query` from `index`.
///
/// Embeds `query` with [`PromptKind::FactChecking`] @ `index.dim`, scores every chunk by
/// `dense_weight * cosine + (1.0 - dense_weight) * normalized_ar_en_lexical_overlap`,
/// and packs top-scoring chunks up to `opts.max_excerpt_chars`.
pub fn retrieve_excerpts(
    index: &ChunkIndex,
    query: &str,
    embedder: &dyn TextEmbedder,
    opts: &RetrieveOptions,
) -> Result<GroundingExcerptResult, EmbedError> {
    if index.chunks.is_empty() || query.trim().is_empty() {
        return Ok(GroundingExcerptResult {
            excerpt: String::new(),
            page_hint: None,
            ranked_hits: Vec::new(),
        });
    }

    let q_emb = embedder.embed_one(PromptKind::FactChecking, query, index.dim)?;
    let q_tokens = normalized_ar_en_tokens(query);
    let q_script = dominant_script(query);
    let w = opts.dense_weight.clamp(0.0, 1.0);

    let mut hits: Vec<RankedChunkHit> = index
        .chunks
        .iter()
        .map(|ic| {
            let dense_score = cosine_similarity(&q_emb, &ic.embedding);
            let d_tokens = normalized_ar_en_tokens(&ic.chunk.text);
            let d_script = dominant_script(&ic.chunk.text);
            let lexical_score = if is_cross_script(q_script, d_script) {
                numeric_token_overlap(&q_tokens, &d_tokens)
            } else {
                token_overlap_ratio(&q_tokens, &d_tokens)
            };
            let score = w * dense_score + (1.0 - w) * lexical_score;
            RankedChunkHit {
                chunk_index: ic.chunk.chunk_index,
                score,
                dense_score,
                lexical_score,
                heading_title: ic.chunk.heading_title.clone(),
                page_start: ic.chunk.page_start,
                page_end: ic.chunk.page_end,
                block_ids: ic.chunk.block_ids.clone(),
                text: ic.chunk.text.clone(),
            }
        })
        .collect();

    hits.sort_by(|a, b| {
        b.score
            .total_cmp(&a.score)
            .then_with(|| a.chunk_index.cmp(&b.chunk_index))
    });

    // Pack top-scoring chunks up to `opts.max_excerpt_chars` preserving `\n\n` separators.
    let budget = opts.max_excerpt_chars.max(64);
    let mut excerpt = String::new();
    let mut excerpt_chars = 0usize;
    let mut min_page: Option<u32> = None;
    let mut max_page: Option<u32> = None;

    for hit in &hits {
        let text_chars = hit.text.chars().count();
        let sep = if excerpt.is_empty() { 0 } else { 2 };
        if excerpt.is_empty() && text_chars > budget {
            let truncated: String = hit.text.chars().take(budget).collect();
            excerpt.push_str(&truncated);
            update_page_bounds(&mut min_page, &mut max_page, hit.page_start, hit.page_end);
            break;
        }
        if excerpt_chars + sep + text_chars > budget {
            continue;
        }
        if !excerpt.is_empty() {
            excerpt.push_str("\n\n");
            excerpt_chars += 2;
        }
        excerpt.push_str(&hit.text);
        excerpt_chars += text_chars;
        update_page_bounds(&mut min_page, &mut max_page, hit.page_start, hit.page_end);
    }

    let page_hint = match (min_page, max_page) {
        (Some(a), Some(b)) if a == b => Some(format!("p. {a}")),
        (Some(a), Some(b)) => Some(format!("pp. {a}-{b}")),
        _ => None,
    };

    if opts.top_k > 0 && hits.len() > opts.top_k {
        hits.truncate(opts.top_k);
    }

    Ok(GroundingExcerptResult {
        excerpt,
        page_hint,
        ranked_hits: hits,
    })
}

fn update_page_bounds(
    min_page: &mut Option<u32>,
    max_page: &mut Option<u32>,
    p_start: Option<u32>,
    p_end: Option<u32>,
) {
    if let Some(a) = p_start {
        *min_page = Some(min_page.map_or(a, |cur| cur.min(a)));
        *max_page = Some(max_page.map_or(a, |cur| cur.max(a)));
    }
    if let Some(b) = p_end {
        *min_page = Some(min_page.map_or(b, |cur| cur.min(b)));
        *max_page = Some(max_page.map_or(b, |cur| cur.max(b)));
    }
}

/// Dominant script class used for cross-script retrieval weighting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScriptClass {
    Arabic,
    Latin,
    Mixed,
    Other,
}

fn dominant_script(text: &str) -> ScriptClass {
    let mut ar = 0usize;
    let mut en = 0usize;
    for c in text.chars() {
        if matches!(c, '\u{0600}'..='\u{06FF}') && c.is_alphabetic() {
            ar += 1;
        } else if c.is_ascii_alphabetic() {
            en += 1;
        }
    }
    if ar >= 3 && en >= 3 {
        let minority_ratio = (ar.min(en) as f32) / ((ar + en) as f32);
        if minority_ratio >= 0.20 {
            return ScriptClass::Mixed;
        }
    }
    if ar >= 3 {
        ScriptClass::Arabic
    } else if en >= 3 {
        ScriptClass::Latin
    } else {
        ScriptClass::Other
    }
}

fn is_cross_script(a: ScriptClass, b: ScriptClass) -> bool {
    matches!(
        (a, b),
        (ScriptClass::Arabic, ScriptClass::Latin) | (ScriptClass::Latin, ScriptClass::Arabic)
    )
}

fn numeric_token_overlap(q_tokens: &HashSet<String>, doc_tokens: &HashSet<String>) -> f32 {
    let mut total = 0usize;
    let mut hits = 0usize;
    for tok in q_tokens {
        if !tok.is_empty() && tok.chars().all(|c| c.is_ascii_digit()) {
            total += 1;
            if doc_tokens.contains(tok) {
                hits += 1;
            }
        }
    }
    if total == 0 {
        0.0
    } else {
        (hits as f32) / (total as f32)
    }
}

fn token_overlap_ratio(q_tokens: &HashSet<String>, doc_tokens: &HashSet<String>) -> f32 {
    if q_tokens.is_empty() {
        return 0.0;
    }
    let hits = q_tokens.iter().filter(|t| doc_tokens.contains(*t)).count();
    (hits as f32) / (q_tokens.len() as f32)
}

/// Normalized Arabic + English lexical overlap in `0.0..=1.0`.
///
/// Folds Arabic-Indic & Eastern Arabic-Indic digits (`٠-٩`, `۰-۹` -> `0-9`), strips Arabic
/// diacritics & tatweel, unifies Alef (`أإآٱ -> ا`), `ى -> ي`, `ة -> ه`, and adds `الـ`-stripped
/// stems for tokens of length >= 5.
#[must_use]
pub fn normalized_ar_en_lexical_overlap(query: &str, doc: &str) -> f32 {
    let q_tokens = normalized_ar_en_tokens(query);
    if q_tokens.is_empty() {
        return 0.0;
    }
    let d_tokens = normalized_ar_en_tokens(doc);
    token_overlap_ratio(&q_tokens, &d_tokens)
}

/// Extracts normalized Arabic + English tokens for lexical overlap scoring.
#[must_use]
pub fn normalized_ar_en_tokens(text: &str) -> HashSet<String> {
    let mut normalized = String::with_capacity(text.len());
    for c in text.nfkc() {
        let folded = match c {
            '\u{0660}'..='\u{0669}' => char::from(b'0' + (c as u32 - 0x0660) as u8),
            '\u{06F0}'..='\u{06F9}' => char::from(b'0' + (c as u32 - 0x06F0) as u8),
            _ => c,
        };
        if folded == '\u{0640}' || is_arabic_diacritic(folded) {
            continue;
        }
        let mapped = match folded {
            '\u{0622}' | '\u{0623}' | '\u{0625}' | '\u{0671}' => '\u{0627}',
            '\u{0649}' => '\u{064A}',
            '\u{0629}' => '\u{0647}',
            other => other,
        };
        for lc in mapped.to_lowercase() {
            if lc.is_alphanumeric() {
                normalized.push(lc);
            } else {
                normalized.push(' ');
            }
        }
    }

    let mut out = HashSet::new();
    for tok in normalized.split_whitespace() {
        let len = tok.chars().count();
        let is_num = tok.chars().all(|c| c.is_ascii_digit());
        if (len >= 3 || (is_num && len >= 2)) && !is_stopword(tok) {
            out.insert(tok.to_owned());
            if let Some(stem) = tok.strip_prefix("ال")
                && stem.chars().count() >= 3
                && !is_stopword(stem)
            {
                out.insert(stem.to_owned());
            }
        }
    }
    out
}

fn is_stopword(tok: &str) -> bool {
    matches!(
        tok,
        "the"
            | "and"
            | "for"
            | "with"
            | "that"
            | "this"
            | "from"
            | "are"
            | "was"
            | "were"
            | "have"
            | "has"
            | "had"
            | "not"
            | "but"
            | "all"
            | "our"
            | "into"
            | "over"
            | "between"
            | "among"
            | "during"
            | "علي"
            | "الي"
            | "التي"
            | "الذي"
            | "هذا"
            | "هذه"
            | "ذلك"
            | "تلك"
            | "بين"
            | "حيث"
            | "نحو"
            | "دون"
            | "خلال"
            | "حول"
            | "عبر"
            | "منها"
            | "فيها"
            | "لها"
            | "عليها"
            | "وقد"
            | "كما"
            | "انها"
            | "بشكل"
    )
}

fn is_arabic_diacritic(c: char) -> bool {
    matches!(
        c,
        '\u{0610}'..='\u{061A}'
            | '\u{064B}'..='\u{065F}'
            | '\u{0670}'
            | '\u{06D6}'..='\u{06ED}'
    )
}

/// Default MRL dimension helper re-exported for callers building retrieval indices.
#[must_use]
pub const fn default_retrieval_dim() -> usize {
    DEFAULT_MRL_DIM
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::truncate_and_l2_normalize;
    use maktab_ir::{
        BlockIr, HeadingMeta, HeadingSource, Provenance, SemanticRole, SourceFormat, TableIr,
    };

    struct KeywordMockEmbedder;

    impl TextEmbedder for KeywordMockEmbedder {
        fn embed(
            &self,
            _prompt: PromptKind,
            texts: &[&str],
            dim: usize,
        ) -> Result<Vec<Vec<f32>>, EmbedError> {
            texts
                .iter()
                .map(|t| {
                    let mut v = vec![0.05_f32; dim.max(4)];
                    if t.contains("اليمن") || t.contains("Yemen") || t.contains("4.3") || t.contains("٤.٣") {
                        v[0] += 1.0;
                    }
                    if t.contains("الصيادلة") || t.contains("pharmacist") || t.contains("38") {
                        v[1] += 1.0;
                    }
                    if t.contains("الجدول") || t.contains("Table") || t.contains("140") {
                        v[2] += 1.0;
                    }
                    truncate_and_l2_normalize(&v, dim)
                })
                .collect()
        }
    }

    fn make_block(id: usize, page: Option<u32>, kind: BlockKind, text: &str) -> BlockIr {
        BlockIr {
            id,
            page,
            kind,
            role: SemanticRole::Body,
            text: text.to_owned(),
            spans: Vec::new(),
            bbox: None,
            provenance: Provenance::Ooxml,
            confidence: None,
            rtl: true,
        }
    }

    #[test]
    fn chunk_document_preserves_paragraphs_tables_headings_and_pages() {
        let mut doc = DocumentIr::new(SourceFormat::Pdf, "a".repeat(64));
        doc.blocks = vec![
            make_block(
                0,
                Some(1),
                BlockKind::Heading(HeadingMeta {
                    level: 1,
                    source: HeadingSource::Styled,
                    style_id: Some("Heading1".to_owned()),
                }),
                "القسم الأول: التمويل الإنساني",
            ),
            make_block(
                1,
                Some(1),
                BlockKind::Paragraph,
                "بلغ إجمالي التمويلات الدولية في اليمن عام ٢٠٢٣ نحو ٤.٣ مليار دولار.",
            ),
            make_block(
                2,
                Some(1),
                BlockKind::Paragraph,
                "وذهب ٦٢٪ من هذه المساعدات إلى برامج الأمن الغذائي الطارئ.",
            ),
            make_block(
                3,
                Some(2),
                BlockKind::Table(TableIr {
                    rows: vec![
                        vec!["السنة".to_owned(), "النسبة".to_owned()],
                        vec!["2023".to_owned(), "140%".to_owned()],
                    ],
                    markdown: "| السنة | النسبة |\n| --- | --- |\n| 2023 | 140% |".to_owned(),
                }),
                "السنة النسبة 2023 140%",
            ),
        ];

        let chunks = chunk_document(&doc, 350);
        assert!(!chunks.is_empty());
        // Must NEVER collapse `\n\n` between paragraphs inside a chunk!
        assert!(chunks[0].text.contains("\n\n"));
        assert_eq!(
            chunks[0].heading_title.as_deref(),
            Some("القسم الأول: التمويل الإنساني")
        );
        assert_eq!(chunks[0].page_start, Some(1));
        assert!(chunks[0].block_ids.contains(&0));
        assert!(chunks[0].block_ids.contains(&1));

        // Table markdown structure preserved cleanly.
        let combined: String = chunks.iter().map(|c| c.text.as_str()).collect::<Vec<_>>().join("\n\n");
        assert!(combined.contains("| السنة | النسبة |\n| --- | --- |\n| 2023 | 140% |"));
    }

    #[test]
    fn lexical_overlap_folds_arabic_digits_diacritics_alef_and_al_prefix() {
        let q = "المساعدات في اليمن عام 2023 وصلت إلى 62%";
        let d = "بَلَغَتْ المُساعَدَاتُ في اليَمَنِ عام ٢٠٢٣ نسبة ٦٢٪";
        let score = normalized_ar_en_lexical_overlap(q, d);
        assert!(score >= 0.75, "expected high normalized AR overlap, got {score}");

        let unrelated = "Completely unrelated English paragraph about astronomy.";
        let low = normalized_ar_en_lexical_overlap(q, unrelated);
        assert_eq!(low, 0.0);
    }

    #[test]
    fn build_index_roundtrip_and_hybrid_retrieval_packs_excerpt_with_page_hint() {
        let mut doc = DocumentIr::new(SourceFormat::Pdf, "b".repeat(64));
        doc.blocks = vec![
            make_block(
                0,
                Some(3),
                BlockKind::Paragraph,
                "بلغت المساعدات في اليمن ٤.٣ مليار دولار عام ٢٠٢٣.",
            ),
            make_block(
                1,
                Some(5),
                BlockKind::Paragraph,
                "أثبتت مراجعة الصيادلة خفض الأعراض الدوائية الضارة بنسبة 38%.",
            ),
        ];

        let embedder = KeywordMockEmbedder;
        let index = build_chunk_index(&doc, &embedder, 100, 8).expect("build index");
        assert_eq!(index.chunks.len(), 2);
        assert_eq!(index.dim, 8);

        // JSON cache roundtrip
        let json = index.to_json().expect("serialize");
        let reloaded = ChunkIndex::from_json(&json).expect("deserialize");
        assert_eq!(index, reloaded);

        let opts = RetrieveOptions {
            dense_weight: 0.85,
            max_excerpt_chars: 80,
            top_k: 2,
        };
        let res = retrieve_excerpts(
            &reloaded,
            "أثبتت مراجعة الصيادلة خفض الأعراض بنسبة 38%",
            &embedder,
            &opts,
        )
        .expect("retrieve");
        assert_eq!(res.ranked_hits[0].chunk_index, 1);
        assert_eq!(res.page_hint.as_deref(), Some("p. 5"));
        assert!(res.excerpt.contains("الصيادلة"));
    }

    #[test]
    fn cross_script_retrieval_prefers_semantic_and_numeric_match_over_lexical_distractor() {
        struct CrossScriptEmbedder;

        impl TextEmbedder for CrossScriptEmbedder {
            fn embed(
                &self,
                _prompt: PromptKind,
                texts: &[&str],
                dim: usize,
            ) -> Result<Vec<Vec<f32>>, EmbedError> {
                texts
                    .iter()
                    .map(|t| {
                        let v = if t.contains("Pharmacist review") || t.contains("مراجعة الصيادلة") {
                            vec![0.95_f32, 0.31, 0.0, 0.0]
                        } else {
                            // Wrong same-script Arabic distractor has moderately high cosine (0.85)
                            // so naive weighted hybrid scoring with heavy lexical overlap would beat
                            // a penalized cross-script target (0.85 * 1.0 = 0.85 vs 0.85 * 0.85 + 0.15 * 0.8).
                            vec![0.85_f32, 0.526, 0.0, 0.0]
                        };
                        let mut padded = vec![0.0_f32; dim.max(4)];
                        for (i, val) in v.into_iter().enumerate() {
                            padded[i] = val;
                        }
                        truncate_and_l2_normalize(&padded, dim)
                    })
                    .collect()
            }
        }

        let mut doc = DocumentIr::new(SourceFormat::Pdf, "c".repeat(64));
        doc.blocks = vec![
            // Same-script Arabic distractor sharing many surface tokens with the query, wrong claim.
            make_block(
                0,
                Some(2),
                BlockKind::Paragraph,
                "أثبتت مراجعة العوامل البيئية ارتفاع التكاليف التشغيلية في المستشفى.",
            ),
            // Cross-script English target matching semantically and on folded Arabic-Indic digit 38.
            make_block(
                1,
                Some(7),
                BlockKind::Paragraph,
                "Pharmacist review reduced adverse drug events by 38% across wards.",
            ),
        ];

        let embedder = CrossScriptEmbedder;
        let index = build_chunk_index(&doc, &embedder, 80, 4).expect("build index");
        assert_eq!(index.chunks.len(), 2, "expected separate chunks per page");
        let opts = RetrieveOptions {
            dense_weight: 0.70,
            max_excerpt_chars: 80,
            top_k: 2,
        };
        let res = retrieve_excerpts(
            &index,
            "أثبتت مراجعة الصيادلة خفض الأعراض الضارة بنسبة ٣٨٪",
            &embedder,
            &opts,
        )
        .expect("retrieve");

        assert_eq!(
            res.ranked_hits[0].chunk_index, 1,
            "cross-script target should beat same-script distractor; hits: {:?}",
            res.ranked_hits
        );
        assert!(res.ranked_hits[0].lexical_score > 0.99);
        assert!(res.ranked_hits[0].score > res.ranked_hits[1].score);
        assert_eq!(res.page_hint.as_deref(), Some("p. 7"));
    }
}
