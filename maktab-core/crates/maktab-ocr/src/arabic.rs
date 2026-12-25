//! Waraqa Arabic line recognizer (`models/v1-int8.onnx`) and exact UAX #9 BiDi ordering.
//!
//! Faithfully mirrors `waraqa/ocr.py` (width-bucketed batching, greedy CTC decoding with
//! per-character peak probability confidence) and `waraqa/bidi.py` (`logical_from_visual`,
//! `visual_label`, UAX #9 `bidi_levels` & L2 `visual_order`).

use std::path::Path;

use ndarray::{Array1, Array4};
use ort::environment::Environment;
use ort::session::Session;
use ort::value::TensorRef;
use rayon::prelude::*;
use unicode_normalization::UnicodeNormalization;

use crate::manifest::OcrError;
use crate::preproc::{GrayBuf, normalize_contrast, scale_to_height};
use crate::runtime::build_session;

const DEFAULT_LINE_HEIGHT: usize = 64;
const DEFAULT_MAX_WIDTH: usize = 2048;
const PAD_RIGHT: usize = 16;
const BATCH_PIXELS: usize = 64 * 1024;
const MAX_BATCH_SIZE: usize = 32;

/// Output of recognizing a single cropped text line.
#[derive(Debug, Clone, PartialEq)]
pub struct Recognition {
    /// Logical (reading) order Unicode string.
    pub text: String,
    /// Left-to-right visual order string as emitted by the CTC head.
    pub visual: String,
    /// Mean peak probability over emitted characters (`0.0` when empty).
    pub confidence: f32,
}

/// ONNX wrapper for Waraqa's `v1-int8.onnx` Arabic line recognizer.
pub struct ArabicReader {
    session: Session,
    alphabet: Vec<String>,
    line_height: usize,
    max_width: usize,
    version: String,
}

impl ArabicReader {
    pub fn load(env: &Environment, model_path: &Path, threads: usize) -> Result<Self, OcrError> {
        let session = build_session(env, model_path, threads)?;
        let meta = session
            .metadata()
            .map_err(|e| OcrError::Ort(format!("metadata lookup failed: {e}")))?;

        let alpha_raw = meta.custom("alphabet").ok_or_else(|| OcrError::InvalidMetadata {
            model: model_path.display().to_string(),
            key: "alphabet".to_owned(),
            reason: "missing custom metadata key".to_owned(),
        })?;
        let alphabet: Vec<String> =
            serde_json::from_str(&alpha_raw).map_err(|e| OcrError::InvalidMetadata {
                model: model_path.display().to_string(),
                key: "alphabet".to_owned(),
                reason: e.to_string(),
            })?;

        let line_height = meta
            .custom("line_height")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(DEFAULT_LINE_HEIGHT);
        let max_width = meta
            .custom("max_width")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(DEFAULT_MAX_WIDTH);
        let version = meta
            .custom("version")
            .unwrap_or_else(|| "unknown".to_owned());
        drop(meta);

        Ok(Self {
            session,
            alphabet,
            line_height,
            max_width,
            version,
        })
    }

    #[must_use]
    pub fn version(&self) -> &str {
        &self.version
    }

