//! Pluggable local EmbeddingGemma-2 backends, task prompt formatting, and MRL normalization.

use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::Mutex;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::error::EmbedError;

/// Default Matryoshka Representation Learning (MRL) dimension for EmbeddingGemma-2 (`256d`).
pub const DEFAULT_MRL_DIM: usize = 256;

/// Native un-truncated output dimension of EmbeddingGemma-2 (`768d`).
pub const NATIVE_EG2_DIM: usize = 768;

/// Exact task-steering prompt templates from EmbeddingGemma-2's `config_sentence_transformers.json`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum PromptKind {
    FactChecking,
    SearchQuery,
    Classification,
    Document { title: Option<String> },
    SentenceSimilarity,
}

impl PromptKind {
    /// Returns the exact EmbeddingGemma-2 instruction prefix string.
    #[must_use]
    pub fn prefix(&self) -> String {
        match self {
            Self::FactChecking => "task: fact checking | query: ".to_owned(),
            Self::SearchQuery => "task: search result | query: ".to_owned(),
            Self::Classification => "task: classification | query: ".to_owned(),
            Self::Document { title } => {
                let title_str = title
                    .as_deref()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .unwrap_or("none");
                format!("title: {title_str} | text: ")
            }
            Self::SentenceSimilarity => "task: sentence similarity | query: ".to_owned(),
        }
    }

    /// Formats `text` with this prompt's EmbeddingGemma-2 prefix.
    #[must_use]
    pub fn format_text(&self, text: &str) -> String {
        let prefix = self.prefix();
        let mut out = String::with_capacity(prefix.len() + text.len());
        out.push_str(&prefix);
        out.push_str(text);
        out
    }
}

/// Slices the leading `dim` floats from `v`, verifies every value is finite (explicit guard
/// against `fp16` silent NaN/Inf corruption), rejects zero-norm vectors, and re-applies L2
/// normalization in `f64` precision.
pub fn truncate_and_l2_normalize(v: &[f32], dim: usize) -> Result<Vec<f32>, EmbedError> {
    if dim == 0 {
        return Err(EmbedError::InvalidDimension(dim));
    }
    if v.len() < dim {
        return Err(EmbedError::DimensionTooSmall {
            expected: dim,
            actual: v.len(),
        });
    }

    let slice = &v[..dim];
    let mut norm_sq = 0.0_f64;
    for (idx, &val) in slice.iter().enumerate() {
        if !val.is_finite() {
            return Err(EmbedError::NonFiniteValue { index: idx });
        }
        let d = f64::from(val);
        norm_sq += d * d;
    }

    if !norm_sq.is_finite() || norm_sq <= 1e-24 {
        return Err(EmbedError::ZeroOrInvalidNorm {
            norm: norm_sq.sqrt(),
        });
    }

    let inv_norm = 1.0_f64 / norm_sq.sqrt();
    let mut out = Vec::with_capacity(dim);
    for (idx, &val) in slice.iter().enumerate() {
        let scaled = (f64::from(val) * inv_norm) as f32;
        if !scaled.is_finite() {
            return Err(EmbedError::NonFiniteValue { index: idx });
        }
        out.push(scaled);
    }
    Ok(out)
}

/// Computes dot-product cosine similarity between two equal-length L2-normalized vectors.
#[must_use]
pub fn cosine_similarity(a: &[f32], b: &[f32]) -> f32 {
    debug_assert_eq!(a.len(), b.len());
    let mut sum = 0.0_f64;
    for (&x, &y) in a.iter().zip(b.iter()) {
        sum += f64::from(x) * f64::from(y);
    }
    sum as f32
}

/// Pluggable local text embedding backend trait (`llama-server`, Python bridge, future `candle`/`ort`).
pub trait TextEmbedder: Send + Sync {
    /// Embeds `texts` using the given EmbeddingGemma-2 [`PromptKind`], returning L2-normalized
    /// `dim`-dimensional vectors in the exact order of `texts`.
    fn embed(
        &self,
        prompt: PromptKind,
        texts: &[&str],
        dim: usize,
    ) -> Result<Vec<Vec<f32>>, EmbedError>;

    /// Convenience helper for embedding a single text.
    fn embed_one(
        &self,
        prompt: PromptKind,
        text: &str,
        dim: usize,
    ) -> Result<Vec<f32>, EmbedError> {
        let mut res = self.embed(prompt, &[text], dim)?;
        res.pop().ok_or(EmbedError::CountMismatch {
            expected: 1,
            actual: 0,
        })
    }
}

