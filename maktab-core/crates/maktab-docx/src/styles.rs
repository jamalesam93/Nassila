//! OOXML `word/styles.xml` parser with `w:basedOn` inheritance, `w:outlineLvl`,
//! Complex Script (`w:szCs` / `w:bCs`) resolution, and body font-size statistics.

use std::collections::{HashMap, HashSet};

use maktab_ir::HeadingSource;
use quick_xml::Reader;
use quick_xml::events::Event;

use crate::DocxError;
use crate::xml_util::{attr_val, parse_w_bool};

/// Default font size (in OOXML half-points; 22 = 11 pt) when `docDefaults` omits `w:sz`.
pub(crate) const FALLBACK_BODY_FONT_HALF_PT: u32 = 22;

#[derive(Debug, Clone, Default)]
struct RawStyle {
    style_id: String,
    name: Option<String>,
    based_on: Option<String>,
    outline_lvl: Option<u8>,
    sz: Option<u32>,
    sz_cs: Option<u32>,
    bold: Option<bool>,
    bold_cs: Option<bool>,
    bidi: Option<bool>,
    vert_align_sup: Option<bool>,
    num_id: Option<String>,
    ilvl: Option<u8>,
}

/// Resolved style metadata after flattening `w:basedOn` inheritance and `w:docDefaults`.
#[derive(Debug, Clone, Default)]
pub(crate) struct ResolvedStyle {
    pub(crate) name: String,
    pub(crate) heading_level: Option<(u8, HeadingSource)>,
    pub(crate) sz: Option<u32>,
    pub(crate) sz_cs: Option<u32>,
    pub(crate) bold: Option<bool>,
    pub(crate) bold_cs: Option<bool>,
    pub(crate) bidi: Option<bool>,
    pub(crate) vert_align_sup: bool,
    pub(crate) num_id: Option<String>,
    pub(crate) ilvl: Option<u8>,
}

/// Parsed OOXML stylesheet (`word/styles.xml`).
#[derive(Debug, Clone, Default)]
pub(crate) struct StyleSheet {
    default_sz: Option<u32>,
    default_sz_cs: Option<u32>,
    styles: HashMap<String, ResolvedStyle>,
}

impl StyleSheet {
    /// Parses `word/styles.xml` into a resolved [`StyleSheet`].
    pub(crate) fn parse(xml: &str) -> Result<Self, DocxError> {
        let mut reader = Reader::from_str(xml);

        let mut default_sz: Option<u32> = None;
        let mut default_sz_cs: Option<u32> = None;
        let mut raw_styles: HashMap<String, RawStyle> = HashMap::new();

        let mut in_doc_defaults = false;
        let mut in_doc_rpr = false;

        let mut current_style: Option<RawStyle> = None;
        let mut in_ppr = false;
        let mut in_rpr = false;
        let mut in_num_pr = false;

        loop {
            match reader.read_event()? {
                Event::Start(e) => match e.local_name().as_ref() {
                    "docDefaults" => in_doc_defaults = true,
                    "rPr" if in_doc_defaults => in_doc_rpr = true,
                    "style" => {
                        let sid = attr_val(&e, "styleId").unwrap_or_default();
                        current_style = Some(RawStyle {
                            style_id: sid,
                            ..RawStyle::default()
                        });
                    }
                    "pPr" if current_style.is_some() => in_ppr = true,
                    "rPr" if current_style.is_some() && !in_ppr => in_rpr = true,
                    "numPr" if current_style.is_some() && in_ppr => in_num_pr = true,
                    tag => {
                        if in_doc_defaults && in_doc_rpr {
                            apply_doc_default_rpr(tag, &e, &mut default_sz, &mut default_sz_cs);
                        } else if let Some(st) = current_style.as_mut() {
                            apply_style_tag(tag, &e, st, in_ppr, in_rpr, in_num_pr);
                        }
                    }
                },
                Event::Empty(e) => {
                    let tag = e.local_name();
                    let tag_str = tag.as_ref();
                    if in_doc_defaults && in_doc_rpr {
                        apply_doc_default_rpr(tag_str, &e, &mut default_sz, &mut default_sz_cs);
                    } else if let Some(st) = current_style.as_mut() {
                        apply_style_tag(tag_str, &e, st, in_ppr, in_rpr, in_num_pr);
                    }
                }
                Event::End(e) => match e.local_name().as_ref() {
                    "docDefaults" => {
                        in_doc_defaults = false;
                        in_doc_rpr = false;
                    }
                    "rPr" if in_doc_defaults => in_doc_rpr = false,
                    "style" => {
                        if let Some(st) = current_style.take()
                            && !st.style_id.is_empty()
                        {
                            raw_styles.insert(st.style_id.clone(), st);
                        }
                        in_ppr = false;
                        in_rpr = false;
                        in_num_pr = false;
                    }
                    "pPr" => {
                        in_ppr = false;
                        in_num_pr = false;
                    }
                    "rPr" => in_rpr = false,
                    "numPr" => in_num_pr = false,
                    _ => {}
                },
                Event::Eof => break,
                _ => {}
            }
        }

        let mut styles = HashMap::with_capacity(raw_styles.len());
        for style_id in raw_styles.keys() {
            let resolved = resolve_style(style_id, &raw_styles, default_sz, default_sz_cs);
            styles.insert(style_id.clone(), resolved);
        }

        Ok(Self {
            default_sz,
            default_sz_cs,
            styles,
        })
    }

