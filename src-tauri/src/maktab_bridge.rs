use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use chrono::Utc;
use maktab_cite::analyze_document;
use maktab_docx::extract_docx_bytes;
use maktab_embed::{
    CrossScriptOptions, CrossScriptReport, DEFAULT_MRL_DIM, GroundingExcerptResult,
    HeadingClassificationReport, LlamaServerEmbedder, PromptKind, RetrieveOptions, SourceChunk,
    TextEmbedder, build_chunk_index_from_chunks, chunk_document, classify_document_headings,
    resolve_unmatched_cross_script, retrieve_excerpts,
};
use maktab_ir::{
    BlockIr, BlockKind, DocumentIr, HeadingMeta, HeadingSource, LegacyExtractionView,
    MaktabExtractionTier, MaktabLanguage, PrimaryScript, Provenance, SemanticRole, SourceFormat,
    SourcePageBoundary, sha256_hex,
};
use maktab_pdf::{PdfOptions, extract_pdf_bytes};
use regex::Regex;
use serde::{Deserialize, Serialize};
use tauri::State;
use url::Url;

use crate::state::{AppState, ensure_subdir};

const MAX_PAPERS_FILE_BYTES: u64 = 50 * 1024 * 1024;
const MAX_EMBED_CACHE_ENTRIES: usize = 64;
const DEFAULT_SOURCE_CHUNK_CHARS: usize = 900;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IrOutlineItem {
    pub label: String,
    pub level: u8,
    pub utf16_offset: usize,
    pub utf16_length: usize,
    pub role: SemanticRole,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeExtractionBundle {
    pub legacy: LegacyExtractionView,
    pub ir: DocumentIr,
    pub body_text: String,
    pub citation_utf16_spans: Vec<(usize, usize)>,
    pub outline: Vec<IrOutlineItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceArtifact {
    pub path: String,
    pub sha256: String,
    pub source_hash: String,
    pub size: u64,
    pub extracted_text_cache_key: String,
    pub tier: MaktabExtractionTier,
    pub languages: Vec<MaktabLanguage>,
    pub warnings: Vec<String>,
    pub page_count: usize,
    pub page_boundaries: Vec<SourcePageBoundary>,
    pub attached_at: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct PaperIdentity {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub doi: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CacheInfo {
    pub count: usize,
    pub bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClearCacheResult {
    pub cleared_count: usize,
    pub freed_bytes: u64,
}

fn byte_to_utf16_offset(s: &str, byte_idx: usize) -> usize {
    let clamped = byte_idx.min(s.len());
    let mut safe = clamped;
    while safe > 0 && !s.is_char_boundary(safe) {
        safe -= 1;
    }
    s[..safe].encode_utf16().count()
}

fn render_block_legacy_text(block: &BlockIr) -> String {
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

fn compute_body_text_and_spans(doc: &DocumentIr) -> (String, Vec<(usize, usize)>) {
    let mut body_text = String::new();
    let mut block_utf16_starts: HashMap<usize, usize> = HashMap::new();
    let mut cursor_utf16 = 0usize;

    for block in &doc.blocks {
        let is_body_like = !matches!(
            block.role,
            SemanticRole::ReferenceHeader
                | SemanticRole::ReferenceEntry
                | SemanticRole::CvAppendix
                | SemanticRole::GlossaryDecoy
                | SemanticRole::Toc
        ) && !matches!(block.kind, BlockKind::FootnoteDef { .. });
        if !is_body_like {
            continue;
        }
        let rendered = render_block_legacy_text(block);
        if rendered.is_empty() {
            continue;
        }
        if !body_text.is_empty() {
            body_text.push_str("\n\n");
            cursor_utf16 += 2;
        }
        block_utf16_starts.insert(block.id, cursor_utf16);
        cursor_utf16 += rendered.encode_utf16().count();
        body_text.push_str(&rendered);
    }

    let block_by_id: HashMap<usize, &BlockIr> = doc.blocks.iter().map(|b| (b.id, b)).collect();
    let spans = doc
        .citations
        .iter()
        .map(|cit| {
            let Some(&block_start_u16) = block_utf16_starts.get(&cit.block_id) else {
                return (0, 0);
            };
            let Some(block) = block_by_id.get(&cit.block_id) else {
                return (block_start_u16, block_start_u16);
            };
            // Account for any list prefix prepended in render_block_legacy_text.
            let prefix_u16 = match &block.kind {
                BlockKind::ListItem(meta)
                    if !meta.prefix.is_empty() && !block.text.starts_with(&meta.prefix) =>
                {
                    meta.prefix.encode_utf16().count()
                }
                _ => 0,
            };
            let start_u16 = block_start_u16 + prefix_u16 + byte_to_utf16_offset(&block.text, cit.start);
            let end_u16 = block_start_u16 + prefix_u16 + byte_to_utf16_offset(&block.text, cit.end);
            (start_u16, end_u16)
        })
        .collect();

    (body_text, spans)
}

fn compute_outline_from_ir(doc: &DocumentIr, legacy_text: &str) -> Vec<IrOutlineItem> {
    let mut out = Vec::new();
    let mut search_from = 0usize;
    let mut seen = std::collections::HashSet::new();

    for block in &doc.blocks {
        let level = match &block.kind {
            BlockKind::Heading(h) => h.level,
            _ if block.role == SemanticRole::ReferenceHeader => 1,
            _ => continue,
        };
        let label = block.text.trim();
        if label.is_empty() || label.chars().count() > 120 {
            continue;
        }
        let dedupe_key = label.to_lowercase();
        if !seen.insert(dedupe_key) {
            continue;
        }
        let found_byte = legacy_text[search_from..]
            .find(label)
            .map(|rel| search_from + rel)
            .or_else(|| legacy_text.find(label));
        let (utf16_offset, utf16_length) = if let Some(b) = found_byte {
            search_from = (b + label.len()).min(legacy_text.len());
            (
                byte_to_utf16_offset(legacy_text, b),
                label.encode_utf16().count(),
            )
        } else {
            (0, label.encode_utf16().count())
        };
        out.push(IrOutlineItem {
            label: label.to_owned(),
            level,
            utf16_offset,
            utf16_length,
            role: block.role,
        });
        if out.len() >= 48 {
            break;
        }
    }
    out
}

pub fn build_bundle_from_ir(doc: DocumentIr) -> NativeExtractionBundle {
    let legacy = doc.to_legacy_view();
    let (body_text, citation_utf16_spans) = compute_body_text_and_spans(&doc);
    let outline = compute_outline_from_ir(&doc, &legacy.text);
    NativeExtractionBundle {
        legacy,
        ir: doc,
        body_text,
        citation_utf16_spans,
        outline,
    }
}

pub fn build_text_ir(text: &str) -> DocumentIr {
    let mut doc = DocumentIr::new(SourceFormat::PlainText, sha256_hex(text.as_bytes()));
    let mut next_id = 0usize;
    let mut para_buf: Vec<&str> = Vec::new();

    let flush_para = |buf: &mut Vec<&str>, blocks: &mut Vec<BlockIr>, id: &mut usize| {
        if buf.is_empty() {
            return;
        }
        let joined = buf.join("\n").trim().to_owned();
        buf.clear();
        if joined.is_empty() {
            return;
        }
        let rtl = joined.chars().any(|c| ('\u{0600}'..='\u{06FF}').contains(&c));
        blocks.push(BlockIr {
            id: *id,
            page: Some(1),
            kind: BlockKind::Paragraph,
            role: SemanticRole::Unknown,
            text: joined,
            spans: Vec::new(),
            bbox: None,
            provenance: Provenance::PdfDigital,
            confidence: None,
            rtl,
        });
        *id += 1;
    };

    for raw_line in text.lines() {
        let trimmed = raw_line.trim();
        if trimmed.is_empty() {
            flush_para(&mut para_buf, &mut doc.blocks, &mut next_id);
            continue;
        }
        let hashes = trimmed.bytes().take_while(|&b| b == b'#').count();
        if (1..=6).contains(&hashes) && trimmed.as_bytes().get(hashes) == Some(&b' ') {
            flush_para(&mut para_buf, &mut doc.blocks, &mut next_id);
            let heading_text = trimmed[hashes..].trim().to_owned();
            if !heading_text.is_empty() {
                let rtl = heading_text
                    .chars()
                    .any(|c| ('\u{0600}'..='\u{06FF}').contains(&c));
                doc.blocks.push(BlockIr {
                    id: next_id,
                    page: Some(1),
                    kind: BlockKind::Heading(HeadingMeta {
                        level: hashes as u8,
                        source: HeadingSource::Styled,
                        style_id: Some(format!("md-h{hashes}")),
                    }),
                    role: SemanticRole::Unknown,
                    text: heading_text,
                    spans: Vec::new(),
                    bbox: None,
                    provenance: Provenance::PdfDigital,
                    confidence: None,
                    rtl,
                });
                next_id += 1;
            }
            continue;
        }
        para_buf.push(raw_line);
    }
    flush_para(&mut para_buf, &mut doc.blocks, &mut next_id);

    doc.recompute_language_profile();
    if doc.language_profile.primary_script == PrimaryScript::Unknown && !text.trim().is_empty() {
        doc.recompute_language_profile();
    }
    analyze_document(&mut doc);
    doc
}

fn build_docx_bundle(bytes: &[u8]) -> Result<NativeExtractionBundle, String> {
    let mut doc = extract_docx_bytes(bytes).map_err(|e| format!("DOCX extraction failed: {e}"))?;
    analyze_document(&mut doc);
    Ok(build_bundle_from_ir(doc))
}

fn build_pdf_bundle(
    bytes: &[u8],
    ocr_enabled: bool,
    use_layout_pack: bool,
) -> Result<NativeExtractionBundle, String> {
    let doc = crate::ocr_runtime::extract_pdf_hybrid_bytes(bytes, ocr_enabled, use_layout_pack)?;
    Ok(build_bundle_from_ir(doc))
}

#[tauri::command]
pub async fn maktab_analyze_text(text: String) -> Result<NativeExtractionBundle, String> {
    tauri::async_runtime::spawn_blocking(move || Ok(build_bundle_from_ir(build_text_ir(&text))))
        .await
        .map_err(|e| format!("Text analysis task failed: {e}"))?
}

#[tauri::command]
pub async fn maktab_extract_docx_path(
    state: State<'_, AppState>,
    file_path: String,
) -> Result<NativeExtractionBundle, String> {
    let allowed = state.assert_readable(&file_path)?;
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = fs::read(&allowed).map_err(|e| format!("Failed to read DOCX: {e}"))?;
        build_docx_bundle(&bytes)
    })
    .await
    .map_err(|e| format!("DOCX extraction task failed: {e}"))?
}

#[tauri::command]
pub async fn maktab_extract_docx_bytes(bytes: Vec<u8>) -> Result<NativeExtractionBundle, String> {
    tauri::async_runtime::spawn_blocking(move || build_docx_bundle(&bytes))
        .await
        .map_err(|e| format!("DOCX extraction task failed: {e}"))?
}

#[tauri::command]
pub async fn maktab_extract_pdf_path(
    state: State<'_, AppState>,
    file_path: String,
    ocr_enabled: Option<bool>,
    use_layout_pack: Option<bool>,
) -> Result<NativeExtractionBundle, String> {
    let allowed = state.assert_readable(&file_path)?;
    let ocr = ocr_enabled.unwrap_or(true);
    let layout = use_layout_pack.unwrap_or(true);
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = fs::read(&allowed).map_err(|e| format!("Failed to read PDF: {e}"))?;
        build_pdf_bundle(&bytes, ocr, layout)
    })
    .await
    .map_err(|e| format!("PDF extraction task failed: {e}"))?
}

#[tauri::command]
pub async fn maktab_extract_pdf_bytes(
    bytes: Vec<u8>,
    ocr_enabled: Option<bool>,
    use_layout_pack: Option<bool>,
) -> Result<NativeExtractionBundle, String> {
    let ocr = ocr_enabled.unwrap_or(true);
    let layout = use_layout_pack.unwrap_or(true);
    tauri::async_runtime::spawn_blocking(move || build_pdf_bundle(&bytes, ocr, layout))
        .await
        .map_err(|e| format!("PDF extraction task failed: {e}"))?
}

#[tauri::command]
pub fn maktab_chunk_ir(ir: DocumentIr, max_chunk_chars: Option<usize>) -> Vec<SourceChunk> {
    chunk_document(&ir, max_chunk_chars.unwrap_or(900))
}

fn source_cache_dir() -> Result<PathBuf, String> {
    ensure_subdir("source-artifacts")
}

#[tauri::command]
pub async fn maktab_attach_source_pdf(
    state: State<'_, AppState>,
    file_path: String,
    ocr_enabled: Option<bool>,
) -> Result<SourceArtifact, String> {
    let allowed = state.assert_readable(&file_path)?;
    let ocr = ocr_enabled.unwrap_or(true);
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = fs::read(&allowed).map_err(|e| format!("Failed to read PDF: {e}"))?;
        let size = bytes.len() as u64;
        let sha256 = sha256_hex(&bytes);
        let cache_dir = source_cache_dir()?;
        let meta_path = cache_dir.join(format!("{sha256}.meta.json"));
        let text_path = cache_dir.join(format!("{sha256}.txt"));

        if meta_path.exists()
            && let Ok(raw) = fs::read_to_string(&meta_path)
            && let Ok(mut cached) = serde_json::from_str::<SourceArtifact>(&raw)
        {
            cached.path = file_path;
            cached.attached_at = Utc::now().to_rfc3339();
            if let Ok(updated) = serde_json::to_string_pretty(&cached) {
                let _ = fs::write(&meta_path, updated);
            }
            return Ok(cached);
        }

        let bundle = build_pdf_bundle(&bytes, ocr, true)?;
        let legacy = bundle.legacy;

        fs::write(&text_path, legacy.text.as_bytes())
            .map_err(|e| format!("Failed to cache extracted PDF text: {e}"))?;

        let artifact = SourceArtifact {
            path: file_path,
            source_hash: format!("sha256:{sha256}"),
            extracted_text_cache_key: format!("source-pdf:{sha256}"),
            sha256,
            size,
            tier: legacy.tier,
            languages: legacy.languages,
            warnings: legacy.warnings,
            page_count: legacy.page_count,
            page_boundaries: legacy.page_boundaries,
            attached_at: Utc::now().to_rfc3339(),
        };

        let meta_json =
            serde_json::to_string_pretty(&artifact).map_err(|e| format!("Serialize error: {e}"))?;
        fs::write(&meta_path, meta_json)
            .map_err(|e| format!("Failed to write source artifact cache: {e}"))?;

        Ok(artifact)
    })
    .await
    .map_err(|e| format!("Attach source PDF task failed: {e}"))?
}