    /// Recognizes a batch of pre-cropped grayscale lines, automatically bucketing lines of
    /// similar width into padded batches (`<= 32` lines, `<= 65536` batch pixels).
    pub fn recognize_crops(&mut self, crops: &[GrayBuf]) -> Result<Vec<Recognition>, OcrError> {
        if crops.is_empty() {
            return Ok(Vec::new());
        }

        let mut results = vec![
            Recognition {
                text: String::new(),
                visual: String::new(),
                confidence: 0.0,
            };
            crops.len()
        ];

        // Parallel preprocessing across line crops: gentle contrast normalize -> scale to line_height.
        let line_height = self.line_height;
        let max_width = self.max_width;
        let prepped: Vec<(usize, usize, Vec<f32>)> = crops
            .par_iter()
            .enumerate()
            .filter_map(|(idx, crop)| {
                if crop.is_empty() {
                    return None;
                }
                let norm = normalize_contrast(crop, true);
                let (w, ink) = scale_to_height(&norm, line_height, max_width);
                Some((idx, w, ink))
            })
            .collect();

        if prepped.is_empty() {
            return Ok(results);
        }
        let valid_indices: Vec<usize> = prepped.iter().map(|(idx, _, _)| *idx).collect();
        let scaled: Vec<(usize, Vec<f32>)> =
            prepped.into_iter().map(|(_, w, ink)| (w, ink)).collect();

        // Width-bucketed batching matching `waraqa/ocr.py::_batches`.
        let mut order: Vec<usize> = (0..scaled.len()).collect();
        order.sort_by_key(|&i| scaled[i].0);

        let mut start = 0usize;
        while start < order.len() {
            let mut end = start + 1;
            while end < order.len() {
                let count = end - start + 1;
                let padded_w = round_up(scaled[order[end]].0 + PAD_RIGHT, 4);
                if count > MAX_BATCH_SIZE || count * padded_w > BATCH_PIXELS {
                    break;
                }
                end += 1;
            }
            let batch = &order[start..end];
            let max_w = batch.iter().map(|&i| scaled[i].0).max().unwrap_or(8);
            let padded_w = round_up(max_w + PAD_RIGHT, 4);

            let mut x = Array4::<f32>::zeros((batch.len(), 1, self.line_height, padded_w));
            let mut widths = Array1::<i64>::zeros(batch.len());
            for (row, &si) in batch.iter().enumerate() {
                let (w, ref ink) = scaled[si];
                widths[row] = w as i64;
                for y in 0..self.line_height {
                    let src_row = &ink[y * w..(y + 1) * w];
                    for col in 0..w {
                        x[[row, 0, y, col]] = src_row[col];
                    }
                }
            }

            let image_in = TensorRef::from_array_view(x.view())
                .map_err(|e| OcrError::Ort(format!("v1 image tensor failed: {e}")))?;
            let widths_in = TensorRef::from_array_view(widths.view())
                .map_err(|e| OcrError::Ort(format!("v1 widths tensor failed: {e}")))?;

            let outputs = self
                .session
                .run(ort::inputs!["image" => image_in, "widths" => widths_in])
                .map_err(|e| OcrError::Ort(format!("v1-int8 inference failed: {e}")))?;

            let logprobs = outputs[0]
                .try_extract_array::<f32>()
                .map_err(|e| OcrError::Ort(format!("v1 logprobs extract failed: {e}")))?;
            let lengths = outputs[1]
                .try_extract_array::<i64>()
                .map_err(|e| OcrError::Ort(format!("v1 lengths extract failed: {e}")))?;

            let shape = logprobs.shape();
            let t_max = shape[1];
            let num_classes = shape[2];
            let lp_slice = logprobs.as_slice().ok_or_else(|| {
                OcrError::Ort("v1 logprobs tensor is not contiguous in memory".to_owned())
            })?;

            for (row, &si) in batch.iter().enumerate() {
                let len = (lengths[[row]].max(0) as usize).min(t_max);
                let row_offset = row * t_max * num_classes;
                let row_data = &lp_slice[row_offset..row_offset + len * num_classes];
                let (raw_visual, conf) = ctc_greedy_decode(row_data, len, num_classes, &self.alphabet);
                let visual = raw_visual.trim().to_owned();
                let logical: String = logical_from_visual(&visual).trim().nfc().collect();
                results[valid_indices[si]] = Recognition {
                    text: logical,
                    visual,
                    confidence: conf,
                };
            }

            start = end;
        }

        Ok(results)
    }
}

#[inline]
const fn round_up(n: usize, multiple: usize) -> usize {
    n.div_ceil(multiple) * multiple
}

