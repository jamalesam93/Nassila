//! End-to-end Maktab OCR pipeline (`OcrEngine` & `OcrPageOutput`).
//!
//! Integrates:
//! - Graceful `OcrMode::Auto` (Full when `layout.onnx` + `tables.onnx` are present, Base otherwise)
//! - Auto-orientation detection (`0°`, `90°`, `270°`)
//! - **Fix 1**: Table-priority region hinting (`table` beats overlapping `sharh`/`text`)
//! - **Fix 2**: Verified C1 numeric/currency router (table cells in Full mode + global suspicious
//!   numeric/currency lines in both Base and Full modes, tagged `Provenance::HybridTableRepaired`)
//! - **Fix 3**: `OcrScriptHint::LatinOnly` direct routing (`lines.onnx -> english.onnx`, skipping
//!   `v1-int8.onnx` completely)
//! - Page-level `rayon` parallelism via [`OcrEngine::ocr_pages_parallel`].

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Mutex;
use std::time::Instant;

use maktab_ir::{
    BlockIr, BlockKind, HeadingMeta, HeadingSource, PrimaryScript, Provenance, SemanticRole,
    TableIr, compute_language_profile,
};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};

use crate::arabic::{ArabicReader, Recognition};
use crate::english::{
    EnglishReader, accept_english_numeric, is_global_suspicious_numeric,
    is_numeric_currency_candidate, looks_english, maybe_english,
};
use crate::layout::{
    ASSET_MIN_SCORE, LayoutDetector, LineRole, Region, box_center, contains_center,
    deduplicated_table_regions, filter_regions, group_y_rows, hint_for_box, median_f32,
    median_line_height,
};
use crate::lines::TextLineDetector;
use crate::manifest::{OcrError, OcrMode, OcrScriptHint, resolve_model_paths};
use crate::preproc::{Box4, GrayBuf, decode_image_bytes, line_crop, percentile_u8, to_luma_gray};
use crate::runtime::init_runtime;
use crate::tables::{TableRecognizer, fallback_table_cells, render_markdown_table};

/// Structured OCR result for a single page.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OcrPageOutput {
    pub page: u32,
    pub mode_used: OcrMode,
    pub blocks: Vec<BlockIr>,
    pub plain_text: String,
    pub rotation: u16,
    pub elapsed_ms: u64,
    pub cells_repaired: usize,
}

/// Pure-Rust ONNX OCR engine tailored for Nassila / Maktab.
pub struct OcrEngine {
    mode_used: OcrMode,
    lines: Mutex<TextLineDetector>,
    arabic: Mutex<ArabicReader>,
    english: Mutex<EnglishReader>,
    layout: Option<Mutex<LayoutDetector>>,
    tables: Option<Mutex<TableRecognizer>>,
}

impl OcrEngine {
    /// Loads ONNX models from `model_dir` according to `mode` (`Auto`, `Base`, or `Full`).
    ///
    /// - `OcrMode::Auto`: uses `Full` when `book/layout.onnx` + `book/tables.onnx` exist,
    ///   and gracefully falls back to `Base` (~25.8 MB pack) when absent.
    /// - `OcrMode::Base`: loads only `lines`, `v1-int8`, and `english`.
    /// - `OcrMode::Full`: requires both Base and optional Layout+Tables packs.
    pub fn load(model_dir: &Path, mode: OcrMode, threads: usize) -> Result<Self, OcrError> {
        let (paths, active_mode) = resolve_model_paths(model_dir, mode)?;
        let (env, _dylib) = init_runtime(Some(model_dir))?;

        let lines = TextLineDetector::load(&env, &paths.lines, threads)?;
        let arabic = ArabicReader::load(&env, &paths.arabic, threads)?;
        let english = EnglishReader::load(&env, &paths.english, threads)?;

        let layout = match &paths.layout {
            Some(p) => Some(Mutex::new(LayoutDetector::load(&env, p, threads)?)),
            None => None,
        };
        let tables = match &paths.tables {
            Some(p) => Some(Mutex::new(TableRecognizer::load(&env, p, threads)?)),
            None => None,
        };

        Ok(Self {
            mode_used: active_mode,
            lines: Mutex::new(lines),
            arabic: Mutex::new(arabic),
            english: Mutex::new(english),
            layout,
            tables,
        })
    }

    /// Concrete active mode (`OcrMode::Base` or `OcrMode::Full`) resolved at load time.
    #[must_use]
    pub const fn mode_used(&self) -> OcrMode {
        self.mode_used
    }

    /// Recognizes a page from an image file on disk (PNG/JPEG/TIFF/WebP).
    pub fn recognize_png_file(
        &self,
        path: &Path,
        page_num: u32,
        script_hint: OcrScriptHint,
    ) -> Result<OcrPageOutput, OcrError> {
        let bytes = std::fs::read(path)?;
        self.recognize_png_bytes(&bytes, page_num, script_hint)
    }

