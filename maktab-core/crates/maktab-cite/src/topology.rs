//! Multi-topology reference segmentation across structured [`DocumentIr`] blocks.
//!
//! Handles all four real-world academic topologies:
//! 1. Interleaved Markdown footnotes (`[^N]: ...`)
//! 2. Heading-scoped monolithic bibliography sections (strictly terminated before trailing CVs/appendices)
//! 3. Per-chapter reference sections (`References — Chapter N`)
//! 4. Native Word footnotes/endnotes (`doc.footnotes` / `doc.endnotes`)

use std::collections::HashSet;
use std::sync::OnceLock;

use maktab_ir::{
    BibEntryIr, BlockIr, BlockKind, DocumentIr, DocumentTopology, ListFormat, NoteIr,
    ReferenceSectionIr, SemanticRole,
};
use regex::Regex;

use crate::csl::parse_csl_entry;
use crate::normalize::{fold_digits, normalize_arabic};

fn md_footnote_def_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)^\s*\[\^(\d{1,4})\]:\s*(.+)$").expect("valid regex"))
}

fn glossary_decoy_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)(?:المصطلحات|الاختصارات|اختصارات|glossary|abbreviations|تسلسل\s+المصادر|source\s+hierarchy|قائمه\s+الجداول|قائمه\s+الاشكال|list\s+of\s+(?:tables|figures))",
        )
        .expect("valid regex")
    })
}

fn toc_header_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?iu)^(?:\d{1,2}\.?\s*)?(?:جدول\s+المحتويات|فهرس\s+المحتويات|قائمه\s+المحتويات|فهرس\s+الموضوعات|محتويات\s+(?:البحث|الدراسه)|هيكل\s+(?:البحث|الدراسه)|خطه\s+(?:البحث|الدراسه)|عناصر\s+(?:البحث|الدراسه)|المحتويات|table\s+of\s+contents|list\s+of\s+contents|contents)\s*[:：.]?\s*$")
            .expect("valid regex")
    })
}

fn toc_trailing_page_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:\t|\s{2,}|\.{2,}|…|_+)\s*\d{1,4}\s*$").expect("valid regex"))
}

fn ref_header_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)^(?:\d{1,2}(?:\.\d{1,2})?\.?\s*)?(?:references?(?:\s*[-–—:]\s*.+)?|bibliography(?:\s*[-–—:]\s*.+)?|works?\s+cited|literature\s+cited|reference\s+list|cited\s+works|selected\s+bibliography|(?:قائمه\s+|لائحه\s+|ثبت\s+|فهرس\s+|اهم\s+)?(?:ال)?(?:مراجع|مصادر)(?:\s+و(?:ال)?(?:مصادر|مراجع|دوريات))?(?:\s+(?:العربيه|الاجنبيه|الانجليزيه|الاساسيه|الرئيسيه|العلميه|المعتمده))?(?:\s*\([^)]+\))?(?:\s*[-–—:].+)?|(?:اولا|ثانيا|ثالثا)\s*[:：.]?\s*(?:ال)?(?:مراجع|مصادر).*|الهوامش\s+والمراجع|المراجع\s+والهوامش)\s*[:：.،]?\s*$",
        )
        .expect("valid regex")
    })
}

fn ref_subheading_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)^(?:(?:\d{1,2}\s*[-–—.):]\s*|(?:اولا|ثانيا|ثالثا|رابعا|خامسا)\s*[:：.\-–—]?\s*)?(?:ال)?(?:مراجع|مصادر)(?:\s+(?:باللغه\s+)?(?:العربيه|الفرنسيه|الاجنبيه|الانجليزيه|الالكترونيه|الشرعيه|التراثيه|المترجمه|الاوليه|الثانويه))?|(?:اولا|ثانيا|ثالثا|رابعا|خامسا)\s*[:：.\-–—]?\s*(?:ال)?(?:كتب|رسائل|مقالات|دوريات|تقارير|قوانين|مواقع|بحوث|ابحاث).*|(?:ال)?(?:مواقع\s+(?:الالكترونيه|الانترنت)|مقالات\s+(?:ال)?الكترونيه|بحوث(?:\s+(?:الاكاديميه|العلميه))?|ابحاث(?:\s+(?:الاكاديميه|العلميه))?|كتب|رسائل(?:\s+العلميه|\s+الجامعيه)?|مقالات|دوريات|تقارير|قوانين\s+والمعاهدات|القوانين\s+والمعاهدات|وثائق)|(?:primary|secondary|online|electronic|arabic|english|french|foreign)\s+(?:sources|references)|websites|books|articles|journals|reports|legislation|treaties)\s*[:：.،]?\s*$",
        )
        .expect("valid regex")
    })
}

