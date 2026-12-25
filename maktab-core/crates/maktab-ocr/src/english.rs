//! English / Latin line recognizer (`book/english.onnx`, PaddleOCR PP-OCRv5 English mobile)
//! and Maktab's verified C1 Numeric/Currency Cell Router.
//!
//! Includes:
//! - Exact Waraqa English reader preprocessing (48px height, pad 320..=3200, `(x/255 - 0.5)/0.5`)
//! - Waraqa's `looks_english` / `maybe_english` fallback triggers
//! - Maktab **Fix 2 (C1 Numeric/Currency Router)**: recovers `0.00 -> ٥.٥٠`, `500.00 -> 5050.٥0`,
//!   and `$833,293 -> 833,293ي` inside table regions (Full mode) AND globally for suspicious
//!   numeric/currency lines (both Base & Full modes).

use std::path::Path;

use ndarray::Array4;
use ort::environment::Environment;
use ort::session::Session;
use ort::value::TensorRef;

use crate::manifest::OcrError;
use crate::preproc::{GrayBuf, normalize_contrast};
use crate::runtime::build_session;

const LINE_HEIGHT: usize = 48;
const MIN_WIDTH: usize = 320;
const MAX_WIDTH: usize = 3200;

/// ONNX wrapper for `book/english.onnx`.
pub struct EnglishReader {
    session: Session,
    input_name: String,
    characters: Vec<String>,
}

impl EnglishReader {
    pub fn load(env: &Environment, model_path: &Path, threads: usize) -> Result<Self, OcrError> {
        let session = build_session(env, model_path, threads)?;
        let input_name = session
            .inputs()
            .first()
            .map(|o| o.name().to_owned())
            .unwrap_or_else(|| "x".to_owned());
        let meta = session
            .metadata()
            .map_err(|e| OcrError::Ort(format!("english metadata lookup failed: {e}")))?;
        let chars_raw = meta
            .custom("characters")
            .ok_or_else(|| OcrError::InvalidMetadata {
                model: model_path.display().to_string(),
                key: "characters".to_owned(),
                reason: "missing custom metadata key".to_owned(),
            })?;
        drop(meta);
        let parsed: Vec<String> =
            serde_json::from_str(&chars_raw).map_err(|e| OcrError::InvalidMetadata {
                model: model_path.display().to_string(),
                key: "characters".to_owned(),
                reason: e.to_string(),
            })?;
        let mut characters = Vec::with_capacity(parsed.len() + 2);
        characters.push(String::new()); // class 0 = CTC blank
        characters.extend(parsed);
        characters.push(" ".to_owned());

        Ok(Self {
            session,
            input_name,
            characters,
        })
    }

    /// Reads one pre-cropped grayscale line with PaddleOCR English PP-OCRv5 mobile.
    pub fn read_crop(&mut self, gray: &GrayBuf) -> Result<(String, f32), OcrError> {
        if gray.is_empty() {
            return Ok((String::new(), 0.0));
        }
        let norm = normalize_contrast(gray, true);
        let input = preprocess_english(&norm);
        let tensor = TensorRef::from_array_view(input.view())
            .map_err(|e| OcrError::Ort(format!("english input tensor failed: {e}")))?;
        let outputs = self
            .session
            .run(ort::inputs![self.input_name.as_str() => tensor])
            .map_err(|e| OcrError::Ort(format!("english inference failed: {e}")))?;
        let probs = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| OcrError::Ort(format!("english output extract failed: {e}")))?;
        let shape = probs.shape();
        if shape.len() != 3 {
            return Err(OcrError::Ort(format!(
                "unexpected english output shape: {shape:?}"
            )));
        }
        let steps = shape[1];
        let classes = shape[2];
        let slice = probs.as_slice().ok_or_else(|| {
            OcrError::Ort("english output tensor is not contiguous".to_owned())
        })?;
        Ok(decode_english_ctc(slice, steps, classes, &self.characters))
    }
}

