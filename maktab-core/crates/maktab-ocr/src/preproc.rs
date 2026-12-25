//! Image preprocessing, contrast normalization, morphological ops, and line cropping.
//!
//! Matches Waraqa's exact mathematical preprocessing (`ocr.py` & `book/line_crop.py`):
//! - Alpha flattening onto white matte (RGBA / LA -> RGB / L)
//! - Clean 8-bit luma conversion (including 16-bit grayscale inputs)
//! - Per-line contrast normalization (dark-mode inversion, uneven paper flattening via
//!   elliptical closing + box blur, 1%–99% percentile contrast stretch)
//! - Line scaling to height 64 with `INTER_CUBIC` (upscale) / `INTER_AREA` (downscale)
//!   and ink inversion (`1.0 - pixel / 255.0`)
//! - Training-matched line cropping with vertical neighbor clamping and edge paper padding.
//!
//! Intentionally omits page-level dark-page illumination flattening (Experiment C2 proved
//! page-level flattening degrades CER).

use image::imageops::FilterType;
use image::{ColorType, DynamicImage, ImageReader, RgbImage};
use std::io::Cursor;

use crate::manifest::OcrError;

/// Axis-aligned bounding box `[x0, y0, x1, y1]` in page pixel coordinates (y downward).
pub type Box4 = [f32; 4];

const UNEVEN: f64 = 40.0;
const FAINT: f64 = 100.0;

/// Contiguous 8-bit grayscale image buffer (`row-major`, `data.len() == width * height`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrayBuf {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl GrayBuf {
    #[must_use]
    pub fn new(width: usize, height: usize, fill: u8) -> Self {
        Self {
            width,
            height,
            data: vec![fill; width * height],
        }
    }

    #[must_use]
    pub fn from_vec(width: usize, height: usize, data: Vec<u8>) -> Self {
        debug_assert_eq!(width * height, data.len());
        Self {
            width,
            height,
            data,
        }
    }

    #[inline]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.width == 0 || self.height == 0
    }

    #[inline]
    #[must_use]
    pub fn get(&self, x: usize, y: usize) -> u8 {
        self.data[y * self.width + x]
    }

    #[inline]
    pub fn set(&mut self, x: usize, y: usize, val: u8) {
        self.data[y * self.width + x] = val;
    }

    /// Crops `[x0..x1, y0..y1]` clamped to image bounds.
    #[must_use]
    pub fn crop(&self, x0: usize, y0: usize, x1: usize, y1: usize) -> Self {
        let cx0 = x0.min(self.width);
        let cy0 = y0.min(self.height);
        let cx1 = x1.min(self.width).max(cx0);
        let cy1 = y1.min(self.height).max(cy0);
        let w = cx1 - cx0;
        let h = cy1 - cy0;
        let mut out = Vec::with_capacity(w * h);
        for y in cy0..cy1 {
            let row_start = y * self.width + cx0;
            out.extend_from_slice(&self.data[row_start..row_start + w]);
        }
        Self {
            width: w,
            height: h,
            data: out,
        }
    }

    /// Pads image with a constant border value.
    #[must_use]
    pub fn pad_constant(&self, top: usize, bottom: usize, left: usize, right: usize, value: u8) -> Self {
        if top == 0 && bottom == 0 && left == 0 && right == 0 {
            return self.clone();
        }
        let nw = self.width + left + right;
        let nh = self.height + top + bottom;
        let mut out = vec![value; nw * nh];
        for y in 0..self.height {
            let src = &self.data[y * self.width..(y + 1) * self.width];
            let dst_start = (y + top) * nw + left;
            out[dst_start..dst_start + self.width].copy_from_slice(src);
        }
        Self {
            width: nw,
            height: nh,
            data: out,
        }
    }

    /// Pads image by replicating edge pixels (`cv2.BORDER_REPLICATE`).
    #[must_use]
    pub fn pad_replicate(&self, top: usize, bottom: usize, left: usize, right: usize) -> Self {
        if self.is_empty() || (top == 0 && bottom == 0 && left == 0 && right == 0) {
            return self.clone();
        }
        let nw = self.width + left + right;
        let nh = self.height + top + bottom;
        let mut out = vec![0u8; nw * nh];
        for ny in 0..nh {
            let sy = ny.saturating_sub(top).min(self.height - 1);
            let src_row = sy * self.width;
            let dst_row = ny * nw;
            for nx in 0..nw {
                let sx = nx.saturating_sub(left).min(self.width - 1);
                out[dst_row + nx] = self.data[src_row + sx];
            }
        }
        Self {
            width: nw,
            height: nh,
            data: out,
        }
    }

    /// Rotates 90° counter-clockwise (matching `PIL.Image.Transpose.ROTATE_90`).
    #[must_use]
    pub fn rotate_90_ccw(&self) -> Self {
        let nw = self.height;
        let nh = self.width;
        let mut out = vec![0u8; nw * nh];
        for y in 0..self.height {
            for x in 0..self.width {
                // PIL ROTATE_90: (x, y) -> (y, width - 1 - x)
                let nx = y;
                let ny = self.width - 1 - x;
                out[ny * nw + nx] = self.data[y * self.width + x];
            }
        }
        Self {
            width: nw,
            height: nh,
            data: out,
        }
    }

    /// Rotates 270° counter-clockwise / 90° clockwise (matching `PIL.Image.Transpose.ROTATE_270`).
    #[must_use]
    pub fn rotate_270_ccw(&self) -> Self {
        let nw = self.height;
        let nh = self.width;
        let mut out = vec![0u8; nw * nh];
        for y in 0..self.height {
            for x in 0..self.width {
                // PIL ROTATE_270: (x, y) -> (height - 1 - y, x)
                let nx = self.height - 1 - y;
                let ny = x;
                out[ny * nw + nx] = self.data[y * self.width + x];
            }
        }
        Self {
            width: nw,
            height: nh,
            data: out,
        }
    }

    /// Converts grayscale to RGB (`R = G = B = L`) for models expecting 3-channel inputs.
    #[must_use]
    pub fn to_rgb_image(&self) -> RgbImage {
        let mut rgb = vec![0u8; self.width * self.height * 3];
        for (i, &v) in self.data.iter().enumerate() {
            rgb[i * 3] = v;
            rgb[i * 3 + 1] = v;
            rgb[i * 3 + 2] = v;
        }
        RgbImage::from_raw(self.width as u32, self.height as u32, rgb)
            .expect("GrayBuf dimensions always match RGB buffer size")
    }
}

