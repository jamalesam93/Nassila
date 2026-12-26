//! Hardened Arabic/English in-text citation parser with strict date/law/list guards
//! and document-level dominant citation-style inference.

use std::sync::OnceLock;

use maktab_ir::{
    BlockIr, BlockKind, CitationKind, DocumentIr, InTextCitationIr, InlineSpanKind, SemanticRole,
};
use regex::Regex;

use crate::normalize::{count_letters, fold_digits, fold_digits_with_map, normalize_arabic};

/// Returns `true` if `n` falls in the Hijri or Gregorian year range (`1400..=2099`),
/// which must NEVER be treated as a Vancouver/numeric citation index.
#[must_use]
pub fn is_year_number(n: u32) -> bool {
    (1400..=2099).contains(&n)
}

/// Safely parses a comma/range numeric citation specification (e.g. `"1"`, `"1-3"`, `"1, 4"`,
/// `"١، ٣-٥"`), rejecting years (`1400..=2099`), year ranges (`1962–1990`, `2026–2031`),
/// out-of-range numbers (`0` or `> 999`), inverted ranges, and huge ranges (`> 30` items).
#[must_use]
pub fn parse_numeric_list_safe(spec: &str) -> Vec<u32> {
    let folded = fold_digits(spec);
    let mut out = Vec::new();

    for raw_part in folded.split([',', '،']) {
        let part = raw_part.trim();
        if part.is_empty() {
            continue;
        }
        if part.contains(['-', '–', '—', '−']) {
            let bits: Vec<&str> = part
                .split(['-', '–', '—', '−'])
                .map(str::trim)
                .collect();
            if bits.len() != 2 {
                return Vec::new();
            }
            let (Ok(a), Ok(b)) = (bits[0].parse::<u32>(), bits[1].parse::<u32>()) else {
                return Vec::new();
            };
            if is_year_number(a) || is_year_number(b) {
                return Vec::new();
            }
            if (1..=999).contains(&a) && a <= b && b <= 999 && (b - a) <= 30 {
                out.extend(a..=b);
            } else {
                return Vec::new();
            }
        } else {
            let Ok(n) = part.parse::<u32>() else {
                return Vec::new();
            };
            if is_year_number(n) || !(1..=999).contains(&n) {
                return Vec::new();
            }
            out.push(n);
        }
    }

    out.sort_unstable();
    out.dedup();
    out
}

fn md_footnote_cite_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\[\^(\d{1,4}(?:\s*[-–—−]\s*\d{1,4})?(?:\s*[,،]\s*\d{1,4}(?:\s*[-–—−]\s*\d{1,4})?)*)\]")
            .expect("valid regex")
    })
}

fn numeric_bracket_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\[(\s*\d+(?:\s*[-–—−]\s*\d+)?(?:\s*[,،]\s*\d+(?:\s*[-–—−]\s*\d+)?)*)\s*\]")
            .expect("valid regex")
    })
}

fn superscript_tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)<sup>(\s*\d+(?:\s*[-–—−]\s*\d+)?(?:\s*[,،]\s*\d+(?:\s*[-–—−]\s*\d+)?)*)\s*</sup>")
            .expect("valid regex")
    })
}

fn numeric_paren_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\((\s*\d+(?:\s*[-–—−]\s*\d+)?(?:\s*[,،]\s*\d+(?:\s*[-–—−]\s*\d+)?)*)\s*\)")
            .expect("valid regex")
    })
}

fn paren_group_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\(([^()\n]{3,200})\)").expect("valid regex"))
}

fn author_year_segment_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)^(?P<author>.+?)(?:\s*[,،]\s*|\s+)(?P<year>(?:1[234]\d{2}\s*هـ?)|(?:1[789]\d{2}|20\d{2}))(?P<suffix>[a-zأ-ي])?(?:\s*[,،:]\s*(?P<locator>.+))?$",
        )
        .expect("valid regex")
    })
}

fn prefix_strip_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)^(?:(?:للمزيد\s+)?(?:[اأإ]نظر|ينظر|راجع|قارن)(?:\s+(?:أيضاً|أيضا|ايضاً|ايضا|كذلك))?(?:\s*[:：،,]\s*|\s+)|(?:نقلاً|نقلًا|نقلا)\s+عن(?:\s*[:：،,]\s*|\s+)|كما\s+(?:ورد\s+في|جاء\s+في|ذكر\s+في|في)(?:\s*[:：،,]\s*|\s+)|(?:مثلاً|مثلًا|مثلا|مثل|حسب|وفقاً\s+لـ?|وفقًا\s+لـ?|وفقا\s+لـ?|وفق)(?:\s*[:：،,]\s*|\s+)|نحو\s*[:：]\s*|كـ\s*|(?:e\.g\.|for\s+example|see\s+also|see|cf\.|compare|cited\s+in)(?:\s*[:：،,]\s*|\s+))",
        )
        .expect("valid regex")
    })
}