    /// Recognizes a page from encoded PNG (or other image) bytes.
    pub fn recognize_png_bytes(
        &self,
        png: &[u8],
        page_num: u32,
        script_hint: OcrScriptHint,
    ) -> Result<OcrPageOutput, OcrError> {
        let t0 = Instant::now();
        let img = decode_image_bytes(png)?;
        let raw_gray = to_luma_gray(&img);
        if raw_gray.is_empty() {
            return Ok(OcrPageOutput {
                page: page_num,
                mode_used: self.mode_used,
                blocks: Vec::new(),
                plain_text: String::new(),
                rotation: 0,
                elapsed_ms: t0.elapsed().as_millis() as u64,
                cells_repaired: 0,
            });
        }

        // 1. Line detection + auto-orientation (0° / 90° / 270°).
        let (gray, boxes, rotation) = self.auto_orient(raw_gray, script_hint)?;
        if boxes.is_empty() {
            return Ok(OcrPageOutput {
                page: page_num,
                mode_used: self.mode_used,
                blocks: Vec::new(),
                plain_text: String::new(),
                rotation,
                elapsed_ms: t0.elapsed().as_millis() as u64,
                cells_repaired: 0,
            });
        }

        // 2. Crop every detected line with vertical neighbor suppression.
        let crops: Vec<GrayBuf> = boxes
            .iter()
            .map(|&b| line_crop(&gray, b, &boxes))
            .collect();

        // 3. Optional layout detection (Full mode only).
        let raw_regions: Vec<Region> = if let Some(layout_mtx) = &self.layout {
            let mut guard = layout_mtx
                .lock()
                .map_err(|_| OcrError::Ort("layout session mutex poisoned".to_owned()))?;
            guard.detect(&gray)?
        } else {
            Vec::new()
        };

        // 4. Text recognition + Script-Hint routing (Fix 3) + Numeric/Currency router (Fix 2).
        let mut texts: Vec<String> = Vec::with_capacity(boxes.len());
        let mut confs: Vec<f32> = Vec::with_capacity(boxes.len());
        let mut line_provenance: Vec<Provenance> = Vec::with_capacity(boxes.len());
        let mut cells_repaired = 0usize;

        if script_hint == OcrScriptHint::LatinOnly {
            // Fix 3: Direct Latin routing (`lines.onnx -> english.onnx`), keeping the ~2x speedup
            // on clean Latin pages, with selective `v1-int8.onnx` rescue ONLY on failed or
            // low-confidence crops (e.g. tall/tight 1930s letterpress scans where PP-OCRv5
            // English collapses while Waraqa v1-int8 reads accurately).
            {
                let mut eng = self
                    .english
                    .lock()
                    .map_err(|_| OcrError::Ort("english session mutex poisoned".to_owned()))?;
                for crop in &crops {
                    let (t, c) = eng.read_crop(crop)?;
                    texts.push(t);
                    confs.push(c);
                    line_provenance.push(Provenance::LatinOcr);
                }
            }

            let rescue_indices: Vec<usize> = (0..crops.len())
                .filter(|&i| confs[i] < 0.78 || texts[i].trim().is_empty())
                .collect();
            if !rescue_indices.is_empty() {
                let rescue_crops: Vec<GrayBuf> =
                    rescue_indices.iter().map(|&i| crops[i].clone()).collect();
                let rescued: Vec<Recognition> = {
                    let mut ar = self
                        .arabic
                        .lock()
                        .map_err(|_| OcrError::Ort("arabic session mutex poisoned".to_owned()))?;
                    ar.recognize_crops(&rescue_crops)?
                };
                for (&orig_idx, ar_rec) in rescue_indices.iter().zip(rescued) {
                    if !ar_rec.text.trim().is_empty() && ar_rec.confidence > confs[orig_idx] {
                        texts[orig_idx] = ar_rec.text;
                        confs[orig_idx] = ar_rec.confidence;
                    }
                }
            }
        } else {
            // Primary Waraqa Arabic recognition (width-bucketed batches).
            let reads: Vec<Recognition> = {
                let mut ar = self
                    .arabic
                    .lock()
                    .map_err(|_| OcrError::Ort("arabic session mutex poisoned".to_owned()))?;
                ar.recognize_crops(&crops)?
            };

            let prelim_texts: Vec<String> = reads.iter().map(|r| r.text.clone()).collect();
            let prelim_filtered = if !raw_regions.is_empty() {
                filter_regions(&raw_regions, &boxes, &prelim_texts, &gray)
            } else {
                Vec::new()
            };
            let table_boxes: Vec<Box4> = deduplicated_table_regions(&prelim_filtered)
                .into_iter()
                .map(|r| r.box_)
                .collect();

            texts = prelim_texts;
            confs = reads.iter().map(|r| r.confidence).collect();
            line_provenance = vec![Provenance::WaraqaOcr; reads.len()];

            // Collect lines needing English fallback OR C1 numeric/currency check so we acquire
            // the English session lock once per page.
            let mut need_english: Vec<(usize, bool, bool)> = Vec::new(); // (idx, is_maybe_eng, in_table)
            for (i, r) in reads.iter().enumerate() {
                let maybe_eng = maybe_english(&r.visual, r.confidence);
                let in_table = table_boxes.iter().any(|&tb| contains_center(tb, boxes[i]));
                let numeric_cand = if in_table {
                    is_numeric_currency_candidate(&r.visual, &r.text)
                } else {
                    is_global_suspicious_numeric(&r.visual, &r.text)
                };
                if maybe_eng || numeric_cand {
                    need_english.push((i, maybe_eng, in_table));
                }
            }

            if !need_english.is_empty() {
                let mut eng = self
                    .english
                    .lock()
                    .map_err(|_| OcrError::Ort("english session mutex poisoned".to_owned()))?;

                for (i, is_maybe_eng, in_table) in need_english {
                    let (eng_text, eng_conf) = eng.read_crop(&crops[i])?;
                    if eng_text.is_empty() {
                        continue;
                    }
                    let r = &reads[i];
                    let mut swapped_as_latin = false;

                    // Standard Waraqa Latin fallback.
                    if is_maybe_eng {
                        if looks_english(&r.visual) {
                            if eng_conf > r.confidence {
                                texts[i] = eng_text.clone();
                                confs[i] = eng_conf;
                                line_provenance[i] = Provenance::LatinOcr;
                                swapped_as_latin = true;
                            }
                        } else if looks_english(&eng_text)
                            && eng_conf >= (r.confidence + 0.15).max(0.78)
                        {
                            texts[i] = eng_text.clone();
                            confs[i] = eng_conf;
                            line_provenance[i] = Provenance::LatinOcr;
                            swapped_as_latin = true;
                        }
                    }

                    // Maktab Fix 2: C1 Numeric/Currency Cell Router (table-scoped + global suspicious).
                    if !swapped_as_latin {
                        let numeric_cand = if in_table {
                            is_numeric_currency_candidate(&r.visual, &r.text)
                        } else {
                            is_global_suspicious_numeric(&r.visual, &r.text)
                        };
                        if numeric_cand
                            && accept_english_numeric(&r.text, r.confidence, &eng_text, eng_conf, in_table)
                        {
                            texts[i] = eng_text;
                            confs[i] = eng_conf;
                            line_provenance[i] = Provenance::HybridTableRepaired;
                            cells_repaired += 1;
                        }
                    }
                }
            }
        }

        // 5. Region filtering, roles, table structure, reading order, and BlockIr assembly.
        let filtered_regions = if !raw_regions.is_empty() {
            filter_regions(&raw_regions, &boxes, &texts, &gray)
        } else {
            Vec::new()
        };

        let is_rtl_page = script_hint != OcrScriptHint::LatinOnly
            && !is_predominantly_latin(&texts);

        let blocks = self.assemble_blocks(
            page_num,
            &gray,
            &boxes,
            &texts,
            &confs,
            &line_provenance,
            &filtered_regions,
            is_rtl_page,
        )?;

        let plain_text = blocks
            .iter()
            .filter_map(|b| {
                let s = match &b.kind {
                    BlockKind::Table(t) if !t.markdown.is_empty() => t.markdown.as_str(),
                    _ => b.text.as_str(),
                };
                let trimmed = s.trim();
                if trimmed.is_empty() { None } else { Some(trimmed) }
            })
            .collect::<Vec<_>>()
            .join("\n\n");

        Ok(OcrPageOutput {
            page: page_num,
            mode_used: self.mode_used,
            blocks,
            plain_text,
            rotation,
            elapsed_ms: t0.elapsed().as_millis() as u64,
            cells_repaired,
        })
    }

