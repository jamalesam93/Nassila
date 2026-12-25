//! Model pack manifest, mode resolution, and error types for `maktab-ocr`.
//!
//! Separates the lightweight required **Base pack** (~25.8 MB: `book/lines.onnx`,
//! `models/v1-int8.onnx`, `book/english.onnx`) from the optional on-demand
//! **Layout+Tables pack** (+171 MB: `book/layout.onnx`, `book/tables.onnx`).

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Relative path of the required DBNet text-line detector (`PP-OCRv5` mobile, Apache-2.0).
pub const REL_LINES_MODEL: &str = "book/lines.onnx";
/// Preferred quantized Arabic line recognizer (`v1-int8.onnx`, ~13.8 MB, Apache-2.0).
pub const REL_ARABIC_INT8_MODEL: &str = "models/v1-int8.onnx";
/// Fallback FP32 Arabic line recognizer (`v1.onnx`, ~23.1 MB, Apache-2.0) when `v1-int8.onnx` is absent.
pub const REL_ARABIC_FP32_MODEL: &str = "models/v1.onnx";
/// Required English / numeric fallback line recognizer (`PP-OCRv5` English mobile, Apache-2.0).
pub const REL_ENGLISH_MODEL: &str = "book/english.onnx";
/// Optional RT-DETRv2 20-class layout detector (+163.8 MB, Apache-2.0).
pub const REL_LAYOUT_MODEL: &str = "book/layout.onnx";
/// Optional SLANet+ table structure recognizer (+7.4 MB, Apache-2.0).
pub const REL_TABLES_MODEL: &str = "book/tables.onnx";

/// OCR execution mode controlling whether the optional Layout+Tables pack is loaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OcrMode {
    /// Use [`OcrMode::Full`] when `book/layout.onnx` + `book/tables.onnx` exist on disk,
    /// otherwise gracefully run [`OcrMode::Base`] with zero error.
    #[default]
    Auto,
    /// Load only the ~25.8 MB Base pack (`lines` + `v1-int8` + `english`) with deterministic
    /// reading order and global numeric/currency repair — even if `layout.onnx` is present.
    Base,
    /// Require the optional Layout+Tables pack (`book/layout.onnx` + `book/tables.onnx`) in
    /// addition to the Base pack.
    Full,
}

/// Per-page script routing hint matching `maktab-pdf`'s deterministic page gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OcrScriptHint {
    ArabicOrMixed,
    /// Skip `v1-int8.onnx` completely and route detected lines directly to `english.onnx`.
    LatinOnly,
    #[default]
    Unknown,
}

/// On-disk inspection status of a single ONNX weight file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelFileStatus {
    pub rel_path: String,
    pub path: PathBuf,
    pub exists: bool,
    pub size_bytes: u64,
    pub required: bool,
}

/// Inspection summary of a Waraqa/Maktab model directory separating required Base weights
/// from optional on-demand Layout+Tables weights.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OcrPackStatus {
    pub model_dir: PathBuf,
    pub base_ready: bool,
    pub base_files: Vec<ModelFileStatus>,
    pub base_total_bytes: u64,
    pub layout_pack_ready: bool,
    pub layout_files: Vec<ModelFileStatus>,
    pub layout_total_bytes: u64,
    /// Mode that [`OcrMode::Auto`] will select for this directory (`None` if Base pack is incomplete).
    pub effective_auto_mode: Option<OcrMode>,
}

/// Resolved filesystem paths for loading an [`crate::OcrEngine`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelPaths {
    pub lines: PathBuf,
    pub arabic: PathBuf,
    pub english: PathBuf,
    pub layout: Option<PathBuf>,
    pub tables: Option<PathBuf>,
}

/// Errors raised by `maktab-ocr`.
#[derive(Debug, Error)]
pub enum OcrError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("image decode error: {0}")]
    Image(#[from] image::ImageError),
    #[error("missing required ONNX model `{rel_path}` at {path}")]
    MissingModel { rel_path: String, path: PathBuf },
    #[error("ONNX Runtime dynamic library not found (set ORT_DYLIB_PATH or place onnxruntime.dll in model dir)")]
    RuntimeNotFound,
    #[error("ONNX Runtime error: {0}")]
    Ort(String),
    #[error("invalid ONNX model metadata `{key}` in {model}: {reason}")]
    InvalidMetadata {
        model: String,
        key: String,
        reason: String,
    },
    #[error("invalid input: {0}")]
    InvalidInput(String),
}

fn stat_file(dir: &Path, rel_path: &str, required: bool) -> ModelFileStatus {
    let path = dir.join(rel_path);
    match std::fs::metadata(&path) {
        Ok(meta) if meta.is_file() => ModelFileStatus {
            rel_path: rel_path.to_owned(),
            path,
            exists: true,
            size_bytes: meta.len(),
            required,
        },
        _ => ModelFileStatus {
            rel_path: rel_path.to_owned(),
            path,
            exists: false,
            size_bytes: 0,
            required,
        },
    }
}