fn month_or_law_start_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)^(?:january|february|march|april|may|june|july|august|september|october|november|december|jan\.?|feb\.?|mar\.?|apr\.?|jun\.?|jul\.?|aug\.?|sep\.?|sept\.?|oct\.?|nov\.?|dec\.?|يناير|فبراير|مارس|ابريل|مايو|يونيو|يوليو|اغسطس|سبتمبر|اكتوبر|نوفمبر|ديسمبر|كانون|شباط|اذار|نيسان|ايار|حزيران|تموز|اب|ايلول|تشرين|محرم|صفر|ربيع|جمادي|رجب|شعبان|رمضان|شوال|ذو\s+القعده|ذي\s+القعده|ذو\s+الحجه|ذي\s+الحجه|الموافق|موافق|بتاريخ|تاريخ|يوم|السبت|الاحد|الاثنين|الثلاثاء|الاربعاء|الخميس|الجمعه|شهر|اوائل|اواخر|منتصف|مطلع|نهايه|بدايه|القانون|قانون|دستور|الدستور|مرسوم|المرسوم|قرار|القرار|لائحه|اللائحه|اتفاقيه|الاتفاقيه|معاهده|المعاهده|ميثاق|الميثاق|الماده|ماده|تعديل|عام|سنه|منذ|حتي|خلال|بين|في\s+عام|في\s+سنه|نحو|حوالي|قرابه|قبل|بعد|فتره|الفتره|مرحله|ثوره|حرب|انتخابات|ازمه|استفتاء|مؤتمر|قمه|اعلان|بيان|احداث|in|since|until|circa|ca\.?|from|by|before|after|during|between|law|act|constitution|decree|resolution|treaty|most\s+notably|who\s+had|established|founded|amended|revised|updated|as\s+of|est\.?|approx\.?)(?:\b|\s|$)",
        )
        .expect("valid regex")
    })
}

fn internal_non_author_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)(?:\b(?:لسنه|لعام|في\s+عام|في\s+سنه|رقم|in\s+the|who|which|that|of\s+the|for\s+the)\b)",
        )
        .expect("valid regex")
    })
}

fn day_month_date_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)\b\d{1,2}\s+(?:يناير|فبراير|مارس|ابريل|مايو|يونيو|يوليو|اغسطس|سبتمبر|اكتوبر|نوفمبر|ديسمبر|كانون|شباط|اذار|نيسان|ايار|حزيران|تموز|اب|ايلول|تشرين|محرم|صفر|ربيع|جمادي|رجب|شعبان|رمضان|شوال|ذو\s+القعده|ذي\s+القعده|ذو\s+الحجه|ذي\s+الحجه|january|february|march|april|may|june|july|august|september|october|november|december)\b",
        )
        .expect("valid regex")
    })
}

fn unambiguous_gregorian_month_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)\b(?:يناير|فبراير|مارس|ابريل|مايو|يونيو|يوليو|اغسطس|سبتمبر|اكتوبر|نوفمبر|ديسمبر|كانون\s+(?:الاول|الثاني)|شباط|اذار|نيسان|ايار|حزيران|تموز|ايلول|تشرين\s+(?:الاول|الثاني)|january|february|april|june|july|august|september|october|november|december)\b",
        )
        .expect("valid regex")
    })
}

fn preceding_label_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)(?:جدول|شكل|الشكل|الجدول|ملحق|الماده|ماده|فقره|الفقره|بند|البند|معادله|المعادله|قانون|القانون|رقم|table|figure|fig\.?|eq\.?|equation|section|sec\.?|article|art\.?|clause|item|no\.?)\s*$",
        )
        .expect("valid regex")
    })
}

fn et_al_suffix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?iu)(?:\s*[,،]?\s*(?:et\s+al\.?|وآخرون|واخرون|وآخرين|واخرين|وزملاؤه|وزملاؤة|وغيرهم))\s*$")
            .expect("valid regex")
    })
}