    /// Runs OCR across multiple pages in parallel using `rayon`, preserving input order.
    pub fn ocr_pages_parallel(
        &self,
        pages: &[(u32, Vec<u8>, OcrScriptHint)],
    ) -> Result<Vec<OcrPageOutput>, OcrError> {
        pages
            .par_iter()
            .map(|(page_num, png, hint)| self.recognize_png_bytes(png, *page_num, *hint))
            .collect()
    }

    /// Detects 90°/270° rotated scans when initial line detection produces vertical/missing boxes.
    fn auto_orient(
        &self,
        gray: GrayBuf,
        script_hint: OcrScriptHint,
    ) -> Result<(GrayBuf, Vec<Box4>, u16), OcrError> {
        let boxes = {
            let mut det = self
                .lines
                .lock()
                .map_err(|_| OcrError::Ort("lines session mutex poisoned".to_owned()))?;
            det.detect(&gray)?
        };

        let mut ratios: Vec<f32> = boxes
            .iter()
            .map(|b| (b[2] - b[0]) / (b[3] - b[1]).max(1.0))
            .collect();
        let tall_vertical = boxes
            .iter()
            .any(|b| (b[3] - b[1]) >= 120.0 && (b[2] - b[0]) / (b[3] - b[1]).max(1.0) < 0.25);
        let median_ratio = if ratios.is_empty() {
            1.0
        } else {
            median_f32(&mut ratios)
        };
        let dark_frac = gray.data.iter().filter(|&&p| p < 200).count() as f32
            / gray.data.len().max(1) as f32;
        let suspicious =
            tall_vertical || (!boxes.is_empty() && median_ratio < 0.85) || (boxes.len() <= 2 && dark_frac > 0.015);

        if !suspicious {
            return Ok((gray, boxes, 0));
        }

        let base_score = self.probe_orientation_score(&gray, &boxes, script_hint)?;
        let mut best_gray = gray;
        let mut best_boxes = boxes;
        let mut best_angle = 0u16;
        let mut best_score = base_score;

        for angle in [90u16, 270u16] {
            let rot = if angle == 90 {
                best_gray.rotate_90_ccw()
            } else {
                best_gray.rotate_270_ccw()
            };
            // Always rotate from the original 0° image, not the current best!
            let cand_gray = if best_angle == 0 {
                rot
            } else {
                // Unreachable unless 90° won; undo 90° CCW (= 270° CCW) to recover original before rotating 270°.
                let orig = best_gray.rotate_270_ccw();
                orig.rotate_270_ccw()
            };
            let rb = {
                let mut det = self
                    .lines
                    .lock()
                    .map_err(|_| OcrError::Ort("lines session mutex poisoned".to_owned()))?;
                det.detect(&cand_gray)?
            };
            let has_horiz = rb
                .iter()
                .any(|b| (b[2] - b[0]) / (b[3] - b[1]).max(1.0) >= 1.2);
            if !has_horiz {
                continue;
            }
            let sc = self.probe_orientation_score(&cand_gray, &rb, script_hint)?;
            if sc >= 6.0 && sc > best_score && (base_score == 0.0 || sc > 1.5 * base_score) {
                best_gray = cand_gray;
                best_boxes = rb;
                best_angle = angle;
                best_score = sc;
            }
        }

        Ok((best_gray, best_boxes, best_angle))
    }