/// Greedy CTC decoder (class 0 = blank): collapses repeated labels, tracks per-character peak
/// probability `exp(max_logprob)`, and returns `(decoded_string, mean_confidence)`.
#[must_use]
pub fn ctc_greedy_decode(
    logprobs: &[f32],
    steps: usize,
    num_classes: usize,
    alphabet: &[String],
) -> (String, f32) {
    let mut out = String::new();
    let mut confidences: Vec<f32> = Vec::new();
    let mut previous = 0usize;

    for t in 0..steps {
        let base = t * num_classes;
        let frame = &logprobs[base..base + num_classes];
        let mut best_k = 0usize;
        let mut best_lp = f32::NEG_INFINITY;
        for (k, &lp) in frame.iter().enumerate() {
            if lp > best_lp {
                best_lp = lp;
                best_k = k;
            }
        }
        let prob = best_lp.exp();
        if best_k != 0 && best_k != previous {
            if let Some(ch) = alphabet.get(best_k - 1) {
                out.push_str(ch);
                confidences.push(prob);
            }
        } else if best_k != 0
            && let Some(last) = confidences.last_mut()
            && prob > *last
        {
            *last = prob;
        }
        previous = best_k;
    }

    let mean_conf = if confidences.is_empty() {
        0.0
    } else {
        confidences.iter().sum::<f32>() / confidences.len() as f32
    };
    (out, mean_conf)
}

// ---------------------------------------------------------------------------
// Exact port of `waraqa/bidi.py` (UAX #9 visual <-> logical ordering)
// ---------------------------------------------------------------------------

#[allow(clippy::upper_case_acronyms)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum BidiClass {
    L,
    R,
    AL,
    EN,
    AN,
    ES,
    ET,
    CS,
    NSM,
    BN,
    WS,
    B,
    S,
    ON,
}

fn bidi_class(c: char) -> BidiClass {
    let u = c as u32;
    match c {
        ' ' | '\u{000C}' | '\u{1680}' | '\u{2000}'..='\u{200A}' | '\u{2028}' | '\u{205F}' | '\u{3000}' => {
            BidiClass::WS
        }
        '\n' | '\r' | '\u{0085}' | '\u{2029}' => BidiClass::B,
        '\t' | '\u{000B}' | '\u{001F}' => BidiClass::S,
        '\u{200B}'..='\u{200D}' | '\u{FEFF}' | '\u{00AD}' => BidiClass::BN,
        '0'..='9' | '\u{06F0}'..='\u{06F9}' => BidiClass::EN,
        '\u{0660}'..='\u{0669}' | '\u{066B}' | '\u{066C}' | '\u{06DD}' => BidiClass::AN,
        '+' | '-' => BidiClass::ES,
        '#' | '$' | '%' | '\u{00A2}'..='\u{00A5}' | '\u{00B0}' | '\u{00B1}' | '\u{066A}' | '\u{20AC}' => {
            BidiClass::ET
        }
        ',' | '.' | '/' | ':' | '\u{00A0}' | '\u{060C}' => BidiClass::CS,
        'A'..='Z' | 'a'..='z' => BidiClass::L,
        // Combining marks / Arabic tashkeel (NSM)
        '\u{0300}'..='\u{036F}'
        | '\u{0610}'..='\u{061A}'
        | '\u{064B}'..='\u{065F}'
        | '\u{0670}'
        | '\u{06D6}'..='\u{06DC}'
        | '\u{06DF}'..='\u{06E4}'
        | '\u{06E7}'..='\u{06E8}'
        | '\u{06EA}'..='\u{06ED}' => BidiClass::NSM,
        // Explicit Arabic ON punctuation/symbols
        '\u{06DE}' | '\u{06E9}' | '\u{FD3E}' | '\u{FD3F}' => BidiClass::ON,
        // Arabic letters & AL punctuation (including ، handled above as CS, ؛ ؟ ؍ ؞ ٭ ﷺ ﷻ)
        '\u{0608}'
        | '\u{060B}'
        | '\u{060D}'
        | '\u{061B}'..='\u{064A}'
        | '\u{066D}'..='\u{066F}'
        | '\u{0671}'..='\u{06D5}'
        | '\u{06E5}'..='\u{06E6}'
        | '\u{06EE}'..='\u{06EF}'
        | '\u{06FA}'..='\u{06FF}'
        | '\u{0750}'..='\u{077F}'
        | '\u{08A0}'..='\u{08FF}'
        | '\u{FB50}'..='\u{FD3D}'
        | '\u{FD50}'..='\u{FDFF}'
        | '\u{FE70}'..='\u{FEFE}' => BidiClass::AL,
        // Hebrew / Syriac / Thaana -> R
        '\u{0590}'..='\u{05FF}' | '\u{0700}'..='\u{074F}' | '\u{0780}'..='\u{07BF}' => {
            BidiClass::R
        }
        // Latin Extended, Greek, Cyrillic -> L
        '\u{00C0}'..='\u{00D6}'
        | '\u{00D8}'..='\u{00F6}'
        | '\u{00F8}'..='\u{02AF}'
        | '\u{0370}'..='\u{052F}' => BidiClass::L,
        _ => {
            if u < 0x80 {
                BidiClass::ON
            } else if c.is_alphabetic() {
                BidiClass::L
            } else {
                BidiClass::ON
            }
        }
    }
}

