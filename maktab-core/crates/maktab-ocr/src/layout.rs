//! Optional RT-DETRv2 20-class layout detector (`book/layout.onnx`, Apache-2.0) and
//! Maktab's **Fix 1 (`_hint` table-priority)** region resolver.

use std::path::Path;

use image::RgbImage;
use image::imageops::FilterType;
use ndarray::Array4;
use ort::environment::Environment;
use ort::session::Session;
use ort::value::TensorRef;

use crate::manifest::OcrError;
use crate::preproc::{Box4, GrayBuf, otsu_threshold};
use crate::runtime::build_session;

pub const ASSET_MIN_SCORE: f32 = 0.5;
const DEFAULT_THRESHOLD: f32 = 0.3;
const TEXT_PICTURE_LINES: usize = 8;
const TEXT_PICTURE_SHARE: f32 = 0.6;
const SNIPPET_LINES: f32 = 8.0;
const TEXT_COVER: f32 = 0.5;
const TEXT_INK: f32 = 0.85;

/// Semantic role assigned to a detected text line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum LineRole {
    Body,
    Matn,
    Sharh,
    Marginalia,
    Heading,
    Header,
    PageNumber,
    Footnote,
    Caption,
    Table,
    FigureText,
    Code,
    Watermark,
    Other,
}

/// Detected layout region in page pixel coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct Region {
    pub label: String,
    pub box_: Box4,
    pub score: f32,
}

/// Optional RT-DETRv2 layout detector (`book/layout.onnx`).
pub struct LayoutDetector {
    session: Session,
    labels: Vec<String>,
    input_size: usize,
    threshold: f32,
}

impl LayoutDetector {
    pub fn load(env: &Environment, model_path: &Path, threads: usize) -> Result<Self, OcrError> {
        let session = build_session(env, model_path, threads)?;
        let meta = session
            .metadata()
            .map_err(|e| OcrError::Ort(format!("layout metadata lookup failed: {e}")))?;
        let labels_raw = meta
            .custom("labels")
            .ok_or_else(|| OcrError::InvalidMetadata {
                model: model_path.display().to_string(),
                key: "labels".to_owned(),
                reason: "missing custom metadata key".to_owned(),
            })?;
        let labels: Vec<String> =
            serde_json::from_str(&labels_raw).map_err(|e| OcrError::InvalidMetadata {
                model: model_path.display().to_string(),
                key: "labels".to_owned(),
                reason: e.to_string(),
            })?;
        let input_size = meta
            .custom("input_size")
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(640);
        drop(meta);

        Ok(Self {
            session,
            labels,
            input_size,
            threshold: DEFAULT_THRESHOLD,
        })
    }

    /// Runs RT-DETRv2 on a grayscale page (converted to RGB) and returns decoded layout regions.
    pub fn detect(&mut self, gray: &GrayBuf) -> Result<Vec<Region>, OcrError> {
        if gray.is_empty() {
            return Ok(Vec::new());
        }
        let rgb = gray.to_rgb_image();
        self.detect_rgb(&rgb)
    }

    pub fn detect_rgb(&mut self, rgb: &RgbImage) -> Result<Vec<Region>, OcrError> {
        let (orig_w, orig_h) = rgb.dimensions();
        let size = self.input_size;
        let resized = image::imageops::resize(rgb, size as u32, size as u32, FilterType::Triangle);
        let raw = resized.into_raw();

        let mut input = Array4::<f32>::zeros((1, 3, size, size));
        for y in 0..size {
            for x in 0..size {
                let off = (y * size + x) * 3;
                input[[0, 0, y, x]] = f32::from(raw[off]) / 255.0;
                input[[0, 1, y, x]] = f32::from(raw[off + 1]) / 255.0;
                input[[0, 2, y, x]] = f32::from(raw[off + 2]) / 255.0;
            }
        }

        let tensor = TensorRef::from_array_view(input.view())
            .map_err(|e| OcrError::Ort(format!("layout input tensor failed: {e}")))?;
        let outputs = self
            .session
            .run(ort::inputs!["image" => tensor])
            .map_err(|e| OcrError::Ort(format!("layout inference failed: {e}")))?;

        let logits = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| OcrError::Ort(format!("layout logits extract failed: {e}")))?;
        let boxes = outputs[1]
            .try_extract_array::<f32>()
            .map_err(|e| OcrError::Ort(format!("layout boxes extract failed: {e}")))?;