// ============================================================================
// LlamaServerEmbedder — Default shipping pure-Rust localhost HTTP/1.1 client
// ============================================================================

/// OpenAI-compatible `POST /v1/embeddings` client for a local `llama-server --embedding` sidecar.
///
/// Uses raw `std::net::TcpStream` HTTP/1.1 over localhost (`127.0.0.1`) with zero TLS bloat.
#[derive(Debug, Clone)]
pub struct LlamaServerEmbedder {
    host: String,
    port: u16,
    path: String,
    model: String,
    timeout: Duration,
    batch_size: usize,
}

#[derive(Serialize)]
struct OpenAiEmbedRequest<'a> {
    model: &'a str,
    input: &'a [String],
}

#[derive(Deserialize)]
struct OpenAiEmbedResponse {
    data: Vec<OpenAiEmbedItem>,
}

#[derive(Deserialize)]
struct OpenAiEmbedItem {
    index: usize,
    embedding: Vec<f32>,
}

impl LlamaServerEmbedder {
    /// Parses a local HTTP base URL such as `"http://127.0.0.1:8090"` or
    /// `"http://127.0.0.1:8090/v1/embeddings"`.
    pub fn new(base_url: &str) -> Result<Self, EmbedError> {
        let trimmed = base_url.trim();
        let rest = trimmed
            .strip_prefix("http://")
            .ok_or_else(|| EmbedError::InvalidUrl {
                url: trimmed.to_owned(),
                reason: "only plain local http:// URLs are supported".to_owned(),
            })?;

        let (authority, raw_path) = match rest.find('/') {
            Some(slash) => (&rest[..slash], &rest[slash..]),
            None => (rest, ""),
        };

        if authority.is_empty() {
            return Err(EmbedError::InvalidUrl {
                url: trimmed.to_owned(),
                reason: "missing host".to_owned(),
            });
        }

        let (host, port) = parse_host_port(authority, trimmed)?;
        let path = if raw_path.is_empty() || raw_path == "/" {
            "/v1/embeddings".to_owned()
        } else {
            raw_path.to_owned()
        };

        Ok(Self {
            host,
            port,
            path,
            model: "embeddinggemma-2".to_owned(),
            timeout: Duration::from_secs(30),
            batch_size: 32,
        })
    }

    /// Sets the `model` field sent in the `/v1/embeddings` JSON payload.
    #[must_use]
    pub fn with_model(mut self, model: impl Into<String>) -> Self {
        self.model = model.into();
        self
    }

    /// Sets connect, read, and write socket timeouts.
    #[must_use]
    pub fn with_timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    /// Sets the maximum number of texts sent in a single `/v1/embeddings` HTTP request.
    #[must_use]
    pub fn with_batch_size(mut self, batch_size: usize) -> Self {
        self.batch_size = batch_size.max(1);
        self
    }

    fn post_batch(&self, formatted: &[String], dim: usize) -> Result<Vec<Vec<f32>>, EmbedError> {
        let payload = serde_json::to_vec(&OpenAiEmbedRequest {
            model: &self.model,
            input: formatted,
        })?;

        let addr_str = format_host_port(&self.host, self.port);
        let addr = addr_str
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| EmbedError::InvalidUrl {
                url: addr_str.clone(),
                reason: "failed to resolve socket address".to_owned(),
            })?;

        let mut stream = TcpStream::connect_timeout(&addr, self.timeout)?;
        stream.set_read_timeout(Some(self.timeout))?;
        stream.set_write_timeout(Some(self.timeout))?;

        let request_head = format!(
            "POST {} HTTP/1.1\r\nHost: {}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nAccept: application/json\r\nAccept-Encoding: identity\r\nConnection: close\r\n\r\n",
            self.path,
            addr_str,
            payload.len()
        );
        stream.write_all(request_head.as_bytes())?;
        stream.write_all(&payload)?;
        stream.flush()?;

        let (status, body) = read_http_response(&mut stream)?;
        if !(200..300).contains(&status) {
            let snippet = String::from_utf8_lossy(&body).into_owned();
            return Err(EmbedError::HttpStatus {
                status,
                body: snippet,
            });
        }