fn mirror_char(c: char) -> char {
    // Note: Quranic ornate parentheses `﴾` (U+FD3E) and `﴿` (U+FD3F) are intentionally NOT mirrored.
    match c {
        '(' => ')',
        ')' => '(',
        '[' => ']',
        ']' => '[',
        '{' => '}',
        '}' => '{',
        '<' => '>',
        '>' => '<',
        '«' => '»',
        '»' => '«',
        '‹' => '›',
        '›' => '‹',
        _ => c,
    }
}

fn has_rtl(s: &str) -> bool {
    let mut has_l = false;
    let mut has_an_or_punct = false;
    for c in s.chars() {
        let b = bidi_class(c);
        if matches!(b, BidiClass::R | BidiClass::AL) {
            return true;
        }
        if b == BidiClass::L {
            has_l = true;
        }
        if b == BidiClass::AN || matches!(c, '،' | '؛' | '؟' | '«' | '»') {
            has_an_or_punct = true;
        }
    }
    if has_l { false } else { has_an_or_punct }
}

fn strong_dir(x: BidiClass) -> Option<BidiClass> {
    match x {
        BidiClass::R | BidiClass::EN | BidiClass::AN => Some(BidiClass::R),
        BidiClass::L => Some(BidiClass::L),
        _ => None,
    }
}

fn as_strong(x: BidiClass) -> BidiClass {
    match x {
        BidiClass::R | BidiClass::EN | BidiClass::AN => BidiClass::R,
        other => other,
    }
}

fn runs_where<T, F: Fn(&T) -> bool>(items: &[T], pred: F) -> Vec<(usize, usize)> {
    let mut runs = Vec::new();
    let mut start: Option<usize> = None;
    for (k, item) in items.iter().enumerate() {
        if pred(item) {
            if start.is_none() {
                start = Some(k);
            }
        } else if let Some(s) = start.take() {
            runs.push((s, k));
        }
    }
    if let Some(s) = start {
        runs.push((s, items.len()));
    }
    runs
}

