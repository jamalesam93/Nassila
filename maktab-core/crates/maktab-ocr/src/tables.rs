//! Optional SLANet+ table structure recognizer (`book/tables.onnx`, Apache-2.0) and
//! `TableIr` builder (RTL row grid + GFM Markdown).
//!
//! Faithfully mirrors `waraqa/book/tables.py`:
//! - 488×488 aspect-preserving resize + zero padding + ImageNet normalization
//! - Token + quad-box decoding (`<tr>`, `</tr>`, `<td`, `<td></td>`, `colspan=`, `rowspan=`)
//! - Cell-grid assignment (`Grid`) mapping detected lines to SLANet+ cells with overlap checks
//! - Whitespace column-cut fallback (`fallback_table_cells`) when SLANet+ returns `< 2` cells.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;

use maktab_ir::TableIr;
use ndarray::Array4;
use ort::environment::Environment;
use ort::session::Session;
use ort::value::TensorRef;

use crate::layout::{box_area, box_center, intersection_area, median_f32};
use crate::manifest::OcrError;
use crate::preproc::{Box4, GrayBuf};
use crate::runtime::build_session;

const SIZE: usize = 488;
const PAD: usize = 8;
const MEAN: [f32; 3] = [0.485, 0.456, 0.406];
const STD: [f32; 3] = [0.229, 0.224, 0.225];

/// Single predicted cell in SLANet+ logical grid coordinates (col is left-to-right).
#[derive(Debug, Clone, PartialEq)]
pub struct TableCell {
    pub box_: Box4,
    pub row: usize,
    pub col: usize,
    pub rowspan: usize,
    pub colspan: usize,
}

impl TableCell {
    #[inline]
    fn row_end(&self) -> usize {
        self.row + self.rowspan.max(1)
    }
}

/// Optional SLANet+ table structure model (`book/tables.onnx`).
pub struct TableRecognizer {
    session: Session,
    input_name: String,
    tokens: Vec<String>,
}

impl TableRecognizer {
    pub fn load(env: &Environment, model_path: &Path, threads: usize) -> Result<Self, OcrError> {
        let session = build_session(env, model_path, threads)?;
        let input_name = session
            .inputs()
            .first()
            .map(|o| o.name().to_owned())
            .unwrap_or_else(|| "x".to_owned());
        let meta = session
            .metadata()
            .map_err(|e| OcrError::Ort(format!("tables metadata lookup failed: {e}")))?;
        let char_raw = meta
            .custom("character")
            .ok_or_else(|| OcrError::InvalidMetadata {
                model: model_path.display().to_string(),
                key: "character".to_owned(),
                reason: "missing custom metadata key".to_owned(),
            })?;
        drop(meta);

        let mut chars: Vec<String> = char_raw.lines().map(ToOwned::to_owned).collect();
        if !chars.iter().any(|c| c == "<td></td>") {
            chars.push("<td></td>".to_owned());
        }
        chars.retain(|c| c != "<td>");

        let mut tokens = Vec::with_capacity(chars.len() + 2);
        tokens.push("sos".to_owned());
        tokens.extend(chars);
        tokens.push("eos".to_owned());

        Ok(Self {
            session,
            input_name,
            tokens,
        })
    }