fn cv_appendix_heading_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)(?:السيره\s+الذاتيه|ملحق(?:\s+|$)|الملاحق|curriculum\s+vitae|\bcv\b|\bappendix\b|\bappendices\b|ملاحظه\s+ختاميه|^\s*wp[1-9]\s*[:：\-–—])",
        )
        .expect("valid regex")
    })
}

fn cv_appendix_paragraph_start_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)^(?:\d{1,2}\.?\s*)?(?:ملحق\b|الملاحق\b|السيره\s+الذاتيه|curriculum\s+vitae|\bappendix\b|\bappendices\b|ملاحظه\s+ختاميه|wp[1-9]\s*[:：\-–—])",
        )
        .expect("valid regex")
    })
}

fn methodology_preamble_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)^(?:منهجيه\s+التوثيق|ملاحظه\s+(?:حول|عن)\s+التوثيق|تم\s+اعداد\s+هذه\s+القائمه|citation\s+methodology)",
        )
        .expect("valid regex")
    })
}

fn chapter_hint_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?iu)(chapter\s+\d+|ch\.?\s*\d+|الفصل\s+\S+|الباب\s+\S+|المبحث\s+\S+)")
            .expect("valid regex")
    })
}

fn bullet_entry_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?s)^\s*[-•▪◦–—]\s+(.+)$").expect("valid regex"))
}

fn multiline_entry_start_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^\s*(?:\[\d{1,3}\]|\(\d{1,3}\)|\d{1,3}[.)]|[-•▪◦])\s+").expect("valid regex")
    })
}

fn bare_url_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)^https?://\S+$").expect("valid regex"))
}

fn year_like_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?:1[34]\d{2}\s*هـ?|1[89]\d{2}|20\d{2})").expect("valid regex")
    })
}

fn bib_entry_cue_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)(?:\bdoi\b|دار\s+\S+|مكتبه\s+\S+|مجله\s+\S+|الطبعه|الناشر|تحقيق\s*[:：]|منشورات\s+\S+|د\.?\s*ت|بدون\s+تاريخ|السابق|المرجع\s+السابق|المصدر\s+السابق|نفس\s+المرجع|(?:انظر|ينظر|راجع)\s*[:：]|ص\s*\d{1,4}|\b(?:press|journal|university|vol\.?|pp?\.?\s*\d|ed\.|ibid|op\.\s*cit)\b)",
        )
        .expect("valid regex")
    })
}

fn is_decorative_char(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '*' | '-'
                | '_'
                | '='
                | '~'
                | '#'
                | '+'
                | '|'
                | '/'
                | '\\'
                | '•'
                | '·'
                | '∙'
                | '–'
                | '—'
                | '―'
                | '‹'
                | '›'
                | '«'
                | '»'
                | '۞'
                | '۝'
                | '\u{2022}'..='\u{2027}'
                | '\u{2190}'..='\u{21FF}'
                | '\u{2500}'..='\u{25FF}'
                | '\u{2600}'..='\u{27BF}'
                | '\u{2B00}'..='\u{2BFF}'
                | '\u{FE00}'..='\u{FE0F}'
                | '\u{1F300}'..='\u{1FAFF}'
        )
}

/// Strips leading and trailing decorative Unicode symbols, bullets, ornaments, and whitespace
/// before heading classification.
fn strip_decorative_edges(s: &str) -> &str {
    s.trim_matches(is_decorative_char)
}

fn looks_like_toc_line(s: &str) -> bool {
    if s.contains("...") || s.contains('…') || s.contains("___") || s.contains("···") {
        return true;
    }
    let folded = fold_digits(s);
    toc_trailing_page_re().is_match(&folded)
}

fn is_thematic_divider(s: &str) -> bool {
    let trimmed = s.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 40 {
        return false;
    }
    let non_ws: Vec<char> = trimmed.chars().filter(|c| !c.is_whitespace()).collect();
    non_ws.len() >= 3
        && non_ws.iter().all(|&c| {
            matches!(
                c,
                '*' | '-' | '_' | '=' | '~' | '–' | '—' | '―' | '•' | '·' | '✦' | '❖' | '◆' | '★'
            )
        })
}

fn parse_bare_entry_marker(folded: &str) -> Option<u32> {
    let s = folded.trim();
    let digits = if let Some(inner) = s.strip_prefix('[').and_then(|r| r.strip_suffix(']')) {
        inner.trim()
    } else if let Some(inner) = s.strip_prefix('(').and_then(|r| r.strip_suffix(')')) {
        inner.trim()
    } else {
        s.strip_suffix('.').or_else(|| s.strip_suffix(')'))?.trim()
    };
    if !(1..=3).contains(&digits.len()) || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let n = digits.parse::<u32>().ok()?;
    (1..=999).contains(&n).then_some(n)
}