fn bracket_pairs(chars: &[char], types: &[BidiClass]) -> Vec<(usize, usize)> {
    let mut stack: Vec<(char, usize)> = Vec::new();
    let mut pairs: Vec<(usize, usize)> = Vec::new();
    for (k, &ch) in chars.iter().enumerate() {
        if types[k] != BidiClass::ON {
            continue;
        }
        match ch {
            '(' => {
                if stack.len() < 63 {
                    stack.push((')', k));
                }
            }
            '[' => {
                if stack.len() < 63 {
                    stack.push((']', k));
                }
            }
            '{' => {
                if stack.len() < 63 {
                    stack.push(('}', k));
                }
            }
            ')' | ']' | '}' => {
                if let Some(depth) = stack.iter().rposition(|&(close, _)| close == ch) {
                    pairs.push((stack[depth].1, k));
                    stack.truncate(depth);
                }
            }
            _ => {}
        }
    }
    pairs.sort_unstable();
    pairs
}

/// Computes UAX #9 BiDi embedding levels per character (`base = 1` for RTL, `0` for LTR).
fn bidi_levels(chars: &[char], base: u8) -> Vec<u8> {
    let n = chars.len();
    let types: Vec<BidiClass> = chars.iter().map(|&c| bidi_class(c)).collect();
    let real: Vec<usize> = (0..n).filter(|&i| types[i] != BidiClass::BN).collect();
    let mut t: Vec<BidiClass> = real.iter().map(|&i| types[i]).collect();
    let sos = if base % 2 == 1 { BidiClass::R } else { BidiClass::L };
    let embedding = sos;

    // W1
    for k in 0..t.len() {
        if t[k] == BidiClass::NSM {
            t[k] = if k > 0 { t[k - 1] } else { sos };
        }
    }
    // W2
    let mut last = sos;
    for cls in &mut t {
        if matches!(*cls, BidiClass::R | BidiClass::L | BidiClass::AL) {
            last = *cls;
        } else if *cls == BidiClass::EN && last == BidiClass::AL {
            *cls = BidiClass::AN;
        }
    }
    // W3
    for cls in &mut t {
        if *cls == BidiClass::AL {
            *cls = BidiClass::R;
        }
    }
    // W4
    if t.len() >= 3 {
        for k in 1..t.len() - 1 {
            if t[k] == BidiClass::ES && t[k - 1] == BidiClass::EN && t[k + 1] == BidiClass::EN {
                t[k] = BidiClass::EN;
            } else if t[k] == BidiClass::CS
                && t[k - 1] == t[k + 1]
                && matches!(t[k - 1], BidiClass::EN | BidiClass::AN)
            {
                t[k] = t[k - 1];
            }
        }
    }
    // W5
    let et_runs = runs_where(&t, |&x| x == BidiClass::ET);
    for (start, end) in et_runs {
        let touches_en = (start > 0 && t[start - 1] == BidiClass::EN)
            || (end < t.len() && t[end] == BidiClass::EN);
        if touches_en {
            for cls in &mut t[start..end] {
                *cls = BidiClass::EN;
            }
        }
    }
    // W6
    for cls in &mut t {
        if matches!(*cls, BidiClass::ES | BidiClass::ET | BidiClass::CS) {
            *cls = BidiClass::ON;
        }
    }
    // W7
    let mut last = sos;
    for cls in &mut t {
        if matches!(*cls, BidiClass::R | BidiClass::L) {
            last = *cls;
        } else if *cls == BidiClass::EN && last == BidiClass::L {
            *cls = BidiClass::L;
        }
    }

    // N0: bracket pairs
    let real_chars: Vec<char> = real.iter().map(|&i| chars[i]).collect();
    for (open, close) in bracket_pairs(&real_chars, &t) {
        let mut has_r = false;
        let mut has_l = false;
        for &cls in &t[open + 1..close] {
            match strong_dir(cls) {
                Some(BidiClass::R) => has_r = true,
                Some(BidiClass::L) => has_l = true,
                _ => {}
            }
        }
        if !has_r && !has_l {
            continue;
        }
        let has_embedding = (embedding == BidiClass::R && has_r) || (embedding == BidiClass::L && has_l);
        let dir = if has_embedding {
            embedding
        } else {
            (0..open)
                .rev()
                .find_map(|q| strong_dir(t[q]))
                .unwrap_or(sos)
        };
        t[open] = dir;
        t[close] = dir;
    }

    // N1, N2
    let neutral_runs = runs_where(&t, |&x| {
        matches!(x, BidiClass::B | BidiClass::S | BidiClass::WS | BidiClass::ON)
    });
    for (start, end) in neutral_runs {
        let before = if start > 0 { as_strong(t[start - 1]) } else { sos };
        let after = if end < t.len() { as_strong(t[end]) } else { sos };
        let fill = if before == after { before } else { embedding };
        for cls in &mut t[start..end] {
            *cls = fill;
        }
    }

    // I1, I2
    let mut levels = vec![base; n];
    for (&i, &x) in real.iter().zip(&t) {
        let lvl = if base.is_multiple_of(2) {
            base + match x {
                BidiClass::R => 1,
                BidiClass::AN | BidiClass::EN => 2,
                _ => 0,
            }
        } else {
            base + match x {
                BidiClass::L | BidiClass::EN | BidiClass::AN => 1,
                _ => 0,
            }
        };
        levels[i] = lvl;
    }
    for i in 0..n {
        if types[i] == BidiClass::BN {
            levels[i] = if i > 0 {
                levels[i - 1]
            } else if i + 1 < n {
                levels[i + 1]
            } else {
                base
            };
        }
    }
    // L1: trailing whitespace
    let mut i = n;
    while i > 0 {
        i -= 1;
        if matches!(types[i], BidiClass::WS | BidiClass::BN) {
            levels[i] = base;
        } else {
            break;
        }
    }
    levels
}