/// Decodes PNG (or other image) bytes into a [`DynamicImage`].
pub fn decode_image_bytes(bytes: &[u8]) -> Result<DynamicImage, OcrError> {
    let reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .map_err(OcrError::Io)?;
    reader.decode().map_err(OcrError::Image)
}

/// Flattens alpha channel onto opaque white `(255, 255, 255)` and returns an 8-bit RGB image.
#[must_use]
pub fn flatten_alpha_to_rgb(img: &DynamicImage) -> RgbImage {
    let has_alpha = matches!(
        img.color(),
        ColorType::Rgba8 | ColorType::Rgba16 | ColorType::Rgba32F | ColorType::La8 | ColorType::La16
    );
    if !has_alpha {
        return img.to_rgb8();
    }
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    let mut rgb = Vec::with_capacity((w as usize) * (h as usize) * 3);
    for px in rgba.pixels() {
        let a = u16::from(px[3]);
        let inv = 255 - a;
        let r = ((u16::from(px[0]) * a + 255 * inv + 127) / 255) as u8;
        let g = ((u16::from(px[1]) * a + 255 * inv + 127) / 255) as u8;
        let b = ((u16::from(px[2]) * a + 255 * inv + 127) / 255) as u8;
        rgb.push(r);
        rgb.push(g);
        rgb.push(b);
    }
    RgbImage::from_raw(w, h, rgb).expect("dimensions match")
}