/// Parses a leading numeric reference marker from a digit-folded line:
/// `[N]`, `(N)`, `N.`, `N)`, `N- `, `N.Text` (no-space), or `.NText` (RTL bidi),
/// returning `(entry_number, body_start_byte_in_folded)`.
fn parse_numbered_entry_prefix(folded: &str) -> Option<(u32, usize)> {
    let lead = folded.len() - folded.trim_start().len();
    let s = &folded[lead..];
    if s.is_empty() {
        return None;
    }

    // 1. `[N]` or `(N)`
    if let Some(close) = s
        .strip_prefix('[')
        .map(|_| ']')
        .or_else(|| s.strip_prefix('(').map(|_| ')'))
    {
        let rest = &s[1..];
        let digits_len = rest.bytes().take_while(u8::is_ascii_digit).count();
        if (1..=3).contains(&digits_len) && rest[digits_len..].starts_with(close) {
            let n = rest[..digits_len].parse::<u32>().ok()?;
            if (1..=999).contains(&n) {
                let after = &rest[digits_len + 1..];
                let ws = after.len() - after.trim_start().len();
                let body_start = lead + 1 + digits_len + 1 + ws;
                if body_start < folded.len() {
                    return Some((n, body_start));
                }
            }
        }
        return None;
    }

    // 2. `.NText` (RTL bidi artifact like `.3Burchinal`)
    if let Some(rest) = s.strip_prefix('.') {
        let digits_len = rest.bytes().take_while(u8::is_ascii_digit).count();
        if (1..=3).contains(&digits_len) {
            let n = rest[..digits_len].parse::<u32>().ok()?;
            if (1..=999).contains(&n) {
                let after = &rest[digits_len..];
                let ws = after.len() - after.trim_start().len();
                let body = &after[ws..];
                if body.chars().next().is_some_and(char::is_alphabetic) {
                    return Some((n, lead + 1 + digits_len + ws));
                }
            }
        }
        return None;
    }

    // 3. `N.`, `N)`, `N- `, `N– `, `N— ` (including no-space `2.زرارقة`, `4.Castro`)
    let digits_len = s.bytes().take_while(u8::is_ascii_digit).count();
    if !(1..=3).contains(&digits_len) {
        return None;
    }
    let n = s[..digits_len].parse::<u32>().ok()?;
    if !(1..=999).contains(&n) {
        return None;
    }
    let after_digits = &s[digits_len..];
    let first_ch = after_digits.chars().next()?;
    let delim_len = first_ch.len_utf8();
    match first_ch {
        '.' | ')' => {
            let after_delim = &after_digits[delim_len..];
            let ws = after_delim.len() - after_delim.trim_start().len();
            let body = &after_delim[ws..];
            if body.is_empty() {
                return None;
            }
            // Reject decimal numbers like `2.5` when there is no space after `.`.
            if ws == 0 && body.chars().next().is_some_and(|c| c.is_ascii_digit()) {
                return None;
            }
            Some((n, lead + digits_len + delim_len + ws))
        }
        '-' | '–' | '—' => {
            let after_delim = &after_digits[delim_len..];
            let ws = after_delim.len() - after_delim.trim_start().len();
            if ws == 0 {
                return None;
            }
            let body_start = lead + digits_len + delim_len + ws;
            if body_start < folded.len() {
                Some((n, body_start))
            } else {
                None
            }
        }
        _ => None,
    }
}

/// Returns `true` if `block` is a reference section header.
///
/// Respects pre-labeled [`SemanticRole::ReferenceHeader`] hints (e.g. from `maktab-embed`),
/// strips leading/trailing decorative Unicode ornaments, rejects glossary/TOC/source-hierarchy
/// decoys, and rejects mid-line captions such as `"المصادر: تقرير البنك الدولي..."`.
#[must_use]
pub fn is_reference_header(block: &BlockIr) -> bool {
    if matches!(
        block.role,
        SemanticRole::GlossaryDecoy | SemanticRole::Toc | SemanticRole::CvAppendix
    ) {
        return false;
    }
    if matches!(
        block.kind,
        BlockKind::Table(_) | BlockKind::FootnoteDef { .. } | BlockKind::Code
    ) {
        return false;
    }

    let trimmed = block.text.trim();
    if trimmed.is_empty() {
        return false;
    }
    if block.role == SemanticRole::ReferenceHeader {
        return true;
    }
    if trimmed.chars().count() > 120 || looks_like_toc_line(trimmed) {
        return false;
    }

    let cleaned = strip_decorative_edges(trimmed);
    if cleaned.is_empty() {
        return false;
    }

    let norm = normalize_arabic(cleaned);
    if glossary_decoy_re().is_match(&norm) || toc_header_re().is_match(&norm) {
        return false;
    }

    let is_heading = matches!(block.kind, BlockKind::Heading(_));
    if !is_heading {
        let body_part = cleaned.trim_end_matches([':', '：', '.', '،', ' ', '\t']);
        if body_part.chars().count() > 55
            || body_part.contains(':')
            || body_part.contains('：')
        {
            return false;
        }
    }

    ref_header_re().is_match(&norm)
}