    /// Looks up a resolved style by `styleId`.
    pub(crate) fn get(&self, style_id: &str) -> Option<&ResolvedStyle> {
        self.styles.get(style_id)
    }

    /// Returns the human-readable `w:name` for a `styleId`, if present.
    pub(crate) fn style_name(&self, style_id: &str) -> Option<&str> {
        self.styles.get(style_id).map(|s| s.name.as_str())
    }

    /// Returns the document default font size in half-points (preferring `szCs` when `prefer_cs`).
    pub(crate) fn default_font_size(&self, prefer_cs: bool) -> u32 {
        let primary = if prefer_cs {
            self.default_sz_cs.or(self.default_sz)
        } else {
            self.default_sz.or(self.default_sz_cs)
        };
        primary.unwrap_or(FALLBACK_BODY_FONT_HALF_PT)
    }

    /// Resolves effective `(sz, sz_cs)` for an optional paragraph style ID.
    pub(crate) fn style_font_sizes(&self, style_id: Option<&str>) -> (Option<u32>, Option<u32>) {
        if let Some(st) = style_id.and_then(|id| self.styles.get(id)) {
            (st.sz.or(self.default_sz), st.sz_cs.or(self.default_sz_cs))
        } else {
            (self.default_sz, self.default_sz_cs)
        }
    }
}

fn apply_doc_default_rpr(
    tag: &str,
    e: &quick_xml::events::BytesStart<'_>,
    default_sz: &mut Option<u32>,
    default_sz_cs: &mut Option<u32>,
) {
    match tag {
        "sz" => {
            if let Some(v) = attr_val(e, "val").and_then(|s| s.parse::<u32>().ok()) {
                *default_sz = Some(v);
            }
        }
        "szCs" => {
            if let Some(v) = attr_val(e, "val").and_then(|s| s.parse::<u32>().ok()) {
                *default_sz_cs = Some(v);
            }
        }
        _ => {}
    }
}

