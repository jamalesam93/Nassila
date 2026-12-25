//! OOXML `word/numbering.xml` parser and stateful list counter supporting
//! `decimal`, `bullet`, `lowerLetter`, `upperLetter`, `lowerRoman`, `upperRoman`,
//! `arabicAlpha`, and `arabicAbjad` numbering formats with `w:lvlOverride` support.

use std::collections::HashMap;

use maktab_ir::{ListFormat, ListMeta};
use quick_xml::Reader;
use quick_xml::events::Event;

use crate::DocxError;
use crate::xml_util::attr_val;

/// Arabic alphabetical sequence (الهجائي — 28 letters) used by OOXML `arabicAlpha`.
const ARABIC_ALPHA: &[&str] = &[
    "أ", "ب", "ت", "ث", "ج", "ح", "خ", "د", "ذ", "ر", "ز", "س", "ش", "ص", "ض", "ط", "ظ", "ع", "غ",
    "ف", "ق", "ك", "ل", "م", "ن", "ه", "و", "ي",
];

/// Arabic abjad sequence (الأبجدي — 28 letters) used by OOXML `arabicAbjad`.
const ARABIC_ABJAD: &[&str] = &[
    "أ", "ب", "ج", "د", "ه", "و", "ز", "ح", "ط", "ي", "ك", "ل", "م", "ن", "س", "ع", "ف", "ص", "ق",
    "ر", "ش", "ت", "ث", "خ", "ذ", "ض", "ظ", "غ",
];

#[derive(Debug, Clone)]
struct LevelDef {
    ilvl: u8,
    start: i64,
    format: ListFormat,
    lvl_text: String,
    lvl_restart: Option<u8>,
}

impl Default for LevelDef {
    fn default() -> Self {
        Self {
            ilvl: 0,
            start: 1,
            format: ListFormat::Decimal,
            lvl_text: "%1.".to_owned(),
            lvl_restart: None,
        }
    }
}

#[derive(Debug, Clone, Default)]
struct LevelOverride {
    start_override: Option<i64>,
    lvl: Option<LevelDef>,
}

#[derive(Debug, Clone, Default)]
struct NumDef {
    abstract_num_id: String,
    overrides: HashMap<u8, LevelOverride>,
}

/// Stateful OOXML list numbering registry parsed from `word/numbering.xml`.
#[derive(Debug, Clone, Default)]
pub(crate) struct NumberingRegistry {
    abstract_nums: HashMap<String, HashMap<u8, LevelDef>>,
    nums: HashMap<String, NumDef>,
    counters: HashMap<(String, u8), i64>,
}

impl NumberingRegistry {
    /// Parses `word/numbering.xml` into a [`NumberingRegistry`].
    pub(crate) fn parse(xml: &str) -> Result<Self, DocxError> {
        let mut reader = Reader::from_str(xml);

        let mut abstract_nums: HashMap<String, HashMap<u8, LevelDef>> = HashMap::new();
        let mut nums: HashMap<String, NumDef> = HashMap::new();

        let mut cur_abstract_id: Option<String> = None;
        let mut cur_abstract_lvls: HashMap<u8, LevelDef> = HashMap::new();

        let mut cur_num_id: Option<String> = None;
        let mut cur_num_def: Option<NumDef> = None;
        let mut cur_override_ilvl: Option<u8> = None;
        let mut cur_override: Option<LevelOverride> = None;

        let mut cur_lvl: Option<LevelDef> = None;

        loop {
            match reader.read_event()? {
                Event::Start(e) => match e.local_name().as_ref() {
                    "abstractNum" => {
                        cur_abstract_id = attr_val(&e, "abstractNumId");
                        cur_abstract_lvls.clear();
                    }
                    "num" => {
                        cur_num_id = attr_val(&e, "numId");
                        cur_num_def = Some(NumDef::default());
                    }
                    "lvlOverride" if cur_num_def.is_some() => {
                        cur_override_ilvl = attr_val(&e, "ilvl").and_then(|s| s.parse::<u8>().ok());
                        cur_override = Some(LevelOverride::default());
                    }
                    "lvl" if cur_abstract_id.is_some() || cur_override.is_some() => {
                        let ilvl = attr_val(&e, "ilvl")
                            .and_then(|s| s.parse::<u8>().ok())
                            .unwrap_or(0);
                        cur_lvl = Some(LevelDef {
                            ilvl,
                            lvl_text: format!("%{}.", ilvl + 1),
                            ..LevelDef::default()
                        });
                    }
                    tag => apply_numbering_leaf(
                        tag,
                        &e,
                        cur_lvl.as_mut(),
                        cur_num_def.as_mut(),
                        cur_override.as_mut(),
                    ),
                },
                Event::Empty(e) => {
                    apply_numbering_leaf(
                        e.local_name().as_ref(),
                        &e,
                        cur_lvl.as_mut(),
                        cur_num_def.as_mut(),
                        cur_override.as_mut(),
                    );
                }
                Event::End(e) => match e.local_name().as_ref() {
                    "lvl" => {
                        if let Some(lvl) = cur_lvl.take() {
                            if let Some(ov) = cur_override.as_mut() {
                                ov.lvl = Some(lvl);
                            } else if cur_abstract_id.is_some() {
                                cur_abstract_lvls.insert(lvl.ilvl, lvl);
                            }
                        }
                    }
                    "lvlOverride" => {
                        if let (Some(ilvl), Some(ov), Some(nd)) = (
                            cur_override_ilvl.take(),
                            cur_override.take(),
                            cur_num_def.as_mut(),
                        ) {
                            nd.overrides.insert(ilvl, ov);
                        }
                    }
                    "abstractNum" => {
                        if let Some(aid) = cur_abstract_id.take() {
                            abstract_nums.insert(aid, std::mem::take(&mut cur_abstract_lvls));
                        }
                    }
                    "num" => {
                        if let (Some(nid), Some(nd)) = (cur_num_id.take(), cur_num_def.take()) {
                            nums.insert(nid, nd);
                        }
                    }
                    _ => {}
                },
                Event::Eof => break,
                _ => {}
            }
        }

        Ok(Self {
            abstract_nums,
            nums,
            counters: HashMap::new(),
        })
    }