        let l_shape = logits.shape();
        if l_shape.len() != 3 {
            return Err(OcrError::Ort(format!(
                "unexpected layout logits shape: {l_shape:?}"
            )));
        }
        let n_queries = l_shape[1];
        let n_classes = l_shape[2];
        let l_slice = logits
            .as_slice()
            .ok_or_else(|| OcrError::Ort("layout logits not contiguous".to_owned()))?;
        let b_slice = boxes
            .as_slice()
            .ok_or_else(|| OcrError::Ort("layout boxes not contiguous".to_owned()))?;

        Ok(decode_rtdetr_outputs(
            l_slice,
            b_slice,
            n_queries,
            n_classes,
            &self.labels,
            orig_w as f32,
            orig_h as f32,
            self.threshold,
        ))
    }
}

/// Exact RT-DETRv2 post-processing matching `layout_detector.py::regions_from_outputs`.
#[allow(clippy::too_many_arguments)]
#[must_use]
pub fn decode_rtdetr_outputs(
    logits: &[f32],
    boxes: &[f32],
    n_queries: usize,
    n_classes: usize,
    labels: &[String],
    width: f32,
    height: f32,
    threshold: f32,
) -> Vec<Region> {
    let total = n_queries * n_classes;
    let mut scored: Vec<(usize, f32)> = (0..total)
        .map(|k| {
            let s = 1.0_f32 / (1.0_f32 + (-logits[k]).exp());
            (k, s)
        })
        .collect();

    // Stable descending sort, take top `n_queries`.
    scored.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));

    let mut out = Vec::new();
    for (k, score) in scored.into_iter().take(n_queries) {
        if score <= threshold {
            break;
        }
        let q = k / n_classes;
        let cls = k % n_classes;
        let Some(label) = labels.get(cls) else {
            continue;
        };
        let cx = boxes[q * 4];
        let cy = boxes[q * 4 + 1];
        let bw = boxes[q * 4 + 2];
        let bh = boxes[q * 4 + 3];
        let x0 = (cx - 0.5 * bw) * width;
        let y0 = (cy - 0.5 * bh) * height;
        let x1 = (cx + 0.5 * bw) * width;
        let y1 = (cy + 0.5 * bh) * height;
        out.push(Region {
            label: label.clone(),
            box_: [x0, y0, x1, y1],
            score,
        });
    }
    out
}

// ---------------------------------------------------------------------------
// Geometry & Maktab Fix 1 (`hint_for_box` table-priority)
// ---------------------------------------------------------------------------

#[inline]
#[must_use]
pub fn box_center(b: Box4) -> (f32, f32) {
    (0.5 * (b[0] + b[2]), 0.5 * (b[1] + b[3]))
}

#[inline]
#[must_use]
pub fn contains_center(outer: Box4, inner: Box4) -> bool {
    let (cx, cy) = box_center(inner);
    cx >= outer[0] && cx <= outer[2] && cy >= outer[1] && cy <= outer[3]
}

#[inline]
#[must_use]
pub fn box_area(b: Box4) -> f32 {
    (b[2] - b[0]).max(0.0) * (b[3] - b[1]).max(0.0)
}

#[inline]
#[must_use]
pub fn intersection_area(a: Box4, b: Box4) -> f32 {
    let h = a[3].min(b[3]) - a[1].max(b[1]);
    if h <= 0.0 {
        return 0.0;
    }
    h * (a[2].min(b[2]) - a[0].max(b[0])).max(0.0)
}

#[inline]
#[must_use]
pub fn box_iou(a: Box4, b: Box4) -> f32 {
    let inter = intersection_area(a, b);
    let union = box_area(a) + box_area(b) - inter;
    if union > 0.0 { inter / union } else { 0.0 }
}