fn author_connector_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?iu)(?:\s*[,،]?\s*(?:&|\band\b)\s+|\s*[,،]\s*و\s+|\s+و\s+)").expect("valid regex")
    })
}

fn ranges_overlap(a: (usize, usize), b: (usize, usize)) -> bool {
    a.0 < b.1 && b.0 < a.1
}

fn is_occupied(occupied: &[(usize, usize)], range: (usize, usize)) -> bool {
    occupied.iter().any(|&r| ranges_overlap(r, range))
}

fn affiliation_cue_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)(?:\b(?:department|faculty|university|college|hospital|institute|school|center|centre|orcid|correspond(?:ing)?|email)\b|@|جامعه|كليه|قسم|معهد|مستشفي)",
        )
        .expect("valid regex")
    })
}

fn is_front_matter_affiliation_sup(
    block: &BlockIr,
    block_idx: usize,
    sup_start: usize,
    sup_end: usize,
) -> bool {
    if matches!(block.kind, BlockKind::Heading(_)) {
        return true;
    }
    let trimmed = block.text.trim();
    let leading_ws = block.text.len() - block.text.trim_start().len();
    if sup_start <= leading_ws {
        return true;
    }
    if block_idx < 10 && trimmed.chars().count() < 160 {
        let norm = normalize_arabic(trimmed);
        if affiliation_cue_re().is_match(&norm) {
            return true;
        }
        let ends_sentence = trimmed.ends_with(['.', '؟', '!', '؛']);
        let after = block.text.get(sup_end..).unwrap_or("").trim_start();
        let followed_by_sentence_punct = after.starts_with(['.', '؟', '!', '؛']);
        let before = &block.text[..sup_start.min(block.text.len())];
        if !ends_sentence
            && !followed_by_sentence_punct
            && !before.contains('.')
            && before.split_whitespace().count() <= 8
        {
            return true;
        }
    }
    false
}

/// Extracts all candidate in-text citations from a single [`BlockIr`], without yet applying
/// document-level dominant-style suppression of bare `(N)` numeric parens.
#[must_use]
pub fn extract_block_citations(block: &BlockIr) -> Vec<InTextCitationIr> {
    extract_block_citations_at(block, usize::MAX)
}