        let parsed: OpenAiEmbedResponse = serde_json::from_slice(&body)?;
        if parsed.data.len() != formatted.len() {
            return Err(EmbedError::CountMismatch {
                expected: formatted.len(),
                actual: parsed.data.len(),
            });
        }

        let mut ordered: Vec<Option<Vec<f32>>> = vec![None; formatted.len()];
        for item in parsed.data {
            if item.index >= formatted.len() || ordered[item.index].is_some() {
                return Err(EmbedError::InvalidResponseIndex {
                    index: item.index,
                    batch_len: formatted.len(),
                });
            }
            let normalized = truncate_and_l2_normalize(&item.embedding, dim)?;
            ordered[item.index] = Some(normalized);
        }

        ordered
            .into_iter()
            .enumerate()
            .map(|(idx, slot)| {
                slot.ok_or(EmbedError::InvalidResponseIndex {
                    index: idx,
                    batch_len: formatted.len(),
                })
            })
            .collect()
    }
}

impl TextEmbedder for LlamaServerEmbedder {
    fn embed(
        &self,
        prompt: PromptKind,
        texts: &[&str],
        dim: usize,
    ) -> Result<Vec<Vec<f32>>, EmbedError> {
        if dim == 0 {
            return Err(EmbedError::InvalidDimension(dim));
        }
        if texts.is_empty() {
            return Ok(Vec::new());
        }

        let formatted: Vec<String> = texts.iter().map(|t| prompt.format_text(t)).collect();
        let mut all = Vec::with_capacity(texts.len());
        for chunk in formatted.chunks(self.batch_size) {
            let mut batch_out = self.post_batch(chunk, dim)?;
            all.append(&mut batch_out);
        }
        Ok(all)
    }
}

fn parse_host_port(authority: &str, full_url: &str) -> Result<(String, u16), EmbedError> {
    if let Some(rest) = authority.strip_prefix('[') {
        let end_bracket = rest.find(']').ok_or_else(|| EmbedError::InvalidUrl {
            url: full_url.to_owned(),
            reason: "unclosed IPv6 bracket".to_owned(),
        })?;
        let host = rest[..end_bracket].to_owned();
        let after = &rest[end_bracket + 1..];
        let port = if after.is_empty() {
            80
        } else if let Some(p_str) = after.strip_prefix(':') {
            p_str.parse::<u16>().map_err(|_| EmbedError::InvalidUrl {
                url: full_url.to_owned(),
                reason: format!("invalid port `{p_str}`"),
            })?
        } else {
            return Err(EmbedError::InvalidUrl {
                url: full_url.to_owned(),
                reason: "unexpected characters after IPv6 host".to_owned(),
            });
        };
        Ok((host, port))
    } else if let Some((host, p_str)) = authority.rsplit_once(':') {
        let port = p_str.parse::<u16>().map_err(|_| EmbedError::InvalidUrl {
            url: full_url.to_owned(),
            reason: format!("invalid port `{p_str}`"),
        })?;
        Ok((host.to_owned(), port))
    } else {
        Ok((authority.to_owned(), 80))
    }
}