    /// Advances the stateful counter for `(num_id, ilvl)` and returns the rendered [`ListMeta`].
    ///
    /// Returns `None` when `num_id` is `"0"` / empty or when `w:numFmt="none"`.
    pub(crate) fn next_list_meta(&mut self, num_id: &str, ilvl: u8) -> Option<ListMeta> {
        if num_id.is_empty() || num_id == "0" {
            return None;
        }

        let def = self.resolve_level_def(num_id, ilvl);
        if matches!(&def.format, ListFormat::Other(s) if s.eq_ignore_ascii_case("none")) {
            return None;
        }

        if def.format == ListFormat::Bullet {
            return Some(ListMeta {
                num_id: num_id.to_owned(),
                level: ilvl,
                format: ListFormat::Bullet,
                prefix: "- ".to_owned(),
            });
        }

        // Advance counter for (num_id, ilvl).
        let key = (num_id.to_owned(), ilvl);
        let next_val = match self.counters.get(&key).copied() {
            Some(prev) => prev + 1,
            None => def.start,
        };
        self.counters.insert(key, next_val);

        // Reset deeper levels belonging to the same num_id unless lvlRestart == 0.
        let deeper_keys: Vec<(String, u8)> = self
            .counters
            .keys()
            .filter(|(nid, lvl)| nid == num_id && *lvl > ilvl)
            .cloned()
            .collect();
        for dk in deeper_keys {
            let deeper_def = self.resolve_level_def(num_id, dk.1);
            if deeper_def.lvl_restart != Some(0) {
                self.counters.remove(&dk);
            }
        }

        let prefix = self.render_lvl_text(num_id, ilvl, &def, next_val);

        Some(ListMeta {
            num_id: num_id.to_owned(),
            level: ilvl,
            format: def.format,
            prefix,
        })
    }

    fn resolve_level_def(&self, num_id: &str, ilvl: u8) -> LevelDef {
        let mut def = LevelDef {
            ilvl,
            lvl_text: format!("%{}.", ilvl + 1),
            ..LevelDef::default()
        };

        if let Some(num_def) = self.nums.get(num_id) {
            if let Some(abs_map) = self.abstract_nums.get(&num_def.abstract_num_id)
                && let Some(abs_lvl) = abs_map.get(&ilvl)
            {
                def = abs_lvl.clone();
            }
            if let Some(ov) = num_def.overrides.get(&ilvl) {
                if let Some(lvl_ov) = &ov.lvl {
                    def = lvl_ov.clone();
                }
                if let Some(start_ov) = ov.start_override {
                    def.start = start_ov;
                }
            }
        }

        def
    }

