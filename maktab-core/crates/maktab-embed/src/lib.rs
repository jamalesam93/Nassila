//! Phase 5 (`maktab-embed`): 100% local/offline EmbeddingGemma-2 (Apache-2.0, 270M text-only
//! @ 256d MRL) intelligence layer for `maktab-core`.
//!
//! Provides:
//! - [`backend`]: Pluggable [`TextEmbedder`] trait, exact EmbeddingGemma-2 [`PromptKind`] prefixes,
//!   MRL [`truncate_and_l2_normalize`] with explicit `NaN`/`Inf`/zero-norm guards (against `fp16`
//!   silent corruption), pure-Rust localhost HTTP/1.1 [`LlamaServerEmbedder`], and persistent
//!   JSON-lines [`PythonBridgeEmbedder`] for local `D:\Models\embeddinggemma-2` benchmarking.
//! - [`classifier`]: Embedded `<10 KB` calibrated 256d heading prototype centroids + structural
//!   and positional priors stamping [`maktab_ir::SemanticRole`] onto document headings.
//! - [`retrieve`]: Block/table-preserving [`chunk_document`], serializable [`ChunkIndex`], and
//!   hybrid dense + normalized AR/EN lexical [`retrieve_excerpts`] for Sanad grounding.
//! - [`cross_script`]: Cross-script (`Latin <-> Arabic`) author-year fallback citation resolver.

pub mod backend;
pub mod classifier;
pub mod cross_script;
pub mod error;
pub mod retrieve;

pub use backend::{
    DEFAULT_EG2_BRIDGE_SCRIPT, DEFAULT_EG2_MODEL_DIR, DEFAULT_EG2_PYTHON, DEFAULT_MRL_DIM,
    LlamaServerEmbedder, NATIVE_EG2_DIM, PromptKind, PythonBridgeEmbedder, TextEmbedder,
    cosine_similarity, truncate_and_l2_normalize,
};
pub use classifier::{
    ClassifierOptions, HeadingCentroids, HeadingClass, HeadingClassification,
    HeadingClassificationReport, classify_document_headings,
    classify_document_headings_with_options,
};
pub use cross_script::{
    CrossScriptMatch, CrossScriptOptions, CrossScriptReport, resolve_unmatched_cross_script,
};
pub use error::EmbedError;
pub use retrieve::{
    ChunkIndex, DEFAULT_DENSE_WEIGHT, DEFAULT_MAX_CHUNK_CHARS, DEFAULT_MAX_EXCERPT_CHARS,
    GroundingExcerptResult, IndexedChunk, RankedChunkHit, RetrieveOptions, SourceChunk,
    build_chunk_index, build_chunk_index_from_chunks, chunk_document,
    normalized_ar_en_lexical_overlap, normalized_ar_en_tokens, retrieve_excerpts,
};