fn apply_style_tag(
    tag: &str,
    e: &quick_xml::events::BytesStart<'_>,
    st: &mut RawStyle,
    in_ppr: bool,
    in_rpr: bool,
    in_num_pr: bool,
) {
    if in_num_pr {
        match tag {
            "numId" => st.num_id = attr_val(e, "val"),
            "ilvl" => {
                if let Some(v) = attr_val(e, "val").and_then(|s| s.parse::<u8>().ok()) {
                    st.ilvl = Some(v);
                }
            }
            _ => {}
        }
        return;
    }

    if in_ppr {
        match tag {
            "outlineLvl" => {
                if let Some(v) = attr_val(e, "val").and_then(|s| s.parse::<u8>().ok()) {
                    st.outline_lvl = Some(v);
                }
            }
            "bidi" => st.bidi = Some(parse_w_bool(e)),
            _ => {}
        }
        return;
    }

    if in_rpr {
        match tag {
            "sz" => {
                if let Some(v) = attr_val(e, "val").and_then(|s| s.parse::<u32>().ok()) {
                    st.sz = Some(v);
                }
            }
            "szCs" => {
                if let Some(v) = attr_val(e, "val").and_then(|s| s.parse::<u32>().ok()) {
                    st.sz_cs = Some(v);
                }
            }
            "b" => st.bold = Some(parse_w_bool(e)),
            "bCs" => st.bold_cs = Some(parse_w_bool(e)),
            "vertAlign" => {
                st.vert_align_sup =
                    Some(attr_val(e, "val").as_deref() == Some("superscript"));
            }
            _ => {}
        }
        return;
    }

    match tag {
        "name" => st.name = attr_val(e, "val"),
        "basedOn" => st.based_on = attr_val(e, "val"),
        _ => {}
    }
}

fn resolve_style(
    style_id: &str,
    raw_styles: &HashMap<String, RawStyle>,
    default_sz: Option<u32>,
    default_sz_cs: Option<u32>,
) -> ResolvedStyle {
    let mut chain: Vec<&RawStyle> = Vec::new();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut cursor = Some(style_id);

    while let Some(id) = cursor {
        if !seen.insert(id) || chain.len() >= 16 {
            break;
        }
        let Some(raw) = raw_styles.get(id) else {
            break;
        };
        chain.push(raw);
        cursor = raw.based_on.as_deref();
    }

    let own = chain.first().copied();
    let name = own
        .and_then(|s| s.name.clone())
        .unwrap_or_else(|| style_id.to_owned());

    // First non-None value walking from child style up to base ancestors.
    let outline_lvl = chain.iter().find_map(|s| s.outline_lvl);
    let sz = chain.iter().find_map(|s| s.sz).or(default_sz);
    let sz_cs = chain.iter().find_map(|s| s.sz_cs).or(default_sz_cs);
    let bold = chain.iter().find_map(|s| s.bold);
    let bold_cs = chain.iter().find_map(|s| s.bold_cs);
    let bidi = chain.iter().find_map(|s| s.bidi);
    let vert_align_sup = chain
        .iter()
        .find_map(|s| s.vert_align_sup)
        .unwrap_or(false);
    let num_id = chain.iter().find_map(|s| s.num_id.clone());
    let ilvl = chain.iter().find_map(|s| s.ilvl);

    // Determine heading level and source.
    let named_level = chain
        .iter()
        .find_map(|s| detect_named_heading_level(&s.style_id, s.name.as_deref()));
    let outline_heading = outline_lvl.and_then(|lvl| {
        // In OOXML, outlineLvl 0..=8 are heading levels 1..=9; 9 means body text.
        if lvl <= 8 { Some(lvl + 1) } else { None }
    });

    let heading_level = match (named_level, outline_heading) {
        (Some(lvl), Some(ol)) => Some((ol.min(lvl), HeadingSource::Styled)),
        (Some(lvl), None) => Some((lvl, HeadingSource::Styled)),
        (None, Some(ol)) => Some((ol, HeadingSource::OutlineLvl)),
        (None, None) => None,
    };

    ResolvedStyle {
        name,
        heading_level,
        sz,
        sz_cs,
        bold,
        bold_cs,
        bidi,
        vert_align_sup,
        num_id,
        ilvl,
    }
}