fn format_host_port(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

fn read_http_response(stream: &mut TcpStream) -> Result<(u16, Vec<u8>), EmbedError> {
    let mut raw = Vec::new();
    stream.read_to_end(&mut raw)?;

    let header_end = raw
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .ok_or_else(|| EmbedError::HttpProtocol("missing CRLFCRLF header terminator".to_owned()))?;

    let header_bytes = &raw[..header_end];
    let body_bytes = &raw[header_end + 4..];

    let header_str = std::str::from_utf8(header_bytes)
        .map_err(|e| EmbedError::HttpProtocol(format!("non-UTF-8 HTTP headers: {e}")))?;

    let mut lines = header_str.split("\r\n");
    let status_line = lines
        .next()
        .ok_or_else(|| EmbedError::HttpProtocol("empty HTTP status line".to_owned()))?;
    let status_code = status_line
        .split_whitespace()
        .nth(1)
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or_else(|| {
            EmbedError::HttpProtocol(format!("invalid HTTP status line `{status_line}`"))
        })?;

    let mut is_chunked = false;
    let mut content_length: Option<usize> = None;
    for line in lines {
        if let Some((k, v)) = line.split_once(':') {
            let key = k.trim().to_ascii_lowercase();
            let val = v.trim();
            if key == "transfer-encoding" && val.to_ascii_lowercase().contains("chunked") {
                is_chunked = true;
            } else if key == "content-length"
                && let Ok(n) = val.parse::<usize>()
            {
                content_length = Some(n);
            }
        }
    }

    let decoded = if is_chunked {
        decode_chunked_body(body_bytes)?
    } else if let Some(len) = content_length {
        if body_bytes.len() < len {
            return Err(EmbedError::HttpProtocol(format!(
                "truncated HTTP body: expected {len} bytes, got {}",
                body_bytes.len()
            )));
        }
        body_bytes[..len].to_vec()
    } else {
        body_bytes.to_vec()
    };

    Ok((status_code, decoded))
}

fn decode_chunked_body(mut data: &[u8]) -> Result<Vec<u8>, EmbedError> {
    let mut out = Vec::new();
    loop {
        let crlf = data
            .windows(2)
            .position(|w| w == b"\r\n")
            .ok_or_else(|| EmbedError::HttpProtocol("malformed chunked size line".to_owned()))?;
        let size_line = std::str::from_utf8(&data[..crlf])
            .map_err(|e| EmbedError::HttpProtocol(format!("invalid chunk size header: {e}")))?;
        let size_hex = size_line.split(';').next().unwrap_or("").trim();
        let chunk_len = usize::from_str_radix(size_hex, 16)
            .map_err(|_| EmbedError::HttpProtocol(format!("invalid hex chunk size `{size_hex}`")))?;
        data = &data[crlf + 2..];
        if chunk_len == 0 {
            break;
        }
        if data.len() < chunk_len + 2 {
            return Err(EmbedError::HttpProtocol(
                "truncated chunked transfer payload".to_owned(),
            ));
        }
        out.extend_from_slice(&data[..chunk_len]);
        data = &data[chunk_len + 2..];
    }
    Ok(out)
}

// ============================================================================
// PythonBridgeEmbedder — Persistent JSON-lines dev/benchmark backend
// ============================================================================

/// Default local `.venv-eg2` Python executable path for development benchmarking.
pub const DEFAULT_EG2_PYTHON: &str =
    r"e:\Antigravity Projects\NassilaAGY\maktab-rust\.venv-eg2\Scripts\python.exe";

/// Default local `eg2_bridge.py` script path.
pub const DEFAULT_EG2_BRIDGE_SCRIPT: &str =
    r"e:\Antigravity Projects\NassilaAGY\maktab-rust\eg2_bridge.py";

/// Default local EmbeddingGemma-2 safetensors model directory.
pub const DEFAULT_EG2_MODEL_DIR: &str = r"D:\Models\embeddinggemma-2";

/// Persistent JSON-lines Python bridge backend running EmbeddingGemma-2 (270M text-only)
/// directly against local safetensors (`D:\Models\embeddinggemma-2`, `bf16` on CUDA or `fp32` on CPU).
pub struct PythonBridgeEmbedder {
    inner: Mutex<BridgeProcess>,
    batch_size: usize,
    device: String,
    dtype: String,
    native_dim: usize,
}

struct BridgeProcess {
    child: Child,
    stdin: ChildStdin,
    stdout: BufReader<ChildStdout>,
}

#[derive(Deserialize)]
struct BridgeReady {
    ready: bool,
    #[serde(default)]
    device: String,
    #[serde(default)]
    dtype: String,
    #[serde(default)]
    native_dim: usize,
    #[serde(default)]
    error: Option<String>,
}

#[derive(Serialize)]
struct BridgeRequest<'a> {
    texts: &'a [String],
    dim: usize,
    batch_size: usize,
}

#[derive(Deserialize)]
struct BridgeResponse {
    ok: bool,
    #[serde(default)]
    embeddings: Vec<Vec<f32>>,
    #[serde(default)]
    error: Option<String>,
}

impl PythonBridgeEmbedder {
    /// Spawns `eg2_bridge.py` using the default local `.venv-eg2` and `D:\Models\embeddinggemma-2`.
    pub fn spawn_default() -> Result<Self, EmbedError> {
        Self::spawn(
            Path::new(DEFAULT_EG2_PYTHON),
            Path::new(DEFAULT_EG2_BRIDGE_SCRIPT),
            Path::new(DEFAULT_EG2_MODEL_DIR),
            "auto",
        )
    }

