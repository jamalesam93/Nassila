//! On-demand PDF page rasterization behind [`PdfRasterizer`].
//!
//! Default backend: pure-Rust [`HayroRasterizer`] (`hayro = "0.10"`, MIT/Apache-2.0)
//! paired with [`image`] (`0.25`) PNG encoding — zero C++/PDFium DLLs required.

use serde::{Deserialize, Serialize};

use crate::PdfError;

/// A single 1-indexed PDF page rasterized to PNG bytes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RasterizedPage {
    /// 1-indexed page number.
    pub page: u32,
    /// Raster width in pixels.
    pub width: u32,
    /// Raster height in pixels.
    pub height: u32,
    /// Encoded PNG payload (RGB8 on opaque white background).
    pub png_bytes: Vec<u8>,
}

/// Pluggable PDF rasterizer that renders only the requested 1-indexed pages.
pub trait PdfRasterizer {
    /// Rasterizes the requested 1-indexed `pages` of `pdf_bytes` at `dpi` dots per inch.
    fn rasterize_pages(
        &self,
        pdf_bytes: &[u8],
        pages: &[u32],
        dpi: u32,
    ) -> Result<Vec<RasterizedPage>, PdfError>;

    /// Convenience helper to rasterize a single 1-indexed page at `dpi`.
    fn rasterize_page(
        &self,
        pdf_bytes: &[u8],
        page: u32,
        dpi: u32,
    ) -> Result<RasterizedPage, PdfError> {
        let mut rendered = self.rasterize_pages(pdf_bytes, &[page], dpi)?;
        rendered
            .pop()
            .ok_or_else(|| PdfError::Rasterize(format!("rasterizer returned no image for page {page}")))
    }
}

/// Pure-Rust PDF rasterizer powered by `hayro 0.10` + `image 0.25`.
#[cfg(feature = "raster-hayro")]
#[derive(Debug, Default, Clone, Copy)]
pub struct HayroRasterizer;

#[cfg(feature = "raster-hayro")]
impl HayroRasterizer {
    /// Creates a new [`HayroRasterizer`].
    #[must_use]
    pub const fn new() -> Self {
        Self
    }
}

#[cfg(feature = "raster-hayro")]
impl PdfRasterizer for HayroRasterizer {
    fn rasterize_pages(
        &self,
        pdf_bytes: &[u8],
        pages: &[u32],
        dpi: u32,
    ) -> Result<Vec<RasterizedPage>, PdfError> {
        use hayro::hayro_interpret::InterpreterSettings;
        use hayro::hayro_syntax::Pdf;
        use hayro::vello_cpu::color::palette::css::WHITE;
        use hayro::{PixmapSettings, RenderCache, RenderSettings, render};
        use image::codecs::png::PngEncoder;
        use image::{ExtendedColorType, ImageEncoder};

        if dpi == 0 {
            return Err(PdfError::Rasterize("dpi must be greater than 0".to_owned()));
        }
        if pages.is_empty() {
            return Ok(Vec::new());
        }

        // Repair degenerate Form XObject /BBox [0 0 0 0] before rasterizing so pages
        // drawn through repaired forms never render blank.
        let owned_bytes = match pdf_inspector::widen_degenerate_form_bboxes_mem(pdf_bytes) {
            Ok(Some(repaired)) => repaired,
            _ => pdf_bytes.to_vec(),
        };

        let pdf = Pdf::new(owned_bytes)
            .map_err(|err| PdfError::Rasterize(format!("hayro failed to parse PDF: {err}")))?;

        let pdf_pages = pdf.pages();
        let total_pages = pdf_pages.len();

        let cache = RenderCache::new();
        let interpreter_settings = InterpreterSettings::default();
        let render_settings = RenderSettings::default();
        let base_scale = dpi as f32 / 72.0;

        let mut out = Vec::with_capacity(pages.len());

        for &page_1idx in pages {
            if page_1idx == 0 || (page_1idx as usize) > total_pages {
                return Err(PdfError::Rasterize(format!(
                    "requested page {page_1idx} is out of bounds (document has {total_pages} pages)"
                )));
            }

            let page = &pdf_pages[(page_1idx - 1) as usize];
            let (raw_w, raw_h) = page.render_dimensions();
            let max_dim = raw_w.max(raw_h).max(1.0);
            // hayro::render casts (width * scale) as u16; cap scale safely below u16::MAX.
            let max_safe_scale = (f32::from(u16::MAX - 1)) / max_dim;
            let scale = base_scale.min(max_safe_scale).max(1.0 / max_dim);

            let pixmap_settings = PixmapSettings {
                x_scale: scale,
                y_scale: scale,
                bg_color: WHITE,
            };

            let pixmap = render(
                page,
                &cache,
                &interpreter_settings,
                &render_settings,
                &pixmap_settings,
            );

            let width = u32::from(pixmap.width());
            let height = u32::from(pixmap.height());
            if width == 0 || height == 0 {
                return Err(PdfError::Rasterize(format!(
                    "hayro produced empty {width}x{height} pixmap for page {page_1idx}"
                )));
            }

            // Convert opaque premultiplied RGBA8 (rendered over WHITE) into packed RGB8.
            let rgba = pixmap.data_as_u8_slice();
            let pixel_count = (width as usize) * (height as usize);
            let mut rgb = Vec::with_capacity(pixel_count * 3);
            for px in rgba.as_chunks::<4>().0 {
                let a = px[3];
                if a == 255 {
                    rgb.push(px[0]);
                    rgb.push(px[1]);
                    rgb.push(px[2]);
                } else {
                    // Composite premultiplied pixel over opaque white (255, 255, 255).
                    let inv_a = 255u16 - u16::from(a);
                    rgb.push((u16::from(px[0]) + inv_a).min(255) as u8);
                    rgb.push((u16::from(px[1]) + inv_a).min(255) as u8);
                    rgb.push((u16::from(px[2]) + inv_a).min(255) as u8);
                }
            }

            let mut png_bytes = Vec::new();
            let encoder = PngEncoder::new(&mut png_bytes);
            encoder
                .write_image(&rgb, width, height, ExtendedColorType::Rgb8)
                .map_err(|err| PdfError::Rasterize(format!("PNG encoding failed: {err}")))?;

            out.push(RasterizedPage {
                page: page_1idx,
                width,
                height,
                png_bytes,
            });
        }

        Ok(out)
    }
}
