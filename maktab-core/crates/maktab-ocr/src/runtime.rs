//! Dynamic ONNX Runtime discovery and process-global `ort::Environment` management.
//!
//! Uses `ort`'s `load-dynamic` + `api-20` features so `maktab-ocr` never downloads giant
//! prebuilt binaries at build time and works seamlessly with ORT 1.20–1.29+ DLLs.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use ort::environment::Environment;
use ort::logging::LogLevel;
use ort::session::Session;
use ort::session::builder::GraphOptimizationLevel;

use crate::manifest::OcrError;

#[derive(Clone)]
struct GlobalOrtState {
    env: Environment,
    dylib_path: PathBuf,
}

static GLOBAL_ORT: OnceLock<GlobalOrtState> = OnceLock::new();

#[cfg(target_os = "windows")]
const ORT_LIB_NAME: &str = "onnxruntime.dll";
#[cfg(target_os = "macos")]
const ORT_LIB_NAME: &str = "libonnxruntime.dylib";
#[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
const ORT_LIB_NAME: &str = "libonnxruntime.so";

/// Locates the ONNX Runtime shared library across standard environment, model-dir,
/// Nassila/LiteParse AppData, and dev workspace locations.
#[must_use]
pub fn find_ort_dylib(model_dir: Option<&Path>) -> Option<PathBuf> {
    // 1. Explicit ORT_DYLIB_PATH override.
    if let Ok(raw) = std::env::var("ORT_DYLIB_PATH") {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            let p = PathBuf::from(trimmed);
            if p.is_file() {
                return Some(p);
            }
        }
    }

    let mut candidates: Vec<PathBuf> = Vec::new();

    // 2. Model directory (direct or `runtime/` subdirectory).
    if let Some(dir) = model_dir {
        candidates.push(dir.join(ORT_LIB_NAME));
        candidates.push(dir.join("runtime").join(ORT_LIB_NAME));
    }

    // 3. Adjacent to the current executable.
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        candidates.push(parent.join(ORT_LIB_NAME));
        candidates.push(parent.join("runtime").join(ORT_LIB_NAME));
    }

    // 4. Local AppData locations (Nassila desktop & LiteParse / OCRia runtime).
    #[cfg(target_os = "windows")]
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let base = PathBuf::from(local_app_data);
        candidates.push(base.join("nassila").join(ORT_LIB_NAME));
        candidates.push(base.join("nassila").join("runtime").join(ORT_LIB_NAME));
        candidates.push(
            base.join("liteparse")
                .join("models")
                .join("ocria-nano")
                .join("runtime")
                .join(ORT_LIB_NAME),
        );
    }

    // 5. Older ORT 1.20 fallback in LiteParse runtime if newer 1.29 wasn't found.
    #[cfg(target_os = "windows")]
    if let Ok(local_app_data) = std::env::var("LOCALAPPDATA") {
        let base = PathBuf::from(local_app_data);
        candidates.push(
            base.join("liteparse")
                .join("models")
                .join("ocria-nano")
                .join("runtime")
                .join("win-x64")
                .join("native")
                .join(ORT_LIB_NAME),
        );
    }

    candidates.into_iter().find(|p| p.is_file())
}

/// Initializes (or retrieves) the process-global ONNX Runtime [`Environment`].
///
/// Safe to call repeatedly across multiple [`crate::OcrEngine::load`] invocations in the
/// same process because `ort 2.0` permits only one active `Environment` per process.
pub fn init_runtime(model_dir: Option<&Path>) -> Result<(Environment, PathBuf), OcrError> {
    if let Some(state) = GLOBAL_ORT.get() {
        return Ok((state.env.clone(), state.dylib_path.clone()));
    }

    let dylib_path = find_ort_dylib(model_dir).ok_or(OcrError::RuntimeNotFound)?;

    let builder = ort::init_from(&dylib_path)
        .map_err(|e| OcrError::Ort(format!("failed to load {}: {e}", dylib_path.display())))?;
    let env = builder
        .with_name("maktab-ocr")
        .with_telemetry(false)
        .build()
        .map_err(|e| OcrError::Ort(format!("failed to create ORT environment: {e}")))?;
    // Suppress harmless unused-initializer warnings printed by exported PaddleOCR/RT-DETR graphs.
    env.set_log_level(LogLevel::Error);

    let state = GlobalOrtState {
        env: env.clone(),
        dylib_path: dylib_path.clone(),
    };
    let _ = GLOBAL_ORT.set(state);
    Ok((env, dylib_path))
}

/// Builds a CPU ONNX [`Session`] for `model_path` with the requested intra-op thread count.
pub fn build_session(
    env: &Environment,
    model_path: &Path,
    threads: usize,
) -> Result<Session, OcrError> {
    let intra = threads.max(1);
    let mut builder = Session::builder(env)
        .map_err(|e| OcrError::Ort(format!("Session::builder failed: {e}")))?
        .with_optimization_level(GraphOptimizationLevel::Level3)
        .unwrap_or_else(|e| e.recover())
        .with_intra_threads(intra)
        .unwrap_or_else(|e| e.recover())
        .with_inter_threads(1)
        .unwrap_or_else(|e| e.recover());

    builder.commit_from_file(model_path).map_err(|e| {
        OcrError::Ort(format!(
            "failed to load ONNX model {}: {e}",
            model_path.display()
        ))
    })
}

/// Returns the first input tensor name, or `default` if metadata is unavailable.
pub fn first_input_name(session: &Session, default: &str) -> String {
    session
        .inputs()
        .first()
        .map(|o| o.name().to_owned())
        .unwrap_or_else(|| default.to_owned())
}

/// Reads a required custom ONNX metadata string key.
pub fn required_meta(
    session: &Session,
    model_path: &Path,
    label: &str,
    key: &str,
) -> Result<String, OcrError> {
    let meta = session
        .metadata()
        .map_err(|e| OcrError::Ort(format!("{label} metadata lookup failed: {e}")))?;
    meta.custom(key).ok_or_else(|| OcrError::InvalidMetadata {
        model: model_path.display().to_string(),
        key: key.to_owned(),
        reason: "missing custom metadata key".to_owned(),
    })
}

/// Reads and JSON-deserializes a required custom ONNX metadata key.
pub fn required_json_meta<T: serde::de::DeserializeOwned>(
    session: &Session,
    model_path: &Path,
    label: &str,
    key: &str,
) -> Result<T, OcrError> {
    let raw = required_meta(session, model_path, label, key)?;
    serde_json::from_str(&raw).map_err(|e| OcrError::InvalidMetadata {
        model: model_path.display().to_string(),
        key: key.to_owned(),
        reason: e.to_string(),
    })
}