    /// Predicts visual cell boxes and logical `(row, col, rowspan, colspan)` for a table region.
    pub fn detect_cells(&mut self, gray: &GrayBuf, table_box: Box4) -> Result<Vec<TableCell>, OcrError> {
        let (crop, x0, y0) = table_crop(gray, table_box, PAD);
        if crop.is_empty() {
            return Ok(Vec::new());
        }
        let h = crop.height;
        let w = crop.width;
        let side = h.max(w);
        let ratio = SIZE as f64 / side as f64;
        let rw = ((w as f64 * ratio) as usize).clamp(1, SIZE);
        let rh = ((h as f64 * ratio) as usize).clamp(1, SIZE);

        let img = image::GrayImage::from_raw(w as u32, h as u32, crop.data)
            .expect("dimensions match");
        let small = image::imageops::resize(
            &img,
            rw as u32,
            rh as u32,
            image::imageops::FilterType::Triangle,
        );
        let raw = small.into_raw();

        let mut input = Array4::<f32>::zeros((1, 3, SIZE, SIZE));
        for c in 0..3 {
            let mean = MEAN[c];
            let inv_std = 1.0 / STD[c];
            for y in 0..rh {
                let row_off = y * rw;
                for x in 0..rw {
                    let v = f32::from(raw[row_off + x]) / 255.0;
                    input[[0, c, y, x]] = (v - mean) * inv_std;
                }
            }
        }

        let tensor = TensorRef::from_array_view(input.view())
            .map_err(|e| OcrError::Ort(format!("tables input tensor failed: {e}")))?;
        let outputs = self
            .session
            .run(ort::inputs![self.input_name.as_str() => tensor])
            .map_err(|e| OcrError::Ort(format!("tables inference failed: {e}")))?;

        let o0 = outputs[0]
            .try_extract_array::<f32>()
            .map_err(|e| OcrError::Ort(format!("tables out0 extract failed: {e}")))?;
        let o1 = outputs[1]
            .try_extract_array::<f32>()
            .map_err(|e| OcrError::Ort(format!("tables out1 extract failed: {e}")))?;

        let (probs_arr, boxes_arr) = if o0.shape().last().copied() == Some(self.tokens.len()) {
            (o0, o1)
        } else {
            (o1, o0)
        };

        let p_shape = probs_arr.shape();
        let b_shape = boxes_arr.shape();
        let steps = p_shape[1];
        let vocab = p_shape[2];
        let box_dim = b_shape[2];

        let p_slice = probs_arr
            .as_slice()
            .ok_or_else(|| OcrError::Ort("tables probs not contiguous".to_owned()))?;
        let b_slice = boxes_arr
            .as_slice()
            .ok_or_else(|| OcrError::Ort("tables boxes not contiguous".to_owned()))?;

        Ok(decode_slanet_outputs(
            &self.tokens,
            p_slice,
            b_slice,
            steps,
            vocab,
            box_dim,
            side as f32,
            x0 as f32,
            y0 as f32,
        ))
    }

    /// Runs SLANet+ on `table_box` and populates a structured [`TableIr`] from the page's lines.
    pub fn build_table(
        &mut self,
        gray: &GrayBuf,
        table_box: Box4,
        line_boxes: &[Box4],
        line_texts: &[String],
        rtl: bool,
    ) -> Result<TableIr, OcrError> {
        let cells = self.detect_cells(gray, table_box)?;
        let rows = grid_table_rows(&cells, line_boxes, line_texts, rtl)
            .unwrap_or_else(|| fallback_table_cells(line_boxes, line_texts, rtl));
        let markdown = render_markdown_table(&rows);
        Ok(TableIr { rows, markdown })
    }
}

fn table_crop(gray: &GrayBuf, b: Box4, pad: usize) -> (GrayBuf, usize, usize) {
    let x0 = (b[0].max(0.0) as usize).saturating_sub(pad);
    let y0 = (b[1].max(0.0) as usize).saturating_sub(pad);
    let x1 = ((b[2].max(0.0) as usize) + pad).min(gray.width);
    let y1 = ((b[3].max(0.0) as usize) + pad).min(gray.height);
    (gray.crop(x0, y0, x1.max(x0), y1.max(y0)), x0, y0)
}