fn extract_block_citations_at(block: &BlockIr, block_idx: usize) -> Vec<InTextCitationIr> {
    let text = &block.text;
    if text.trim().is_empty() {
        return Vec::new();
    }

    let mut cites = Vec::new();
    let mut occupied: Vec<(usize, usize)> = Vec::new();

    // 1. Typed InlineSpans from OOXML (Word footnotes, endnotes, superscripts).
    for span in &block.spans {
        let start = span.start.min(text.len());
        let end = span.end.min(text.len()).max(start);
        match &span.kind {
            InlineSpanKind::FootnoteRef { id } => {
                let nums = parse_numeric_list_safe(id);
                if !nums.is_empty() {
                    let (s, e) = expand_adjacent_sup_tag(text, start, end);
                    let raw = text.get(s..e).unwrap_or(id.as_str()).to_owned();
                    occupied.push((s, e));
                    cites.push(InTextCitationIr {
                        kind: CitationKind::WordFootnote,
                        raw,
                        block_id: block.id,
                        start: s,
                        end: e,
                        numbers: nums,
                        authors: Vec::new(),
                        year: None,
                        is_hijri: false,
                        locator: None,
                    });
                }
            }
            InlineSpanKind::EndnoteRef { id } => {
                let nums = parse_numeric_list_safe(id);
                if !nums.is_empty() {
                    let (s, e) = expand_adjacent_sup_tag(text, start, end);
                    let raw = text.get(s..e).unwrap_or(id.as_str()).to_owned();
                    occupied.push((s, e));
                    cites.push(InTextCitationIr {
                        kind: CitationKind::Endnote,
                        raw,
                        block_id: block.id,
                        start: s,
                        end: e,
                        numbers: nums,
                        authors: Vec::new(),
                        year: None,
                        is_hijri: false,
                        locator: None,
                    });
                }
            }
            InlineSpanKind::Superscript => {
                if start < end
                    && !is_occupied(&occupied, (start, end))
                    && !is_front_matter_affiliation_sup(block, block_idx, start, end)
                    && let Some(slice) = text.get(start..end)
                {
                    let inner = slice
                        .trim()
                        .strip_prefix("<sup>")
                        .or_else(|| slice.trim().strip_prefix("<SUP>"))
                        .unwrap_or(slice.trim());
                    let inner = inner
                        .strip_suffix("</sup>")
                        .or_else(|| inner.strip_suffix("</SUP>"))
                        .unwrap_or(inner)
                        .trim();
                    let nums = parse_numeric_list_safe(inner);
                    if !nums.is_empty() {
                        occupied.push((start, end));
                        cites.push(InTextCitationIr {
                            kind: CitationKind::NumericSuperscript,
                            raw: slice.to_owned(),
                            block_id: block.id,
                            start,
                            end,
                            numbers: nums,
                            authors: Vec::new(),
                            year: None,
                            is_hijri: false,
                            locator: None,
                        });
                    }
                }
            }
            InlineSpanKind::Hyperlink { .. } | InlineSpanKind::FieldCode { .. } => {}
        }
    }

    let (folded, map) = fold_digits_with_map(text);

    // 2. Markdown footnote citations `[^1]`, `[^1,2]`.
    for caps in md_footnote_cite_re().captures_iter(&folded) {
        let m = caps.get(0).expect("match 0");
        let orig = (map[m.start()], map[m.end()]);
        if is_occupied(&occupied, orig) {
            continue;
        }
        let nums = parse_numeric_list_safe(&caps[1]);
        if !nums.is_empty() {
            occupied.push(orig);
            cites.push(InTextCitationIr {
                kind: CitationKind::MarkdownFootnote,
                raw: text[orig.0..orig.1].to_owned(),
                block_id: block.id,
                start: orig.0,
                end: orig.1,
                numbers: nums,
                authors: Vec::new(),
                year: None,
                is_hijri: false,
                locator: None,
            });
        }
    }

    // 3. Numeric brackets `[1]`, `[1-3]`, `[1,4]`.
    for caps in numeric_bracket_re().captures_iter(&folded) {
        let m = caps.get(0).expect("match 0");
        let orig = (map[m.start()], map[m.end()]);
        if is_occupied(&occupied, orig) {
            continue;
        }
        let nums = parse_numeric_list_safe(&caps[1]);
        if !nums.is_empty() {
            occupied.push(orig);
            cites.push(InTextCitationIr {
                kind: CitationKind::NumericBracket,
                raw: text[orig.0..orig.1].to_owned(),
                block_id: block.id,
                start: orig.0,
                end: orig.1,
                numbers: nums,
                authors: Vec::new(),
                year: None,
                is_hijri: false,
                locator: None,
            });
        }
    }

    // 4. HTML superscript tags `<sup>1</sup>`, `<sup>1-3</sup>`.
    for caps in superscript_tag_re().captures_iter(&folded) {
        let m = caps.get(0).expect("match 0");
        let orig = (map[m.start()], map[m.end()]);
        if is_occupied(&occupied, orig)
            || is_front_matter_affiliation_sup(block, block_idx, orig.0, orig.1)
        {
            continue;
        }
        let nums = parse_numeric_list_safe(&caps[1]);
        if !nums.is_empty() {
            occupied.push(orig);
            cites.push(InTextCitationIr {
                kind: CitationKind::NumericSuperscript,
                raw: text[orig.0..orig.1].to_owned(),
                block_id: block.id,
                start: orig.0,
                end: orig.1,
                numbers: nums,
                authors: Vec::new(),
                year: None,
                is_hijri: false,
                locator: None,
            });
        }
    }

    // 5. Numeric parens `(1)`, `(1-3)` with strict guards (years, enumerated lists, table/law labels).
    for caps in numeric_paren_re().captures_iter(&folded) {
        let m = caps.get(0).expect("match 0");
        let orig = (map[m.start()], map[m.end()]);
        if is_occupied(&occupied, orig) {
            continue;
        }
        let nums = parse_numeric_list_safe(&caps[1]);
        if nums.is_empty() {
            continue;
        }
        let before = &folded[..m.start()];
        // Reject journal `vol(issue)` and math/article patterns like `57(2)`, `14(3)`, `53(1)`.
        if before.chars().next_back().is_some_and(|c| c.is_ascii_digit()) {
            continue;
        }
        if is_preceded_by_colon_or_label(before) {
            continue;
        }
        occupied.push(orig);
        cites.push(InTextCitationIr {
            kind: CitationKind::NumericParen,
            raw: text[orig.0..orig.1].to_owned(),
            block_id: block.id,
            start: orig.0,
            end: orig.1,
            numbers: nums,
            authors: Vec::new(),
            year: None,
            is_hijri: false,
            locator: None,
        });
    }

    // 6. Author-Year parenthetical citations (AR/EN/Hijri + multi-cite `;` + prefix stripping).
    for caps in paren_group_re().captures_iter(&folded) {
        let full_m = caps.get(0).expect("match 0");
        let inner_m = caps.get(1).expect("match 1");
        let full_orig = (map[full_m.start()], map[full_m.end()]);
        if is_occupied(&occupied, full_orig) {
            continue;
        }

        let inner_str = inner_m.as_str();
        let segments = split_semicolon_segments(inner_str, inner_m.start());
        let multi = segments.len() > 1;

        for (seg_start, seg_end, seg_folded) in segments {
            let Some(parsed) = parse_author_year_segment(seg_folded) else {
                continue;
            };
            let (orig_s, orig_e) = if multi {
                (map[seg_start], map[seg_end])
            } else {
                full_orig
            };
            if is_occupied(&occupied, (orig_s, orig_e)) {
                continue;
            }
            occupied.push((orig_s, orig_e));
            cites.push(InTextCitationIr {
                kind: CitationKind::AuthorYear,
                raw: text[orig_s..orig_e].to_owned(),
                block_id: block.id,
                start: orig_s,
                end: orig_e,
                numbers: Vec::new(),
                authors: parsed.authors,
                year: Some(parsed.year),
                is_hijri: parsed.is_hijri,
                locator: parsed.locator,
            });
        }
    }

    cites.sort_by_key(|c| (c.start, c.end));
    cites
}