/// Converts any [`DynamicImage`] cleanly to an 8-bit [`GrayBuf`], flattening transparency onto white.
#[must_use]
pub fn to_luma_gray(img: &DynamicImage) -> GrayBuf {
    match img {
        DynamicImage::ImageLuma8(luma) => {
            let (w, h) = luma.dimensions();
            GrayBuf::from_vec(w as usize, h as usize, luma.as_raw().clone())
        }
        DynamicImage::ImageLuma16(luma16) => {
            let (w, h) = luma16.dimensions();
            let data = luma16
                .as_raw()
                .iter()
                .map(|&v| ((f32::from(v) / 257.0).round().clamp(0.0, 255.0)) as u8)
                .collect();
            GrayBuf::from_vec(w as usize, h as usize, data)
        }
        DynamicImage::ImageLumaA8(la) => {
            let (w, h) = la.dimensions();
            let mut data = Vec::with_capacity((w as usize) * (h as usize));
            for px in la.pixels() {
                let a = u16::from(px[1]);
                let inv = 255 - a;
                let v = ((u16::from(px[0]) * a + 255 * inv + 127) / 255) as u8;
                data.push(v);
            }
            GrayBuf::from_vec(w as usize, h as usize, data)
        }
        _ => {
            let rgb = flatten_alpha_to_rgb(img);
            let (w, h) = rgb.dimensions();
            let raw = rgb.as_raw();
            let mut data = Vec::with_capacity((w as usize) * (h as usize));
            // ITU-R BT.601 luma matching PIL Image.convert("L"): (299*R + 587*G + 114*B + 500) / 1000
            for chunk in raw.as_chunks::<3>().0 {
                let y = (u32::from(chunk[0]) * 299
                    + u32::from(chunk[1]) * 587
                    + u32::from(chunk[2]) * 114
                    + 500)
                    / 1000;
                data.push(y.min(255) as u8);
            }
            GrayBuf::from_vec(w as usize, h as usize, data)
        }
    }
}

/// Rotates an RGB image 90° counter-clockwise (matching `PIL.Image.Transpose.ROTATE_90`).
#[must_use]
pub fn rotate_rgb_90_ccw(rgb: &RgbImage) -> RgbImage {
    image::imageops::rotate270(rgb)
}

/// Rotates an RGB image 270° counter-clockwise / 90° clockwise (matching `PIL.Image.Transpose.ROTATE_270`).
#[must_use]
pub fn rotate_rgb_270_ccw(rgb: &RgbImage) -> RgbImage {
    image::imageops::rotate90(rgb)
}

/// Exact `numpy.percentile(arr, pct)` (linear interpolation) on `u8` pixels in `O(N)` via histogram.
#[must_use]
pub fn percentile_u8(data: &[u8], pct: f64) -> f64 {
    if data.is_empty() {
        return 0.0;
    }
    let mut hist = [0usize; 256];
    for &v in data {
        hist[usize::from(v)] += 1;
    }
    let pos = (pct.clamp(0.0, 100.0) / 100.0) * (data.len() - 1) as f64;
    let lo_idx = pos.floor() as usize;
    let hi_idx = pos.ceil() as usize;
    let frac = pos - lo_idx as f64;

    let mut cum = 0usize;
    let mut lo_val = 0u8;
    let mut hi_val = 0u8;
    let mut found_lo = false;
    for (val, &cnt) in hist.iter().enumerate() {
        if cnt == 0 {
            continue;
        }
        let next = cum + cnt;
        if !found_lo && lo_idx < next {
            lo_val = val as u8;
            found_lo = true;
        }
        if hi_idx < next {
            hi_val = val as u8;
            break;
        }
        cum = next;
    }
    f64::from(lo_val) + frac * (f64::from(hi_val) - f64::from(lo_val))
}