#[must_use]
pub fn median_line_height(boxes: &[Box4]) -> f32 {
    if boxes.is_empty() {
        return 0.0;
    }
    let mut long: Vec<f32> = boxes
        .iter()
        .filter(|b| (b[2] - b[0]) > 3.0 * (b[3] - b[1]))
        .map(|b| b[3] - b[1])
        .collect();
    if long.is_empty() {
        long = boxes.iter().map(|b| b[3] - b[1]).collect();
    }
    median_f32(&mut long)
}

#[must_use]
pub fn median_f32(vals: &mut [f32]) -> f32 {
    if vals.is_empty() {
        return 0.0;
    }
    vals.sort_by(f32::total_cmp);
    let mid = vals.len() / 2;
    if vals.len() % 2 == 1 {
        vals[mid]
    } else {
        0.5 * (vals[mid - 1] + vals[mid])
    }
}

#[must_use]
pub fn region_label_to_role(label: &str) -> LineRole {
    match label {
        "text" | "list_item" | "formula" | "document_index" | "form" | "key_value_region" => {
            LineRole::Body
        }
        "code" => LineRole::Code,
        "section_header" | "title" => LineRole::Heading,
        "page_header" => LineRole::Header,
        "page_footer" => LineRole::PageNumber,
        "footnote" => LineRole::Footnote,
        "caption" => LineRole::Caption,
        "table" => LineRole::Table,
        "picture" => LineRole::FigureText,
        "matn" => LineRole::Matn,
        "sharh" => LineRole::Sharh,
        "marginalia" => LineRole::Marginalia,
        _ => LineRole::Other,
    }
}

/// **Maktab Fix 1 (`_hint` table-priority)**:
/// Any line whose center falls inside a `table` region (`score >= 0.5`) takes [`LineRole::Table`]
/// BEFORE smallest-area tie-breaking, preventing overlapping `sharh`/`text` regions from
/// re-emitting table lines as duplicate prose!
#[must_use]
pub fn hint_for_box(b: Box4, regions: &[Region]) -> LineRole {
    if regions
        .iter()
        .any(|r| r.label == "table" && r.score >= ASSET_MIN_SCORE && contains_center(r.box_, b))
    {
        return LineRole::Table;
    }
    let best = regions
        .iter()
        .filter(|r| {
            contains_center(r.box_, b)
                && !((r.label == "picture" || r.label == "table") && r.score < ASSET_MIN_SCORE)
        })
        .min_by(|a, b| box_area(a.box_).total_cmp(&box_area(b.box_)));
    match best {
        Some(r) => region_label_to_role(&r.label),
        None => LineRole::Body,
    }
}

