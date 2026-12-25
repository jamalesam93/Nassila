//! Error types for `maktab-embed`.

use thiserror::Error;

/// Errors produced by embedding backends, MRL post-processing, classifiers, or retrievers.
#[derive(Debug, Error)]
pub enum EmbedError {
    #[error("invalid target embedding dimension: {0} (must be > 0)")]
    InvalidDimension(usize),

    #[error("embedding vector length {actual} is smaller than requested MRL dimension {expected}")]
    DimensionTooSmall { expected: usize, actual: usize },

    #[error("embedding vector contains non-finite value (NaN/Inf) at index {index}; check that fp16 is disabled")]
    NonFiniteValue { index: usize },

    #[error("embedding vector has zero or non-finite L2 norm ({norm})")]
    ZeroOrInvalidNorm { norm: f64 },

    #[error("invalid endpoint URL `{url}`: {reason}")]
    InvalidUrl { url: String, reason: String },

    #[error("I/O error communicating with embedding backend: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON serialization/deserialization error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("embedding HTTP server returned status {status}: {body}")]
    HttpStatus { status: u16, body: String },

    #[error("malformed HTTP response from embedding server: {0}")]
    HttpProtocol(String),

    #[error("backend returned {actual} embeddings for {expected} inputs")]
    CountMismatch { expected: usize, actual: usize },

    #[error("backend returned invalid or duplicate embedding index {index} for batch of size {batch_len}")]
    InvalidResponseIndex { index: usize, batch_len: usize },

    #[error("Python bridge process error: {0}")]
    Bridge(String),

    #[error("centroid asset error: {0}")]
    CentroidAsset(String),
}