fn preprocess_english(gray: &GrayBuf) -> Array4<f32> {
    let h = gray.height.max(1);
    let w = gray.width.max(1);
    let scaled_f = (LINE_HEIGHT as f64) * (w as f64) / (h as f64);
    let width = (scaled_f as usize).clamp(MIN_WIDTH, MAX_WIDTH);
    let resized_w = (scaled_f.ceil() as usize).clamp(1, width);

    let img = image::GrayImage::from_raw(w as u32, h as u32, gray.data.clone())
        .expect("dimensions match");
    let resized = image::imageops::resize(
        &img,
        resized_w as u32,
        LINE_HEIGHT as u32,
        image::imageops::FilterType::Triangle,
    );
    let raw = resized.into_raw();

    let mut out = Array4::<f32>::zeros((1, 3, LINE_HEIGHT, width));
    for y in 0..LINE_HEIGHT {
        let row_off = y * resized_w;
        for x in 0..resized_w {
            let v = (f32::from(raw[row_off + x]) / 255.0 - 0.5) / 0.5;
            out[[0, 0, y, x]] = v;
            out[[0, 1, y, x]] = v;
            out[[0, 2, y, x]] = v;
        }
    }
    out
}

/// Greedy CTC decoder for PaddleOCR English probabilities (`class 0 = blank`).
#[must_use]
pub fn decode_english_ctc(
    probs: &[f32],
    steps: usize,
    classes: usize,
    characters: &[String],
) -> (String, f32) {
    let mut text = String::new();
    let mut conf_sum = 0.0_f64;
    let mut conf_cnt = 0usize;
    let mut prev = 0usize;

    for t in 0..steps {
        let base = t * classes;
        let frame = &probs[base..base + classes];
        let mut best_k = 0usize;
        let mut best_p = f32::NEG_INFINITY;
        for (k, &p) in frame.iter().enumerate() {
            if p > best_p {
                best_p = p;
                best_k = k;
            }
        }
        if best_k != 0
            && best_k != prev
            && let Some(ch) = characters.get(best_k)
        {
            text.push_str(ch);
            conf_sum += f64::from(best_p);
            conf_cnt += 1;
        }
        prev = best_k;
    }

    let mean = if conf_cnt == 0 {
        0.0
    } else {
        (conf_sum / conf_cnt as f64) as f32
    };
    (text.trim().to_owned(), mean)
}

// ---------------------------------------------------------------------------
// Character classifiers & Waraqa English fallback heuristics
// ---------------------------------------------------------------------------

#[inline]
pub(crate) fn is_arabic_letter(c: char) -> bool {
    matches!(
        c,
        '\u{0621}'..='\u{063A}' | '\u{0641}'..='\u{064A}' | '\u{0671}'..='\u{06D3}'
    )
}

#[inline]
pub(crate) fn is_latin_letter(c: char) -> bool {
    c.is_ascii_alphabetic()
        || matches!(
            c,
            '\u{00C0}'..='\u{00D6}' | '\u{00D8}'..='\u{00F6}' | '\u{00F8}'..='\u{00FF}'
        )
}

#[inline]
fn is_any_digit(c: char) -> bool {
    c.is_ascii_digit() || ('\u{0660}'..='\u{0669}').contains(&c) || ('\u{06F0}'..='\u{06F9}').contains(&c)
}

#[inline]
fn is_arabic_indic_digit(c: char) -> bool {
    ('\u{0660}'..='\u{0669}').contains(&c)
}

/// Waraqa's `looks_english`: at least 3 Latin letters, Latin >= 70% of letters, and no
/// 3-letter Arabic word run.
#[must_use]
pub fn looks_english(text: &str) -> bool {
    let mut latin = 0usize;
    let mut arabic = 0usize;
    let mut ar_run = 0usize;
    for c in text.chars() {
        if is_latin_letter(c) {
            latin += 1;
            ar_run = 0;
        } else if is_arabic_letter(c) {
            arabic += 1;
            ar_run += 1;
            if ar_run >= 3 {
                return false;
            }
        } else {
            ar_run = 0;
        }
    }
    latin >= 3 && (latin as f32) >= 0.7 * (latin + arabic) as f32
}

/// Waraqa's `maybe_english`: triggers English fallback on lines already looking Latin,
/// or on low-confidence Arabic reads that may be noisy Latin misread as gibberish.
#[must_use]
pub fn maybe_english(visual: &str, confidence: f32) -> bool {
    if looks_english(visual) {
        return true;
    }
    if confidence >= 0.78 || visual.trim().chars().count() < 4 {
        return false;
    }
    let latin = visual.chars().filter(|&c| is_latin_letter(c)).count();
    latin >= 2 || confidence < 0.62
}