/// Returns `true` if `block` is an Arabic or English category subheading inside an active
/// bibliography (e.g. `أولاً: المراجع العربية`, `المواقع الالكترونية:`, `الكتب`).
#[must_use]
pub fn is_reference_subheading(block: &BlockIr) -> bool {
    let trimmed = strip_decorative_edges(block.text.trim());
    if trimmed.is_empty() || trimmed.chars().count() > 80 {
        return false;
    }
    if matches!(block.kind, BlockKind::ListItem(_) | BlockKind::Table(_)) {
        return false;
    }
    let folded = fold_digits(trimmed);
    if year_like_re().is_match(&folded) || folded.contains("http://") || folded.contains("https://")
    {
        return false;
    }
    let norm = normalize_arabic(trimmed);
    ref_subheading_re().is_match(&norm)
}

/// Returns `true` if `block` marks the start of a CV or Appendix boundary that must terminate
/// an active reference section and be excluded from body citation scanning.
#[must_use]
pub fn is_cv_or_appendix_boundary(block: &BlockIr) -> bool {
    if block.role == SemanticRole::CvAppendix {
        return true;
    }
    let trimmed = block.text.trim();
    if trimmed.is_empty() {
        return false;
    }
    let cleaned = strip_decorative_edges(trimmed);
    let norm = normalize_arabic(cleaned);
    match block.kind {
        BlockKind::Heading(_) => cv_appendix_heading_re().is_match(&norm),
        BlockKind::Paragraph | BlockKind::ListItem(_) | BlockKind::TextBox => {
            if cv_appendix_paragraph_start_re().is_match(&norm) {
                // Guard against numbered bib entries whose title contains "ملحق"
                let folded = fold_digits(trimmed);
                if parse_numbered_entry_prefix(&folded).is_some() && year_like_re().is_match(&folded) {
                    return false;
                }
                return true;
            }
            trimmed.chars().count() < 100
                && parse_numbered_entry_prefix(&fold_digits(trimmed)).is_none()
                && !bullet_entry_re().is_match(trimmed)
                && (norm.contains("السيره الذاتيه") || norm.contains("curriculum vitae"))
        }
        _ => false,
    }
}

/// Detects an accidentally Heading-styled bibliography entry inside an active reference section
/// (e.g. `14. مقابلة: خبير الذكاء الاصطناعي ... (2024). أخبار الأمم المتحدة` in `ar_zenodo_13999005`).
fn looks_like_accidental_heading_entry(block: &BlockIr, prev_entry_num: Option<u32>) -> bool {
    let trimmed = block.text.trim();
    let folded = fold_digits(trimmed);
    if let Some((n, _)) = parse_numbered_entry_prefix(&folded) {
        let continues_seq = prev_entry_num.is_some_and(|p| n == p + 1);
        let has_bib_signal = year_like_re().is_match(&folded)
            || folded.contains("http://")
            || folded.contains("https://")
            || trimmed.chars().count() > 75;
        if continues_seq || has_bib_signal {
            return true;
        }
    }
    false
}

/// Extracts an explicit leading reference number (e.g. `[74]`, `(1)`, `15.`, `3)`, `7- `, `2.Name`)
/// and the cleaned entry text without the leading marker. Rejects years (`1400..=2099`) as entry numbers.
#[must_use]
pub fn extract_entry_number_and_text(block: &BlockIr, line: &str) -> (Option<u32>, String) {
    let trimmed = line.trim();
    let folded = fold_digits(trimmed);

    if let Some((n, _)) = parse_numbered_entry_prefix(&folded) {
        // Strip prefix from original text while keeping original Arabic characters intact.
        let stripped = strip_leading_marker_preserve_original(trimmed);
        return (Some(n), stripped);
    }

    // Fallback: check ListMeta decimal prefix if text did not already contain the number.
    if let BlockKind::ListItem(ref meta) = block.kind
        && meta.format == ListFormat::Decimal
    {
        let pfolded = fold_digits(meta.prefix.trim());
        let digits: String = pfolded.chars().take_while(|c| c.is_ascii_digit()).collect();
        if let Ok(n) = digits.parse::<u32>()
            && (1..=999).contains(&n)
        {
            let stripped = strip_leading_marker_preserve_original(trimmed);
            return (Some(n), stripped);
        }
    }

    if let Some(caps) = bullet_entry_re().captures(trimmed) {
        return (None, caps[1].trim().to_owned());
    }

    (None, trimmed.to_owned())
}

fn strip_leading_marker_preserve_original(s: &str) -> String {
    let (folded, map) = crate::normalize::fold_digits_with_map(s);
    if let Some((_, body_start)) = parse_numbered_entry_prefix(&folded) {
        let orig_start = map[body_start];
        return s[orig_start..].trim().to_owned();
    }
    if let Some(caps) = bullet_entry_re().captures(s) {
        return caps[1].trim().to_owned();
    }
    s.trim().to_owned()
}