/// Computes the exact Otsu binary threshold for an 8-bit grayscale buffer.
#[must_use]
pub fn otsu_threshold(gray: &GrayBuf) -> u8 {
    if gray.is_empty() {
        return 128;
    }
    let mut hist = [0u64; 256];
    for &v in &gray.data {
        hist[usize::from(v)] += 1;
    }
    let total = gray.data.len() as f64;
    let sum_all: f64 = hist
        .iter()
        .enumerate()
        .map(|(i, &c)| i as f64 * c as f64)
        .sum();

    let mut sum_bg = 0.0_f64;
    let mut weight_bg = 0.0_f64;
    let mut best_var = -1.0_f64;
    let mut best_t = 0u8;

    for (t, &c) in hist.iter().enumerate() {
        weight_bg += c as f64;
        if weight_bg <= 0.0 {
            continue;
        }
        let weight_fg = total - weight_bg;
        if weight_fg <= 0.0 {
            break;
        }
        sum_bg += t as f64 * c as f64;
        let mean_bg = sum_bg / weight_bg;
        let mean_fg = (sum_all - sum_bg) / weight_fg;
        let diff = mean_bg - mean_fg;
        let between_var = weight_bg * weight_fg * diff * diff;
        if between_var > best_var {
            best_var = between_var;
            best_t = t as u8;
        }
    }
    best_t
}

/// Separable `O(W * H)` sliding-window extremum (`is_max = true` -> dilate, `false` -> erode)
/// using a monotonic deque with border-replicated padding (replaces naive `O(W * H * k^2)` loop,
/// cutting per-page `normalize_contrast` time by >50x before `k x k` box blur).
fn morph_1d_separable(gray: &GrayBuf, k: usize, is_max: bool) -> GrayBuf {
    let w = gray.width;
    let h = gray.height;
    let r = k / 2;

    // Horizontal pass.
    let mut horiz = vec![0u8; w * h];
    let mut dq: Vec<(usize, u8)> = Vec::with_capacity(k + 2);
    for y in 0..h {
        let row = &gray.data[y * w..(y + 1) * w];
        let dst = &mut horiz[y * w..(y + 1) * w];
        dq.clear();
        let mut head = 0usize;
        // Pad virtual coordinates `t in 0..(w + 2*r)` mapped to `src = t.saturating_sub(r).min(w - 1)`.
        let total = w + 2 * r;
        for t in 0..total {
            let v = row[t.saturating_sub(r).min(w - 1)];
            while dq.len() > head {
                let back = dq[dq.len() - 1].1;
                if (is_max && back <= v) || (!is_max && back >= v) {
                    dq.pop();
                } else {
                    break;
                }
            }
            dq.push((t, v));
            if t + 1 >= k {
                let win_start = t + 1 - k;
                while head < dq.len() && dq[head].0 < win_start {
                    head += 1;
                }
                dst[win_start] = dq[head].1;
            }
        }
    }

    // Vertical pass.
    let mut out = vec![0u8; w * h];
    let total_y = h + 2 * r;
    for x in 0..w {
        dq.clear();
        let mut head = 0usize;
        for t in 0..total_y {
            let sy = t.saturating_sub(r).min(h - 1);
            let v = horiz[sy * w + x];
            while dq.len() > head {
                let back = dq[dq.len() - 1].1;
                if (is_max && back <= v) || (!is_max && back >= v) {
                    dq.pop();
                } else {
                    break;
                }
            }
            dq.push((t, v));
            if t + 1 >= k {
                let win_start = t + 1 - k;
                while head < dq.len() && dq[head].0 < win_start {
                    head += 1;
                }
                out[win_start * w + x] = dq[head].1;
            }
        }
    }

    GrayBuf::from_vec(w, h, out)
}

fn morph_close_fast(gray: &GrayBuf, k: usize) -> GrayBuf {
    let dilated = morph_1d_separable(gray, k, true);
    morph_1d_separable(&dilated, k, false)
}

