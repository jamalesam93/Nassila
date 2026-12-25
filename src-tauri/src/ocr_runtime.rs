use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

use futures_util::StreamExt;
use maktab_cite::analyze_document;
use maktab_ir::{BlockIr, DocumentIr, PageRoute};
use maktab_ocr::{
    OcrEngine, OcrMode, OcrPageOutput, OcrScriptHint, REL_ARABIC_INT8_MODEL, REL_ENGLISH_MODEL,
    REL_LAYOUT_MODEL, REL_LINES_MODEL, REL_TABLES_MODEL, find_ort_dylib, inspect_model_dir,
};
use maktab_pdf::{HayroRasterizer, PdfOptions, PdfRasterizer, extract_pdf_bytes};
use reqwest::redirect::Policy;
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::state::ensure_subdir;

const WARAQA_PRIMARY_BASE: &str = "https://huggingface.co/ieasybooks-org/waraqa/resolve/main";
const WARAQA_FALLBACK_BASE: &str = "https://huggingface.co/iw4p/ketab-ocr/resolve/main";
#[cfg(target_os = "windows")]
const ORT_WIN_X64_ZIP_URL: &str =
    "https://github.com/microsoft/onnxruntime/releases/download/v1.20.1/onnxruntime-win-x64-1.20.1.zip";
const DEFAULT_OCR_DPI: u32 = 200;

pub const OCR_PROGRESS_EVENT: &str = "maktab:ocr-download-progress";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrStatusPayload {
    pub model_dir: String,
    pub ort_ready: bool,
    pub ort_path: Option<String>,
    pub base_ready: bool,
    pub base_total_bytes: u64,
    pub layout_ready: bool,
    pub layout_total_bytes: u64,
    pub effective_auto_mode: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OcrDownloadProgressPayload {
    pub pack: String,
    pub file: String,
    pub completed: usize,
    pub total: usize,
    pub bytes_downloaded: u64,
    pub total_bytes: Option<u64>,
}

pub fn resolve_ocr_model_dir() -> Result<PathBuf, String> {
    if let Ok(raw) = std::env::var("MAKTAB_OCR_MODELS_DIR") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            fs::create_dir_all(&p)
                .map_err(|e| format!("Failed to create OCR model dir {}: {e}", p.display()))?;
            return Ok(p);
        }
    }
    ensure_subdir("waraqa-ocr")
}

fn format_mode(mode: OcrMode) -> String {
    match mode {
        OcrMode::Auto => "auto",
        OcrMode::Base => "base",
        OcrMode::Full => "full",
    }
    .to_owned()
}

fn build_status(dir: &std::path::Path) -> OcrStatusPayload {
    let status = inspect_model_dir(dir);
    let ort = find_ort_dylib(Some(dir));
    OcrStatusPayload {
        model_dir: dir.to_string_lossy().into_owned(),
        ort_ready: ort.is_some(),
        ort_path: ort.map(|p| p.to_string_lossy().into_owned()),
        base_ready: status.base_ready,
        base_total_bytes: status.base_total_bytes,
        layout_ready: status.layout_pack_ready,
        layout_total_bytes: status.layout_total_bytes,
        effective_auto_mode: status.effective_auto_mode.map(format_mode),
    }
}

#[tauri::command]
pub fn maktab_ocr_status() -> Result<OcrStatusPayload, String> {
    let dir = resolve_ocr_model_dir()?;
    Ok(build_status(&dir))
}