    fn probe_orientation_score(
        &self,
        gray: &GrayBuf,
        boxes: &[Box4],
        script_hint: OcrScriptHint,
    ) -> Result<f32, OcrError> {
        let mut horiz: Vec<Box4> = boxes
            .iter()
            .copied()
            .filter(|b| (b[2] - b[0]) / (b[3] - b[1]).max(1.0) >= 1.2)
            .collect();
        if horiz.is_empty() {
            return Ok(0.0);
        }
        horiz.sort_by(|a, b| (b[2] - b[0]).total_cmp(&(a[2] - a[0])));
        horiz.truncate(5);
        let crops: Vec<GrayBuf> = horiz.iter().map(|&b| line_crop(gray, b, boxes)).collect();

        if script_hint == OcrScriptHint::LatinOnly {
            let mut eng = self
                .english
                .lock()
                .map_err(|_| OcrError::Ort("english session mutex poisoned".to_owned()))?;
            let mut sum = 0.0_f32;
            for c in &crops {
                let (t, conf) = eng.read_crop(c)?;
                sum += t.trim().chars().count() as f32 * conf;
            }
            Ok(sum)
        } else {
            let mut ar = self
                .arabic
                .lock()
                .map_err(|_| OcrError::Ort("arabic session mutex poisoned".to_owned()))?;
            let reads = ar.recognize_crops(&crops)?;
            Ok(reads
                .iter()
                .map(|r| r.text.trim().chars().count() as f32 * r.confidence)
                .sum())
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn assemble_blocks(
        &self,
        page_num: u32,
        gray: &GrayBuf,
        boxes: &[Box4],
        texts: &[String],
        confs: &[f32],
        provs: &[Provenance],
        regions: &[Region],
        rtl: bool,
    ) -> Result<Vec<BlockIr>, OcrError> {
        let hm = median_line_height(boxes).max(8.0);
        let has_layout = !regions.is_empty();

        // 1. Initial roles (Full mode uses Fix 1 table-priority hinting; Base mode uses geometry).
        let mut roles: Vec<LineRole> = if has_layout {
            boxes.iter().map(|&b| hint_for_box(b, regions)).collect()
        } else {
            vec![LineRole::Body; boxes.len()]
        };

        // 2. Build deduplicated tables in Full mode, and lock table line ownership.
        let table_regions = deduplicated_table_regions(regions);
        let mut built_tables: Vec<(Box4, TableIr, Provenance, f32, HashSet<usize>)> = Vec::new();
        let mut line_to_table: HashMap<usize, usize> = HashMap::new();

        for tr in &table_regions {
            let inside: Vec<usize> = boxes
                .iter()
                .enumerate()
                .filter(|(_, b)| contains_center(tr.box_, **b))
                .map(|(i, _)| i)
                .collect();
            if inside.is_empty() {
                continue;
            }
            let t_boxes: Vec<Box4> = inside.iter().map(|&i| boxes[i]).collect();
            let t_texts: Vec<String> = inside.iter().map(|&i| texts[i].clone()).collect();

            let table_ir = if let Some(t_mtx) = &self.tables {
                let mut guard = t_mtx
                    .lock()
                    .map_err(|_| OcrError::Ort("tables session mutex poisoned".to_owned()))?;
                guard.build_table(gray, tr.box_, &t_boxes, &t_texts, rtl)?
            } else {
                let rows = fallback_table_cells(&t_boxes, &t_texts, rtl);
                let markdown = render_markdown_table(&rows);
                TableIr { rows, markdown }
            };

            let any_repaired = inside
                .iter()
                .any(|&i| provs[i] == Provenance::HybridTableRepaired);
            let all_latin = inside.iter().all(|&i| provs[i] == Provenance::LatinOcr);
            let t_prov = if any_repaired {
                Provenance::HybridTableRepaired
            } else if all_latin {
                Provenance::LatinOcr
            } else {
                Provenance::WaraqaOcr
            };
            let t_conf = inside.iter().map(|&i| confs[i]).sum::<f32>() / inside.len() as f32;

            let t_idx = built_tables.len();
            let owned: HashSet<usize> = inside.into_iter().collect();
            for &i in &owned {
                roles[i] = LineRole::Table;
                line_to_table.insert(i, t_idx);
            }
            built_tables.push((tr.box_, table_ir, t_prov, t_conf, owned));
        }

        // Any line tagged Table that does not belong to a retained table reverts to Body.
        for (i, role) in roles.iter_mut().enumerate() {
            if *role == LineRole::Table && !line_to_table.contains_key(&i) {
                *role = LineRole::Body;
            }
        }

        // 3. Drop faint watermarks (ink 3rd percentile in 205..235 when dark text exists).
        drop_watermarks(&mut roles, boxes, gray);

        // 4. Footnote separator rule (both Base and Full modes).
        let asset_boxes: Vec<Box4> = regions
            .iter()
            .filter(|r| (r.label == "table" || r.label == "picture") && r.score >= ASSET_MIN_SCORE)
            .map(|r| r.box_)
            .collect();
        apply_footnote_separator_rule(&mut roles, boxes, gray, &asset_boxes);

        // If no Matn region exists, treat Sharh as ordinary Body.
        if !roles.contains(&LineRole::Matn) {
            for r in &mut roles {
                if *r == LineRole::Sharh {
                    *r = LineRole::Body;
                }
            }
        }

        // 5. Split 2-page landscape spreads (right page first in RTL, left page first in LTR).
        let spreads = split_spread(boxes, gray.width as f32, gray.height as f32, rtl)
            .unwrap_or_else(|| vec![(0..boxes.len()).collect()]);

        // 6. Compute reading order and emit structured BlockIr items.
        let mut blocks: Vec<BlockIr> = Vec::new();
        let mut emitted_tables: HashSet<usize> = HashSet::new();
        let mut next_block_id = 0usize;
        let mut next_footnote_num = 1usize;

        for side_ids in spreads {
            if !has_layout {
                infer_base_headings(&side_ids, boxes, &mut roles, hm);
            }

            let ordered = order_side_lines(&side_ids, boxes, &roles, hm, rtl, has_layout);

            // Group contiguous non-table lines into logical blocks, inserting tables at their
            // first encountered line (or vertical anchor) without duplicate emission.
            let mut pending: Vec<usize> = Vec::new();
            let mut pending_role: Option<LineRole> = None;

            let flush_pending = |pending: &mut Vec<usize>,
                                 pending_role: &mut Option<LineRole>,
                                 blocks: &mut Vec<BlockIr>,
                                 next_block_id: &mut usize,
                                 next_footnote_num: &mut usize| {
                if pending.is_empty() {
                    return;
                }
                let role = pending_role.unwrap_or(LineRole::Body);
                let text = pending
                    .iter()
                    .map(|&i| texts[i].trim())
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" ");
                if text.is_empty() {
                    pending.clear();
                    *pending_role = None;
                    return;
                }
                let bbox = union_bbox(pending.iter().map(|&i| boxes[i]));
                let conf = pending.iter().map(|&i| confs[i]).sum::<f32>() / pending.len() as f32;
                let prov = if pending
                    .iter()
                    .any(|&i| provs[i] == Provenance::HybridTableRepaired)
                {
                    Provenance::HybridTableRepaired
                } else if pending.iter().all(|&i| provs[i] == Provenance::LatinOcr) {
                    Provenance::LatinOcr
                } else {
                    Provenance::WaraqaOcr
                };

                let kind = match role {
                    LineRole::Heading => BlockKind::Heading(HeadingMeta {
                        level: 2,
                        source: HeadingSource::VisualInferred,
                        style_id: None,
                    }),
                    LineRole::Caption => BlockKind::Caption,
                    LineRole::Code => BlockKind::Code,
                    LineRole::Footnote => {
                        let id = extract_note_id(&text).unwrap_or_else(|| {
                            let n = *next_footnote_num;
                            *next_footnote_num += 1;
                            n.to_string()
                        });
                        BlockKind::FootnoteDef { id }
                    }
                    _ => BlockKind::Paragraph,
                };

                let profile = compute_language_profile(&text);
                let block_rtl = rtl
                    && matches!(
                        profile.primary_script,
                        PrimaryScript::Arabic | PrimaryScript::Mixed
                    )
                    && profile.ar_chars >= profile.en_chars;

                let id = *next_block_id;
                *next_block_id += 1;
                blocks.push(BlockIr {
                    id,
                    page: Some(page_num),
                    kind,
                    role: SemanticRole::Body,
                    text,
                    spans: Vec::new(),
                    bbox: Some(bbox),
                    provenance: prov,
                    confidence: Some(conf.clamp(0.0, 1.0)),
                    rtl: block_rtl,
                });

                pending.clear();
                *pending_role = None;
            };

            let step = typical_vertical_step(&side_ids, boxes, hm);
            let (col_x0, col_x1) = horizontal_span(&side_ids, boxes);
            let col_w = (col_x1 - col_x0).max(1.0);

            for &i in &ordered {
                // Table line -> emit its TableIr block ONCE at the first table line encountered!
                if let Some(&t_idx) = line_to_table.get(&i) {
                    if emitted_tables.insert(t_idx) {
                        flush_pending(
                            &mut pending,
                            &mut pending_role,
                            &mut blocks,
                            &mut next_block_id,
                            &mut next_footnote_num,
                        );
                        let (t_box, ref t_ir, t_prov, t_conf, _) = built_tables[t_idx];
                        if !t_ir.markdown.is_empty() {
                            let id = next_block_id;
                            next_block_id += 1;
                            blocks.push(BlockIr {
                                id,
                                page: Some(page_num),
                                kind: BlockKind::Table(t_ir.clone()),
                                role: SemanticRole::Body,
                                text: t_ir.markdown.clone(),
                                spans: Vec::new(),
                                bbox: Some(t_box),
                                provenance: t_prov,
                                confidence: Some(t_conf.clamp(0.0, 1.0)),
                                rtl,
                            });
                        }
                    }
                    continue;
                }

                let r = roles[i];
                if matches!(r, LineRole::Watermark | LineRole::FigureText) {
                    continue;
                }
                if texts[i].trim().is_empty() {
                    continue;
                }

                // Decide if this line starts a new block.
                let starts_new = if let Some(&prev) = pending.last() {
                    let role_changed = pending_role != Some(r);
                    let always_split = matches!(
                        r,
                        LineRole::Heading | LineRole::Header | LineRole::PageNumber | LineRole::Code
                    );
                    let dy = boxes[i][1] - boxes[prev][1];
                    let large_gap = dy > 1.55 * step || dy < -0.5 * hm;
                    let same_visual_row = (box_center(boxes[i]).1 - box_center(boxes[prev]).1).abs() < 0.5 * hm;
                    let para_indent = if rtl {
                        let right_indent = col_x1 - boxes[i][2];
                        let prev_short_left = boxes[prev][0] - col_x0;
                        !same_visual_row
                            && ((right_indent > 0.8 * hm && right_indent < 0.45 * col_w)
                                || prev_short_left > 2.2 * hm)
                    } else {
                        let left_indent = boxes[i][0] - col_x0;
                        let prev_short_right = col_x1 - boxes[prev][2];
                        !same_visual_row
                            && ((left_indent > 0.8 * hm && left_indent < 0.45 * col_w)
                                || prev_short_right > 2.2 * hm)
                    };
                    let new_footnote = r == LineRole::Footnote && extract_note_id(&texts[i]).is_some();

                    role_changed || always_split || large_gap || para_indent || new_footnote
                } else {
                    false
                };

                if starts_new {
                    flush_pending(
                        &mut pending,
                        &mut pending_role,
                        &mut blocks,
                        &mut next_block_id,
                        &mut next_footnote_num,
                    );
                }

                pending.push(i);
                pending_role = Some(r);
            }

            flush_pending(
                &mut pending,
                &mut pending_role,
                &mut blocks,
                &mut next_block_id,
                &mut next_footnote_num,
            );
        }

        // Flush any unanchored table that had no ordered line reference (defensive).
        for (t_idx, (t_box, t_ir, t_prov, t_conf, _)) in built_tables.into_iter().enumerate() {
            if emitted_tables.insert(t_idx) && !t_ir.markdown.is_empty() {
                let id = next_block_id;
                next_block_id += 1;
                blocks.push(BlockIr {
                    id,
                    page: Some(page_num),
                    kind: BlockKind::Table(t_ir.clone()),
                    role: SemanticRole::Body,
                    text: t_ir.markdown,
                    spans: Vec::new(),
                    bbox: Some(t_box),
                    provenance: t_prov,
                    confidence: Some(t_conf.clamp(0.0, 1.0)),
                    rtl,
                });
            }
        }

        Ok(blocks)
    }
}

// ---------------------------------------------------------------------------
// Lean Maktab layout & reading-order rules
// ---------------------------------------------------------------------------

fn is_predominantly_latin(texts: &[String]) -> bool {
    let combined = texts.join(" ");
    let profile = compute_language_profile(&combined);
    profile.primary_script == PrimaryScript::Latin
}

fn union_bbox(iter: impl Iterator<Item = Box4>) -> Box4 {
    let mut x0 = f32::INFINITY;
    let mut y0 = f32::INFINITY;
    let mut x1 = f32::NEG_INFINITY;
    let mut y1 = f32::NEG_INFINITY;
    for b in iter {
        x0 = x0.min(b[0]);
        y0 = y0.min(b[1]);
        x1 = x1.max(b[2]);
        y1 = y1.max(b[3]);
    }
    [x0, y0, x1, y1]
}

fn typical_vertical_step(ids: &[usize], boxes: &[Box4], hm: f32) -> f32 {
    let mut ys: Vec<f32> = ids.iter().map(|&i| boxes[i][1]).collect();
    ys.sort_by(f32::total_cmp);
    let mut gaps: Vec<f32> = ys
        .windows(2)
        .map(|w| w[1] - w[0])
        .filter(|&d| d > 0.25 * hm && d < 3.0 * hm)
        .collect();
    if gaps.is_empty() {
        1.5 * hm
    } else {
        median_f32(&mut gaps)
    }
}

fn horizontal_span(ids: &[usize], boxes: &[Box4]) -> (f32, f32) {
    if ids.is_empty() {
        return (0.0, 1.0);
    }
    let mut x0s: Vec<f32> = ids.iter().map(|&i| boxes[i][0]).collect();
    let mut x1s: Vec<f32> = ids.iter().map(|&i| boxes[i][2]).collect();
    x0s.sort_by(f32::total_cmp);
    x1s.sort_by(f32::total_cmp);
    let lo_idx = (x0s.len() / 10).min(x0s.len() - 1);
    let hi_idx = ((x1s.len() * 9) / 10).min(x1s.len() - 1);
    (x0s[lo_idx], x1s[hi_idx])
}

fn extract_note_id(text: &str) -> Option<String> {
    let trimmed = text.trim_start_matches(|c: char| !c.is_alphanumeric());
    let mut digits = String::new();
    for c in trimmed.chars().take(4) {
        if let Some(d) = fold_digit_ascii(c) {
            digits.push(d);
        } else {
            break;
        }
    }
    if digits.is_empty() || digits.len() > 3 {
        return None;
    }
    let rest = trimmed[trimmed.chars().take(digits.len()).map(char::len_utf8).sum::<usize>()..].trim_start();
    if rest.starts_with('.') || rest.starts_with(')') || rest.starts_with('-') || rest.starts_with(':') {
        Some(digits)
    } else {
        None
    }
}

fn fold_digit_ascii(c: char) -> Option<char> {
    if c.is_ascii_digit() {
        Some(c)
    } else if ('\u{0660}'..='\u{0669}').contains(&c) {
        Some((b'0' + (c as u32 - 0x0660) as u8) as char)
    } else if ('\u{06F0}'..='\u{06F9}').contains(&c) {
        Some((b'0' + (c as u32 - 0x06F0) as u8) as char)
    } else {
        None
    }
}

/// Drops faint watermark lines (`3rd percentile in 205..235`) when normal dark ink (`< 150`) is present.
fn drop_watermarks(roles: &mut [LineRole], boxes: &[Box4], gray: &GrayBuf) {
    let mut inks = Vec::with_capacity(boxes.len());
    let mut min_ink = 255.0_f64;
    for b in boxes {
        let x0 = (b[0].max(0.0) as usize).min(gray.width);
        let y0 = (b[1].max(0.0) as usize).min(gray.height);
        let x1 = (b[2].max(0.0) as usize).min(gray.width);
        let y1 = (b[3].max(0.0) as usize).min(gray.height);
        if x1 > x0 && y1 > y0 {
            let crop = gray.crop(x0, y0, x1, y1);
            let p3 = percentile_u8(&crop.data, 3.0);
            min_ink = min_ink.min(p3);
            inks.push(p3);
        } else {
            inks.push(255.0);
        }
    }
    if min_ink >= 150.0 {
        return;
    }
    for (role, ink) in roles.iter_mut().zip(inks) {
        if ink > 205.0 && ink < 235.0 && *role != LineRole::Table {
            *role = LineRole::Watermark;
        }
    }
}

/// Detects horizontal footnote separator rules in the lower 60% of the page (`footnotes.py`).
fn apply_footnote_separator_rule(
    roles: &mut [LineRole],
    boxes: &[Box4],
    gray: &GrayBuf,
    asset_boxes: &[Box4],
) {
    if boxes.is_empty() || gray.height < 40 || gray.width < 40 {
        return;
    }
    let h = gray.height;
    let w = gray.width;
    let min_run = (0.08 * w as f32) as usize;
    let max_run = (0.50 * w as f32) as usize;
    let max_thick = (h / 400).max(3);
    let pad = 0.01 * h as f32;

    let left_all = boxes.iter().map(|b| b[0]).fold(f32::INFINITY, f32::min);
    let right_all = boxes.iter().map(|b| b[2]).fold(f32::NEG_INFINITY, f32::max);

    let mut rules_found: Vec<f32> = Vec::new();
    let mut y = (h * 4) / 10;
    while y + 2 < h {
        let row_off = y * w;
        let mut best_start = 0usize;
        let mut best_len = 0usize;
        let mut cur_start = None;
        for x in 0..w {
            if gray.data[row_off + x] < 128 {
                if cur_start.is_none() {
                    cur_start = Some(x);
                }
            } else if let Some(s) = cur_start.take()
                && x - s > best_len
            {
                best_len = x - s;
                best_start = s;
            }
        }
        if let Some(s) = cur_start
            && w - s > best_len
        {
            best_len = w - s;
            best_start = s;
        }

        if best_len >= min_run && best_len <= max_run {
            let x0 = best_start;
            let x1 = best_start + best_len;
            let mut thick = 1usize;
            while y + thick < h && thick <= max_thick + 1 {
                let dark = (x0..x1)
                    .filter(|&x| gray.data[(y + thick) * w + x] < 128)
                    .count();
                if (dark as f32 / best_len as f32) > 0.8 {
                    thick += 1;
                } else {
                    break;
                }
            }
            if thick <= max_thick {
                let above_dark = if y > 4 {
                    let mut cnt = 0usize;
                    let mut tot = 0usize;
                    for ry in (y - 4)..(y - 1) {
                        for x in x0..x1 {
                            tot += 1;
                            if gray.data[ry * w + x] < 128 {
                                cnt += 1;
                            }
                        }
                    }
                    cnt as f32 / tot.max(1) as f32
                } else {
                    0.0
                };
                let below_dark = if y + thick + 4 < h {
                    let mut cnt = 0usize;
                    let mut tot = 0usize;
                    for ry in (y + thick + 1)..(y + thick + 4) {
                        for x in x0..x1 {
                            tot += 1;
                            if gray.data[ry * w + x] < 128 {
                                cnt += 1;
                            }
                        }
                    }
                    cnt as f32 / tot.max(1) as f32
                } else {
                    0.0
                };
                let cx = 0.5 * (x0 + x1) as f32;
                let ry = y as f32 + 0.5 * thick as f32;
                let in_asset = asset_boxes.iter().any(|r| {
                    cx >= r[0] - pad && cx <= r[2] + pad && ry >= r[1] - pad && ry <= r[3] + pad
                });
                if above_dark < 0.15
                    && below_dark < 0.15
                    && cx >= left_all - pad
                    && cx <= right_all + pad
                    && !in_asset
                {
                    rules_found.push(ry);
                    y += thick + 2;
                    continue;
                }
            }
        }
        y += 1;
    }

    if rules_found.is_empty() {
        return;
    }

    let mut body_heights: Vec<f32> = boxes
        .iter()
        .enumerate()
        .filter(|(i, _)| matches!(roles[*i], LineRole::Body | LineRole::Sharh | LineRole::Matn))
        .map(|(_, b)| b[3] - b[1])
        .collect();
    if body_heights.is_empty() {
        body_heights = boxes.iter().map(|b| b[3] - b[1]).collect();
    }
    let body_h = median_f32(&mut body_heights);

    rules_found.sort_by(|a, b| b.total_cmp(a));
    let mut chosen_y = None;
    for ry in rules_found {
        let has_above = boxes.iter().enumerate().any(|(i, b)| {
            b[3] < ry
                && matches!(
                    roles[i],
                    LineRole::Body | LineRole::Sharh | LineRole::Matn | LineRole::Heading
                )
        });
        let below_cnt = boxes
            .iter()
            .enumerate()
            .filter(|(i, b)| b[1] > ry && roles[*i] != LineRole::Marginalia)
            .count();
        if has_above && below_cnt > 0 && (below_cnt as f32) < 0.6 * boxes.len() as f32 {
            chosen_y = Some(ry);
            break;
        }
    }

    let Some(rule_y) = chosen_y else {
        return;
    };
    let below: Vec<usize> = boxes
        .iter()
        .enumerate()
        .filter(|(i, b)| b[1] > rule_y && roles[*i] != LineRole::Marginalia)
        .map(|(i, _)| i)
        .collect();
    for &i in &below {
        if matches!(
            roles[i],
            LineRole::Body | LineRole::Sharh | LineRole::Other | LineRole::Heading | LineRole::Caption
        ) && (boxes[i][3] - boxes[i][1]) <= 0.92 * body_h
        {
            roles[i] = LineRole::Footnote;
        }
    }
    let fn_cnt = below.iter().filter(|&&i| roles[i] == LineRole::Footnote).count();
    if !below.is_empty() && (fn_cnt as f32) >= 0.5 * below.len() as f32 {
        for &i in &below {
            if matches!(
                roles[i],
                LineRole::Body | LineRole::Sharh | LineRole::Other | LineRole::Caption
            ) {
                roles[i] = LineRole::Footnote;
            }
        }
    }
}

/// Detects landscape two-page spreads (`width >= 1.1 * height`) and splits into `(first, second)` page halves.
fn split_spread(boxes: &[Box4], width: f32, height: f32, rtl: bool) -> Option<Vec<Vec<usize>>> {
    if width < 1.1 * height || boxes.len() < 6 {
        return None;
    }
    let w_int = (width as usize).max(1);
    let mut cover = vec![0usize; w_int + 1];
    let mut cys: Vec<f32> = boxes.iter().map(|b| 0.5 * (b[1] + b[3])).collect();
    let mut sorted_cys = cys.clone();
    sorted_cys.sort_by(f32::total_cmp);
    let y_lo = sorted_cys[(sorted_cys.len() / 20).min(sorted_cys.len() - 1)];
    let y_hi = sorted_cys[((sorted_cys.len() * 19) / 20).min(sorted_cys.len() - 1)];

    for (b, &cy) in boxes.iter().zip(&cys) {
        if (b[2] - b[0]) < 0.6 * width && cy >= y_lo && cy <= y_hi {
            let x0 = (b[0].max(0.0) as usize).min(w_int);
            let x1 = (b[2].max(0.0) as usize).min(w_int);
            for slot in &mut cover[x0..=x1] {
                *slot += 1;
            }
        }
    }

    let allowed = ((0.04 * boxes.len() as f32) as usize).max(1);
    let start_x = (0.35 * width) as usize;
    let end_x = ((0.65 * width) as usize).min(w_int);
    let mut best_run = 0usize;
    let mut gutter: Option<usize> = None;
    let mut run = 0usize;
    for (x, &cnt) in cover.iter().enumerate().take(end_x).skip(start_x) {
        if cnt <= allowed {
            run += 1;
            if run > best_run {
                best_run = run;
                gutter = Some(x - run / 2);
            }
        } else {
            run = 0;
        }
    }

    let gx = gutter? as f32;
    if (best_run as f32) < 0.01 * width {
        return None;
    }

    let left_only = boxes.iter().filter(|b| b[2] <= gx).count();
    let right_only = boxes.iter().filter(|b| b[0] >= gx).count();
    let body_crossing = boxes
        .iter()
        .zip(cys.drain(..))
        .filter(|(b, cy)| *cy >= y_lo && *cy <= y_hi && b[0] < gx && b[2] > gx)
        .count();
    let total_crossing = boxes.iter().filter(|b| b[0] < gx && b[2] > gx).count();
    if left_only < 2
        || right_only < 2
        || body_crossing > allowed
        || total_crossing * 4 >= boxes.len()
    {
        return None;
    }

    let right: Vec<usize> = boxes
        .iter()
        .enumerate()
        .filter(|(_, b)| 0.5 * (b[0] + b[2]) >= gx)
        .map(|(i, _)| i)
        .collect();
    let left: Vec<usize> = boxes
        .iter()
        .enumerate()
        .filter(|(_, b)| 0.5 * (b[0] + b[2]) < gx)
        .map(|(i, _)| i)
        .collect();

    if rtl {
        Some(vec![right, left])
    } else {
        Some(vec![left, right])
    }
}

/// Visual heading inference used in Base mode when `layout.onnx` is absent.
fn infer_base_headings(ids: &[usize], boxes: &[Box4], roles: &mut [LineRole], hm: f32) {
    let body_ids: Vec<usize> = ids
        .iter()
        .copied()
        .filter(|&i| roles[i] == LineRole::Body)
        .collect();
    if body_ids.len() < 3 {
        return;
    }
    let (x0, x1) = horizontal_span(&body_ids, boxes);
    let width = (x1 - x0).max(1.0);
    let step = typical_vertical_step(&body_ids, boxes, hm);

    let mut ys = body_ids;
    ys.sort_by(|&a, &b| boxes[a][1].total_cmp(&boxes[b][1]));

    for (k, &i) in ys.iter().enumerate() {
        let w = boxes[i][2] - boxes[i][0];
        let h = boxes[i][3] - boxes[i][1];
        let c = 0.5 * (boxes[i][0] + boxes[i][2]);
        let above = if k > 0 {
            boxes[i][1] - boxes[ys[k - 1]][1]
        } else {
            9.0 * step
        };
        let below = if k + 1 < ys.len() {
            boxes[ys[k + 1]][1] - boxes[i][1]
        } else {
            9.0 * step
        };
        let centred = (c - 0.5 * (x0 + x1)).abs() < 0.08 * width && w < 0.75 * width;
        let taller = h > 1.45 * hm && w < 0.9 * width;
        if (centred && above > 1.3 * step && below > 1.3 * step) || taller {
            roles[i] = LineRole::Heading;
        }
    }
}

/// Orders lines on one page side:
/// `Header -> Matn -> Flow (Body/Heading/Caption/Code/Table interleaved by vertical anchor) -> Marginalia -> Footnotes -> PageNumber`.
fn order_side_lines(
    ids: &[usize],
    boxes: &[Box4],
    roles: &[LineRole],
    hm: f32,
    rtl: bool,
    has_layout: bool,
) -> Vec<usize> {
    let mut header: Vec<usize> = Vec::new();
    let mut matn: Vec<usize> = Vec::new();
    let mut flow: Vec<usize> = Vec::new();
    let mut marginalia: Vec<usize> = Vec::new();
    let mut footnotes: Vec<usize> = Vec::new();
    let mut page_nums: Vec<usize> = Vec::new();

    for &i in ids {
        match roles[i] {
            LineRole::Header => header.push(i),
            LineRole::Matn => matn.push(i),
            LineRole::Marginalia => marginalia.push(i),
            LineRole::Footnote => footnotes.push(i),
            LineRole::PageNumber => page_nums.push(i),
            LineRole::Watermark | LineRole::FigureText => {}
            _ => flow.push(i),
        }
    }

    let sort_reading = |list: &mut Vec<usize>| {
        list.sort_by(|&a, &b| {
            let ya = boxes[a][1];
            let yb = boxes[b][1];
            if (ya - yb).abs() < 0.5 * hm {
                if rtl {
                    boxes[b][2].total_cmp(&boxes[a][2])
                } else {
                    boxes[a][0].total_cmp(&boxes[b][0])
                }
            } else {
                ya.total_cmp(&yb)
            }
        });
    };

    sort_reading(&mut header);
    let ordered_matn = order_flow_band(&matn, boxes, hm, rtl, has_layout);
    let ordered_flow = order_flow_band(&flow, boxes, hm, rtl, has_layout);
    let ordered_marg = order_flow_band(&marginalia, boxes, hm, rtl, has_layout);
    let ordered_fn = order_flow_band(&footnotes, boxes, hm, rtl, has_layout);
    sort_reading(&mut page_nums);

    let mut out = Vec::with_capacity(ids.len());
    out.extend(header);
    out.extend(ordered_matn);
    out.extend(ordered_flow);
    out.extend(ordered_marg);
    out.extend(ordered_fn);
    out.extend(page_nums);
    out
}

/// Orders a flowing block of lines, handling both:
/// - True 2-column prose (column-by-column in RTL or LTR order), AND
/// - Tabular / multi-cell rows (e.g. Base mode without `layout.onnx` on financial tables),
///   which are kept row-by-row (RTL or LTR) so labels stay paired with their row values!
fn order_flow_band(
    ids: &[usize],
    boxes: &[Box4],
    hm: f32,
    rtl: bool,
    has_layout: bool,
) -> Vec<usize> {
    if ids.len() <= 1 {
        return ids.to_vec();
    }

    let y_rows = group_y_rows(ids, boxes, hm);

    // If many visual rows contain >= 3 cells (a table in Base mode), emit strictly row-by-row!
    let wide_multi_cell_rows = y_rows.iter().filter(|r| r.len() >= 3).count();
    if !has_layout && wide_multi_cell_rows >= 2 {
        return emit_rows(&y_rows, boxes, rtl);
    }

    // Check for genuine 2-column prose layout (disjoint horizontal columns coexisting vertically).
    let cols = cluster_columns(ids, boxes, hm, rtl);
    if cols.len() == 2 && cols.iter().all(|c| c.len() >= 3) {
        let a_y0 = cols[0].iter().map(|&i| boxes[i][1]).fold(f32::INFINITY, f32::min);
        let a_y1 = cols[0].iter().map(|&i| boxes[i][3]).fold(f32::NEG_INFINITY, f32::max);
        let b_y0 = cols[1].iter().map(|&i| boxes[i][1]).fold(f32::INFINITY, f32::min);
        let b_y1 = cols[1].iter().map(|&i| boxes[i][3]).fold(f32::NEG_INFINITY, f32::max);
        let vertical_overlap = a_y1.min(b_y1) - a_y0.max(b_y0);
        if vertical_overlap > 2.0 * hm {
            let mut out = Vec::with_capacity(ids.len());
            for mut col in cols {
                col.sort_by(|&a, &b| boxes[a][1].total_cmp(&boxes[b][1]));
                out.extend(col);
            }
            return out;
        }
    }

    // Default: clean row-by-row reading order (top-to-bottom, right-to-left for RTL / left-to-right for LTR).
    emit_rows(&y_rows, boxes, rtl)
}

fn emit_rows(y_rows: &[Vec<usize>], boxes: &[Box4], rtl: bool) -> Vec<usize> {
    let mut out = Vec::new();
    for row in y_rows {
        let mut r = row.clone();
        if rtl {
            r.sort_by(|&a, &b| boxes[b][2].total_cmp(&boxes[a][2]));
        } else {
            r.sort_by(|&a, &b| boxes[a][0].total_cmp(&boxes[b][0]));
        }
        out.extend(r);
    }
    out
}

fn cluster_columns(ids: &[usize], boxes: &[Box4], hm: f32, rtl: bool) -> Vec<Vec<usize>> {
    let mut sorted = ids.to_vec();
    sorted.sort_by(|&a, &b| boxes[a][0].total_cmp(&boxes[b][0]));
    let mut groups: Vec<(f32, Vec<usize>)> = Vec::new();
    for i in sorted {
        if let Some(last) = groups.last_mut()
            && boxes[i][0] <= last.0 - 0.4 * hm
        {
            last.1.push(i);
            last.0 = last.0.max(boxes[i][2]);
        } else {
            groups.push((boxes[i][2], vec![i]));
        }
    }
    if rtl {
        groups.sort_by(|a, b| b.0.total_cmp(&a.0));
    } else {
        groups.sort_by(|a, b| a.0.total_cmp(&b.0));
    }
    groups.into_iter().map(|(_, v)| v).collect()
}