#[allow(clippy::too_many_arguments)]
fn decode_slanet_outputs(
    tokens: &[String],
    probs: &[f32],
    boxes: &[f32],
    steps: usize,
    vocab: usize,
    box_dim: usize,
    side: f32,
    x0: f32,
    y0: f32,
) -> Vec<TableCell> {
    let mut seq: Vec<(&str, &[f32])> = Vec::new();
    for k in 0..steps {
        let p_row = &probs[k * vocab..(k + 1) * vocab];
        let mut best_t = 0usize;
        let mut best_v = f32::NEG_INFINITY;
        for (t, &v) in p_row.iter().enumerate() {
            if v > best_v {
                best_v = v;
                best_t = t;
            }
        }
        let tok = tokens.get(best_t).map(String::as_str).unwrap_or("");
        if tok == "eos" && k > 0 {
            break;
        }
        if tok != "sos" && tok != "eos" {
            let b_row = &boxes[k * box_dim..(k + 1) * box_dim];
            seq.push((tok, b_row));
        }
    }

    let mut cells: Vec<TableCell> = Vec::new();
    let mut taken: HashSet<(usize, usize)> = HashSet::new();
    let mut row = 0usize;
    let mut col = 0usize;
    let mut i = 0usize;

    while i < seq.len() {
        let (tok, b_raw) = seq[i];
        if tok == "<tr>" {
            col = 0;
        } else if tok == "</tr>" {
            row += 1;
        } else if tok == "<td>" || tok == "<td" || tok == "<td></td>" {
            let mut rowspan = 1usize;
            let mut colspan = 1usize;
            if tok == "<td" {
                while i + 1 < seq.len() && !seq[i + 1].0.starts_with('>') {
                    i += 1;
                    let attr = seq[i].0;
                    if attr.contains("colspan=") {
                        colspan = parse_span_attr(attr);
                    } else if attr.contains("rowspan=") {
                        rowspan = parse_span_attr(attr);
                    }
                }
            }
            while taken.contains(&(row, col)) {
                col += 1;
            }
            if b_raw.iter().any(|&v| v != 0.0) && box_dim >= 4 {
                let mut min_x = f32::INFINITY;
                let mut min_y = f32::INFINITY;
                let mut max_x = f32::NEG_INFINITY;
                let mut max_y = f32::NEG_INFINITY;
                for pair in b_raw.as_chunks::<2>().0 {
                    let px = pair[0] * side + x0;
                    let py = pair[1] * side + y0;
                    min_x = min_x.min(px);
                    max_x = max_x.max(px);
                    min_y = min_y.min(py);
                    max_y = max_y.max(py);
                }
                cells.push(TableCell {
                    box_: [min_x, min_y, max_x, max_y],
                    row,
                    col,
                    rowspan,
                    colspan,
                });
            }
            for r in row..row + rowspan {
                for c in col..col + colspan {
                    taken.insert((r, c));
                }
            }
            col += colspan;
        }
        i += 1;
    }

    cells
}

fn parse_span_attr(attr: &str) -> usize {
    let digits: String = attr.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse::<usize>().ok().unwrap_or(1).max(1)
}

#[inline]
fn axis_fit(start: f32, end: f32, lo: f32, hi: f32) -> (f32, f32) {
    (end.min(hi) - start.max(lo), -(start + end - lo - hi).abs())
}

fn cmp_fit(a: (f32, f32), b: (f32, f32)) -> std::cmp::Ordering {
    a.0.total_cmp(&b.0).then_with(|| a.1.total_cmp(&b.1))
}