/// Detects canonical heading styles from `styleId` or `w:name` (EN/AR/FR variants).
fn detect_named_heading_level(style_id: &str, name: Option<&str>) -> Option<u8> {
    let candidates = [name.unwrap_or_default(), style_id];
    for raw in candidates {
        let lower = raw.trim().to_ascii_lowercase();
        if lower.is_empty() {
            continue;
        }
        if lower == "title" || raw.trim() == "عنوان" {
            return Some(1);
        }
        if lower == "subtitle" || raw.trim() == "عنوان فرعي" {
            return Some(2);
        }
        if let Some(rest) = lower.strip_prefix("heading")
            && let Some(lvl) = parse_trailing_heading_num(rest)
        {
            return Some(lvl);
        }
        if let Some(rest) = lower.strip_prefix("titre")
            && let Some(lvl) = parse_trailing_heading_num(rest)
        {
            return Some(lvl);
        }
        if let Some(rest) = raw.trim().strip_prefix("عنوان")
            && let Some(lvl) = parse_trailing_heading_num(rest)
        {
            return Some(lvl);
        }
    }
    None
}

fn parse_trailing_heading_num(rest: &str) -> Option<u8> {
    let trimmed = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '-' || c == '_');
    if trimmed.is_empty() || !trimmed.chars().all(|c| c.is_ascii_digit()) {
        return None;
    }
    let n = trimmed.parse::<u8>().ok()?;
    if (1..=9).contains(&n) { Some(n) } else { None }
}

/// Computes the median font size (in OOXML half-points) across body paragraphs.
///
/// Falls back to `fallback` when no body paragraph font sizes were recorded.
pub(crate) fn compute_median_body_font_size(sizes: &[u32], fallback: u32) -> u32 {
    if sizes.is_empty() {
        return fallback;
    }
    let mut sorted = sizes.to_vec();
    sorted.sort_unstable();
    let mid = sorted.len() / 2;
    if sorted.len().is_multiple_of(2) {
        (sorted[mid - 1] + sorted[mid]) / 2
    } else {
        sorted[mid]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_based_on_inheritance_and_sz_cs() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <w:styles xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
          <w:docDefaults>
            <w:rPrDefault><w:rPr><w:sz w:val="22"/><w:szCs w:val="24"/></w:rPr></w:rPrDefault>
          </w:docDefaults>
          <w:style w:type="paragraph" w:styleId="Normal">
            <w:name w:val="Normal"/>
            <w:rPr><w:sz w:val="24"/><w:szCs w:val="28"/></w:rPr>
          </w:style>
          <w:style w:type="paragraph" w:styleId="Heading1">
            <w:name w:val="heading 1"/>
            <w:basedOn w:val="Normal"/>
            <w:pPr><w:outlineLvl w:val="0"/></w:pPr>
            <w:rPr><w:b/><w:bCs/><w:szCs w:val="36"/></w:rPr>
          </w:style>
          <w:style w:type="paragraph" w:styleId="CustomSection">
            <w:name w:val="Section Custom"/>
            <w:basedOn w:val="Normal"/>
            <w:pPr><w:outlineLvl w:val="1"/></w:pPr>
          </w:style>
        </w:styles>"#;

        let sheet = StyleSheet::parse(xml).expect("parse styles");
        let h1 = sheet.get("Heading1").expect("Heading1 exists");
        assert_eq!(h1.heading_level, Some((1, HeadingSource::Styled)));
        assert_eq!(h1.sz, Some(24)); // inherited from Normal
        assert_eq!(h1.sz_cs, Some(36)); // overridden
        assert_eq!(h1.bold, Some(true));
        assert_eq!(h1.bold_cs, Some(true));

        let custom = sheet.get("CustomSection").expect("CustomSection exists");
        assert_eq!(custom.heading_level, Some((2, HeadingSource::OutlineLvl)));
        assert_eq!(custom.sz_cs, Some(28)); // inherited from Normal

        assert_eq!(compute_median_body_font_size(&[28, 28, 24, 32, 28], 22), 28);
        assert_eq!(compute_median_body_font_size(&[], 24), 24);
    }
}