#[tauri::command]
pub async fn maktab_ocr_download_pack(
    app: AppHandle,
    pack: String,
) -> Result<OcrStatusPayload, String> {
    let rel_files: Vec<&'static str> = match pack.trim() {
        "base" => vec![REL_LINES_MODEL, REL_ARABIC_INT8_MODEL, REL_ENGLISH_MODEL],
        "layout" => vec![REL_LAYOUT_MODEL, REL_TABLES_MODEL],
        other => return Err(format!("Unknown OCR pack: {other}")),
    };

    let dir = resolve_ocr_model_dir()?;
    let client = reqwest::Client::builder()
        .redirect(Policy::limited(8))
        .timeout(Duration::from_secs(600))
        .connect_timeout(Duration::from_secs(20))
        .user_agent(format!("Nassila/{}", env!("CARGO_PKG_VERSION")))
        .build()
        .map_err(|e| format!("Failed to initialize download client: {e}"))?;

    let needs_ort = pack.trim() == "base" && cfg!(target_os = "windows") && find_ort_dylib(Some(&dir)).is_none();
    let total = rel_files.len() + usize::from(needs_ort);
    for (idx, rel) in rel_files.iter().enumerate() {
        let dest = dir.join(rel);
        if dest.is_file() {
            let _ = app.emit(
                OCR_PROGRESS_EVENT,
                OcrDownloadProgressPayload {
                    pack: pack.clone(),
                    file: (*rel).to_owned(),
                    completed: idx + 1,
                    total,
                    bytes_downloaded: 0,
                    total_bytes: None,
                },
            );
            continue;
        }
        if let Some(parent) = dest.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("Failed to create model subdirectory: {e}"))?;
        }

        let primary_url = format!("{WARAQA_PRIMARY_BASE}/{rel}");
        let resp = match client.get(&primary_url).send().await {
            Ok(r) if r.status().as_u16() == 404 => {
                let fallback_url = format!("{WARAQA_FALLBACK_BASE}/{rel}");
                client
                    .get(&fallback_url)
                    .send()
                    .await
                    .map_err(|e| format!("Failed to download {rel}: {e}"))?
            }
            Ok(r) => r,
            Err(e) => return Err(format!("Failed to download {rel}: {e}")),
        };

        if !resp.status().is_success() {
            return Err(format!("Download failed for {rel}: HTTP {}", resp.status()));
        }

        let total_bytes = resp.content_length();
        let part_path = dest.with_extension("onnx.part");
        let mut out_file = File::create(&part_path)
            .map_err(|e| format!("Failed to create temp file for {rel}: {e}"))?;

        let mut downloaded = 0u64;
        let mut last_emit = 0u64;
        let mut stream = resp.bytes_stream();
        while let Some(chunk_res) = stream.next().await {
            let chunk = chunk_res.map_err(|e| format!("Stream error downloading {rel}: {e}"))?;
            out_file
                .write_all(&chunk)
                .map_err(|e| format!("Disk write error for {rel}: {e}"))?;
            downloaded += chunk.len() as u64;
            if downloaded - last_emit >= 256 * 1024 || total_bytes == Some(downloaded) {
                last_emit = downloaded;
                let _ = app.emit(
                    OCR_PROGRESS_EVENT,
                    OcrDownloadProgressPayload {
                        pack: pack.clone(),
                        file: (*rel).to_owned(),
                        completed: idx,
                        total,
                        bytes_downloaded: downloaded,
                        total_bytes,
                    },
                );
            }
        }
        out_file
            .flush()
            .map_err(|e| format!("Failed to flush {rel}: {e}"))?;
        drop(out_file);

        fs::rename(&part_path, &dest)
            .map_err(|e| format!("Failed to finalize {rel}: {e}"))?;

        let _ = app.emit(
            OCR_PROGRESS_EVENT,
            OcrDownloadProgressPayload {
                pack: pack.clone(),
                file: (*rel).to_owned(),
                completed: idx + 1,
                total,
                bytes_downloaded: downloaded,
                total_bytes: Some(downloaded),
            },
        );
    }

    #[cfg(target_os = "windows")]
    if needs_ort {
        download_and_extract_ort_dll(&app, &client, &dir, &pack, rel_files.len(), total).await?;
    }

    Ok(build_status(&dir))
}