/// Assigns detected lines to SLANet+ grid cells (mirroring `waraqa/book/tables.py::grid_table`).
#[must_use]
pub fn grid_table_rows(
    cells: &[TableCell],
    boxes: &[Box4],
    texts: &[String],
    rtl: bool,
) -> Option<Vec<Vec<String>>> {
    if cells.len() < 2 || boxes.len() != texts.len() {
        return None;
    }
    let indices: Vec<usize> = texts
        .iter()
        .enumerate()
        .filter(|(_, s)| !s.trim().is_empty())
        .map(|(i, _)| i)
        .collect();
    if indices.is_empty() {
        return None;
    }

    let mut starts: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (k, c) in cells.iter().enumerate() {
        starts.entry(c.row).or_default().push(k);
    }
    for ks in starts.values_mut() {
        if rtl {
            ks.sort_by(|&a, &b| cells[b].col.cmp(&cells[a].col));
        } else {
            ks.sort_by(|&a, &b| cells[a].col.cmp(&cells[b].col));
        }
    }
    let rows: Vec<usize> = starts.keys().copied().collect();
    let mut covering: HashMap<usize, Vec<usize>> = rows.iter().map(|&r| (r, Vec::new())).collect();
    for (k, c) in cells.iter().enumerate() {
        let first = rows.partition_point(|&r| r < c.row);
        let last = rows.partition_point(|&r| r < c.row_end());
        for &r in &rows[first..last] {
            if let Some(v) = covering.get_mut(&r) {
                v.push(k);
            }
        }
    }

    let mut bounds: HashMap<usize, (f32, f32)> = HashMap::new();
    for (&r, ks) in &starts {
        let single: Vec<usize> = ks.iter().copied().filter(|&k| cells[k].rowspan <= 1).collect();
        let src = if single.is_empty() { ks.as_slice() } else { single.as_slice() };
        let y0 = src.iter().map(|&k| cells[k].box_[1]).fold(f32::INFINITY, f32::min);
        let y1 = src.iter().map(|&k| cells[k].box_[3]).fold(f32::NEG_INFINITY, f32::max);
        bounds.insert(r, (y0, y1));
    }

    let mut got: HashMap<usize, Vec<usize>> = HashMap::new();
    for &i in &indices {
        let line = boxes[i];
        let best_row = *rows
            .iter()
            .max_by(|&&ra, &&rb| {
                let (a0, a1) = bounds[&ra];
                let (b0, b1) = bounds[&rb];
                cmp_fit(axis_fit(line[1], line[3], a0, a1), axis_fit(line[1], line[3], b0, b1))
            })
            .expect("rows non-empty");
        let in_row = &covering[&best_row];
        let best_cell = *in_row
            .iter()
            .max_by(|&&ka, &&kb| {
                let fa = axis_fit(line[0], line[2], cells[ka].box_[0], cells[ka].box_[2]);
                let fb = axis_fit(line[0], line[2], cells[kb].box_[0], cells[kb].box_[2]);
                cmp_fit(fa, fb).then_with(|| cells[kb].col.cmp(&cells[ka].col))
            })
            .unwrap_or(&0);

        let chosen = check_cell_coverage(cells, line, best_cell);
        got.entry(chosen).or_default().push(i);
    }

    let mut out_rows = Vec::with_capacity(rows.len());
    for r in &rows {
        let ks = &starts[r];
        let row_cells: Vec<String> = ks
            .iter()
            .map(|&k| {
                if let Some(ids) = got.get(&k) {
                    join_cell_lines(ids, boxes, texts, rtl)
                } else {
                    String::new()
                }
            })
            .collect();
        out_rows.push(row_cells);
    }
    Some(out_rows)
}

fn check_cell_coverage(cells: &[TableCell], line: Box4, best: usize) -> usize {
    if cells.len() <= 1 {
        return best;
    }
    let size = box_area(line);
    let covered = intersection_area(line, cells[best].box_);
    if covered >= size {
        return best;
    }
    let [x0, y0, x1, y1] = line;
    let mut full = Vec::new();
    let mut dominant = Vec::new();
    for (k, cell) in cells.iter().enumerate() {
        let [left, top, right, bottom] = cell.box_;
        if top >= y1 || bottom <= y0 || left >= x1 || right <= x0 {
            continue;
        }
        if top <= y0 && bottom >= y1 && left <= x0 && right >= x1 {
            full.push(k);
        }
        if covered < size * 0.5 && intersection_area(line, cell.box_) > size * 0.5 {
            dominant.push(k);
        }
    }
    if full.len() == 1 {
        return full[0];
    }
    if dominant.len() == 1 {
        let k = dominant[0];
        if covered < size * 0.1 || cells[k].rowspan > 1 {
            return k;
        }
    }
    best
}