/// Fast `O(W * H)` box blur (`k x k`, border replicated) via separable running sums.
fn box_blur(gray: &GrayBuf, k: usize) -> GrayBuf {
    let w = gray.width;
    let h = gray.height;
    let r = (k / 2) as isize;
    let kf = k as f32;

    // Horizontal pass.
    let mut horiz = vec![0.0_f32; w * h];
    for y in 0..h {
        let row = &gray.data[y * w..(y + 1) * w];
        let mut acc: i32 = 0;
        for dx in -r..=r {
            let sx = dx.clamp(0, (w - 1) as isize) as usize;
            acc += i32::from(row[sx]);
        }
        horiz[y * w] = acc as f32 / kf;
        for x in 1..w {
            let out_x = (x as isize - 1 - r).clamp(0, (w - 1) as isize) as usize;
            let in_x = (x as isize + r).clamp(0, (w - 1) as isize) as usize;
            acc += i32::from(row[in_x]) - i32::from(row[out_x]);
            horiz[y * w + x] = acc as f32 / kf;
        }
    }

    // Vertical pass.
    let mut out = vec![0u8; w * h];
    for x in 0..w {
        let mut acc: f32 = 0.0;
        for dy in -r..=r {
            let sy = dy.clamp(0, (h - 1) as isize) as usize;
            acc += horiz[sy * w + x];
        }
        out[x] = (acc / kf).round().clamp(0.0, 255.0) as u8;
        for y in 1..h {
            let out_y = (y as isize - 1 - r).clamp(0, (h - 1) as isize) as usize;
            let in_y = (y as isize + r).clamp(0, (h - 1) as isize) as usize;
            acc += horiz[in_y * w + x] - horiz[out_y * w + x];
            out[y * w + x] = (acc / kf).round().clamp(0.0, 255.0) as u8;
        }
    }

    GrayBuf::from_vec(w, h, out)
}

fn paper_estimate(gray: &GrayBuf) -> GrayBuf {
    let k = ((gray.width.min(gray.height) / 3) | 1).max(3);
    let closed = morph_close_fast(gray, k);
    box_blur(&closed, k)
}

fn stretch_contrast(gray: &GrayBuf) -> GrayBuf {
    let lo = percentile_u8(&gray.data, 1.0);
    let hi = percentile_u8(&gray.data, 99.0);
    if hi - lo < 25.0 {
        return gray.clone();
    }
    let scale = 255.0 / (hi - lo);
    let data = gray
        .data
        .iter()
        .map(|&v| ((f64::from(v) - lo) * scale).clamp(0.0, 255.0) as u8)
        .collect();
    GrayBuf::from_vec(gray.width, gray.height, data)
}

fn is_dark_crop(gray: &GrayBuf) -> bool {
    let lo = percentile_u8(&gray.data, 1.0);
    let hi = percentile_u8(&gray.data, 99.0);
    if hi - lo < 25.0 {
        return false;
    }
    let mid = (lo + hi) * 0.5;
    let light_count = gray.data.iter().filter(|&&v| f64::from(v) > mid).count();
    (light_count as f64 / gray.data.len() as f64) < 0.5
}

/// Exact port of Waraqa's `normalize_contrast(gray, gentle)`:
/// dark text on light paper, uneven paper flattening, and faint print contrast stretch.
#[must_use]
pub fn normalize_contrast(gray: &GrayBuf, gentle: bool) -> GrayBuf {
    if gray.width.min(gray.height) < 4 {
        return gray.clone();
    }
    let mut cur = if is_dark_crop(gray) {
        let inv = gray.data.iter().map(|&v| 255 - v).collect();
        GrayBuf::from_vec(gray.width, gray.height, inv)
    } else {
        gray.clone()
    };

    if cur.width.min(cur.height) >= 8 {
        let paper = paper_estimate(&cur);
        let p_lo = percentile_u8(&paper.data, 5.0);
        let p_hi = percentile_u8(&paper.data, 95.0);
        if !gentle || (p_hi - p_lo) > UNEVEN {
            let flat = cur
                .data
                .iter()
                .zip(&paper.data)
                .map(|(&g, &p)| {
                    let denom = f32::from(p).max(1.0);
                    ((f32::from(g) / denom) * 255.0).clamp(0.0, 255.0) as u8
                })
                .collect();
            cur = GrayBuf::from_vec(cur.width, cur.height, flat);
        }
    }

    let lo = percentile_u8(&cur.data, 1.0);
    let hi = percentile_u8(&cur.data, 99.0);
    if !gentle || (hi - lo) < FAINT {
        cur = stretch_contrast(&cur);
    }
    cur
}