#[tauri::command]
pub async fn maktab_identify_paper_pdf(
    state: State<'_, AppState>,
    file_path: String,
) -> Result<PaperIdentity, String> {
    let allowed = state.assert_readable(&file_path)?;
    tauri::async_runtime::spawn_blocking(move || {
        let meta = fs::metadata(&allowed).map_err(|e| format!("Failed to stat PDF: {e}"))?;
        if meta.len() > MAX_PAPERS_FILE_BYTES {
            return Err("PDF exceeds the papers size cap".to_owned());
        }
        let bytes = fs::read(&allowed).map_err(|e| format!("Failed to read PDF: {e}"))?;
        let output = extract_pdf_bytes(&bytes, &PdfOptions::default())
            .map_err(|e| format!("PDF inspection failed: {e}"))?;
        let legacy = output.document.to_legacy_view();

        let doi_re = Regex::new(r"(?i)\b(10\.\d{4,9}/[^\s\]\)>,;]+)").unwrap();
        let head: String = legacy.text.chars().take(6000).collect();
        let doi = doi_re.captures(&head).and_then(|c| {
            c.get(1)
                .map(|m| m.as_str().trim_end_matches('.').to_owned())
        });

        let title = legacy
            .text
            .lines()
            .map(str::trim)
            .find(|line| line.chars().count() >= 12 && line.chars().count() <= 220)
            .map(str::to_owned);

        Ok(PaperIdentity { doi, title })
    })
    .await
    .map_err(|e| format!("Paper identification task failed: {e}"))?
}