// ---------------------------------------------------------------------------
// Maktab Fix 2: Verified C1 Numeric/Currency Cell Router
// ---------------------------------------------------------------------------

const ALLOWED_CURRENCY_UNITS: &[&str] = &[
    "USD", "EUR", "GBP", "SAR", "YER", "AED", "Q", "M", "K", "B", "N", "NA", "ID",
];

fn is_clean_numeric_eng_char(c: char) -> bool {
    c.is_whitespace()
        || c.is_ascii_alphanumeric()
        || matches!(
            c,
            '$' | '€' | '£' | '¥' | '%' | '+' | '-' | '–' | '—' | '.' | ',' | '/' | '(' | ')' | ':' | ';'
        )
}

fn is_pure_numeric_sym_char(c: char) -> bool {
    c.is_whitespace()
        || c.is_ascii_digit()
        || matches!(
            c,
            '$' | '€' | '£' | '¥' | '%' | '+' | '-' | '–' | '—' | '.' | ',' | '/' | '(' | ')' | ':' | ';'
        )
}

/// Returns `true` if a line is a candidate for the C1 numeric/currency router inside a table:
/// short (`<= 36` chars), at least 1 digit, and at most 2 Arabic letters.
#[must_use]
pub fn is_numeric_currency_candidate(visual: &str, text: &str) -> bool {
    let s = if !text.trim().is_empty() {
        text.trim()
    } else {
        visual.trim()
    };
    let char_len = s.chars().count();
    if char_len == 0 || char_len > 36 {
        return false;
    }
    let digits = s.chars().filter(|&c| is_any_digit(c)).count();
    if digits == 0 {
        return false;
    }
    let ar = s.chars().filter(|&c| is_arabic_letter(c)).count();
    ar <= 2
}

/// Returns `true` when a line outside a known table region (e.g. in `OcrMode::Base` without
/// `layout.onnx`, or unboxed financial tables) shows one of Waraqa's known numeric/currency
/// failure signatures:
/// - `٥` alongside decimal/digits (`0.00 -> ٥.٥٠`, `500.00 -> 5050.٥0`)
/// - mixed ASCII (`0-9`) and Arabic-Indic (`٠-٩`) digits in the same line
/// - 1–2 stray Arabic letters alongside `>= 3` digits (`$833,293 -> 833,293ي`, `1,744,928ي`).
#[must_use]
pub fn is_global_suspicious_numeric(visual: &str, text: &str) -> bool {
    if !is_numeric_currency_candidate(visual, text) {
        return false;
    }
    let s = if !text.trim().is_empty() {
        text.trim()
    } else {
        visual.trim()
    };
    let has_ascii = s.chars().any(|c| c.is_ascii_digit());
    let has_ar_indic = s.chars().any(is_arabic_indic_digit);
    let total_digits = s.chars().filter(|&c| is_any_digit(c)).count();
    let ar_letters = s.chars().filter(|&c| is_arabic_letter(c)).count();
    let suspicious_zero = s.contains('٥')
        && (s.contains('.') || s.contains('٫') || s.contains('٠') || has_ascii);
    let stray_ar_with_digits = (ar_letters == 1 || ar_letters == 2) && total_digits >= 3;
    let mixed_digit_scripts = has_ascii && has_ar_indic;

    suspicious_zero || mixed_digit_scripts || stray_ar_with_digits
}

