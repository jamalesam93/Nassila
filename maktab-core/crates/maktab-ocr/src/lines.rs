//! DBNet text-line detector (`book/lines.onnx`, PaddleOCR PP-OCRv5 mobile, Apache-2.0).
//!
//! Pure-Rust port of `waraqa/book/text_lines.py`:
//! - Resize keeping aspect ratio (max side 960, rounded to multiples of 32) + ImageNet norm
//! - Probability map thresholding (`0.3`), 8-connected components, convex hull + rotating-calipers
//!   minimum-area bounding rectangle, polygon mean score filter (`>= 0.6`)
//! - Exact analytical rectangle unclipping (`unclip_ratio = 1.5`) matching `pyclipper` `JT_ROUND`
//! - Small-image replicate-padding + upscaling (`height < 160`).

use std::path::Path;

use ndarray::Array4;
use ort::environment::Environment;
use ort::session::Session;
use ort::value::TensorRef;

use crate::manifest::OcrError;
use crate::preproc::{Box4, GrayBuf, resize_gray};
use crate::runtime::build_session;

const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const STD: [f32; 3] = [0.229, 0.224, 0.225];
const SMALL_HEIGHT: usize = 160;
const MAX_ZOOM: f64 = 4.0;
const SMALL_MARGIN: usize = 8;

/// Tunable DBNet post-processing thresholds matching Waraqa's `DBSettings`.
#[derive(Debug, Clone, Copy)]
pub struct DbSettings {
    pub long_side: usize,
    pub threshold: f32,
    pub box_threshold: f32,
    pub unclip_ratio: f32,
    pub max_candidates: usize,
    pub min_size: f32,
}

impl Default for DbSettings {
    fn default() -> Self {
        Self {
            long_side: 960,
            threshold: 0.3,
            box_threshold: 0.6,
            unclip_ratio: 1.5,
            max_candidates: 1000,
            min_size: 3.0,
        }
    }
}

/// ONNX wrapper for `book/lines.onnx`.
pub struct TextLineDetector {
    session: Session,
    input_name: String,
    settings: DbSettings,
}

impl TextLineDetector {
    pub fn load(env: &Environment, model_path: &Path, threads: usize) -> Result<Self, OcrError> {
        let session = build_session(env, model_path, threads)?;
        let input_name = session
            .inputs()
            .first()
            .map(|o| o.name().to_owned())
            .unwrap_or_else(|| "x".to_owned());
        Ok(Self {
            session,
            input_name,
            settings: DbSettings::default(),
        })
    }

    /// Detects axis-aligned text line bounding boxes `[x0, y0, x1, y1]` in page pixels.
    pub fn detect(&mut self, gray: &GrayBuf) -> Result<Vec<Box4>, OcrError> {
        if gray.is_empty() {
            return Ok(Vec::new());
        }
        if gray.height >= SMALL_HEIGHT {
            return self.detect_direct(gray);
        }

        // Small crop zoom-in path matching `TextLineDetector.detect`.
        let padded = gray.pad_replicate(SMALL_MARGIN, SMALL_MARGIN, SMALL_MARGIN, SMALL_MARGIN);
        let scale = (SMALL_HEIGHT as f64 / padded.height as f64).clamp(1.0, MAX_ZOOM);
        let big = if scale > 1.0 {
            let nw = (padded.width as f64 * scale).round() as usize;
            let nh = (padded.height as f64 * scale).round() as usize;
            resize_gray(&padded, nw, nh, true)
        } else {
            padded.clone()
        };
        let sx = big.width as f32 / padded.width as f32;
        let sy = big.height as f32 / padded.height as f32;
        let margin = SMALL_MARGIN as f32;
        let w = gray.width as f32;
        let h = gray.height as f32;

        let raw_boxes = self.detect_direct(&big)?;
        let mut out = Vec::with_capacity(raw_boxes.len());
        for b in raw_boxes {
            let x0 = (b[0] / sx - margin).max(0.0);
            let y0 = (b[1] / sy - margin).max(0.0);
            let x1 = (b[2] / sx - margin).min(w);
            let y1 = (b[3] / sy - margin).min(h);
            if x1 - x0 >= 2.0 && y1 - y0 >= 2.0 {
                out.push([x0, y0, x1, y1]);
            }
        }
        Ok(out)
    }