fn visual_order(levels: &[u8]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..levels.len()).collect();
    let min_odd = match levels.iter().copied().filter(|l| l % 2 == 1).min() {
        Some(m) => m,
        None => return order,
    };
    let max_lvl = levels.iter().copied().max().unwrap_or(0);
    for level in (min_odd..=max_lvl).rev() {
        let runs = runs_where(&order, |&idx| levels[idx] >= level);
        for (start, end) in runs {
            order[start..end].reverse();
        }
    }
    order
}

/// Converts logical reading order text -> left-to-right visual display order.
#[must_use]
pub fn visual_label(text: &str, base: u8) -> String {
    let chars: Vec<char> = text.chars().collect();
    let levels = bidi_levels(&chars, base);
    visual_order(&levels)
        .into_iter()
        .map(|i| {
            if levels[i] % 2 == 1 {
                mirror_char(chars[i])
            } else {
                chars[i]
            }
        })
        .collect()
}

fn reverse_runs(visual: &str) -> String {
    let reversed: Vec<char> = visual.chars().rev().map(mirror_char).collect();
    let levels = bidi_levels(&reversed, 1);
    let mut out = String::with_capacity(visual.len());
    let mut i = 0;
    while i < reversed.len() {
        if levels[i].is_multiple_of(2) {
            let mut j = i;
            while j < reversed.len() && levels[j].is_multiple_of(2) {
                j += 1;
            }
            for &c in reversed[i..j].iter().rev() {
                out.push(mirror_char(c));
            }
            i = j;
        } else {
            out.push(reversed[i]);
            i += 1;
        }
    }
    out
}

fn open_brackets(chars: &[char]) -> isize {
    let mut bal = 0isize;
    for &c in chars {
        match c {
            '(' | '[' | '{' => bal += 1,
            ')' | ']' | '}' => bal -= 1,
            _ => {}
        }
    }
    bal
}