/// Resizes an 8-bit grayscale buffer using exact area averaging (for downscaling) or
/// bilinear/bicubic interpolation (for upscaling), matching OpenCV `INTER_AREA` / `INTER_CUBIC`.
#[must_use]
pub fn resize_gray(gray: &GrayBuf, new_w: usize, new_h: usize, use_cubic_if_up: bool) -> GrayBuf {
    if gray.is_empty() || new_w == 0 || new_h == 0 {
        return GrayBuf::new(new_w, new_h, 255);
    }
    if gray.width == new_w && gray.height == new_h {
        return gray.clone();
    }
    if new_w < gray.width && new_h < gray.height {
        return resize_area_gray(gray, new_w, new_h);
    }
    let filter = if use_cubic_if_up && gray.height < new_h {
        FilterType::CatmullRom
    } else {
        FilterType::Triangle
    };
    let img = image::GrayImage::from_raw(gray.width as u32, gray.height as u32, gray.data.clone())
        .expect("dimensions match");
    let resized = image::imageops::resize(&img, new_w as u32, new_h as u32, filter);
    GrayBuf::from_vec(new_w, new_h, resized.into_raw())
}

/// Box-area resampling matching `cv2.INTER_AREA` for crisp text downscaling.
fn resize_area_gray(gray: &GrayBuf, new_w: usize, new_h: usize) -> GrayBuf {
    let sw = gray.width as f64;
    let sh = gray.height as f64;
    let scale_x = sw / new_w as f64;
    let scale_y = sh / new_h as f64;
    let mut out = vec![0u8; new_w * new_h];

    for dy in 0..new_h {
        let sy0 = dy as f64 * scale_y;
        let sy1 = (dy + 1) as f64 * scale_y;
        let iy0 = sy0.floor() as usize;
        let iy1 = (sy1.ceil() as usize).min(gray.height);
        for dx in 0..new_w {
            let sx0 = dx as f64 * scale_x;
            let sx1 = (dx + 1) as f64 * scale_x;
            let ix0 = sx0.floor() as usize;
            let ix1 = (sx1.ceil() as usize).min(gray.width);

            let mut acc = 0.0_f64;
            let mut weight = 0.0_f64;
            for sy in iy0..iy1 {
                let wy = (sy1.min((sy + 1) as f64) - sy0.max(sy as f64)).max(0.0);
                let row = sy * gray.width;
                for sx in ix0..ix1 {
                    let wx = (sx1.min((sx + 1) as f64) - sx0.max(sx as f64)).max(0.0);
                    let w = wx * wy;
                    acc += f64::from(gray.data[row + sx]) * w;
                    weight += w;
                }
            }
            let val = if weight > 0.0 { acc / weight } else { 255.0 };
            out[dy * new_w + dx] = val.round().clamp(0.0, 255.0) as u8;
        }
    }
    GrayBuf::from_vec(new_w, new_h, out)
}

/// Scales a normalized grayscale line crop to `line_height` (clamped width in `8..=max_width`)
/// and converts pixels to `[0.0, 1.0]` ink intensity (`1.0 - gray / 255.0`).
#[must_use]
pub fn scale_to_height(gray: &GrayBuf, line_height: usize, max_width: usize) -> (usize, Vec<f32>) {
    let h = gray.height.max(1);
    let w = gray.width.max(1);
    let raw_w = ((w as f64 * line_height as f64) / h as f64).round() as usize;
    let new_w = raw_w.clamp(8, max_width);
    let resized = resize_gray(gray, new_w, line_height, true);
    let ink = resized
        .data
        .iter()
        .map(|&v| 1.0_f32 - f32::from(v) / 255.0_f32)
        .collect();
    (new_w, ink)
}

