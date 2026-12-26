//! Shared ZIP and `quick-xml` 0.43 helpers for OOXML parsing.

use std::collections::HashMap;
use std::io::{Cursor, Read};

use maktab_ir::{InlineSpan, InlineSpanKind};
use quick_xml::{Reader, XmlVersion};
use quick_xml::events::{BytesRef, BytesStart, Event};
use zip::ZipArchive;
use zip::result::ZipError;

use crate::DocxError;

/// Reads a UTF-8 XML part from a `.docx` ZIP archive, returning `Ok(None)` if absent.
pub(crate) fn read_zip_part(
    archive: &mut ZipArchive<Cursor<&[u8]>>,
    name: &str,
) -> Result<Option<String>, DocxError> {
    match archive.by_name(name) {
        Ok(mut file) => {
            let mut buf = Vec::with_capacity(file.size() as usize);
            file.read_to_end(&mut buf)?;
            let text = String::from_utf8(buf)?;
            Ok(Some(text.trim_start_matches('\u{feff}').to_owned()))
        }
        Err(ZipError::FileNotFound) => Ok(None),
        Err(err) => Err(DocxError::Zip(err)),
    }
}

/// Parses an OOXML `.rels` XML file into a map of `Id -> Target`.
pub(crate) fn parse_rels(xml: &str) -> Result<HashMap<String, String>, DocxError> {
    let mut reader = Reader::from_str(xml);
    let mut map = HashMap::new();

    loop {
        match reader.read_event()? {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == "Relationship" => {
                if let (Some(id), Some(target)) = (attr_val(&e, "Id"), attr_val(&e, "Target"))
                    && !id.is_empty()
                    && !target.is_empty()
                {
                    map.insert(id, target);
                }
            }
            Event::Eof => break,
            _ => {}
        }
    }

    Ok(map)
}

/// Returns the unescaped value of the first attribute matching `local` (ignoring namespace prefix).
pub(crate) fn attr_val(e: &BytesStart<'_>, local: &str) -> Option<String> {
    for attr in e.attributes().flatten() {
        if attr.key.local_name().as_ref() == local
            && let Ok(val) = attr.normalized_value(XmlVersion::Implicit1_0)
        {
            return Some(val.into_owned());
        }
    }
    None
}

/// Parses an OOXML boolean toggle element such as `<w:b/>`, `<w:b w:val="0"/>`, or `<w:bidi/>`.
///
/// In WordprocessingML, the absence of `w:val` means `true`; `"0"`, `"false"`, and `"none"`
/// explicitly mean `false`.
pub(crate) fn parse_w_bool(e: &BytesStart<'_>) -> bool {
    match attr_val(e, "val") {
        None => true,
        Some(v) => !matches!(
            v.trim().to_ascii_lowercase().as_str(),
            "0" | "false" | "off" | "none"
        ),
    }
}

/// Decodes a `quick-xml` `Event::GeneralRef` into its character/string representation.
pub(crate) fn resolve_general_ref(r: &BytesRef<'_>) -> String {
    if let Ok(Some(ch)) = r.resolve_char_ref() {
        return ch.to_string();
    }
    match r.as_ref() {
        "amp" => "&".to_owned(),
        "lt" => "<".to_owned(),
        "gt" => ">".to_owned(),
        "quot" => "\"".to_owned(),
        "apos" => "'".to_owned(),
        other => format!("&{other};"),
    }
}

/// Returns `true` if `ch` is an Arabic alphabetic letter.
pub(crate) fn is_arabic_letter(ch: char) -> bool {
    matches!(
        ch,
        '\u{0621}'..='\u{063A}'
            | '\u{0641}'..='\u{064A}'
            | '\u{0671}'..='\u{06D3}'
            | '\u{06D5}'
            | '\u{06FA}'..='\u{06FC}'
            | '\u{0750}'..='\u{077F}'
            | '\u{08A0}'..='\u{08FF}'
            | '\u{FB50}'..='\u{FDFF}'
            | '\u{FE70}'..='\u{FEFF}'
    )
}

/// Returns `true` if `ch` is a Latin alphabetic letter.
pub(crate) fn is_latin_letter(ch: char) -> bool {
    ch.is_ascii_alphabetic()
        || matches!(
            ch,
            '\u{00C0}'..='\u{00D6}' | '\u{00D8}'..='\u{00F6}' | '\u{00F8}'..='\u{024F}'
        )
}

/// Counts `(arabic_letters, latin_letters)` in `text`.
pub(crate) fn count_script_letters(text: &str) -> (usize, usize) {
    let mut ar = 0usize;
    let mut en = 0usize;
    for ch in text.chars() {
        if is_arabic_letter(ch) {
            ar += 1;
        } else if is_latin_letter(ch) {
            en += 1;
        }
    }
    (ar, en)
}

/// Determines whether a block should be flagged as RTL (`rtl: true`).
pub(crate) fn infer_rtl(explicit_bidi: Option<bool>, text: &str) -> bool {
    if explicit_bidi == Some(true) {
        return true;
    }
    let (ar, en) = count_script_letters(text);
    ar > 0 && ar >= en
}

#[derive(Debug, Clone)]
pub(crate) struct PendingSpan {
    pub(crate) start: usize,
    pub(crate) end: usize,
    pub(crate) kind: InlineSpanKind,
}

/// Maps OOXML empty whitespace/break elements (`tab`, `br`, `cr`, `noBreakHyphen`) to text chars.
pub(crate) fn push_ooxml_empty_char(tag: &str, buf: &mut String) -> bool {
    match tag {
        "tab" => buf.push('\t'),
        "br" | "cr" => buf.push('\n'),
        "noBreakHyphen" => buf.push('-'),
        _ => return false,
    }
    true
}

/// Adjusts pending UTF-8 byte-range spans after trimming leading whitespace and optional prefix.
pub(crate) fn finalize_spans(
    final_text: &str,
    trim_start: usize,
    prefix_len: usize,
    pending: &[PendingSpan],
) -> Vec<InlineSpan> {
    let body_len = final_text.len().saturating_sub(prefix_len);
    let mut out = Vec::with_capacity(pending.len());
    for sp in pending {
        let adj_start = sp.start.saturating_sub(trim_start).min(body_len);
        let adj_end = sp.end.saturating_sub(trim_start).min(body_len);
        let is_field = matches!(sp.kind, InlineSpanKind::FieldCode { .. });
        if adj_end > adj_start || is_field {
            out.push(InlineSpan::from_byte_range(
                final_text,
                prefix_len + adj_start,
                prefix_len + adj_end,
                sp.kind.clone(),
            ));
        }
    }
    out
}