fn expand_adjacent_sup_tag(text: &str, start: usize, end: usize) -> (usize, usize) {
    if start < end {
        return (start, end);
    }
    if let Some(tail) = text.get(start..)
        && let Some(m) = superscript_tag_re().find(tail)
        && m.start() == 0
    {
        return (start, start + m.end());
    }
    (start, end)
}

fn is_preceded_by_colon_or_label(before_folded: &str) -> bool {
    let trimmed = before_folded.trim_end();
    if trimmed.ends_with(':') || trimmed.ends_with('：') {
        return true;
    }
    // Check last ~30 chars normalized for labels like `جدول (1)`, `المادة (8)`, `Table (1)`.
    let tail_start = trimmed
        .char_indices()
        .rev()
        .nth(32)
        .map_or(0, |(i, _)| i);
    let norm_tail = normalize_arabic(&trimmed[tail_start..]);
    preceding_label_re().is_match(&norm_tail)
}

fn split_semicolon_segments(inner: &str, base_offset: usize) -> Vec<(usize, usize, &str)> {
    let mut result = Vec::new();
    let mut seg_start = 0usize;

    for (idx, ch) in inner.char_indices() {
        if ch == ';' || ch == '؛' {
            push_trimmed_segment(inner, base_offset, seg_start, idx, &mut result);
            seg_start = idx + ch.len_utf8();
        }
    }
    push_trimmed_segment(inner, base_offset, seg_start, inner.len(), &mut result);
    result
}

fn push_trimmed_segment<'a>(
    inner: &'a str,
    base_offset: usize,
    start: usize,
    end: usize,
    out: &mut Vec<(usize, usize, &'a str)>,
) {
    let slice = &inner[start..end];
    let lead = slice.len() - slice.trim_start().len();
    let trail = slice.len() - slice.trim_end().len();
    let s = start + lead;
    let e = end.saturating_sub(trail);
    if s < e {
        out.push((base_offset + s, base_offset + e, &inner[s..e]));
    }
}

struct ParsedAuthorYear {
    authors: Vec<String>,
    year: u32,
    is_hijri: bool,
    locator: Option<String>,
}