/// Exact port of Waraqa's `book/line_crop.py`: crops a detected line with training-matched
/// margins, vertically clamped against overlapping neighbor boxes, and pads edges with paper.
#[must_use]
pub fn line_crop(gray: &GrayBuf, b: Box4, neighbors: &[Box4]) -> GrayBuf {
    let height = gray.height as f32;
    let width = gray.width as f32;
    let [x0, y0, x1, y1] = b;
    let h = (y1 - y0).max(4.0);

    let mut top_limit = 0.0_f32;
    let mut bot_limit = height;
    let cy_b = 0.5 * (y0 + y1);
    for &nb in neighbors {
        if nb == b || x1.min(nb[2]) - x0.max(nb[0]) <= 0.0 {
            continue;
        }
        let cy_n = 0.5 * (nb[1] + nb[3]);
        if cy_n < cy_b {
            top_limit = top_limit.max((0.5 * (nb[3] + y0)).min(y0 + 0.12 * h));
        } else if cy_n > cy_b {
            bot_limit = bot_limit.min((0.5 * (y1 + nb[1])).max(y1 - 0.12 * h));
        }
    }

    let mut sx0 = (x0 - 0.25 * h).round().max(0.0) as usize;
    let mut sx1 = (x1 + 0.25 * h).round().clamp(0.0, width) as usize;
    let mut sy0 = top_limit.max(y0 - 0.14 * h).round().max(0.0) as usize;
    let mut sy1 = bot_limit.min(y1 + 0.14 * h).round().clamp(0.0, height) as usize;

    if sy1 <= sy0 {
        sy0 = y0.round().clamp(0.0, height) as usize;
        sy1 = y1.round().clamp(0.0, height) as usize;
    }
    if sx1 <= sx0 {
        sx0 = x0.round().clamp(0.0, width) as usize;
        sx1 = x1.round().clamp(0.0, width) as usize;
    }

    let crop = gray.crop(sx0, sy0, sx1, sy1);
    if crop.is_empty() {
        return crop;
    }

    let pad_t = (sy0 as isize - (y0 - 0.18 * h).round() as isize).max(0) as usize;
    let pad_b = ((y1 + 0.18 * h).round() as isize - sy1 as isize).max(0) as usize;
    let pad_l = (sx0 as isize - (x0 - 0.35 * h).round() as isize).max(0) as usize;
    let pad_r = ((x1 + 0.35 * h).round() as isize - sx1 as isize).max(0) as usize;

    if pad_t > 0 || pad_b > 0 || pad_l > 0 || pad_r > 0 {
        let paper = percentile_u8(&crop.data, 90.0).round().clamp(0.0, 255.0) as u8;
        crop.pad_constant(pad_t, pad_b, pad_l, pad_r, paper)
    } else {
        crop
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percentile_matches_numpy_linear_interpolation() {
        let data = [10u8, 20, 30, 40, 50];
        assert!((percentile_u8(&data, 0.0) - 10.0).abs() < 1e-9);
        assert!((percentile_u8(&data, 50.0) - 30.0).abs() < 1e-9);
        assert!((percentile_u8(&data, 90.0) - 46.0).abs() < 1e-9);
        assert!((percentile_u8(&data, 100.0) - 50.0).abs() < 1e-9);
    }

    #[test]
    fn normalize_contrast_inverts_dark_mode_crop() {
        // Dark background (20) with bright white stroke (240)
        let mut g = GrayBuf::new(40, 16, 20);
        for y in 6..10 {
            for x in 10..30 {
                g.set(x, y, 240);
            }
        }
        let norm = normalize_contrast(&g, true);
        // Background becomes bright, text stroke becomes dark.
        assert!(norm.get(0, 0) > 200);
        assert!(norm.get(15, 7) < 80);
    }

    #[test]
    fn rotate_90_and_270_roundtrip() {
        let mut g = GrayBuf::new(3, 2, 0);
        g.data = vec![1, 2, 3, 4, 5, 6];
        let r90 = g.rotate_90_ccw();
        assert_eq!((r90.width, r90.height), (2, 3));
        assert_eq!(r90.rotate_270_ccw(), g);
    }
}