#[tauri::command]
pub fn maktab_cache_info() -> Result<CacheInfo, String> {
    let dir = source_cache_dir()?;
    let mut txt_count = 0usize;
    let mut meta_count = 0usize;
    let mut bytes = 0u64;
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            if let Ok(meta) = entry.metadata()
                && meta.is_file()
            {
                bytes += meta.len();
                let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
                if name.ends_with(".txt") {
                    txt_count += 1;
                } else if name.ends_with(".meta.json") {
                    meta_count += 1;
                }
            }
        }
    }
    Ok(CacheInfo {
        count: txt_count.max(meta_count),
        bytes,
    })
}

#[tauri::command]
pub fn maktab_clear_cache() -> Result<ClearCacheResult, String> {
    let dir = source_cache_dir()?;
    let mut cleared_count = 0usize;
    let mut freed_bytes = 0u64;
    if let Ok(entries) = fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if let Ok(meta) = entry.metadata()
                && meta.is_file()
                && fs::remove_file(&path).is_ok()
            {
                cleared_count += 1;
                freed_bytes += meta.len();
            }
        }
    }
    Ok(ClearCacheResult {
        cleared_count,
        freed_bytes,
    })
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LoadedSourceArtifactPayload {
    pub status: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub actual_sha256: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
}