    /// Spawns a persistent `eg2_bridge.py` child process and waits for its `ready` handshake.
    pub fn spawn(
        python_exe: &Path,
        script_path: &Path,
        model_dir: &Path,
        device_req: &str,
    ) -> Result<Self, EmbedError> {
        let mut child = Command::new(python_exe)
            .arg(script_path)
            .arg("--model")
            .arg(model_dir)
            .arg("--device")
            .arg(device_req)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::inherit())
            .spawn()
            .map_err(|e| {
                EmbedError::Bridge(format!(
                    "failed to spawn `{}` `{}`: {e}",
                    python_exe.display(),
                    script_path.display()
                ))
            })?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| EmbedError::Bridge("failed to open child stdin".to_owned()))?;
        let stdout_pipe = child
            .stdout
            .take()
            .ok_or_else(|| EmbedError::Bridge("failed to open child stdout".to_owned()))?;
        let mut stdout = BufReader::new(stdout_pipe);

        let mut ready_line = String::new();
        let n = stdout.read_line(&mut ready_line)?;
        if n == 0 {
            let _ = child.wait();
            return Err(EmbedError::Bridge(
                "bridge process exited before sending ready handshake".to_owned(),
            ));
        }

        let ready: BridgeReady = serde_json::from_str(ready_line.trim()).map_err(|e| {
            EmbedError::Bridge(format!(
                "invalid ready handshake JSON `{}`: {e}",
                ready_line.trim()
            ))
        })?;
        if !ready.ready {
            let _ = child.wait();
            return Err(EmbedError::Bridge(
                ready
                    .error
                    .unwrap_or_else(|| "bridge failed to initialize".to_owned()),
            ));
        }

        Ok(Self {
            inner: Mutex::new(BridgeProcess {
                child,
                stdin,
                stdout,
            }),
            batch_size: 32,
            device: ready.device,
            dtype: ready.dtype,
            native_dim: if ready.native_dim > 0 {
                ready.native_dim
            } else {
                NATIVE_EG2_DIM
            },
        })
    }

    /// Sets the inference batch size sent to `eg2_bridge.py`.
    #[must_use]
    pub fn with_batch_size(mut self, batch_size: usize) -> Self {
        self.batch_size = batch_size.max(1);
        self
    }

    /// Reports the active device (`"cuda"` or `"cpu"`).
    #[must_use]
    pub fn device(&self) -> &str {
        &self.device
    }

    /// Reports the active precision (`"bfloat16"` or `"float32"`).
    #[must_use]
    pub fn dtype(&self) -> &str {
        &self.dtype
    }

    /// Reports the model's native output dimension (768 for EmbeddingGemma-2).
    #[must_use]
    pub fn native_dim(&self) -> usize {
        self.native_dim
    }

    /// Returns `true` if the default local `.venv-eg2`, `eg2_bridge.py`, and `D:\Models\embeddinggemma-2`
    /// paths all exist on disk.
    #[must_use]
    pub fn default_paths_available() -> bool {
        PathBuf::from(DEFAULT_EG2_PYTHON).exists()
            && PathBuf::from(DEFAULT_EG2_BRIDGE_SCRIPT).exists()
            && PathBuf::from(DEFAULT_EG2_MODEL_DIR).exists()
    }
}

impl TextEmbedder for PythonBridgeEmbedder {
    fn embed(
        &self,
        prompt: PromptKind,
        texts: &[&str],
        dim: usize,
    ) -> Result<Vec<Vec<f32>>, EmbedError> {
        if dim == 0 {
            return Err(EmbedError::InvalidDimension(dim));
        }
        if texts.is_empty() {
            return Ok(Vec::new());
        }

        let formatted: Vec<String> = texts.iter().map(|t| prompt.format_text(t)).collect();
        let req_json = serde_json::to_string(&BridgeRequest {
            texts: &formatted,
            dim,
            batch_size: self.batch_size,
        })?;

        let mut guard = self
            .inner
            .lock()
            .map_err(|_| EmbedError::Bridge("bridge mutex poisoned".to_owned()))?;

        guard.stdin.write_all(req_json.as_bytes())?;
        guard.stdin.write_all(b"\n")?;
        guard.stdin.flush()?;

        let mut resp_line = String::new();
        let n = guard.stdout.read_line(&mut resp_line)?;
        if n == 0 {
            return Err(EmbedError::Bridge(
                "bridge process closed stdout unexpectedly".to_owned(),
            ));
        }

        let resp: BridgeResponse = serde_json::from_str(resp_line.trim()).map_err(|e| {
            EmbedError::Bridge(format!("invalid bridge response JSON: {e}"))
        })?;
        if !resp.ok {
            return Err(EmbedError::Bridge(
                resp.error
                    .unwrap_or_else(|| "unknown bridge error".to_owned()),
            ));
        }
        if resp.embeddings.len() != texts.len() {
            return Err(EmbedError::CountMismatch {
                expected: texts.len(),
                actual: resp.embeddings.len(),
            });
        }

        resp.embeddings
            .iter()
            .map(|v| truncate_and_l2_normalize(v, dim))
            .collect()
    }
}