fn join_cell_lines(ids: &[usize], boxes: &[Box4], texts: &[String], rtl: bool) -> String {
    if ids.len() == 1 {
        return texts[ids[0]].trim().to_owned();
    }
    let mut sorted = ids.to_vec();
    let mut heights: Vec<f32> = sorted.iter().map(|&i| boxes[i][3] - boxes[i][1]).collect();
    let hm = median_f32(&mut heights).max(4.0);
    sorted.sort_by(|&a, &b| {
        let ca = 0.5 * (boxes[a][1] + boxes[a][3]);
        let cb = 0.5 * (boxes[b][1] + boxes[b][3]);
        if (ca - cb).abs() < 0.5 * hm {
            if rtl {
                boxes[b][2].total_cmp(&boxes[a][2])
            } else {
                boxes[a][0].total_cmp(&boxes[b][0])
            }
        } else {
            ca.total_cmp(&cb)
        }
    });
    sorted
        .into_iter()
        .map(|i| texts[i].trim())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whitespace-cut fallback table reconstruction when SLANet+ returns `< 2` cells
/// (port of `waraqa/book/tables.py::table_cells`).
#[must_use]
pub fn fallback_table_cells(boxes: &[Box4], texts: &[String], rtl: bool) -> Vec<Vec<String>> {
    if boxes.is_empty() {
        return Vec::new();
    }
    let mut heights: Vec<f32> = boxes.iter().map(|b| b[3] - b[1]).collect();
    let hm = median_f32(&mut heights).max(4.0);

    let x_min = boxes.iter().map(|b| b[0]).fold(f32::INFINITY, f32::min);
    let x_max = boxes.iter().map(|b| b[2]).fold(f32::NEG_INFINITY, f32::max);
    let span = ((x_max - x_min).max(1.0) as usize) + 2;
    let mut cover = vec![0u32; span];
    for b in boxes {
        let a = ((b[0] - x_min).max(0.0) as usize).min(span - 1);
        let c = (((b[2] - x_min).max(0.0) as usize) + 1).min(span);
        for slot in &mut cover[a..c] {
            *slot += 1;
        }
    }
    let mut cuts: Vec<f32> = Vec::new();
    let mut run = 0usize;
    for (x, &c) in cover.iter().enumerate() {
        if c == 0 {
            run += 1;
            continue;
        }
        if (run as f32) > 0.6 * hm {
            cuts.push(x_min + x as f32 - run as f32 * 0.5);
        }
        run = 0;
    }

    let centers: Vec<(f32, f32)> = boxes.iter().map(|&b| box_center(b)).collect();
    let cols: Vec<usize> = centers
        .iter()
        .map(|&(cx, _)| cuts.partition_point(|&cut| cut < cx))
        .collect();
    let n_cols = cols.iter().copied().max().unwrap_or(0) + 1;

    let mut order: Vec<usize> = (0..boxes.len()).collect();
    order.sort_by(|&a, &b| centers[a].1.total_cmp(&centers[b].1));

    let mut rows: Vec<Vec<usize>> = Vec::new();
    for i in order {
        if let Some(last) = rows.last_mut() {
            let y_diff = centers[i].1 - centers[last[0]].1;
            if y_diff < 0.7 * hm && last.iter().all(|&j| cols[j] != cols[i]) {
                last.push(i);
                continue;
            }
        }
        rows.push(vec![i]);
    }

    let mut out = Vec::with_capacity(rows.len());
    for mut row in rows {
        row.sort_by(|&a, &b| boxes[a][1].total_cmp(&boxes[b][1]));
        let mut cells = vec![String::new(); n_cols];
        for i in row {
            let c = cols[i];
            let t = texts[i].trim();
            if t.is_empty() {
                continue;
            }
            if !cells[c].is_empty() {
                cells[c].push(' ');
            }
            cells[c].push_str(t);
        }
        if rtl {
            cells.reverse();
        }
        out.push(cells);
    }
    out
}

/// Renders a row grid into clean GFM Markdown (`| col1 | col2 |`).
#[must_use]
pub fn render_markdown_table(rows: &[Vec<String>]) -> String {
    let max_cols = rows.iter().map(Vec::len).max().unwrap_or(0);
    if rows.is_empty() || max_cols == 0 {
        return String::new();
    }
    let fmt_row = |cells: &[String]| -> String {
        let mut line = String::from("|");
        for c in 0..max_cols {
            let raw = cells.get(c).map(String::as_str).unwrap_or("");
            let escaped = raw.replace('|', "\\|").replace('\n', " ");
            line.push(' ');
            line.push_str(escaped.trim());
            line.push_str(" |");
        }
        line
    };

    let mut out = Vec::with_capacity(rows.len() + 1);
    out.push(fmt_row(&rows[0]));
    let mut sep = String::from("|");
    for _ in 0..max_cols {
        sep.push_str(" --- |");
    }
    out.push(sep);
    for r in &rows[1..] {
        out.push(fmt_row(r));
    }
    out.join("\n")
}