    fn detect_direct(&mut self, gray: &GrayBuf) -> Result<Vec<Box4>, OcrError> {
        let input = preprocess_dbnet(gray, self.settings.long_side);
        let tensor = TensorRef::from_array_view(input.view())
            .map_err(|e| OcrError::Ort(format!("lines input tensor failed: {e}")))?;
        let outputs = self
            .session
            .run(ort::inputs![self.input_name.as_str() => tensor])
            .map_err(|e| OcrError::Ort(format!("lines inference failed: {e}")))?;
        let prob_arr = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| OcrError::Ort(format!("lines output extract failed: {e}")))?;
        let shape = prob_arr.shape();
        if shape.len() != 4 {
            return Err(OcrError::Ort(format!(
                "unexpected lines output shape: {shape:?}"
            )));
        }
        let ph = shape[2];
        let pw = shape[3];
        let slice = prob_arr.as_slice().ok_or_else(|| {
            OcrError::Ort("lines output tensor is not contiguous".to_owned())
        })?;
        Ok(boxes_from_prob_map(
            slice,
            pw,
            ph,
            gray.width,
            gray.height,
            self.settings,
        ))
    }
}

fn preprocess_dbnet(gray: &GrayBuf, long_side: usize) -> Array4<f32> {
    let h = gray.height;
    let w = gray.width;
    let max_dim = h.max(w);
    let ratio = if max_dim > long_side {
        long_side as f64 / max_dim as f64
    } else {
        1.0
    };
    let rh = ((((h as f64 * ratio) as usize) as f64 / 32.0).round() as usize * 32).max(32);
    let rw = ((((w as f64 * ratio) as usize) as f64 / 32.0).round() as usize * 32).max(32);

    // Bilinear resize matching `cv2.resize` default.
    let resized = if rh != h || rw != w {
        let img = image::GrayImage::from_raw(w as u32, h as u32, gray.data.clone())
            .expect("dimensions match");
        let r = image::imageops::resize(
            &img,
            rw as u32,
            rh as u32,
            image::imageops::FilterType::Triangle,
        );
        r.into_raw()
    } else {
        gray.data.clone()
    };

    let mut out = Array4::<f32>::zeros((1, 3, rh, rw));
    for c in 0..3 {
        let mean = MEAN[c];
        let inv_std = 1.0 / STD[c];
        for y in 0..rh {
            let row_off = y * rw;
            for x in 0..rw {
                let v = f32::from(resized[row_off + x]) / 255.0;
                out[[0, c, y, x]] = (v - mean) * inv_std;
            }
        }
    }
    out
}

/// Decodes axis-aligned text line boxes from a DBNet `[ph, pw]` probability map.
#[must_use]
pub fn boxes_from_prob_map(
    prob: &[f32],
    pw: usize,
    ph: usize,
    orig_w: usize,
    orig_h: usize,
    settings: DbSettings,
) -> Vec<Box4> {
    if pw == 0 || ph == 0 || prob.len() < pw * ph {
        return Vec::new();
    }
    let sx = orig_w as f32 / pw as f32;
    let sy = orig_h as f32 / ph as f32;

    let components = connected_components_extreme_points(prob, pw, ph, settings.threshold, settings.max_candidates);
    let mut out = Vec::with_capacity(components.len());

    for pts in components {
        if pts.len() < 3 {
            continue;
        }
        let hull = convex_hull(&pts);
        if hull.len() < 3 {
            continue;
        }
        let rect = min_area_rect(&hull);
        let short_side = rect.w.min(rect.h);
        if short_side < settings.min_size {
            continue;
        }
        let corners = rect.corners();
        if mean_score_in_quad(prob, pw, ph, &corners) < settings.box_threshold {
            continue;
        }

        let unclipped = unclip_rect(&rect, settings.unclip_ratio);
        if unclipped.w.min(unclipped.h) < settings.min_size + 2.0 {
            continue;
        }
        let u_corners = unclipped.corners();
        let mut min_x = f32::INFINITY;
        let mut min_y = f32::INFINITY;
        let mut max_x = f32::NEG_INFINITY;
        let mut max_y = f32::NEG_INFINITY;
        for &(cx, cy) in &u_corners {
            let px = (cx * sx).round().clamp(0.0, orig_w as f32);
            let py = (cy * sy).round().clamp(0.0, orig_h as f32);
            min_x = min_x.min(px);
            min_y = min_y.min(py);
            max_x = max_x.max(px);
            max_y = max_y.max(py);
        }
        if max_x > min_x && max_y > min_y {
            out.push([min_x, min_y, max_x, max_y]);
        }
    }

    out
}