    fn render_lvl_text(&self, num_id: &str, ilvl: u8, def: &LevelDef, current_val: i64) -> String {
        let template = def.lvl_text.trim();
        if template.is_empty() || !template.contains('%') {
            let formatted = format_number(current_val, &def.format);
            return format!("{formatted}. ");
        }

        let mut out = String::new();
        let mut chars = template.chars().peekable();
        while let Some(ch) = chars.next() {
            if ch == '%'
                && let Some(&next_ch) = chars.peek()
                && ('1'..='9').contains(&next_ch)
            {
                chars.next();
                let target_ilvl = (next_ch as u8) - b'1';
                if target_ilvl == ilvl {
                    out.push_str(&format_number(current_val, &def.format));
                } else {
                    let target_def = self.resolve_level_def(num_id, target_ilvl);
                    let val = self
                        .counters
                        .get(&(num_id.to_owned(), target_ilvl))
                        .copied()
                        .unwrap_or(target_def.start);
                    out.push_str(&format_number(val, &target_def.format));
                }
                continue;
            }
            out.push(ch);
        }

        let trimmed = out.trim();
        if trimmed.is_empty() {
            let formatted = format_number(current_val, &def.format);
            format!("{formatted}. ")
        } else {
            format!("{trimmed} ")
        }
    }
}

fn apply_numbering_leaf(
    tag: &str,
    e: &quick_xml::events::BytesStart<'_>,
    cur_lvl: Option<&mut LevelDef>,
    cur_num_def: Option<&mut NumDef>,
    cur_override: Option<&mut LevelOverride>,
) {
    if let Some(lvl) = cur_lvl {
        match tag {
            "start" => {
                if let Some(v) = attr_val(e, "val").and_then(|s| s.parse::<i64>().ok()) {
                    lvl.start = v;
                }
            }
            "numFmt" => {
                if let Some(v) = attr_val(e, "val") {
                    lvl.format = parse_list_format(&v);
                }
            }
            "lvlText" => {
                if let Some(v) = attr_val(e, "val") {
                    lvl.lvl_text = v;
                }
            }
            "lvlRestart" => {
                if let Some(v) = attr_val(e, "val").and_then(|s| s.parse::<u8>().ok()) {
                    lvl.lvl_restart = Some(v);
                }
            }
            _ => {}
        }
        return;
    }

    if let Some(ov) = cur_override
        && tag == "startOverride"
        && let Some(v) = attr_val(e, "val").and_then(|s| s.parse::<i64>().ok())
    {
        ov.start_override = Some(v);
        return;
    }

    if let Some(nd) = cur_num_def
        && tag == "abstractNumId"
        && let Some(v) = attr_val(e, "val")
    {
        nd.abstract_num_id = v;
    }
}

fn parse_list_format(val: &str) -> ListFormat {
    match val {
        "decimal" | "decimalZero" | "decimalEnclosedCircle" | "decimalEnclosedParen" => {
            ListFormat::Decimal
        }
        "bullet" => ListFormat::Bullet,
        "lowerLetter" => ListFormat::LowerLetter,
        "upperLetter" => ListFormat::UpperLetter,
        "lowerRoman" => ListFormat::LowerRoman,
        "upperRoman" => ListFormat::UpperRoman,
        "arabicAlpha" => ListFormat::ArabicAlpha,
        "arabicAbjad" => ListFormat::ArabicAbjad,
        other => ListFormat::Other(other.to_owned()),
    }
}

pub(crate) fn format_number(n: i64, format: &ListFormat) -> String {
    if n <= 0 {
        return n.to_string();
    }
    let u = n as usize;
    match format {
        ListFormat::Decimal | ListFormat::Other(_) => n.to_string(),
        ListFormat::Bullet => "-".to_owned(),
        ListFormat::LowerLetter => format_latin_alpha(u, false),
        ListFormat::UpperLetter => format_latin_alpha(u, true),
        ListFormat::LowerRoman => format_roman(u).to_ascii_lowercase(),
        ListFormat::UpperRoman => format_roman(u),
        ListFormat::ArabicAlpha => format_arabic_seq(u, ARABIC_ALPHA),
        ListFormat::ArabicAbjad => format_arabic_seq(u, ARABIC_ABJAD),
    }
}

/// Formats 1-based positive integers as OOXML alphabetic markers (`a..z, aa..zz`).
fn format_latin_alpha(n: usize, upper: bool) -> String {
    let idx = (n - 1) % 26;
    let repeat = ((n - 1) / 26) + 1;
    let base = if upper { b'A' } else { b'a' };
    let ch = (base + idx as u8) as char;
    std::iter::repeat_n(ch, repeat).collect()
}