fn parse_author_year_segment(seg: &str) -> Option<ParsedAuthorYear> {
    let caps = author_year_segment_re().captures(seg.trim())?;
    let raw_author = caps.name("author")?.as_str().trim();
    let year_raw = caps.name("year")?.as_str().trim();
    let locator = caps
        .name("locator")
        .map(|m| m.as_str().trim().to_owned())
        .filter(|s| !s.is_empty());

    // Strip citation prefixes like `مثل `, `انظر: `, `e.g., `, `see `.
    let cleaned_author = prefix_strip_re().replace(raw_author, "").trim().to_owned();
    if cleaned_author.is_empty() {
        return None;
    }

    // Reject pure-number pairs like `(2005، 2007)` or leading digits.
    if cleaned_author.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return None;
    }
    if count_letters(&cleaned_author) < 3 {
        return None;
    }

    let norm_author = normalize_arabic(&cleaned_author);

    // Reject English/Arabic/Hijri months and legal/constitutional/temporal phrases.
    if month_or_law_start_re().is_match(&norm_author) {
        return None;
    }
    if internal_non_author_re().is_match(&norm_author) {
        return None;
    }
    // Reject calendar dates like `(الموافق 2 فبراير 1898م)` or `(في 3 مارس 2021)` while preserving
    // legitimate `Author, Month Year` citations like `(Shader, January 2003)`.
    let first_comma_part = norm_author.split([',', '،']).next().unwrap_or("");
    if day_month_date_re().is_match(first_comma_part)
        || unambiguous_gregorian_month_re().is_match(first_comma_part)
    {
        return None;
    }

    let word_count = cleaned_author.split_whitespace().count();
    let has_multi_author_cue = cleaned_author.contains('&')
        || norm_author.contains(" and ")
        || norm_author.contains("et al")
        || norm_author.contains("واخرون")
        || norm_author.contains("واخرين")
        || norm_author.contains(" و ");

    // Skip long prose clauses inside parentheses.
    if word_count > 5 && !has_multi_author_cue {
        return None;
    }
    let has_comma_or_colon =
        seg.contains(',') || seg.contains('،') || seg.contains(':') || seg.contains('：');
    if !has_comma_or_colon && word_count > 3 && !has_multi_author_cue {
        return None;
    }

    let is_hijri = year_raw.contains('ه');
    let year_digits: String = year_raw.chars().filter(|c| c.is_ascii_digit()).collect();
    let year = year_digits.parse::<u32>().ok()?;
    if is_hijri {
        if !(1200..=1500).contains(&year) {
            return None;
        }
    } else if !(1700..=2099).contains(&year) {
        return None;
    }

    let authors = split_intext_authors(&cleaned_author);
    if authors.is_empty() {
        return None;
    }

    Some(ParsedAuthorYear {
        authors,
        year,
        is_hijri,
        locator,
    })
}

fn split_intext_authors(cleaned: &str) -> Vec<String> {
    let without_etal = et_al_suffix_re().replace(cleaned, "");
    let trimmed = without_etal
        .trim()
        .trim_matches([',', '،', '.', ':', '：', ' ']);
    if trimmed.is_empty() {
        return Vec::new();
    }

    let mut authors = Vec::new();
    for part in author_connector_re().split(trimmed) {
        let p = part.trim().trim_matches([',', '،', '.', ':', '：', ' ']);
        if count_letters(p) >= 2 {
            authors.push(p.to_owned());
        }
    }
    if authors.is_empty() {
        authors.push(trimmed.to_owned());
    }
    authors
}

/// Extracts in-text citations across all [`SemanticRole::Body`] blocks of `doc`,
/// applying the document-level **dominant citation-style gate**:
/// - When the document clearly cites predominantly via `[N]`, `[^N]`, `<sup>N</sup>`,
///   Word footnotes, or endnotes (`>= 3` total hits) — OR predominantly via `AuthorYear` (`>= 5` hits) —
///   bare `(N)` [`CitationKind::NumericParen`] candidates (e.g. sample counts `(120)`, `(40)`)
///   are suppressed.
pub fn extract_citations(doc: &mut DocumentIr) {
    doc.citations.clear();

    let mut raw_cites = Vec::new();
    for (block_idx, block) in doc.blocks.iter().enumerate() {
        if block.role != SemanticRole::Body {
            continue;
        }
        raw_cites.extend(extract_block_citations_at(block, block_idx));
    }

    let strong_non_paren_numeric = raw_cites
        .iter()
        .filter(|c| {
            matches!(
                c.kind,
                CitationKind::NumericBracket
                    | CitationKind::MarkdownFootnote
                    | CitationKind::NumericSuperscript
                    | CitationKind::WordFootnote
                    | CitationKind::Endnote
            )
        })
        .count();

    let author_year_count = raw_cites
        .iter()
        .filter(|c| c.kind == CitationKind::AuthorYear)
        .count();

    let suppress_numeric_paren = strong_non_paren_numeric >= 3 || author_year_count >= 5;

    if suppress_numeric_paren {
        raw_cites.retain(|c| c.kind != CitationKind::NumericParen);
    }

    doc.citations = raw_cites;
}