/// Filters false-positive picture/table detections matching `analyze.py::_filtered_regions`.
#[must_use]
pub fn filter_regions(regions: &[Region], boxes: &[Box4], texts: &[String], gray: &GrayBuf) -> Vec<Region> {
    let hm = median_line_height(boxes);

    // 1. Text-heavy pictures (`_text_pictures`).
    let mut texty = vec![false; regions.len()];
    for (idx, r) in regions.iter().enumerate() {
        if r.label != "picture" || r.score < ASSET_MIN_SCORE {
            continue;
        }
        let inside: Vec<usize> = boxes
            .iter()
            .enumerate()
            .filter(|(_, b)| contains_center(r.box_, **b))
            .map(|(i, _)| i)
            .collect();
        let wordy = inside
            .iter()
            .filter(|&&i| count_arabic_words(&texts[i]) >= 2)
            .count();
        if wordy >= TEXT_PICTURE_LINES && (wordy as f32) >= TEXT_PICTURE_SHARE * inside.len() as f32 {
            texty[idx] = true;
        }
    }

    // 2. Tables double-detected as pictures (`_tables_seen_as_pictures`).
    let table_boxes: Vec<Box4> = regions
        .iter()
        .filter(|r| r.label == "table" && r.score >= ASSET_MIN_SCORE)
        .map(|r| r.box_)
        .collect();
    let mut drop_flags = vec![false; regions.len()];
    for (idx, r) in regions.iter().enumerate() {
        if r.label == "picture" && table_boxes.iter().any(|&tb| box_iou(r.box_, tb) > 0.6) {
            let wordy = boxes
                .iter()
                .enumerate()
                .filter(|(_, b)| contains_center(r.box_, **b))
                .filter(|(i, _)| count_arabic_words(&texts[*i]) >= 2)
                .count();
            if wordy >= TEXT_PICTURE_LINES {
                drop_flags[idx] = true;
            }
        }
    }

    // 3. Single-column prose falsely tagged as table (`_prose_seen_as_tables`).
    if !boxes.is_empty() && hm > 0.0 {
        for (idx, r) in regions.iter().enumerate() {
            if r.label != "table" {
                continue;
            }
            let rw = (r.box_[2] - r.box_[0]).max(1.0);
            let inside: Vec<usize> = boxes
                .iter()
                .enumerate()
                .filter(|(_, b)| contains_center(r.box_, **b))
                .map(|(i, _)| i)
                .collect();
            if inside.len() < 4 {
                continue;
            }
            let wide = inside
                .iter()
                .filter(|&&i| (boxes[i][2] - boxes[i][0]) >= 0.65 * rw)
                .count();
            let n_rows = group_y_rows(&inside, boxes, hm).len().max(1);
            if (wide as f32) >= 0.75 * inside.len() as f32
                && (inside.len() as f32 / n_rows as f32) <= 1.15
            {
                drop_flags[idx] = true;
            }
        }
    }

    // 4. Short-snippet picture coverage (`_covered_by_text`).
    if !boxes.is_empty() && (gray.height as f32) <= SNIPPET_LINES * hm {
        let thresh = otsu_threshold(gray);
        let mut in_lines = vec![false; gray.width * gray.height];
        for b in boxes {
            let x0 = (b[0].max(0.0) as usize).min(gray.width);
            let y0 = (b[1].max(0.0) as usize).min(gray.height);
            let x1 = (b[2].ceil().max(0.0) as usize).min(gray.width);
            let y1 = (b[3].ceil().max(0.0) as usize).min(gray.height);
            for y in y0..y1 {
                for x in x0..x1 {
                    in_lines[y * gray.width + x] = true;
                }
            }
        }
        for (idx, r) in regions.iter().enumerate() {
            if r.label != "picture" && r.label != "ornament" {
                continue;
            }
            if r.score < ASSET_MIN_SCORE {
                drop_flags[idx] = true;
                continue;
            }
            let x0 = (r.box_[0].max(0.0) as usize).min(gray.width);
            let y0 = (r.box_[1].max(0.0) as usize).min(gray.height);
            let x1 = (r.box_[2].ceil().max(0.0) as usize).min(gray.width);
            let y1 = (r.box_[3].ceil().max(0.0) as usize).min(gray.height);
            let mut total_ink = 0usize;
            let mut covered_ink = 0usize;
            let mut covered_px = 0usize;
            let total_px = (y1 - y0) * (x1 - x0);
            for y in y0..y1 {
                for x in x0..x1 {
                    let p = y * gray.width + x;
                    let is_ink = gray.data[p] <= thresh;
                    if is_ink {
                        total_ink += 1;
                        if in_lines[p] {
                            covered_ink += 1;
                        }
                    }
                    if in_lines[p] {
                        covered_px += 1;
                    }
                }
            }
            let share = if total_ink > 0 {
                covered_ink as f32 / total_ink as f32
            } else {
                0.0
            };
            let cover = if total_px > 0 {
                covered_px as f32 / total_px as f32
            } else {
                0.0
            };
            let inside: Vec<usize> = boxes
                .iter()
                .enumerate()
                .filter(|(_, b)| contains_center(r.box_, **b))
                .map(|(i, _)| i)
                .collect();
            let wordy_cnt = inside
                .iter()
                .filter(|&&i| texts[i].chars().filter(|c| c.is_alphabetic()).count() >= 2)
                .count();
            if (share >= TEXT_INK || cover >= TEXT_COVER)
                && !inside.is_empty()
                && (wordy_cnt as f32) >= TEXT_PICTURE_SHARE * inside.len() as f32
            {
                drop_flags[idx] = true;
            }
        }
    }

    regions
        .iter()
        .enumerate()
        .filter(|&(idx, _)| !drop_flags[idx] && !texty[idx])
        .map(|(_, r)| r.clone())
        .collect()
}