impl Drop for PythonBridgeEmbedder {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.inner.lock() {
            let _ = guard.stdin.write_all(b"{\"cmd\":\"shutdown\"}\n");
            let _ = guard.stdin.flush();
            let mut sink = String::new();
            let _ = guard.stdout.read_line(&mut sink);
            let _ = guard.child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    };
    use std::thread;

    #[test]
    fn prompt_kind_formats_exact_embeddinggemma2_prefixes() {
        assert_eq!(
            PromptKind::FactChecking.format_text("claim"),
            "task: fact checking | query: claim"
        );
        assert_eq!(
            PromptKind::SearchQuery.format_text("find me"),
            "task: search result | query: find me"
        );
        assert_eq!(
            PromptKind::Classification.format_text("المراجع الأساسية"),
            "task: classification | query: المراجع الأساسية"
        );
        assert_eq!(
            PromptKind::Document { title: None }.format_text("body"),
            "title: none | text: body"
        );
        assert_eq!(
            PromptKind::Document {
                title: Some("   ".to_owned())
            }
            .format_text("body"),
            "title: none | text: body"
        );
        assert_eq!(
            PromptKind::Document {
                title: Some("Chapter 1".to_owned())
            }
            .format_text("body"),
            "title: Chapter 1 | text: body"
        );
        assert_eq!(
            PromptKind::SentenceSimilarity.format_text("Young"),
            "task: sentence similarity | query: Young"
        );
    }

    #[test]
    fn truncate_and_l2_normalize_renormalizes_and_rejects_nan_inf_zero() {
        let raw = vec![3.0_f32, 4.0, 100.0, -50.0];
        let out = truncate_and_l2_normalize(&raw, 2).expect("valid 2d slice");
        assert_eq!(out.len(), 2);
        assert!((out[0] - 0.6).abs() < 1e-6);
        assert!((out[1] - 0.8).abs() < 1e-6);
        let norm: f32 = out.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((norm - 1.0).abs() < 1e-6);

        // Rejects NaN and Inf (fp16 silent corruption guard)
        let with_nan = vec![1.0_f32, f32::NAN, 0.5];
        assert!(matches!(
            truncate_and_l2_normalize(&with_nan, 2),
            Err(EmbedError::NonFiniteValue { index: 1 })
        ));
        let with_inf = vec![f32::INFINITY, 1.0];
        assert!(matches!(
            truncate_and_l2_normalize(&with_inf, 2),
            Err(EmbedError::NonFiniteValue { index: 0 })
        ));

        // Rejects zero-norm vector
        let zeros = vec![0.0_f32; 8];
        assert!(matches!(
            truncate_and_l2_normalize(&zeros, 4),
            Err(EmbedError::ZeroOrInvalidNorm { .. })
        ));

        // Rejects dim=0 and too-short vector
        assert!(matches!(
            truncate_and_l2_normalize(&raw, 0),
            Err(EmbedError::InvalidDimension(0))
        ));
        assert!(matches!(
            truncate_and_l2_normalize(&raw, 5),
            Err(EmbedError::DimensionTooSmall {
                expected: 5,
                actual: 4
            })
        ));
    }