/// Splits a single block into one or more bibliography entry lines when a plain-text paragraph
/// packs multiple numbered/bulleted entries separated by newlines.
fn split_block_entry_lines(text: &str) -> Vec<&str> {
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if lines.len() <= 1 {
        return if text.trim().is_empty() {
            Vec::new()
        } else {
            vec![text.trim()]
        };
    }

    let marker_lines = lines
        .iter()
        .filter(|l| multiline_entry_start_re().is_match(&fold_digits(l)))
        .count();
    if marker_lines >= 2 {
        lines
    } else {
        vec![text.trim()]
    }
}

/// Runs multi-topology segmentation over `doc`, populating:
/// - `doc.blocks[*].role` (and `BlockKind::FootnoteDef` for interleaved `[^N]:` defs)
/// - `doc.footnotes` (appending extracted interleaved `[^N]:` defs without duplicating native footnotes)
/// - `doc.reference_sections` (with parsed CSL metadata for each [`BibEntryIr`])
/// - `doc.topology`
pub fn segment_document(doc: &mut DocumentIr) {
    doc.reference_sections.clear();

    let mut existing_fn_ids: HashSet<String> =
        doc.footnotes.iter().map(|n| n.id.clone()).collect();
    let mut md_footnote_count: usize = 0;

    // Track blocks already claimed by a non-body structure (footnotes, ref sections, decoys, TOC, CV).
    let block_count = doc.blocks.len();
    let mut claimed = vec![false; block_count];

    // Pass 1: Extract interleaved Markdown footnote definitions `[^N]: ...`.
    for (idx, block) in doc.blocks.iter_mut().enumerate() {
        if let BlockKind::FootnoteDef { ref id } = block.kind {
            md_footnote_count += 1;
            block.role = SemanticRole::ReferenceEntry;
            claimed[idx] = true;
            if existing_fn_ids.insert(id.clone()) {
                doc.footnotes.push(NoteIr {
                    id: id.clone(),
                    text: block.text.trim().to_owned(),
                    spans: block.spans.clone(),
                });
            }
            continue;
        }

        let trimmed = block.text.trim();
        let (folded, map) = crate::normalize::fold_digits_with_map(trimmed);
        if let Some(caps) = md_footnote_def_re().captures(&folded) {
            let id = caps[1].to_owned();
            let body_m = caps.get(2).expect("capture group 2 exists");
            let body_orig = trimmed[map[body_m.start()]..map[body_m.end()]].trim().to_owned();
            block.kind = BlockKind::FootnoteDef { id: id.clone() };
            block.role = SemanticRole::ReferenceEntry;
            claimed[idx] = true;
            md_footnote_count += 1;
            if existing_fn_ids.insert(id.clone()) {
                doc.footnotes.push(NoteIr {
                    id,
                    text: body_orig,
                    spans: Vec::new(),
                });
            }
        }
    }

    // Pass 2: Mark Glossary / TOC decoys so they cannot trigger reference headers or CV boundaries.
    let mut in_toc = false;
    let mut toc_level: u8 = 1;
    for (idx, block) in doc.blocks.iter_mut().enumerate() {
        if claimed[idx] {
            continue;
        }
        let norm = normalize_arabic(strip_decorative_edges(block.text.trim()));
        if toc_header_re().is_match(&norm) && block.text.trim().chars().count() <= 80 {
            block.role = SemanticRole::Toc;
            claimed[idx] = true;
            in_toc = true;
            toc_level = match block.kind {
                BlockKind::Heading(ref h) => h.level,
                _ => 1,
            };
            continue;
        }
        if in_toc {
            if let BlockKind::Heading(ref h) = block.kind
                && h.level <= toc_level
            {
                in_toc = false;
            } else if block.text.trim().chars().count() <= 140
                && !matches!(block.kind, BlockKind::Heading(_))
            {
                block.role = SemanticRole::Toc;
                claimed[idx] = true;
                continue;
            } else {
                in_toc = false;
            }
        }

        if glossary_decoy_re().is_match(&norm) && block.text.trim().chars().count() <= 120 {
            block.role = SemanticRole::GlossaryDecoy;
            claimed[idx] = true;
        }
    }

    // Pass 3: Detect ALL heading-scoped reference sections (Monolithic + Per-Chapter).
    let mut raw_sections: Vec<RawSection> = Vec::new();
    let mut last_chapter_hint: Option<String> = None;

    let mut i = 0;
    while i < block_count {
        if claimed[i] {
            i += 1;
            continue;
        }

        // Track recent chapter headings for chapter_hint fallback.
        if let BlockKind::Heading(_) = doc.blocks[i].kind
            && !is_reference_header(&doc.blocks[i])
            && let Some(m) = chapter_hint_re().find(&doc.blocks[i].text)
        {
            last_chapter_hint = Some(m.as_str().trim().to_owned());
        }

        if is_reference_header(&doc.blocks[i]) {
            let header_block_id = doc.blocks[i].id;
            let header_text = doc.blocks[i].text.trim().to_owned();
            let heading_level = match doc.blocks[i].kind {
                BlockKind::Heading(ref h) => Some(h.level),
                _ => None,
            };
            let eff_hdr_level = heading_level.unwrap_or(1);
            let chapter_hint = chapter_hint_re()
                .find(&header_text)
                .map(|m| m.as_str().trim().to_owned())
                .or_else(|| last_chapter_hint.clone());

            let prev_header_role = doc.blocks[i].role;
            doc.blocks[i].role = SemanticRole::ReferenceHeader;
            claimed[i] = true;

            let mut newly_claimed: Vec<(usize, SemanticRole)> = vec![(i, prev_header_role)];
            let mut entries: Vec<RawEntry> = Vec::new();
            let mut prev_num: Option<u32> = None;
            let mut pending_num: Option<u32> = None;
            let mut swallowed_non_ref_headings: usize = 0;
            let mut j = i + 1;

            while j < block_count {
                if claimed[j] {
                    j += 1;
                    continue;
                }

                // Skip floating diagram/callout textboxes (e.g. PRISMA flow diagrams trailing References).
                if matches!(doc.blocks[j].kind, BlockKind::TextBox) {
                    j += 1;
                    continue;
                }

                // Strictly stop at any CV/Appendix boundary.
                if is_cv_or_appendix_boundary(&doc.blocks[j]) {
                    break;
                }

                // Check heading-level termination.
                if let BlockKind::Heading(ref nh) = doc.blocks[j].kind {
                    if is_reference_subheading(&doc.blocks[j]) {
                        newly_claimed.push((j, doc.blocks[j].role));
                        doc.blocks[j].role = SemanticRole::ReferenceHeader;
                        claimed[j] = true;
                        j += 1;
                        continue;
                    }
                    if nh.level <= eff_hdr_level {
                        if looks_like_accidental_heading_entry(&doc.blocks[j], prev_num) {
                            // Accidentally Heading-styled bibliography item: keep inside section.
                        } else {
                            break;
                        }
                    } else if !looks_like_accidental_heading_entry(&doc.blocks[j], prev_num) {
                        swallowed_non_ref_headings += 1;
                    }
                }

                // Stop if a new independent top-level reference header begins (e.g. adjacent
                // unstyled chapter reference blocks), unless it is a category subheading.
                if is_reference_subheading(&doc.blocks[j]) {
                    newly_claimed.push((j, doc.blocks[j].role));
                    doc.blocks[j].role = SemanticRole::ReferenceHeader;
                    claimed[j] = true;
                    j += 1;
                    continue;
                }
                if is_reference_header(&doc.blocks[j]) {
                    break;
                }

                let txt = doc.blocks[j].text.trim();
                if txt.is_empty() {
                    newly_claimed.push((j, doc.blocks[j].role));
                    claimed[j] = true;
                    j += 1;
                    continue;
                }

                // Skip methodology preamble lines right after the reference heading.
                if entries.is_empty()
                    && methodology_preamble_re().is_match(&normalize_arabic(txt))
                {
                    newly_claimed.push((j, doc.blocks[j].role));
                    doc.blocks[j].role = SemanticRole::ReferenceHeader;
                    claimed[j] = true;
                    j += 1;
                    continue;
                }

                // Attach bare continuation URL paragraph to the preceding reference entry
                // (e.g. `تم الاسترجاع من:\nhttps://...`).
                if bare_url_re().is_match(txt)
                    && let Some(prev) = entries.last_mut()
                    && (prev.raw.ends_with(':')
                        || prev.raw.ends_with('：')
                        || !prev.raw.contains("http"))
                {
                    prev.raw.push(' ');
                    prev.raw.push_str(txt);
                    newly_claimed.push((j, doc.blocks[j].role));
                    doc.blocks[j].role = SemanticRole::ReferenceEntry;
                    claimed[j] = true;
                    j += 1;
                    continue;
                }

                // Extract one or more entries from this block.
                let block_id = doc.blocks[j].id;
                let lines = split_block_entry_lines(txt);
                for line in lines {
                    if let Some(bare_n) = parse_bare_entry_marker(&fold_digits(line)) {
                        pending_num = Some(bare_n);
                        continue;
                    }
                    let (mut explicit_num, cleaned) =
                        extract_entry_number_and_text(&doc.blocks[j], line);
                    if cleaned.is_empty() {
                        continue;
                    }
                    if explicit_num.is_none()
                        && let Some(pn) = pending_num.take()
                    {
                        explicit_num = Some(pn);
                    } else if explicit_num.is_some() {
                        pending_num = None;
                    }
                    if let Some(n) = explicit_num {
                        prev_num = Some(n);
                    }
                    entries.push(RawEntry {
                        explicit_num,
                        raw: cleaned,
                        block_id,
                    });
                }
                newly_claimed.push((j, doc.blocks[j].role));
                doc.blocks[j].role = SemanticRole::ReferenceEntry;
                claimed[j] = true;
                j += 1;
            }

            // Guard against TOC / early-outline false-trigger swallowing body prose:
            // If a candidate header appears in the first 35% of a substantial document and its
            // collected blocks look like body prose rather than bibliography entries, roll back.
            if prev_header_role != SemanticRole::ReferenceHeader
                && is_early_prose_false_trigger(
                    i,
                    j,
                    block_count,
                    &entries,
                    swallowed_non_ref_headings,
                )
            {
                for (k, orig_role) in newly_claimed {
                    doc.blocks[k].role = orig_role;
                    claimed[k] = false;
                }
                i += 1;
                continue;
            }

            raw_sections.push(RawSection {
                header_block_id: Some(header_block_id),
                header_text,
                heading_level,
                chapter_hint,
                entries,
            });
            i = j;
        } else {
            i += 1;
        }
    }

    // Pass 3B: Fallback detector for unheaded tail numbered endnotes/references
    // (e.g. `(1)..(10)` following `* * *` at document tail when no headed ref section exists).
    if raw_sections.is_empty()
        && md_footnote_count == 0
        && doc.footnotes.is_empty()
        && doc.endnotes.is_empty()
        && let Some(tail_section) = detect_unheaded_tail_endnotes(doc, &mut claimed)
    {
        raw_sections.push(tail_section);
    }

    // Pass 4: Mark trailing CV/Appendix sections so body citation extraction skips them.
    let had_ref_section = !raw_sections.is_empty();
    let first_ref_idx = raw_sections
        .first()
        .and_then(|s| s.header_block_id)
        .and_then(|hid| doc.blocks.iter().position(|b| b.id == hid));

    let mut in_cv = false;
    for (idx, block) in doc.blocks.iter_mut().enumerate() {
        if claimed[idx] {
            continue;
        }
        if !in_cv && is_cv_or_appendix_boundary(block) {
            let norm = normalize_arabic(strip_decorative_edges(block.text.trim()));
            let explicit_cv =
                norm.contains("السيره الذاتيه") || norm.contains("curriculum vitae");
            let after_refs = first_ref_idx.is_some_and(|r| idx > r);
            let in_second_half = idx * 2 >= block_count;
            if explicit_cv || after_refs || (!had_ref_section && in_second_half) || block.role == SemanticRole::CvAppendix {
                in_cv = true;
            }
        }
        if in_cv {
            block.role = SemanticRole::CvAppendix;
            claimed[idx] = true;
        } else if block.role == SemanticRole::Unknown {
            block.role = SemanticRole::Body;
        }
    }

    // Pass 5: Build finalized ReferenceSectionIr entries with canonical keys & parsed CSL.
    let is_per_chapter = raw_sections.len() > 1;
    let mut used_keys: HashSet<String> = HashSet::new();

    for (sec_idx, sec) in raw_sections.into_iter().enumerate() {
        let sec_num = sec_idx + 1;
        let mut bib_entries = Vec::with_capacity(sec.entries.len());

        for (entry_idx, entry) in sec.entries.into_iter().enumerate() {
            let ordinal = entry.explicit_num.unwrap_or((entry_idx + 1) as u32);
            let base_key = if is_per_chapter {
                format!("ch{sec_num}-ref-{ordinal}")
            } else {
                format!("ref-{ordinal}")
            };
            let key = deduplicate_key(base_key, &mut used_keys);
            let csl = parse_csl_entry(&entry.raw);
            bib_entries.push(BibEntryIr {
                key,
                raw: entry.raw,
                block_id: entry.block_id,
                csl: Some(csl),
            });
        }

        doc.reference_sections.push(ReferenceSectionIr {
            header_block_id: sec.header_block_id,
            header_text: sec.header_text,
            heading_level: sec.heading_level,
            chapter_hint: sec.chapter_hint,
            entries: bib_entries,
        });
    }

    // Pass 6: Determine DocumentTopology.
    doc.topology = if md_footnote_count >= 5 && doc.reference_sections.is_empty() {
        DocumentTopology::InterleavedMdFootnotes
    } else if doc.reference_sections.len() > 1 {
        DocumentTopology::PerChapterRefs
    } else if doc.reference_sections.len() == 1 {
        DocumentTopology::MonolithicRefs
    } else if md_footnote_count >= 1 {
        DocumentTopology::InterleavedMdFootnotes
    } else if !doc.footnotes.is_empty() || !doc.endnotes.is_empty() {
        DocumentTopology::WordFootnotes
    } else {
        DocumentTopology::None
    };
}