fn is_sha256_hex(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_registered_artifact_path(expected_sha256: &str, file_path: &str) -> bool {
    let Ok(cache_dir) = source_cache_dir() else {
        return false;
    };
    let meta_path = cache_dir.join(format!("{expected_sha256}.meta.json"));
    let Ok(raw) = fs::read_to_string(&meta_path) else {
        return false;
    };
    let Ok(cached) = serde_json::from_str::<SourceArtifact>(&raw) else {
        return false;
    };
    crate::state::canonicalize_path(&cached.path) == crate::state::canonicalize_path(file_path)
}

#[tauri::command]
pub async fn maktab_load_source_artifact(
    state: State<'_, AppState>,
    file_path: String,
    expected_sha256: String,
) -> Result<LoadedSourceArtifactPayload, String> {
    let expected = expected_sha256.trim().to_ascii_lowercase();
    if !is_sha256_hex(&expected) {
        return Err("Invalid source artifact SHA-256".to_owned());
    }
    let trimmed = file_path.trim().to_owned();
    let is_pdf = PathBuf::from(&trimmed)
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"));
    if !is_pdf {
        return Err("Source artifacts must be PDF files".to_owned());
    }
    let session_allowed = state.assert_readable(&trimmed).is_ok();
    let registered_allowed = is_registered_artifact_path(&expected, &trimmed);
    if !session_allowed && !registered_allowed {
        return Err("File read is not allowed for this source artifact path".to_owned());
    }

    tauri::async_runtime::spawn_blocking(move || {
        let path = PathBuf::from(&trimmed);
        if !path.exists() || !path.is_file() {
            return Ok(LoadedSourceArtifactPayload {
                status: "missing".to_owned(),
                actual_sha256: None,
                text: None,
            });
        }
        let bytes = fs::read(&path).map_err(|e| format!("Failed to read source PDF: {e}"))?;
        let actual = sha256_hex(&bytes);
        if actual != expected {
            return Ok(LoadedSourceArtifactPayload {
                status: "changed".to_owned(),
                actual_sha256: Some(actual),
                text: None,
            });
        }
        let text_path = source_cache_dir()?.join(format!("{expected}.txt"));
        let text = if text_path.exists() {
            fs::read_to_string(&text_path)
                .map_err(|e| format!("Failed to read cached artifact text: {e}"))?
        } else {
            let bundle = build_pdf_bundle(&bytes, true, true)?;
            let _ = fs::write(&text_path, bundle.legacy.text.as_bytes());
            bundle.legacy.text
        };
        Ok(LoadedSourceArtifactPayload {
            status: "ready".to_owned(),
            actual_sha256: None,
            text: Some(text),
        })
    })
    .await
    .map_err(|e| format!("Load source artifact task failed: {e}"))?
}

/// Restricts optional EmbeddingGemma-2 server URLs strictly to loopback HTTP (`127.0.0.1` / `localhost`).
pub fn validate_local_embed_url(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    let parsed = Url::parse(trimmed).map_err(|_| "Invalid local embed URL".to_owned())?;
    if parsed.scheme() != "http" {
        return Err("Local embed URL must use http://".to_owned());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Authenticated embed URLs are not allowed".to_owned());
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| "Local embed URL is missing host".to_owned())?
        .to_ascii_lowercase();
    if host != "127.0.0.1" && host != "localhost" {
        return Err("Local embed URL must target 127.0.0.1 or localhost".to_owned());
    }
    let port = parsed
        .port()
        .ok_or_else(|| "Local embed URL must specify an explicit port".to_owned())?;
    Ok(format!("http://{host}:{port}"))
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HeadingClassificationBundle {
    pub ir: DocumentIr,
    pub report: HeadingClassificationReport,
    pub body_text: String,
    pub citation_utf16_spans: Vec<(usize, usize)>,
    pub outline: Vec<IrOutlineItem>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CrossScriptBundle {
    pub ir: DocumentIr,
    pub report: CrossScriptReport,
}

#[tauri::command]
pub async fn maktab_classify_headings(
    embed_url: String,
    mut ir: DocumentIr,
) -> Result<HeadingClassificationBundle, String> {
    let safe_url = validate_local_embed_url(&embed_url)?;
    tauri::async_runtime::spawn_blocking(move || {
        let embedder = LlamaServerEmbedder::new(&safe_url)
            .map_err(|e| format!("Embedder init failed: {e}"))?;
        let report = classify_document_headings(&mut ir, &embedder)
            .map_err(|e| format!("Heading classification failed: {e}"))?;
        if report.reference_headers > 0 || report.cv_appendices > 0 || report.glossary_decoys > 0 {
            analyze_document(&mut ir);
        }
        let bundle = build_bundle_from_ir(ir);
        Ok(HeadingClassificationBundle {
            ir: bundle.ir,
            report,
            body_text: bundle.body_text,
            citation_utf16_spans: bundle.citation_utf16_spans,
            outline: bundle.outline,
        })
    })
    .await
    .map_err(|e| format!("Heading classification task failed: {e}"))?
}

#[tauri::command]
pub async fn maktab_resolve_cross_script(
    embed_url: String,
    mut ir: DocumentIr,
) -> Result<CrossScriptBundle, String> {
    let safe_url = validate_local_embed_url(&embed_url)?;
    tauri::async_runtime::spawn_blocking(move || {
        let embedder = LlamaServerEmbedder::new(&safe_url)
            .map_err(|e| format!("Embedder init failed: {e}"))?;
        let report = resolve_unmatched_cross_script(&mut ir, &embedder, &CrossScriptOptions::default())
            .map_err(|e| format!("Cross-script resolution failed: {e}"))?;
        Ok(CrossScriptBundle { ir, report })
    })
    .await
    .map_err(|e| format!("Cross-script resolution task failed: {e}"))?
}

#[tauri::command]
pub async fn maktab_embed_ping(embed_url: String) -> Result<bool, String> {
    let safe_url = validate_local_embed_url(&embed_url)?;
    tauri::async_runtime::spawn_blocking(move || {
        let embedder = LlamaServerEmbedder::new(&safe_url)
            .map_err(|e| format!("Embedder init failed: {e}"))?;
        let vec = embedder
            .embed_one(PromptKind::SearchQuery, "ok", DEFAULT_MRL_DIM)
            .map_err(|e| format!("Embedder ping failed: {e}"))?;
        Ok(!vec.is_empty())
    })
    .await
    .map_err(|e| format!("Embedder ping task failed: {e}"))?
}

fn chunk_plain_source_text(
    source_text: &str,
    page_boundaries: Option<&[SourcePageBoundary]>,
    max_chunk_chars: usize,
) -> Vec<SourceChunk> {
    let limit = max_chunk_chars.max(128);
    let mut chunks = Vec::new();
    let mut cursor = 0usize;
    let total_chars = source_text.chars().count();
    let chars: Vec<char> = source_text.chars().collect();
    let overlap = (limit / 6).min(120);

    let page_for_offset = |off: usize| -> Option<u32> {
        let bounds = page_boundaries?;
        for b in bounds {
            if off >= b.start && off < b.end {
                return Some(b.page);
            }
        }
        bounds.last().map(|b| b.page)
    };

    while cursor < total_chars {
        let raw_end = (cursor + limit).min(total_chars);
        let mut end = raw_end;
        if end < total_chars {
            // Prefer breaking on a newline or whitespace near the window end.
            let lookback = (end - cursor).min(160);
            if let Some(rel) = chars[end - lookback..end]
                .iter()
                .rposition(|c| *c == '\n' || c.is_whitespace())
            {
                let candidate = end - lookback + rel;
                if candidate > cursor + limit / 3 {
                    end = candidate;
                }
            }
        }
        let text: String = chars[cursor..end].iter().collect();
        let trimmed = text.trim();
        if !trimmed.is_empty() {
            let idx = chunks.len();
            chunks.push(SourceChunk {
                chunk_index: idx,
                heading_title: None,
                page_start: page_for_offset(cursor),
                page_end: page_for_offset(end.saturating_sub(1)),
                block_ids: vec![idx],
                char_start: cursor,
                char_end: end,
                text: trimmed.to_owned(),
            });
        }
        if end >= total_chars {
            break;
        }
        cursor = end.saturating_sub(overlap).max(cursor + 1);
    }
    chunks
}

#[tauri::command]
pub async fn maktab_retrieve_for_source(
    state: State<'_, AppState>,
    embed_url: String,
    source_hash: String,
    source_text: String,
    page_boundaries: Option<Vec<SourcePageBoundary>>,
    query: String,
    max_excerpt_chars: Option<usize>,
) -> Result<GroundingExcerptResult, String> {
    let safe_url = validate_local_embed_url(&embed_url)?;
    let cache_key = format!("{safe_url}|{source_hash}");
    let cached_index = state
        .embed_index_cache
        .lock()
        .ok()
        .and_then(|map| map.get(&cache_key).cloned());

    let (index, newly_built) = if let Some(idx) = cached_index {
        (idx, false)
    } else {
        let built = tauri::async_runtime::spawn_blocking({
            let safe_url = safe_url.clone();
            let source_hash = source_hash.clone();
            move || {
                let embedder = LlamaServerEmbedder::new(&safe_url)
                    .map_err(|e| format!("Embedder init failed: {e}"))?;
                let chunks = chunk_plain_source_text(
                    &source_text,
                    page_boundaries.as_deref(),
                    DEFAULT_SOURCE_CHUNK_CHARS,
                );
                if chunks.is_empty() {
                    return Ok(None);
                }
                let idx = build_chunk_index_from_chunks(
                    &source_hash,
                    chunks,
                    &embedder,
                    DEFAULT_MRL_DIM,
                )
                .map_err(|e| format!("Chunk index build failed: {e}"))?;
                Ok::<_, String>(Some(idx))
            }
        })
        .await
        .map_err(|e| format!("Chunk index task failed: {e}"))??;
        let Some(idx) = built else {
            return Ok(GroundingExcerptResult {
                excerpt: String::new(),
                page_hint: None,
                ranked_hits: Vec::new(),
            });
        };
        (idx, true)
    };

    if newly_built && let Ok(mut map) = state.embed_index_cache.lock() {
        if map.len() >= MAX_EMBED_CACHE_ENTRIES {
            map.clear();
        }
        map.insert(cache_key, index.clone());
    }

    tauri::async_runtime::spawn_blocking(move || {
        let embedder = LlamaServerEmbedder::new(&safe_url)
            .map_err(|e| format!("Embedder init failed: {e}"))?;
        let opts = RetrieveOptions {
            max_excerpt_chars: max_excerpt_chars.unwrap_or(4200),
            ..RetrieveOptions::default()
        };
        retrieve_excerpts(&index, &query, &embedder, &opts)
            .map_err(|e| format!("Excerpt retrieval failed: {e}"))
    })
    .await
    .map_err(|e| format!("Excerpt retrieval task failed: {e}"))?
}

#[tauri::command]
pub async fn maktab_retrieve_excerpts(
    embed_url: String,
    chunks: Vec<SourceChunk>,
    query: String,
    max_excerpt_chars: Option<usize>,
) -> Result<GroundingExcerptResult, String> {
    let safe_url = validate_local_embed_url(&embed_url)?;
    tauri::async_runtime::spawn_blocking(move || {
        let embedder = LlamaServerEmbedder::new(&safe_url)
            .map_err(|e| format!("Embedder init failed: {e}"))?;
        let index = build_chunk_index_from_chunks("adhoc", chunks, &embedder, DEFAULT_MRL_DIM)
            .map_err(|e| format!("Chunk index build failed: {e}"))?;
        let opts = RetrieveOptions {
            max_excerpt_chars: max_excerpt_chars.unwrap_or(4200),
            ..RetrieveOptions::default()
        };
        retrieve_excerpts(&index, &query, &embedder, &opts)
            .map_err(|e| format!("Excerpt retrieval failed: {e}"))
    })
    .await
    .map_err(|e| format!("Excerpt retrieval task failed: {e}"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_embed_url_allows_only_loopback_http() {
        assert_eq!(
            validate_local_embed_url("http://127.0.0.1:8090").unwrap(),
            "http://127.0.0.1:8090"
        );
        assert_eq!(
            validate_local_embed_url("http://localhost:8090/v1/embeddings").unwrap(),
            "http://localhost:8090"
        );
        assert!(validate_local_embed_url("https://127.0.0.1:8090").is_err());
        assert!(validate_local_embed_url("http://192.168.1.5:8090").is_err());
        assert!(validate_local_embed_url("http://example.com:8090").is_err());
        assert!(validate_local_embed_url("http://127.0.0.1").is_err());
        assert!(validate_local_embed_url("http://user:pass@127.0.0.1:8090").is_err());
    }

    #[test]
    fn analyze_text_emits_exact_utf16_spans_and_outline_for_arabic_and_english() {
        let sample = "# المقدمة\n\nتشير الدراسات الحديثة إلى أثر العلاج [1] في تحسين النتائج.\n\n## المراجع\n\n[1] أحمد، محمد (2022). دراسة سريرية. مجلة الطب، 10(2)، 15-25.";
        let bundle = build_bundle_from_ir(build_text_ir(sample));
        assert!(!bundle.ir.reference_sections.is_empty(), "should detect Arabic references");
        assert!(!bundle.ir.citations.is_empty(), "should detect [1] citation");
        assert_eq!(bundle.citation_utf16_spans.len(), bundle.ir.citations.len());

        let body_u16: Vec<u16> = bundle.body_text.encode_utf16().collect();
        for (cit, (start, end)) in bundle.ir.citations.iter().zip(bundle.citation_utf16_spans.iter()) {
            assert!(*end > *start && *end <= body_u16.len());
            let sliced = String::from_utf16(&body_u16[*start..*end]).expect("valid utf16 slice");
            assert_eq!(sliced, cit.raw);
        }

        let legacy_u16: Vec<u16> = bundle.legacy.text.encode_utf16().collect();
        assert!(!bundle.outline.is_empty(), "should produce outline items");
        let first = &bundle.outline[0];
        let sliced_heading =
            String::from_utf16(&legacy_u16[first.utf16_offset..first.utf16_offset + first.utf16_length])
                .expect("valid utf16 heading");
        assert_eq!(sliced_heading, first.label);
    }
}