/// Verified C1 acceptance predicate deciding whether to replace Waraqa's Arabic read with
/// `english.onnx`'s clean numeric/currency output.
#[must_use]
pub fn accept_english_numeric(
    waraqa_text: &str,
    waraqa_conf: f32,
    eng_text: &str,
    eng_conf: f32,
    in_table: bool,
) -> bool {
    let et = eng_text.trim();
    if et.is_empty() || !et.chars().any(|c| c.is_ascii_digit()) {
        return false;
    }
    if !et.chars().all(is_clean_numeric_eng_char) {
        return false;
    }

    // Reject English reads with random Latin words unless currency/unit code or original had Latin.
    let has_latin_orig = waraqa_text.chars().any(|c| c.is_ascii_alphabetic());
    if !has_latin_orig {
        let mut word = String::new();
        for c in et.chars().chain(std::iter::once(' ')) {
            if c.is_ascii_alphabetic() {
                word.push(c.to_ascii_uppercase());
            } else if !word.is_empty() {
                if !ALLOWED_CURRENCY_UNITS.contains(&word.as_str()) {
                    return false;
                }
                word.clear();
            }
        }
    }

    let has_ar_indic = waraqa_text.chars().any(is_arabic_indic_digit);
    let has_ascii_dig = waraqa_text.chars().any(|c| c.is_ascii_digit());
    let ar_count = waraqa_text.chars().filter(|&c| is_arabic_letter(c)).count();
    let has_stray_ar = ar_count == 1 || ar_count == 2;
    let suspicious_zero = waraqa_text.contains('٥')
        && (waraqa_text.contains('.')
            || waraqa_text.contains('٫')
            || waraqa_text.contains('٠')
            || has_ascii_dig);
    let pure_numeric_sym = et.chars().all(is_pure_numeric_sym_char);

    if in_table {
        if eng_conf >= 0.90
            && (suspicious_zero
                || has_stray_ar
                || (has_ar_indic && has_ascii_dig)
                || eng_conf >= waraqa_conf - 0.03)
        {
            return true;
        }
        if eng_conf >= 0.85 && eng_conf > waraqa_conf + 0.02 {
            return true;
        }
        false
    } else {
        eng_conf >= 0.93
            && (suspicious_zero
                || (has_stray_ar && pure_numeric_sym)
                || (has_ar_indic && has_ascii_dig && pure_numeric_sym))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numeric_router_recovers_zero_and_dollar_in_table_and_base_mode() {
        // 0.00 misread as ٥.٥٠ -> caught in BOTH table & global Base mode
        assert!(is_numeric_currency_candidate("٥.٥٠", "٥.٥٠"));
        assert!(is_global_suspicious_numeric("٥.٥٠", "٥.٥٠"));
        assert!(accept_english_numeric("٥.٥٠", 0.92, "0.00", 0.98, true));
        assert!(accept_english_numeric("٥.٥٠", 0.92, "0.00", 0.98, false));

        // $833,293 misread as 833,293ي -> caught in BOTH table & global Base mode
        assert!(is_global_suspicious_numeric("833,293ي", "833,293ي"));
        assert!(accept_english_numeric("833,293ي", 0.91, "$833,293", 0.97, true));
        assert!(accept_english_numeric("833,293ي", 0.91, "$833,293", 0.97, false));

        // 500.00 misread as 5050.٥0 -> mixed scripts + suspicious zero
        assert!(is_global_suspicious_numeric("5050.٥0", "5050.٥0"));
        assert!(accept_english_numeric("5050.٥0", 0.89, "500.00", 0.96, false));

        // Clean Arabic prose with a year must NOT be routed
        assert!(!is_numeric_currency_candidate("تقرير عام 2024", "تقرير عام 2024"));
        assert!(!is_global_suspicious_numeric("تقرير عام 2024", "تقرير عام 2024"));

        // Random hallucinated English word on numeric candidate is rejected
        assert!(!accept_english_numeric("٥.٥٠", 0.90, "foo 0.00", 0.99, true));
        // Known currency code is allowed
        assert!(accept_english_numeric("1,200ي", 0.88, "USD 1,200", 0.96, true));
    }

    #[test]
    fn english_ctc_decoder_collapses_repeats_and_skips_blank() {
        let chars: Vec<String> = vec!["".into(), "0".into(), ".".into(), "$".into(), " ".into()];
        // Classes: 0=blank, 1='0', 2='.', 3='$', 4=' '
        // Sequence: [3, 1, 1, 2, 0, 1, 0, 1] -> "$0.00"
        let seq = [3usize, 1, 1, 2, 0, 1, 0, 1];
        let mut probs = vec![0.01_f32; seq.len() * 5];
        for (t, &cls) in seq.iter().enumerate() {
            probs[t * 5 + cls] = 0.95;
        }
        let (text, conf) = decode_english_ctc(&probs, seq.len(), 5, &chars);
        assert_eq!(text, "$0.00");
        assert!((conf - 0.95).abs() < 1e-5);
    }
}