fn deduplicate_key(base: String, used: &mut HashSet<String>) -> String {
    if used.insert(base.clone()) {
        return base;
    }
    let mut suffix = 2u32;
    loop {
        let candidate = format!("{base}-{suffix}");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

fn entry_has_bib_signal(raw: &str, explicit_num: Option<u32>) -> bool {
    if explicit_num.is_some() {
        return true;
    }
    let folded = fold_digits(raw);
    if year_like_re().is_match(&folded)
        || folded.contains("http://")
        || folded.contains("https://")
    {
        return true;
    }
    let norm = normalize_arabic(&folded);
    bib_entry_cue_re().is_match(&norm)
}

fn is_early_prose_false_trigger(
    header_idx: usize,
    end_idx: usize,
    block_count: usize,
    entries: &[RawEntry],
    swallowed_non_ref_headings: usize,
) -> bool {
    if block_count < 20 || header_idx * 100 >= block_count * 35 {
        return false;
    }
    if entries.is_empty() {
        return true;
    }

    let sample_n = entries.len().min(12);
    let bib_like = entries[..sample_n]
        .iter()
        .filter(|e| entry_has_bib_signal(&e.raw, e.explicit_num))
        .count();

    if swallowed_non_ref_headings >= 2 && bib_like * 100 < sample_n * 40 {
        return true;
    }
    if (end_idx - header_idx) * 100 > block_count * 40 && bib_like * 100 < sample_n * 40 {
        return true;
    }
    sample_n >= 3 && bib_like * 100 < sample_n * 25
}

fn detect_unheaded_tail_endnotes(
    doc: &mut DocumentIr,
    claimed: &mut [bool],
) -> Option<RawSection> {
    let block_count = doc.blocks.len();
    if block_count < 6 {
        return None;
    }

    // Trim trailing empty blocks.
    let mut end = block_count;
    while end > 0 && doc.blocks[end - 1].text.trim().is_empty() {
        end -= 1;
    }
    if end < 4 {
        return None;
    }

    // Collect contiguous numbered blocks backward from the tail.
    let mut run: Vec<(usize, u32, String)> = Vec::new();
    let mut idx = end;
    while idx > 0 {
        idx -= 1;
        if claimed[idx] {
            break;
        }
        let txt = doc.blocks[idx].text.trim();
        if txt.is_empty() {
            continue;
        }
        let folded = fold_digits(txt);
        if let Some((n, _)) = parse_numbered_entry_prefix(&folded) {
            let (_, cleaned) = extract_entry_number_and_text(&doc.blocks[idx], txt);
            if !cleaned.is_empty() {
                run.push((idx, n, cleaned));
                continue;
            }
        }
        break;
    }

    if run.len() < 3 {
        return None;
    }
    run.reverse();

    // Must start at 1 and be strictly sequential 1..=N.
    if run[0].1 != 1 {
        return None;
    }
    for w in run.windows(2) {
        if w[1].1 != w[0].1 + 1 {
            return None;
        }
    }

    let run_start = run[0].0;
    let divider_idx = run_start
        .checked_sub(1)
        .filter(|&d| !claimed[d] && is_thematic_divider(&doc.blocks[d].text));

    // Must live in the final 30% of the document (or final 40% when preceded by a thematic divider).
    let pos_ok = if divider_idx.is_some() {
        run_start * 100 >= block_count * 60
    } else {
        run_start * 100 >= block_count * 70
    };
    if !pos_ok {
        return None;
    }

    // Require bibliographic/endnote signal density so numbered recommendations lists never trigger.
    let bib_like = run
        .iter()
        .filter(|(_, _, cleaned)| entry_has_bib_signal(cleaned, None))
        .count();
    let min_pct = if divider_idx.is_some() { 30 } else { 40 };
    if bib_like < 2 || bib_like * 100 < run.len() * min_pct {
        return None;
    }

    let header_block_id = divider_idx.map(|d| {
        doc.blocks[d].role = SemanticRole::ReferenceHeader;
        claimed[d] = true;
        doc.blocks[d].id
    });

    let mut entries = Vec::with_capacity(run.len());
    for (bidx, num, cleaned) in run {
        let block_id = doc.blocks[bidx].id;
        doc.blocks[bidx].role = SemanticRole::ReferenceEntry;
        claimed[bidx] = true;
        entries.push(RawEntry {
            explicit_num: Some(num),
            raw: cleaned,
            block_id,
        });
    }

    Some(RawSection {
        header_block_id,
        header_text: String::new(),
        heading_level: None,
        chapter_hint: None,
        entries,
    })
}

struct RawSection {
    header_block_id: Option<usize>,
    header_text: String,
    heading_level: Option<u8>,
    chapter_hint: Option<String>,
    entries: Vec<RawEntry>,
}

struct RawEntry {
    explicit_num: Option<u32>,
    raw: String,
    block_id: usize,
}