/// Extracts 8-connected components above `threshold`, returning each component's row-extreme
/// points `(min_x, y)` and `(max_x, y)` (which preserve the exact convex hull while keeping
/// hull computation `O(height)` per blob).
fn connected_components_extreme_points(
    prob: &[f32],
    pw: usize,
    ph: usize,
    threshold: f32,
    max_candidates: usize,
) -> Vec<Vec<(f32, f32)>> {
    let mut visited = vec![false; pw * ph];
    let mut stack: Vec<(usize, usize)> = Vec::new();
    let mut components: Vec<Vec<(f32, f32)>> = Vec::new();
    // Per-row min/max tracker reused across components.
    let mut row_min = vec![usize::MAX; ph];
    let mut row_max = vec![0usize; ph];
    let mut touched_rows: Vec<usize> = Vec::new();

    for y in 0..ph {
        let row_off = y * pw;
        for x in 0..pw {
            let idx = row_off + x;
            if visited[idx] || prob[idx] <= threshold {
                continue;
            }
            visited[idx] = true;
            stack.push((x, y));
            touched_rows.clear();

            while let Some((cx, cy)) = stack.pop() {
                if row_min[cy] == usize::MAX {
                    touched_rows.push(cy);
                    row_min[cy] = cx;
                    row_max[cy] = cx;
                } else {
                    if cx < row_min[cy] {
                        row_min[cy] = cx;
                    }
                    if cx > row_max[cy] {
                        row_max[cy] = cx;
                    }
                }

                let y0 = cy.saturating_sub(1);
                let y1 = (cy + 1).min(ph - 1);
                let x0 = cx.saturating_sub(1);
                let x1 = (cx + 1).min(pw - 1);
                for ny in y0..=y1 {
                    let n_off = ny * pw;
                    for nx in x0..=x1 {
                        let n_idx = n_off + nx;
                        if !visited[n_idx] && prob[n_idx] > threshold {
                            visited[n_idx] = true;
                            stack.push((nx, ny));
                        }
                    }
                }
            }

            let mut pts = Vec::with_capacity(touched_rows.len() * 2);
            for &ry in &touched_rows {
                let x_lo = row_min[ry];
                let x_hi = row_max[ry];
                pts.push((x_lo as f32, ry as f32));
                if x_hi != x_lo {
                    pts.push((x_hi as f32, ry as f32));
                }
                row_min[ry] = usize::MAX;
                row_max[ry] = 0;
            }
            components.push(pts);
            if components.len() >= max_candidates {
                return components;
            }
        }
    }

    components
}