/// Formats 1-based positive integers using an Arabic 28-letter sequence (`أ..ي` or `أ..غ`).
fn format_arabic_seq(n: usize, table: &[&str]) -> String {
    let idx = (n - 1) % table.len();
    let repeat = ((n - 1) / table.len()) + 1;
    table[idx].repeat(repeat)
}

/// Formats 1-based positive integers as standard uppercase Roman numerals.
fn format_roman(mut n: usize) -> String {
    if n >= 4000 {
        return n.to_string();
    }
    const TABLE: &[(usize, &str)] = &[
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for &(val, sym) in TABLE {
        while n >= val {
            out.push_str(sym);
            n -= val;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn supports_decimal_bullet_letter_roman_arabic_and_lvl_override() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
        <w:numbering xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
          <w:abstractNum w:abstractNumId="1">
            <w:lvl w:ilvl="0">
              <w:start w:val="1"/>
              <w:numFmt w:val="decimal"/>
              <w:lvlText w:val="%1."/>
            </w:lvl>
            <w:lvl w:ilvl="1">
              <w:start w:val="1"/>
              <w:numFmt w:val="lowerLetter"/>
              <w:lvlText w:val="%2)"/>
            </w:lvl>
          </w:abstractNum>
          <w:abstractNum w:abstractNumId="2">
            <w:lvl w:ilvl="0">
              <w:start w:val="1"/>
              <w:numFmt w:val="arabicAlpha"/>
              <w:lvlText w:val="%1."/>
            </w:lvl>
            <w:lvl w:ilvl="1">
              <w:start w:val="1"/>
              <w:numFmt w:val="arabicAbjad"/>
              <w:lvlText w:val="%2-"/>
            </w:lvl>
          </w:abstractNum>
          <w:abstractNum w:abstractNumId="3">
            <w:lvl w:ilvl="0">
              <w:start w:val="1"/>
              <w:numFmt w:val="upperRoman"/>
              <w:lvlText w:val="%1."/>
            </w:lvl>
            <w:lvl w:ilvl="1">
              <w:numFmt w:val="bullet"/>
              <w:lvlText w:val="•"/>
            </w:lvl>
          </w:abstractNum>
          <w:num w:numId="10">
            <w:abstractNumId w:val="1"/>
            <w:lvlOverride w:ilvl="0"><w:startOverride w:val="5"/></w:lvlOverride>
          </w:num>
          <w:num w:numId="20"><w:abstractNumId w:val="2"/></w:num>
          <w:num w:numId="30"><w:abstractNumId w:val="3"/></w:num>
        </w:numbering>"#;

        let mut reg = NumberingRegistry::parse(xml).expect("parse numbering");

        let m1 = reg.next_list_meta("10", 0).unwrap();
        assert_eq!(m1.prefix, "5. ");
        assert_eq!(m1.format, ListFormat::Decimal);

        let m1a = reg.next_list_meta("10", 1).unwrap();
        assert_eq!(m1a.prefix, "a) ");
        assert_eq!(m1a.format, ListFormat::LowerLetter);

        let m2 = reg.next_list_meta("10", 0).unwrap();
        assert_eq!(m2.prefix, "6. ");
        // Sub-level resets when parent level increments
        let m2a = reg.next_list_meta("10", 1).unwrap();
        assert_eq!(m2a.prefix, "a) ");

        // ArabicAlpha + ArabicAbjad
        assert_eq!(reg.next_list_meta("20", 0).unwrap().prefix, "أ. ");
        assert_eq!(reg.next_list_meta("20", 0).unwrap().prefix, "ب. ");
        assert_eq!(reg.next_list_meta("20", 0).unwrap().prefix, "ت. ");
        assert_eq!(reg.next_list_meta("20", 1).unwrap().prefix, "أ- ");
        assert_eq!(reg.next_list_meta("20", 1).unwrap().prefix, "ب- ");
        assert_eq!(reg.next_list_meta("20", 1).unwrap().prefix, "ج- ");

        // UpperRoman + Bullet
        assert_eq!(reg.next_list_meta("30", 0).unwrap().prefix, "I. ");
        assert_eq!(reg.next_list_meta("30", 0).unwrap().prefix, "II. ");
        assert_eq!(reg.next_list_meta("30", 0).unwrap().prefix, "III. ");
        assert_eq!(reg.next_list_meta("30", 0).unwrap().prefix, "IV. ");
        assert_eq!(reg.next_list_meta("30", 1).unwrap().prefix, "- ");
        assert_eq!(reg.next_list_meta("0", 0), None);
    }
}