#[cfg(target_os = "windows")]
async fn download_and_extract_ort_dll(
    app: &AppHandle,
    client: &reqwest::Client,
    dir: &Path,
    pack: &str,
    completed_before: usize,
    total: usize,
) -> Result<(), String> {
    let runtime_dir = dir.join("runtime");
    fs::create_dir_all(&runtime_dir)
        .map_err(|e| format!("Failed to create OCR runtime directory: {e}"))?;

    let dest_dll = runtime_dir.join("onnxruntime.dll");
    let zip_part = runtime_dir.join("onnxruntime-win-x64.zip.part");

    let resp = client
        .get(ORT_WIN_X64_ZIP_URL)
        .send()
        .await
        .map_err(|e| format!("Failed to download ONNX Runtime: {e}"))?;

    if !resp.status().is_success() {
        return Err(format!(
            "Download failed for onnxruntime.dll: HTTP {}",
            resp.status()
        ));
    }

    let total_bytes = resp.content_length();
    let mut out_zip = File::create(&zip_part)
        .map_err(|e| format!("Failed to create temp ONNX Runtime archive: {e}"))?;

    let mut downloaded = 0u64;
    let mut last_emit = 0u64;
    let mut stream = resp.bytes_stream();
    while let Some(chunk_res) = stream.next().await {
        let chunk = chunk_res.map_err(|e| format!("Stream error downloading ONNX Runtime: {e}"))?;
        out_zip
            .write_all(&chunk)
            .map_err(|e| format!("Disk write error for ONNX Runtime archive: {e}"))?;
        downloaded += chunk.len() as u64;
        if downloaded - last_emit >= 512 * 1024 || total_bytes == Some(downloaded) {
            last_emit = downloaded;
            let _ = app.emit(
                OCR_PROGRESS_EVENT,
                OcrDownloadProgressPayload {
                    pack: pack.to_owned(),
                    file: "runtime/onnxruntime.dll".to_owned(),
                    completed: completed_before,
                    total,
                    bytes_downloaded: downloaded,
                    total_bytes,
                },
            );
        }
    }
    out_zip
        .flush()
        .map_err(|e| format!("Failed to flush ONNX Runtime archive: {e}"))?;
    drop(out_zip);

    let extract_res = (|| -> Result<(), String> {
        let archive_file = File::open(&zip_part)
            .map_err(|e| format!("Failed to open ONNX Runtime archive: {e}"))?;
        let mut archive = zip::ZipArchive::new(archive_file)
            .map_err(|e| format!("Invalid ONNX Runtime zip archive: {e}"))?;

        let mut target_idx = None;
        for i in 0..archive.len() {
            let entry = archive
                .by_index(i)
                .map_err(|e| format!("Failed to inspect ONNX Runtime archive: {e}"))?;
            let name = entry
                .name()
                .map_err(|e| format!("Failed to read zip entry name: {e}"))?;
            let normalized = name.replace('\\', "/");
            if normalized.ends_with("/lib/onnxruntime.dll") || normalized == "lib/onnxruntime.dll" {
                target_idx = Some(i);
                break;
            }
        }
        let idx = target_idx
            .ok_or_else(|| "onnxruntime.dll was not found inside the downloaded archive".to_owned())?;
        let mut entry = archive
            .by_index(idx)
            .map_err(|e| format!("Failed to read onnxruntime.dll from archive: {e}"))?;

        let dll_part = runtime_dir.join("onnxruntime.dll.part");
        let mut dll_file = File::create(&dll_part)
            .map_err(|e| format!("Failed to create temp onnxruntime.dll: {e}"))?;
        io::copy(&mut entry, &mut dll_file)
            .map_err(|e| format!("Failed to extract onnxruntime.dll: {e}"))?;
        dll_file
            .flush()
            .map_err(|e| format!("Failed to flush onnxruntime.dll: {e}"))?;
        drop(dll_file);

        fs::rename(&dll_part, &dest_dll)
            .map_err(|e| format!("Failed to finalize onnxruntime.dll: {e}"))?;
        Ok(())
    })();

    let _ = fs::remove_file(&zip_part);
    extract_res?;

    let _ = app.emit(
        OCR_PROGRESS_EVENT,
        OcrDownloadProgressPayload {
            pack: pack.to_owned(),
            file: "runtime/onnxruntime.dll".to_owned(),
            completed: completed_before + 1,
            total,
            bytes_downloaded: downloaded,
            total_bytes: Some(downloaded),
        },
    );
    Ok(())
}

#[tauri::command]
pub fn maktab_ocr_remove_layout_pack() -> Result<OcrStatusPayload, String> {
    let dir = resolve_ocr_model_dir()?;
    for rel in [REL_LAYOUT_MODEL, REL_TABLES_MODEL] {
        let p = dir.join(rel);
        if p.exists() {
            let _ = fs::remove_file(&p);
        }
        let part = p.with_extension("onnx.part");
        if part.exists() {
            let _ = fs::remove_file(&part);
        }
    }
    Ok(build_status(&dir))
}

fn script_hint_from_route_reasons(reasons: &[String]) -> OcrScriptHint {
    for reason in reasons {
        match reason.as_str() {
            "script:latin_only" => return OcrScriptHint::LatinOnly,
            "script:arabic_or_mixed" => return OcrScriptHint::ArabicOrMixed,
            "script:unknown" => return OcrScriptHint::Unknown,
            _ => {}
        }
    }
    OcrScriptHint::Unknown
}