/// NMS-deduplicated table regions sorted top-to-bottom (`score >= 0.5`, `iou <= 0.6`).
#[must_use]
pub fn deduplicated_table_regions(regions: &[Region]) -> Vec<Region> {
    let mut cands: Vec<&Region> = regions
        .iter()
        .filter(|r| r.label == "table" && r.score >= ASSET_MIN_SCORE)
        .collect();
    cands.sort_by(|a, b| b.score.total_cmp(&a.score));
    let mut kept: Vec<Region> = Vec::new();
    for r in cands {
        if !kept.iter().any(|k| box_iou(k.box_, r.box_) > 0.6) {
            kept.push(r.clone());
        }
    }
    kept.sort_by(|a, b| a.box_[1].total_cmp(&b.box_[1]));
    kept
}

fn count_arabic_words(text: &str) -> usize {
    let mut words = 0usize;
    let mut run = 0usize;
    for c in text.chars() {
        if crate::english::is_arabic_letter(c) {
            run += 1;
        } else if !matches!(c, '\u{0610}'..='\u{061A}' | '\u{064B}'..='\u{065F}' | '\u{0670}') {
            if run >= 2 {
                words += 1;
            }
            run = 0;
        }
    }
    if run >= 2 {
        words += 1;
    }
    words
}

/// Groups line indices into horizontal visual rows (vertical centers within `0.5 * hm`).
#[must_use]
pub fn group_y_rows(ids: &[usize], boxes: &[Box4], hm: f32) -> Vec<Vec<usize>> {
    let mut sorted = ids.to_vec();
    sorted.sort_by(|&a, &b| {
        let ca = 0.5 * (boxes[a][1] + boxes[a][3]);
        let cb = 0.5 * (boxes[b][1] + boxes[b][3]);
        ca.total_cmp(&cb)
    });
    let mut out: Vec<(f32, Vec<usize>)> = Vec::new();
    for i in sorted {
        let cy = 0.5 * (boxes[i][1] + boxes[i][3]);
        if let Some(last) = out.last_mut()
            && (cy - last.0).abs() < 0.5 * hm
        {
            last.1.push(i);
            continue;
        }
        out.push((cy, vec![i]));
    }
    out.into_iter().map(|(_, v)| v).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fix1_table_priority_beats_smaller_overlapping_sharh() {
        let table = Region {
            label: "table".to_owned(),
            box_: [50.0, 100.0, 800.0, 600.0],
            score: 0.92,
        };
        let smaller_sharh = Region {
            label: "sharh".to_owned(),
            box_: [100.0, 150.0, 400.0, 220.0],
            score: 0.85,
        };
        let line_box = [150.0, 170.0, 350.0, 200.0];
        assert_eq!(hint_for_box(line_box, &[table, smaller_sharh]), LineRole::Table);
    }

    #[test]
    fn document_index_and_partial_texty_pictures_are_never_erased() {
        assert_eq!(region_label_to_role("document_index"), LineRole::Body);

        // Partial-page (< WHOLE_PAGE) picture containing 8 Arabic lines must be filtered out
        // so enclosed prose lines are not dropped as FigureText.
        let gray = GrayBuf::new(1000, 1400, 255);
        let pic = Region {
            label: "picture".to_owned(),
            box_: [50.0, 100.0, 950.0, 700.0], // ~38% of page (< 85% WHOLE_PAGE)
            score: 0.88,
        };
        let mut boxes = Vec::new();
        let mut texts = Vec::new();
        for k in 0..8 {
            let y = 120.0 + k as f32 * 60.0;
            boxes.push([100.0, y, 900.0, y + 30.0]);
            texts.push("تقرير التنمية الاقتصادية في اليمن".to_owned());
        }
        let filtered = filter_regions(&[pic], &boxes, &texts, &gray);
        assert!(filtered.is_empty(), "text-heavy picture should be dropped");
    }
}