fn islands(visual: &str, digits_join: bool) -> String {
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Kind {
        Ltr,
        Rtl,
        Digit,
        Neutral,
    }
    let chars: Vec<char> = visual.chars().collect();
    let kinds: Vec<Kind> = chars
        .iter()
        .map(|&c| {
            let b = bidi_class(c);
            if b == BidiClass::L || (digits_join && matches!(b, BidiClass::EN | BidiClass::AN)) {
                Kind::Ltr
            } else if matches!(b, BidiClass::R | BidiClass::AL) {
                Kind::Rtl
            } else if matches!(b, BidiClass::EN | BidiClass::AN) {
                Kind::Digit
            } else {
                Kind::Neutral
            }
        })
        .collect();

    let mut tokens: Vec<String> = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if matches!(kinds[i], Kind::Ltr | Kind::Digit) {
            let k = kinds[i];
            let mut j = i;
            let mut last = i;
            while j < chars.len()
                && kinds[j] != Kind::Rtl
                && !(matches!(kinds[j], Kind::Ltr | Kind::Digit) && kinds[j] != k)
            {
                if kinds[j] == k {
                    last = j;
                }
                j += 1;
            }
            while last + 1 < chars.len()
                && matches!(chars[last + 1], ')' | ']' | '}')
                && open_brackets(&chars[i..=last]) > 0
            {
                last += 1;
            }
            tokens.push(chars[i..=last].iter().collect());
            i = last + 1;
        } else {
            tokens.push(mirror_char(chars[i]).to_string());
            i += 1;
        }
    }

    let mut out = String::with_capacity(visual.len());
    for tok in tokens.into_iter().rev() {
        out.push_str(&tok);
    }
    out
}

/// Converts left-to-right visual OCR output into Unicode logical reading order
/// (exact port of `waraqa/bidi.py::logical_from_visual`).
#[must_use]
pub fn logical_from_visual(visual: &str) -> String {
    if !has_rtl(visual) {
        return visual.to_owned();
    }
    let candidates = [
        islands(visual, true),
        reverse_runs(visual),
        islands(visual, false),
    ];
    for base in [1u8, 0u8] {
        for cand in &candidates {
            if visual_label(cand, base) == visual {
                return cand.clone();
            }
        }
    }
    candidates[0].clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bidi_roundtrips_arabic_with_numbers_brackets_and_latin() {
        let cases = [
            "مرحبا بكم في اليمن",
            "سنة 2024 ميلادية",
            "النسبة (12.5%) في التقرير",
            "المبلغ 1,744,928 دولار",
            "قال تعالى: ﴿الحمد لله رب العالمين﴾",
            "نظام Nassila للتحقق العلمي 2026",
            "الأرقام ١٢٣٤٥٦٧٨٩٠",
        ];
        for logical in cases {
            let vis = visual_label(logical, 1);
            let back = logical_from_visual(&vis);
            assert_eq!(back, logical, "roundtrip failed for `{logical}` (visual `{vis}`)");
        }
    }

    #[test]
    fn bidi_preserves_pure_latin_untouched() {
        let s = "History of the Arabs (1937) - $1,250.00";
        assert_eq!(logical_from_visual(s), s);
    }

    #[test]
    fn ctc_greedy_decode_collapses_repeats_and_computes_peak_confidence() {
        let alphabet: Vec<String> = vec!["ا".into(), "ب".into(), "ت".into()];
        // 4 classes: 0=blank, 1=ا, 2=ب, 3=ت
        // Steps: [1 (lp=-0.2), 1 (lp=-0.05), 0, 2 (lp=-0.1), 3 (lp=-0.3)]
        let mut lp = vec![-10.0_f32; 5 * 4];
        lp[1] = -0.2;
        lp[5] = -0.05;
        lp[8] = -0.01;
        lp[14] = -0.1;
        lp[19] = -0.3;

        let (text, conf) = ctc_greedy_decode(&lp, 5, 4, &alphabet);
        assert_eq!(text, "ابت");
        let expected = ((-0.05_f32).exp() + (-0.1_f32).exp() + (-0.3_f32).exp()) / 3.0;
        assert!((conf - expected).abs() < 1e-5);
    }
}