fn merge_ocr_pages_into_document(
    doc: &mut DocumentIr,
    mut ocr_results: BTreeMap<u32, OcrPageOutput>,
) {
    let mut existing_by_page: HashMap<u32, Vec<BlockIr>> = HashMap::new();
    let mut orphan_blocks: Vec<BlockIr> = Vec::new();
    let known_pages: HashMap<u32, ()> = doc.pages.iter().map(|p| (p.page, ())).collect();

    for block in std::mem::take(&mut doc.blocks) {
        if let Some(p) = block.page
            && known_pages.contains_key(&p)
        {
            existing_by_page.entry(p).or_default().push(block);
        } else {
            orphan_blocks.push(block);
        }
    }

    let mut merged_blocks: Vec<BlockIr> = Vec::new();
    let mut next_block_id = 0usize;

    for page in &mut doc.pages {
        if let Some(ocr_out) = ocr_results.remove(&page.page) {
            let mut block_ids = Vec::with_capacity(ocr_out.blocks.len());
            let mut conf_sum = 0.0_f32;
            let mut conf_count = 0usize;

            for mut block in ocr_out.blocks {
                if let Some(c) = block.confidence {
                    conf_sum += c;
                    conf_count += 1;
                }
                block.id = next_block_id;
                block.page = Some(page.page);
                block_ids.push(next_block_id);
                next_block_id += 1;
                merged_blocks.push(block);
            }

            page.route = PageRoute::OcrCompleted;
            page.block_ids = block_ids;
            page.confidence = if conf_count > 0 {
                Some((conf_sum / conf_count as f32).clamp(0.0, 1.0))
            } else {
                Some(1.0)
            };
        } else if let Some(digital_blocks) = existing_by_page.remove(&page.page) {
            let mut block_ids = Vec::with_capacity(digital_blocks.len());
            for mut block in digital_blocks {
                block.id = next_block_id;
                block_ids.push(next_block_id);
                next_block_id += 1;
                merged_blocks.push(block);
            }
            page.block_ids = block_ids;
        }
    }

    for mut block in orphan_blocks {
        block.id = next_block_id;
        next_block_id += 1;
        merged_blocks.push(block);
    }

    doc.blocks = merged_blocks;
    doc.recompute_language_profile();
}

/// Runs hybrid `maktab-pdf -> hayro -> maktab-ocr -> maktab-cite` on PDF bytes.
/// OCR runs only on pages flagged `RouteToOcr`, and only when enabled and the Base pack + ORT DLL exist.
pub fn extract_pdf_hybrid_bytes(
    bytes: &[u8],
    ocr_enabled: bool,
    use_layout_pack: bool,
) -> Result<DocumentIr, String> {
    let output = extract_pdf_bytes(
        bytes,
        &PdfOptions {
            ocr_dpi: DEFAULT_OCR_DPI,
            rasterize_failed_pages: false,
        },
    )
    .map_err(|e| format!("PDF extraction failed: {e}"))?;
    let mut doc = output.document;

    let failed_pages: Vec<u32> = doc
        .pages
        .iter()
        .filter(|p| matches!(p.route, PageRoute::RouteToOcr { .. }))
        .map(|p| p.page)
        .collect();

    if ocr_enabled
        && !failed_pages.is_empty()
        && let Ok(dir) = resolve_ocr_model_dir()
        && inspect_model_dir(&dir).base_ready
        && find_ort_dylib(Some(&dir)).is_some()
    {
        let page_hints: HashMap<u32, OcrScriptHint> = doc
            .pages
            .iter()
            .filter_map(|p| match &p.route {
                PageRoute::RouteToOcr { reasons } => {
                    Some((p.page, script_hint_from_route_reasons(reasons)))
                }
                _ => None,
            })
            .collect();

        if let Ok(rasters) =
            HayroRasterizer::new().rasterize_pages(bytes, &failed_pages, DEFAULT_OCR_DPI)
        {
            let mode = if use_layout_pack {
                OcrMode::Auto
            } else {
                OcrMode::Base
            };
            let threads = std::thread::available_parallelism()
                .map(|n| n.get().clamp(2, 6))
                .unwrap_or(4);

            if let Ok(engine) = OcrEngine::load(&dir, mode, threads) {
                let mut ocr_results = BTreeMap::new();
                for rp in &rasters {
                    let hint = page_hints
                        .get(&rp.page)
                        .copied()
                        .unwrap_or(OcrScriptHint::Unknown);
                    if let Ok(page_out) = engine.recognize_png_bytes(&rp.png_bytes, rp.page, hint) {
                        ocr_results.insert(rp.page, page_out);
                    }
                }
                if !ocr_results.is_empty() {
                    merge_ocr_pages_into_document(&mut doc, ocr_results);
                }
            }
        }
    }

    analyze_document(&mut doc);
    Ok(doc)
}
