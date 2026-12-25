//! `maktab-ocr`: lean, Maktab-tailored pure-Rust ONNX OCR engine built around
//! `ieasybooks/waraqa`'s Apache-2.0 ONNX weights.
//!
//! # Model Packs
//! - **Base pack (~25.8 MB, required)**: `book/lines.onnx`, `models/v1-int8.onnx`, `book/english.onnx`.
//! - **Layout+Tables pack (+171 MB, optional on-demand)**: `book/layout.onnx`, `book/tables.onnx`.
//!
//! [`OcrMode::Auto`] automatically activates Full mode when the optional Layout+Tables pack is
//! present and gracefully falls back to Base mode when absent.

pub mod arabic;
pub mod english;
pub mod layout;
pub mod lines;
pub mod manifest;
pub mod pipeline;
pub mod preproc;
pub mod runtime;
pub mod tables;

pub use manifest::{
    ModelFileStatus, ModelPaths, OcrError, OcrMode, OcrPackStatus, OcrScriptHint,
    REL_ARABIC_FP32_MODEL, REL_ARABIC_INT8_MODEL, REL_ENGLISH_MODEL, REL_LAYOUT_MODEL,
    REL_LINES_MODEL, REL_TABLES_MODEL, inspect_model_dir, resolve_model_paths,
};
pub use pipeline::{OcrEngine, OcrPageOutput};
pub use runtime::find_ort_dylib;