/// Andrew's monotone chain convex hull (returns vertices in counter-clockwise order).
fn convex_hull(points: &[(f32, f32)]) -> Vec<(f32, f32)> {
    let mut pts = points.to_vec();
    pts.sort_by(|a, b| a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
    pts.dedup();
    if pts.len() <= 2 {
        return pts;
    }

    let cross = |o: (f32, f32), a: (f32, f32), b: (f32, f32)| -> f64 {
        f64::from(a.0 - o.0) * f64::from(b.1 - o.1) - f64::from(a.1 - o.1) * f64::from(b.0 - o.0)
    };

    let mut lower: Vec<(f32, f32)> = Vec::new();
    for &p in &pts {
        while lower.len() >= 2 && cross(lower[lower.len() - 2], lower[lower.len() - 1], p) <= 0.0 {
            lower.pop();
        }
        lower.push(p);
    }

    let mut upper: Vec<(f32, f32)> = Vec::new();
    for &p in pts.iter().rev() {
        while upper.len() >= 2 && cross(upper[upper.len() - 2], upper[upper.len() - 1], p) <= 0.0 {
            upper.pop();
        }
        upper.push(p);
    }

    lower.pop();
    upper.pop();
    lower.extend(upper);
    lower
}

/// Oriented minimum-area bounding rectangle defined by center, orthonormal axes `(ux, uy)`, `(vx, vy)`,
/// and full dimensions `(w, h)`.
#[derive(Debug, Clone, Copy)]
pub struct OrientedRect {
    pub cx: f32,
    pub cy: f32,
    pub ux: f32,
    pub uy: f32,
    pub vx: f32,
    pub vy: f32,
    pub w: f32,
    pub h: f32,
}

impl OrientedRect {
    /// Returns the 4 corners in counter-clockwise order around the perimeter.
    #[must_use]
    pub fn corners(&self) -> [(f32, f32); 4] {
        let hw = 0.5 * self.w;
        let hh = 0.5 * self.h;
        [
            (self.cx - hw * self.ux - hh * self.vx, self.cy - hw * self.uy - hh * self.vy),
            (self.cx + hw * self.ux - hh * self.vx, self.cy + hw * self.uy - hh * self.vy),
            (self.cx + hw * self.ux + hh * self.vx, self.cy + hw * self.uy + hh * self.vy),
            (self.cx - hw * self.ux + hh * self.vx, self.cy - hw * self.uy + hh * self.vy),
        ]
    }
}

/// Exact minimum-area enclosing rectangle of a convex polygon (equivalent to `cv2.minAreaRect`).
#[must_use]
pub fn min_area_rect(hull: &[(f32, f32)]) -> OrientedRect {
    let n = hull.len();
    let mut best_area = f64::INFINITY;
    let mut best = OrientedRect {
        cx: hull[0].0,
        cy: hull[0].1,
        ux: 1.0,
        uy: 0.0,
        vx: 0.0,
        vy: 1.0,
        w: 0.0,
        h: 0.0,
    };

    for i in 0..n {
        let p0 = hull[i];
        let p1 = hull[(i + 1) % n];
        let dx = f64::from(p1.0 - p0.0);
        let dy = f64::from(p1.1 - p0.1);
        let len = dx.hypot(dy);
        if len < 1e-9 {
            continue;
        }
        let ux = dx / len;
        let uy = dy / len;
        let vx = -uy;
        let vy = ux;

        let mut min_u = f64::INFINITY;
        let mut max_u = f64::NEG_INFINITY;
        let mut min_v = f64::INFINITY;
        let mut max_v = f64::NEG_INFINITY;
        for &(px, py) in hull {
            let pu = f64::from(px) * ux + f64::from(py) * uy;
            let pv = f64::from(px) * vx + f64::from(py) * vy;
            min_u = min_u.min(pu);
            max_u = max_u.max(pu);
            min_v = min_v.min(pv);
            max_v = max_v.max(pv);
        }

        let w = max_u - min_u;
        let h = max_v - min_v;
        let area = w * h;
        if area < best_area {
            best_area = area;
            let cu = 0.5 * (min_u + max_u);
            let cv = 0.5 * (min_v + max_v);
            best = OrientedRect {
                cx: (cu * ux + cv * vx) as f32,
                cy: (cu * uy + cv * vy) as f32,
                ux: ux as f32,
                uy: uy as f32,
                vx: vx as f32,
                vy: vy as f32,
                w: w as f32,
                h: h as f32,
            };
        }
    }

    best
}

/// Analytical DBNet polygon unclipping for an [`OrientedRect`]:
/// `distance = (W * H) * ratio / (2 * (W + H))`, expanding both width and height by `2 * distance`.
/// Mathematically identical to `pyclipper.PyclipperOffset` (`JT_ROUND`) followed by `minAreaRect`.
#[must_use]
pub fn unclip_rect(rect: &OrientedRect, ratio: f32) -> OrientedRect {
    let perim = 2.0 * (rect.w + rect.h);
    let dist = if perim > 1e-6 {
        (rect.w * rect.h * ratio) / perim
    } else {
        0.0
    };
    OrientedRect {
        w: rect.w + 2.0 * dist,
        h: rect.h + 2.0 * dist,
        ..*rect
    }
}

/// Computes the mean probability inside a convex 4-corner polygon (matching `cv2.fillPoly` + `cv2.mean`).
fn mean_score_in_quad(prob: &[f32], pw: usize, ph: usize, quad: &[(f32, f32); 4]) -> f32 {
    let mut min_x = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for &(x, y) in quad {
        min_x = min_x.min(x);
        max_x = max_x.max(x);
        min_y = min_y.min(y);
        max_y = max_y.max(y);
    }

    let x0 = (min_x.floor() as isize).clamp(0, (pw - 1) as isize) as usize;
    let x1 = (max_x.ceil() as isize).clamp(0, (pw - 1) as isize) as usize;
    let y0 = (min_y.floor() as isize).clamp(0, (ph - 1) as isize) as usize;
    let y1 = (max_y.ceil() as isize).clamp(0, (ph - 1) as isize) as usize;

    let mut sum = 0.0_f64;
    let mut count = 0usize;
    for y in y0..=y1 {
        let fy = y as f32;
        let row_off = y * pw;
        for x in x0..=x1 {
            let fx = x as f32;
            if point_in_convex_quad(fx, fy, quad) {
                sum += f64::from(prob[row_off + x]);
                count += 1;
            }
        }
    }
    if count == 0 {
        0.0
    } else {
        (sum / count as f64) as f32
    }
}

#[inline]
fn point_in_convex_quad(px: f32, py: f32, q: &[(f32, f32); 4]) -> bool {
    let mut has_pos = false;
    let mut has_neg = false;
    for i in 0..4 {
        let (ax, ay) = q[i];
        let (bx, by) = q[(i + 1) % 4];
        let cross = (bx - ax) * (py - ay) - (by - ay) * (px - ax);
        if cross > 1e-4 {
            has_pos = true;
        } else if cross < -1e-4 {
            has_neg = true;
        }
        if has_pos && has_neg {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dbnet_box_unclipping_matches_pyclipper_formula() {
        // 100x10 horizontal text line in prob map: area=1000, perimeter=220, ratio=1.5
        // distance = 1000 * 1.5 / 220 = 6.81818... -> expanded dims: 113.636 x 23.636
        let rect = OrientedRect {
            cx: 150.0,
            cy: 50.0,
            ux: 1.0,
            uy: 0.0,
            vx: 0.0,
            vy: 1.0,
            w: 100.0,
            h: 10.0,
        };
        let u = unclip_rect(&rect, 1.5);
        let expected_d = 1000.0 * 1.5 / 220.0;
        assert!((u.w - (100.0 + 2.0 * expected_d)).abs() < 1e-4);
        assert!((u.h - (10.0 + 2.0 * expected_d)).abs() < 1e-4);
    }

    #[test]
    fn dbnet_boxes_from_synthetic_prob_map() {
        let pw = 128usize;
        let ph = 64usize;
        let mut prob = vec![0.0_f32; pw * ph];
        // Synthetic horizontal text line blob at x in [20..100], y in [25..33]
        for y in 25..=33 {
            for x in 20..=100 {
                prob[y * pw + x] = 0.92;
            }
        }
        let boxes = boxes_from_prob_map(&prob, pw, ph, 256, 128, DbSettings::default());
        assert_eq!(boxes.len(), 1);
        let b = boxes[0];
        // Unclipped box should expand beyond raw scaled [40, 50, 200, 66]
        assert!(b[0] < 40.0);
        assert!(b[2] > 200.0);
        assert!(b[1] < 50.0);
        assert!(b[3] > 66.0);
    }
}