    #[test]
    fn llama_server_embedder_wire_protocol_batching_reordering_and_nan_guard() {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind loopback");
        let addr = listener.local_addr().expect("local addr");
        let request_count = Arc::new(AtomicUsize::new(0));
        let req_count_srv = Arc::clone(&request_count);

        let handle = thread::spawn(move || {
            for _ in 0..3 {
                let (mut stream, _) = listener.accept().expect("accept");
                let call_idx = req_count_srv.fetch_add(1, Ordering::SeqCst);

                let mut buf = Vec::new();
                let mut tmp = [0u8; 4096];
                let header_end = loop {
                    let n = stream.read(&mut tmp).expect("read req");
                    buf.extend_from_slice(&tmp[..n]);
                    if let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        break pos;
                    }
                };
                let headers = std::str::from_utf8(&buf[..header_end]).expect("utf8 headers");
                assert!(headers.starts_with("POST /v1/embeddings HTTP/1.1\r\n"));
                let content_len: usize = headers
                    .split("\r\n")
                    .find_map(|line| {
                        let (k, v) = line.split_once(':')?;
                        if k.eq_ignore_ascii_case("content-length") {
                            v.trim().parse().ok()
                        } else {
                            None
                        }
                    })
                    .expect("content-length header");
                let mut body = buf[header_end + 4..].to_vec();
                while body.len() < content_len {
                    let n = stream.read(&mut tmp).expect("read body");
                    body.extend_from_slice(&tmp[..n]);
                }
                let req_val: serde_json::Value =
                    serde_json::from_slice(&body[..content_len]).expect("valid json req");
                assert_eq!(req_val["model"], "eg2-test");
                let inputs = req_val["input"].as_array().expect("input array");

                let resp_json = if call_idx == 0 {
                    // First batch of 2: return indices OUT OF ORDER (1 then 0) to verify sorting,
                    // with 4d raw unnormalized vectors so MRL truncation to 2d + L2 norm is verified.
                    assert_eq!(inputs.len(), 2);
                    assert_eq!(inputs[0], "task: fact checking | query: alpha");
                    assert_eq!(inputs[1], "task: fact checking | query: beta");
                    serde_json::json!({
                        "data": [
                            { "index": 1, "embedding": [0.0, 5.0, 99.0, 99.0] },
                            { "index": 0, "embedding": [3.0, 4.0, 99.0, 99.0] }
                        ]
                    })
                    .to_string()
                } else if call_idx == 1 {
                    // Second batch of 1: use chunked transfer encoding!
                    assert_eq!(inputs.len(), 1);
                    assert_eq!(inputs[0], "task: fact checking | query: gamma");
                    let body_s = serde_json::json!({
                        "data": [
                            { "index": 0, "embedding": [6.0, 8.0, -4.0, 2.0] }
                        ]
                    })
                    .to_string();
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nTransfer-Encoding: chunked\r\nConnection: close\r\n\r\n{:x}\r\n{}\r\n0\r\n\r\n",
                        body_s.len(),
                        body_s
                    );
                    stream.write_all(resp.as_bytes()).expect("write chunked");
                    continue;
                } else {
                    // Third call: zero-norm / corrupted vector should be rejected by Rust guard!
                    serde_json::json!({
                        "data": [
                            { "index": 0, "embedding": [0.0, 0.0, 1.0, 1.0] }
                        ]
                    })
                    .to_string()
                };

                let resp = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                    resp_json.len(),
                    resp_json
                );
                stream.write_all(resp.as_bytes()).expect("write resp");
            }
        });

        let client = LlamaServerEmbedder::new(&format!("http://{addr}"))
            .expect("valid url")
            .with_model("eg2-test")
            .with_batch_size(2)
            .with_timeout(Duration::from_secs(5));

        let embs = client
            .embed(PromptKind::FactChecking, &["alpha", "beta", "gamma"], 2)
            .expect("batched embed ok");
        assert_eq!(embs.len(), 3);
        assert!((embs[0][0] - 0.6).abs() < 1e-6 && (embs[0][1] - 0.8).abs() < 1e-6);
        assert!((embs[1][0] - 0.0).abs() < 1e-6 && (embs[1][1] - 1.0).abs() < 1e-6);
        assert!((embs[2][0] - 0.6).abs() < 1e-6 && (embs[2][1] - 0.8).abs() < 1e-6);

        // Trigger zero-norm rejection on leading 2d slice `[0.0, 0.0]`
        let err = client
            .embed_one(PromptKind::FactChecking, "corrupt", 2)
            .expect_err("must reject zero-norm 2d slice");
        assert!(matches!(err, EmbedError::ZeroOrInvalidNorm { .. }));

        handle.join().expect("server thread finished");
        assert_eq!(request_count.load(Ordering::SeqCst), 3);
    }
}