/// Inspects `dir` and reports availability & byte sizes for the required Base pack
/// (~25.8 MB) and the optional on-demand Layout+Tables pack (+171 MB).
#[must_use]
pub fn inspect_model_dir(dir: &Path) -> OcrPackStatus {
    let lines = stat_file(dir, REL_LINES_MODEL, true);
    let arabic_int8 = stat_file(dir, REL_ARABIC_INT8_MODEL, true);
    let arabic = if arabic_int8.exists {
        arabic_int8
    } else {
        let fp32 = stat_file(dir, REL_ARABIC_FP32_MODEL, true);
        if fp32.exists { fp32 } else { arabic_int8 }
    };
    let english = stat_file(dir, REL_ENGLISH_MODEL, true);

    let base_files = vec![lines, arabic, english];
    let base_ready = base_files.iter().all(|f| f.exists);
    let base_total_bytes = base_files.iter().map(|f| f.size_bytes).sum();

    let layout = stat_file(dir, REL_LAYOUT_MODEL, false);
    let tables = stat_file(dir, REL_TABLES_MODEL, false);
    let layout_files = vec![layout, tables];
    let layout_pack_ready = layout_files.iter().all(|f| f.exists);
    let layout_total_bytes = layout_files.iter().map(|f| f.size_bytes).sum();

    let effective_auto_mode = if !base_ready {
        None
    } else if layout_pack_ready {
        Some(OcrMode::Full)
    } else {
        Some(OcrMode::Base)
    };

    OcrPackStatus {
        model_dir: dir.to_path_buf(),
        base_ready,
        base_files,
        base_total_bytes,
        layout_pack_ready,
        layout_files,
        layout_total_bytes,
        effective_auto_mode,
    }
}

/// Resolves exact model paths and the concrete active [`OcrMode`] (`Base` or `Full`) for `dir`.
pub fn resolve_model_paths(dir: &Path, mode: OcrMode) -> Result<(ModelPaths, OcrMode), OcrError> {
    let status = inspect_model_dir(dir);
    for f in &status.base_files {
        if !f.exists {
            return Err(OcrError::MissingModel {
                rel_path: f.rel_path.clone(),
                path: f.path.clone(),
            });
        }
    }

    let active_mode = match mode {
        OcrMode::Base => OcrMode::Base,
        OcrMode::Auto => {
            if status.layout_pack_ready {
                OcrMode::Full
            } else {
                OcrMode::Base
            }
        }
        OcrMode::Full => {
            for f in &status.layout_files {
                if !f.exists {
                    return Err(OcrError::MissingModel {
                        rel_path: f.rel_path.clone(),
                        path: f.path.clone(),
                    });
                }
            }
            OcrMode::Full
        }
    };

    let (layout, tables) = if active_mode == OcrMode::Full {
        (
            Some(status.layout_files[0].path.clone()),
            Some(status.layout_files[1].path.clone()),
        )
    } else {
        (None, None)
    };

    Ok((
        ModelPaths {
            lines: status.base_files[0].path.clone(),
            arabic: status.base_files[1].path.clone(),
            english: status.base_files[2].path.clone(),
            layout,
            tables,
        },
        active_mode,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_dir(tag: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("clock")
            .as_nanos();
        let base = std::env::var_os("CARGO_TARGET_TMPDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                    .join("..")
                    .join("..")
                    .join("target")
                    .join("test-tmp")
            });
        let dir = base.join(format!("maktab_ocr_{tag}_{}_{nanos}", std::process::id()));
        fs::create_dir_all(dir.join("book")).expect("create book dir");
        fs::create_dir_all(dir.join("models")).expect("create models dir");
        dir
    }

    #[test]
    fn manifest_distinguishes_base_only_vs_full_pack() {
        let dir = make_temp_dir("manifest");

        // Empty directory -> neither base nor layout ready.
        let empty = inspect_model_dir(&dir);
        assert!(!empty.base_ready);
        assert!(!empty.layout_pack_ready);
        assert_eq!(empty.effective_auto_mode, None);
        assert!(resolve_model_paths(&dir, OcrMode::Auto).is_err());

        // Populate Base pack only.
        fs::write(dir.join(REL_LINES_MODEL), b"lines").unwrap();
        fs::write(dir.join(REL_ARABIC_INT8_MODEL), b"arabic-int8").unwrap();
        fs::write(dir.join(REL_ENGLISH_MODEL), b"english").unwrap();

        let base_only = inspect_model_dir(&dir);
        assert!(base_only.base_ready);
        assert!(!base_only.layout_pack_ready);
        assert_eq!(base_only.effective_auto_mode, Some(OcrMode::Base));
        assert_eq!(base_only.base_total_bytes, 5 + 11 + 7);
        assert_eq!(base_only.layout_total_bytes, 0);

        let (paths_auto, active_auto) = resolve_model_paths(&dir, OcrMode::Auto).unwrap();
        assert_eq!(active_auto, OcrMode::Base);
        assert!(paths_auto.layout.is_none());
        assert!(paths_auto.tables.is_none());
        assert!(resolve_model_paths(&dir, OcrMode::Full).is_err());

        // Add optional Layout+Tables pack.
        fs::write(dir.join(REL_LAYOUT_MODEL), b"layout-rtdetr").unwrap();
        fs::write(dir.join(REL_TABLES_MODEL), b"tables-slanet").unwrap();

        let full = inspect_model_dir(&dir);
        assert!(full.base_ready);
        assert!(full.layout_pack_ready);
        assert_eq!(full.effective_auto_mode, Some(OcrMode::Full));
        assert_eq!(full.layout_total_bytes, 13 + 13);

        let (paths_full, active_full) = resolve_model_paths(&dir, OcrMode::Auto).unwrap();
        assert_eq!(active_full, OcrMode::Full);
        assert!(paths_full.layout.is_some());
        assert!(paths_full.tables.is_some());

        // Base mode ignores layout/tables even when present on disk.
        let (paths_forced_base, active_forced_base) =
            resolve_model_paths(&dir, OcrMode::Base).unwrap();
        assert_eq!(active_forced_base, OcrMode::Base);
        assert!(paths_forced_base.layout.is_none());
        assert!(paths_forced_base.tables.is_none());

        let _ = fs::remove_dir_all(&dir);
    }
}
