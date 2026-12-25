//! Deterministic per-page quality gate (`DigitalClean` vs `RouteToOcr`).
//!
//! Calibrated against `ocr-ab/pages-big.json` and Nassila's
//! `src/engine/maktab/ocr/post-process.ts`:
//! - `CMAP_GAP_RATIO_WARN = 0.02`
//! - `ARABIC_RARE_LETTER_RATIO_WARN = 0.02`
//! - `RARE_ARABIC_LETTERS = [\u{063B}-\u{063F}\u{0671}-\u{0673}\u{06D3}\u{067A}-\u{067F}\u{06A0}-\u{06AF}]`

use maktab_ir::{PageRoute, PrimaryScript, compute_language_profile};
use serde::{Deserialize, Serialize};

use crate::inspector::PdfDocumentType;

/// Maximum tolerable share of unmapped ToUnicode CMap codes before a text layer is
/// rejected in favour of OCR (matches `CMAP_GAP_RATIO_WARN` in `post-process.ts`).
pub const CMAP_GAP_RATIO_WARN: f32 = 0.02;

/// Maximum tolerable share of rare/extended Arabic letters (`RARE_ARABIC_LETTERS`)
/// before a page is flagged as legacy non-Unicode Arabic mojibake (matches
/// `ARABIC_RARE_LETTER_RATIO_WARN` in `post-process.ts`).
pub const ARABIC_RARE_LETTER_RATIO_WARN: f32 = 0.02;

/// Minimum Arabic character count (`U+0600..=U+06FF`) required before evaluating
/// per-page statistical mojibake and general reversal gates.
pub const MIN_ARABIC_CHARS_FOR_GATE: usize = 200;

/// Lower Arabic character floor for high-confidence character-reversal signals
/// (e.g. impossible word-initial `ة` taa marbuta on title/short pages).
pub const MIN_ARABIC_CHARS_FOR_SHORT_REVERSAL: usize = 40;

/// Lower Arabic character floor for strong reversed stop-word signals (`نم`/`ىلع`/`ىلا`)
/// when zero forward common particles appear on the page.
pub const MIN_ARABIC_CHARS_FOR_SHORT_STOPWORD_REVERSAL: usize = 80;

/// Minimum `U+FFFD` replacement character count required alongside
/// [`REPLACEMENT_CHAR_RATIO_WARN`] before routing a page to OCR.
pub const REPLACEMENT_CHAR_MIN_COUNT: usize = 5;

/// Minimum `U+FFFD` share of effective page characters (alongside
/// [`REPLACEMENT_CHAR_MIN_COUNT`]) before flagging a page as `replacement_chars`.
pub const REPLACEMENT_CHAR_RATIO_WARN: f32 = 0.0065;

/// High `U+FFFD` density threshold that triggers `replacement_chars` even on shorter
/// pages with at least [`REPLACEMENT_CHAR_HIGH_RATIO_MIN_COUNT`] replacement chars.
pub const REPLACEMENT_CHAR_HIGH_RATIO_WARN: f32 = 0.015;

/// Minimum `U+FFFD` count required when triggering via [`REPLACEMENT_CHAR_HIGH_RATIO_WARN`].
pub const REPLACEMENT_CHAR_HIGH_RATIO_MIN_COUNT: usize = 3;

/// Minimum alphabetic characters required before overriding an upstream
/// `suspected_garbled_text` flag on otherwise spotless prose pages.
pub const CLEAN_PROSE_OVERRIDE_MIN_ALPHA: usize = 1_000;

/// Minimum non-whitespace characters expected on a content-bearing page before
/// flagging the page as sparse/empty.
pub const SPARSE_PAGE_MIN_CHARS: usize = 80;

/// Downstream OCR script routing hint attached to `PageRoute::RouteToOcr { reasons }`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OcrScriptHint {
    ArabicOrMixed,
    LatinOnly,
    Unknown,
}

impl OcrScriptHint {
    /// Machine-readable reason tag stored inside `PageRoute::RouteToOcr { reasons }`.
    #[must_use]
    pub const fn as_reason_tag(self) -> &'static str {
        match self {
            Self::ArabicOrMixed => "script:arabic_or_mixed",
            Self::LatinOnly => "script:latin_only",
            Self::Unknown => "script:unknown",
        }
    }
}

/// Inputs to the per-page deterministic quality gate.
#[derive(Debug, Clone)]
pub struct PageGateInput<'a> {
    /// 1-indexed page number.
    pub page: u32,
    /// Document-level PDF classification from `pdf-inspector`.
    pub pdf_type: PdfDocumentType,
    /// Extracted markdown/text for this page.
    pub text: &'a str,
    /// Upstream `pages_needing_ocr` flag for this page.
    pub inspector_needs_ocr: bool,
    /// Upstream machine-readable OCR reasons for this page.
    pub inspector_ocr_reasons: &'a [String],
    /// True when upstream detected an invisible (fabricated OCR) text layer on this page.
    pub has_invisible_text_layer: bool,
    /// Document-level `sum(unmapped) / sum(codes)` CMap gap ratio.
    pub cmap_gap_ratio: f32,
    /// Document-level primary script fallback used when a failed page has no text.
    pub doc_primary_script: PrimaryScript,
    /// Optional document-level mojibake flag (e.g. legacy non-Unicode font across the book)
    /// so short cover/divider pages of a mojibake book are not left as garbled `DigitalClean`.
    pub doc_has_mojibake: bool,
    /// Optional document-level reversed-Arabic flag.
    pub doc_has_reversed_arabic: bool,
}

/// Returns `true` for rare/extended Arabic code points that modern Unicode Arabic
/// virtually never uses, but legacy non-Unicode Arabic PDF fonts map glyphs onto
/// (`[\u{063B}-\u{063F}\u{0671}-\u{0673}\u{06D3}\u{067A}-\u{067F}\u{06A0}-\u{06AF}]`).
#[must_use]
pub fn is_rare_arabic_mojibake_char(ch: char) -> bool {
    matches!(
        ch,
        '\u{063B}'..='\u{063F}'
            | '\u{0671}'..='\u{0673}'
            | '\u{06D3}'
            | '\u{067A}'..='\u{067F}'
            | '\u{06A0}'..='\u{06AF}'
    )
}

/// Returns `(rare_count, arabic_count, rare_ratio)` over `U+0600..=U+06FF` characters.
#[must_use]
pub fn arabic_rare_letter_stats(text: &str) -> (usize, usize, f32) {
    let mut arabic_count = 0usize;
    let mut rare_count = 0usize;
    for ch in text.chars() {
        if ('\u{0600}'..='\u{06FF}').contains(&ch) {
            arabic_count += 1;
            if is_rare_arabic_mojibake_char(ch) {
                rare_count += 1;
            }
        }
    }
    let ratio = if arabic_count == 0 {
        0.0
    } else {
        rare_count as f32 / arabic_count as f32
    };
    (rare_count, arabic_count, ratio)
}

/// Returns `true` when `text` contains enough Arabic characters (`>= 200`) and its
/// rare-Arabic-letter ratio exceeds [`ARABIC_RARE_LETTER_RATIO_WARN`] (`0.02`).
#[must_use]
pub fn looks_like_arabic_mojibake(text: &str) -> bool {
    let (_rare, arabic, ratio) = arabic_rare_letter_stats(text);
    arabic >= MIN_ARABIC_CHARS_FOR_GATE && ratio > ARABIC_RARE_LETTER_RATIO_WARN
}

/// Strips Arabic diacritics/tashkeel and tatweel from a token for reversal checks.
fn strip_arabic_marks(token: &str) -> String {
    token
        .chars()
        .filter(|&ch| {
            !matches!(
                ch,
                '\u{0610}'..='\u{061A}'
                    | '\u{0640}'
                    | '\u{064B}'..='\u{065F}'
                    | '\u{0670}'
                    | '\u{06D6}'..='\u{06ED}'
            )
        })
        .collect()
}

/// Diagnostic counts from the character-reversed Arabic detector.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReversedArabicStats {
    pub arabic_chars: usize,
    pub forward_fi: usize,
    pub reversed_fi: usize,
    pub forward_common: usize,
    pub reversed_common: usize,
    pub leading_taa_marbuta: usize,
    pub arabic_words: usize,
}

/// Computes forward vs. character-reversed Arabic token counts.
#[must_use]
pub fn reversed_arabic_stats(text: &str) -> ReversedArabicStats {
    const FORWARD_COMMON: &[&str] = &[
        "في", "من", "على", "إلى", "الى", "عن", "التي", "الذي", "هذا", "كما", "بعد", "بين", "كان",
        "كانت",
    ];
    const REVERSED_COMMON: &[&str] = &[
        "يف", "نم", "ىلع", "ىلإ", "ىلا", "نع", "يتلا", "يذلا", "اذه", "امك", "دعب", "نيب", "ناك",
        "تناك",
    ];

    let arabic_chars = text
        .chars()
        .filter(|ch| ('\u{0600}'..='\u{06FF}').contains(ch))
        .count();

    let mut forward_fi = 0usize;
    let mut reversed_fi = 0usize;
    let mut forward_common = 0usize;
    let mut reversed_common = 0usize;
    let mut leading_taa_marbuta = 0usize;
    let mut arabic_words = 0usize;

    for raw in text.split(|ch: char| !('\u{0600}'..='\u{06FF}').contains(&ch)) {
        if raw.is_empty() {
            continue;
        }
        let cleaned = strip_arabic_marks(raw);
        if cleaned.is_empty() {
            continue;
        }
        arabic_words += 1;

        if cleaned.starts_with('ة') && cleaned.chars().count() >= 3 {
            leading_taa_marbuta += 1;
        }

        match cleaned.as_str() {
            "في" => {
                forward_fi += 1;
                forward_common += 1;
            }
            "يف" => {
                reversed_fi += 1;
                reversed_common += 1;
            }
            tok if FORWARD_COMMON.contains(&tok) => {
                forward_common += 1;
            }
            tok if REVERSED_COMMON.contains(&tok) => {
                reversed_common += 1;
            }
            _ => {}
        }
    }

    ReversedArabicStats {
        arabic_chars,
        forward_fi,
        reversed_fi,
        forward_common,
        reversed_common,
        leading_taa_marbuta,
        arabic_words,
    }
}

/// Returns `true` when `text` shows character-reversed Arabic word order (`يف` vs `في`,
/// reversed common particles `نم`/`ىلع`/`ىلا`, or impossible word-initial `ة` taa marbuta).
///
/// Full statistical rules apply at `>= 200` Arabic characters, while high-confidence
/// signals (word-initial `ة` on `>= 15%` of words with `>= 3` occurrences and `0` forward
/// common particles, or `>= 3` reversed particles at `>= 80` Arabic characters with `0`
/// forward particles) also catch shorter title/preface pages.
#[must_use]
pub fn looks_like_reversed_arabic(text: &str) -> bool {
    let stats = reversed_arabic_stats(text);
    if stats.arabic_chars < MIN_ARABIC_CHARS_FOR_SHORT_REVERSAL {
        return false;
    }

    let short_taa_marbuta_reversed = stats.leading_taa_marbuta >= 3
        && stats.arabic_words > 0
        && stats.leading_taa_marbuta * 100 >= stats.arabic_words * 15
        && stats.forward_common == 0;
    let short_stopword_reversed = stats.arabic_chars >= MIN_ARABIC_CHARS_FOR_SHORT_STOPWORD_REVERSAL
        && stats.reversed_common >= 3
        && stats.forward_common == 0;

    if short_taa_marbuta_reversed || short_stopword_reversed {
        return true;
    }

    if stats.arabic_chars < MIN_ARABIC_CHARS_FOR_GATE {
        return false;
    }

    let fi_reversed = stats.reversed_fi >= 2 && stats.reversed_fi > stats.forward_fi;
    let common_reversed =
        stats.reversed_common >= 4 && stats.reversed_common > stats.forward_common.saturating_mul(2);
    let taa_marbuta_reversed = stats.leading_taa_marbuta >= 5
        && stats.arabic_words > 0
        && stats.leading_taa_marbuta * 10 >= stats.arabic_words
        && stats.forward_common <= stats.reversed_common;

    fi_reversed || common_reversed || taa_marbuta_reversed
}

/// Returns `(fffd_count, effective_chars, fffd_ratio)` over visible page content.
#[must_use]
pub fn replacement_char_stats(text: &str) -> (usize, usize, f32) {
    let fffd_count = text.chars().filter(|&ch| ch == '\u{FFFD}').count();
    let effective_chars = effective_trimmed_chars(text);
    let ratio = if effective_chars == 0 {
        0.0
    } else {
        fffd_count as f32 / effective_chars as f32
    };
    (fffd_count, effective_chars, ratio)
}

/// Returns `true` when `text` contains enough `U+FFFD` replacement characters to
/// indicate broken ligature/glyph ToUnicode mappings requiring OCR.
#[must_use]
pub fn has_excessive_replacement_chars(text: &str) -> bool {
    let (count, _effective_chars, ratio) = replacement_char_stats(text);
    (count >= REPLACEMENT_CHAR_MIN_COUNT && ratio >= REPLACEMENT_CHAR_RATIO_WARN)
        || (count >= REPLACEMENT_CHAR_HIGH_RATIO_MIN_COUNT
            && ratio > REPLACEMENT_CHAR_HIGH_RATIO_WARN)
}

fn is_private_use_char(ch: char) -> bool {
    matches!(
        ch as u32,
        0xE000..=0xF8FF | 0xF0000..=0xFFFFD | 0x100000..=0x10FFFD
    )
}

/// Returns `true` when extracted page text is unmistakably clean, abundant natural-language
/// prose (e.g. a 10k-char scientific paper page whose author-initials line tripped upstream
/// `pdf-inspector`'s span-level `suspected_garbled_text` heuristic).
#[must_use]
pub fn is_clean_prose_overriding_garbled_flag(text: &str, cmap_gap_ratio: f32) -> bool {
    if cmap_gap_ratio > CMAP_GAP_RATIO_WARN {
        return false;
    }
    if looks_like_arabic_mojibake(text) || looks_like_reversed_arabic(text) {
        return false;
    }

    let mut alpha = 0usize;
    let mut alnum = 0usize;
    let mut non_ws_non_md = 0usize;
    let mut fffd = 0usize;
    let mut ascii_letters = 0usize;
    let mut ascii_vowels = 0usize;
    let mut letter_bigrams = 0usize;
    let mut case_shift_bigrams = 0usize;
    let mut prev_ascii: Option<char> = None;

    for ch in text.chars() {
        if is_private_use_char(ch) || ('\u{0080}'..='\u{009F}').contains(&ch) {
            return false;
        }
        if ch == '\u{FFFD}' {
            fffd += 1;
        }

        if ch.is_ascii_alphabetic() {
            ascii_letters += 1;
            if matches!(ch.to_ascii_lowercase(), 'a' | 'e' | 'i' | 'o' | 'u') {
                ascii_vowels += 1;
            }
            if let Some(prev) = prev_ascii {
                letter_bigrams += 1;
                if prev.is_ascii_lowercase() && ch.is_ascii_uppercase() {
                    case_shift_bigrams += 1;
                }
            }
            prev_ascii = Some(ch);
        } else {
            prev_ascii = None;
        }

        if ch.is_whitespace() || matches!(ch, '#' | '*' | '|' | '-' | '_') {
            continue;
        }
        non_ws_non_md += 1;
        if ch.is_alphabetic() {
            alpha += 1;
        }
        if ch.is_alphanumeric() {
            alnum += 1;
        }
    }

    if alpha < CLEAN_PROSE_OVERRIDE_MIN_ALPHA || non_ws_non_md == 0 {
        return false;
    }

    let fffd_ratio = fffd as f32 / non_ws_non_md as f32;
    if fffd >= REPLACEMENT_CHAR_MIN_COUNT || fffd_ratio >= 0.005 {
        return false;
    }

    if alnum * 100 < non_ws_non_md * 70 {
        return false;
    }

    // Reject substitution-cipher garbled ASCII (starved vowels or frequent mid-word case flips).
    if ascii_letters >= 200 && ascii_letters * 2 >= alpha {
        if ascii_vowels * 100 < ascii_letters * 30 {
            return false;
        }
        if letter_bigrams >= 100 && case_shift_bigrams * 100 >= letter_bigrams * 5 {
            return false;
        }
    }

    true
}

/// Counts visible content characters on a page, ignoring standalone `[Image: ...]`
/// placeholders synthesized by `pdf-inspector`.
#[must_use]
pub fn effective_trimmed_chars(text: &str) -> usize {
    let mut count = 0usize;
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed.starts_with("[Image:") && trimmed.ends_with(']') {
            continue;
        }
        count += trimmed.chars().count();
    }
    count
}

/// Returns `true` if `text` contains at least one `[Image: ...]` placeholder emitted by
/// `pdf-inspector`.
#[must_use]
fn contains_image_placeholder(text: &str) -> bool {
    text.lines().any(|line| {
        let t = line.trim();
        t.starts_with("[Image:") && t.ends_with(']')
    })
}

/// Classifies the script hint for a page routed to OCR (`ArabicOrMixed`, `LatinOnly`, or `Unknown`).
#[must_use]
pub fn classify_ocr_script_hint(page_text: &str, doc_primary_script: PrimaryScript) -> OcrScriptHint {
    let profile = compute_language_profile(page_text);
    if profile.ar_chars > 0 {
        return OcrScriptHint::ArabicOrMixed;
    }
    if profile.en_chars >= 20 {
        return OcrScriptHint::LatinOnly;
    }
    match doc_primary_script {
        PrimaryScript::Latin => OcrScriptHint::LatinOnly,
        PrimaryScript::Arabic | PrimaryScript::Mixed => OcrScriptHint::ArabicOrMixed,
        PrimaryScript::Unknown => OcrScriptHint::Unknown,
    }
}

fn push_unique(reasons: &mut Vec<String>, reason: &str) {
    if !reasons.iter().any(|r| r == reason) {
        reasons.push(reason.to_owned());
    }
}

/// Evaluates all 5 deterministic quality gates for a single PDF page and returns
/// [`PageRoute::DigitalClean`] or [`PageRoute::RouteToOcr`].
#[must_use]
pub fn evaluate_page_gate(input: &PageGateInput<'_>) -> PageRoute {
    let mut reasons: Vec<String> = Vec::new();

    // Gate 1: pdf-inspector structural flags
    if matches!(
        input.pdf_type,
        PdfDocumentType::Scanned | PdfDocumentType::ImageBased
    ) {
        push_unique(&mut reasons, "scanned");
    }

    if input.has_invisible_text_layer {
        push_unique(&mut reasons, "invisible_text_layer");
    }

    let mut overrode_garbled = false;
    for raw_reason in input.inspector_ocr_reasons {
        match raw_reason.as_str() {
            "scanned" => push_unique(&mut reasons, "scanned"),
            "invisible_text_layer" => push_unique(&mut reasons, "invisible_text_layer"),
            "suspected_garbled_text" => {
                if is_clean_prose_overriding_garbled_flag(input.text, input.cmap_gap_ratio) {
                    overrode_garbled = true;
                } else {
                    push_unique(&mut reasons, "garbled_text");
                }
            }
            "vector_text" => push_unique(&mut reasons, "vector_text"),
            "no_text" => push_unique(&mut reasons, "no_text"),
            other if !other.is_empty() => push_unique(&mut reasons, other),
            _ => {}
        }
    }

    if input.inspector_needs_ocr && reasons.is_empty() && !overrode_garbled {
        push_unique(&mut reasons, "inspector_needs_ocr");
    }

    if input.cmap_gap_ratio > CMAP_GAP_RATIO_WARN {
        push_unique(&mut reasons, "cmap_gap");
    }

    // Gate 1b: U+FFFD replacement-character gate (broken ligature/glyph CMaps)
    if has_excessive_replacement_chars(input.text) {
        push_unique(&mut reasons, "replacement_chars");
    }

    // Gate 2: Legacy Arabic mojibake detector (catches non-Unicode fonts where cmapGaps == 0)
    if looks_like_arabic_mojibake(input.text) {
        push_unique(&mut reasons, "mojibake");
    } else if input.doc_has_mojibake {
        // Short pages (<200 Arabic chars) inside a confirmed legacy-mojibake book carry the
        // same broken font encoding (e.g. title/chapter pages); route them to OCR too.
        let (rare, arabic, ratio) = arabic_rare_letter_stats(input.text);
        if (arabic >= 20 && (rare > 0 || ratio > 0.0)) || effective_trimmed_chars(input.text) < SPARSE_PAGE_MIN_CHARS {
            push_unique(&mut reasons, "mojibake");
        }
    }

    // Gate 3: Character-reversed Arabic detector
    if looks_like_reversed_arabic(input.text)
        || (input.doc_has_reversed_arabic && reversed_arabic_stats(input.text).arabic_chars >= 20)
    {
        push_unique(&mut reasons, "reversed_arabic");
    }

    // Gate 4: Sparse/empty page gate (`trimmed_chars < 80` on non-blank/scanned pages)
    let trimmed_chars = effective_trimmed_chars(input.text);
    if trimmed_chars < SPARSE_PAGE_MIN_CHARS {
        let is_scanned_or_image_backed = matches!(
            input.pdf_type,
            PdfDocumentType::Scanned | PdfDocumentType::ImageBased | PdfDocumentType::Mixed
        ) || input.inspector_needs_ocr
            || contains_image_placeholder(input.text);

        // Route sparse pages when the page is scanned/image-backed, has non-empty sparse
        // text (<80 chars) without being a pure blank separator, or is an empty page in
        // a scanned/mixed PDF.
        if is_scanned_or_image_backed || trimmed_chars > 0 {
            push_unique(&mut reasons, "sparse_page");
        }
    }

    if reasons.is_empty() {
        return PageRoute::DigitalClean;
    }

    // Gate 5: Attach script hint for downstream OCR routing (`ArabicOrMixed` vs `LatinOnly`)
    let script_hint = classify_ocr_script_hint(input.text, input.doc_primary_script);
    push_unique(&mut reasons, script_hint.as_reason_tag());

    PageRoute::RouteToOcr { reasons }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_input<'a>(text: &'a str) -> PageGateInput<'a> {
        PageGateInput {
            page: 1,
            pdf_type: PdfDocumentType::TextBased,
            text,
            inspector_needs_ocr: false,
            inspector_ocr_reasons: &[],
            has_invisible_text_layer: false,
            cmap_gap_ratio: 0.0,
            doc_primary_script: PrimaryScript::Arabic,
            doc_has_mojibake: false,
            doc_has_reversed_arabic: false,
        }
    }

    #[test]
    fn clean_arabic_passes_digital_clean() {
        let clean = "شهدت التنمية الاقتصادية والاجتماعية في الجمهورية اليمنية تحولات عميقة خلال العقد الماضي، \
            حيث تشير التقارير الاستراتيجية الصادرة عن مراكز الدراسات إلى أن البنية التحتية في المحافظات الساحلية \
            تحتاج إلى استثمارات مستدامة في قطاعات الطاقة والمياه والتعليم والصحة، مع ضرورة تعزيز الحوكمة المحلية \
            ودعم المؤسسات الوطنية لتحقيق الاستقرار الاقتصادي والاجتماعي على المدى المتوسط والطويل.";
        let route = evaluate_page_gate(&base_input(clean));
        assert_eq!(route, PageRoute::DigitalClean);
    }

    #[test]
    fn mojibake_arabic_routes_to_ocr_with_arabic_hint() {
        // Construct >= 200 Arabic chars with > 2% rare Arabic mojibake chars (e.g. ٱ, ٻ, ڠ, ػ)
        let mut garbled = String::new();
        for _ in 0..15 {
            garbled.push_str("الزيدية ٱلحوثية ٻين ڠير ػلى السياسة اليمنية والتاريخ المعاصر ");
        }
        let route = evaluate_page_gate(&base_input(&garbled));
        match route {
            PageRoute::RouteToOcr { reasons } => {
                assert!(reasons.contains(&"mojibake".to_owned()), "reasons={reasons:?}");
                assert!(
                    reasons.contains(&"script:arabic_or_mixed".to_owned()),
                    "reasons={reasons:?}"
                );
            }
            other => panic!("expected RouteToOcr(mojibake), got {other:?}"),
        }
    }

    #[test]
    fn reversed_arabic_routes_to_ocr() {
        // Character-reversed Arabic sentences ("في" -> "يف", "من" -> "نم", "على" -> "ىلع", "إلى" -> "ىلإ")
        let mut reversed = String::new();
        for _ in 0..8 {
            reversed.push_str(
                "ةيبرعلا ةموكحلا تدهش يف هذه ةرتفلا تالحت ةريبك نم ةيحان داصتقلاا ىلع ىوتسم ةلودلا ىلا مايأ ةمداق ",
            );
        }
        let route = evaluate_page_gate(&base_input(&reversed));
        match route {
            PageRoute::RouteToOcr { reasons } => {
                assert!(
                    reasons.contains(&"reversed_arabic".to_owned()),
                    "reasons={reasons:?}"
                );
                assert!(
                    reasons.contains(&"script:arabic_or_mixed".to_owned()),
                    "reasons={reasons:?}"
                );
            }
            other => panic!("expected RouteToOcr(reversed_arabic), got {other:?}"),
        }
    }

    #[test]
    fn cmap_gap_above_threshold_routes_to_ocr_with_latin_hint() {
        let english = "This is a clean English academic paragraph discussing macroeconomic stabilization, \
            fiscal consolidation, central bank reserves, and trade balance recovery across emerging markets \
            during the 2020-2025 observation window.";
        let mut input = base_input(english);
        input.doc_primary_script = PrimaryScript::Latin;
        input.cmap_gap_ratio = 0.035;

        let route = evaluate_page_gate(&input);
        match route {
            PageRoute::RouteToOcr { reasons } => {
                assert!(reasons.contains(&"cmap_gap".to_owned()), "reasons={reasons:?}");
                assert!(
                    reasons.contains(&"script:latin_only".to_owned()),
                    "reasons={reasons:?}"
                );
            }
            other => panic!("expected RouteToOcr(cmap_gap), got {other:?}"),
        }
    }

    #[test]
    fn sparse_scanned_page_routes_to_ocr() {
        let mut input = base_input("12");
        input.pdf_type = PdfDocumentType::Scanned;
        input.inspector_needs_ocr = true;
        let scanned_reasons = vec!["scanned".to_owned()];
        input.inspector_ocr_reasons = &scanned_reasons;

        let route = evaluate_page_gate(&input);
        match route {
            PageRoute::RouteToOcr { reasons } => {
                assert!(reasons.contains(&"scanned".to_owned()), "reasons={reasons:?}");
                assert!(
                    reasons.contains(&"sparse_page".to_owned()),
                    "reasons={reasons:?}"
                );
                assert!(
                    reasons.contains(&"script:arabic_or_mixed".to_owned()),
                    "reasons={reasons:?}"
                );
            }
            other => panic!("expected RouteToOcr(scanned), got {other:?}"),
        }
    }

    #[test]
    fn invisible_text_layer_routes_to_ocr() {
        let clean = "شهدت التنمية الاقتصادية والاجتماعية في الجمهورية اليمنية تحولات عميقة خلال العقد الماضي، \
            حيث تشير التقارير الاستراتيجية الصادرة عن مراكز الدراسات إلى أن البنية التحتية تحتاج إلى استثمارات مستدامة.";
        let mut input = base_input(clean);
        input.has_invisible_text_layer = true;
        input.inspector_needs_ocr = true;
        let reasons_vec = vec!["invisible_text_layer".to_owned()];
        input.inspector_ocr_reasons = &reasons_vec;

        let route = evaluate_page_gate(&input);
        match route {
            PageRoute::RouteToOcr { reasons } => {
                assert!(
                    reasons.contains(&"invisible_text_layer".to_owned()),
                    "reasons={reasons:?}"
                );
            }
            other => panic!("expected RouteToOcr(invisible_text_layer), got {other:?}"),
        }
    }

    #[test]
    fn replacement_chars_gate_catches_corrupted_pages_and_allows_sparse_noise() {
        // 14 U+FFFD in ~1,200 chars (~1.1%, basilios-like) -> RouteToOcr(replacement_chars)
        let mut corrupted = String::new();
        for _ in 0..14 {
            corrupted.push_str(
                "في هذه العظة القصيرة يحكي القديس باسيليوس \u{FFFD}نه يرفض تصنيف الروح القدس بين المخلوقات ",
            );
        }
        let route = evaluate_page_gate(&base_input(&corrupted));
        match route {
            PageRoute::RouteToOcr { reasons } => {
                assert!(
                    reasons.contains(&"replacement_chars".to_owned()),
                    "reasons={reasons:?}"
                );
                assert!(
                    reasons.contains(&"script:arabic_or_mixed".to_owned()),
                    "reasons={reasons:?}"
                );
            }
            other => panic!("expected RouteToOcr(replacement_chars), got {other:?}"),
        }

        // High-density short page (4 U+FFFD in ~180 chars = ~2.2% > 1.5%) -> RouteToOcr
        let short_corrupted = "تقرير \u{FFFD}ستراتيجي حول \u{FFFD}قتصاد اليمن و\u{FFFD}تمويلات الدولية خلال \u{FFFD}عقد الماضي \
            في قطاع الطاقة والمياه والتعليم والصحة والبنية التحتية في المحافظات الساحلية اليمنية.";
        assert!(has_excessive_replacement_chars(short_corrupted));

        // Low-density stray ligature noise (5 U+FFFD in ~2,100 chars = 0.24%) -> DigitalClean
        let mut mild = String::new();
        for i in 0..25 {
            if i < 5 {
                mild.push_str(
                    "شهدت التنمية الاقتصادية والاجتماعية في الجمهورية اليمنية تحولات \u{FFFD}ميقة خلال العقد الماضي ",
                );
            } else {
                mild.push_str(
                    "شهدت التنمية الاقتصادية والاجتماعية في الجمهورية اليمنية تحولات عميقة خلال العقد الماضي ",
                );
            }
        }
        assert_eq!(evaluate_page_gate(&base_input(&mild)), PageRoute::DigitalClean);
    }

    #[test]
    fn short_reversed_arabic_below_200_chars_routes_to_ocr() {
        // Exact basilios p2 shape: <200 Arabic chars, 6 impossible leading-`ة` words, 0 forward particles
        let basilios_p2 = "# ةظع\n\n# ةلهآ ةثلاث اوسيل\n\n\
            لوقن اننأب ينمعاز ،انيلع نوترفي نيلذا دض ةلهآ ةثلاثب\n\n\
            **يصريقلا سويلساب سيدقلا**\n**ةجمرت**\n**يركز لدعا**";
        let stats = reversed_arabic_stats(basilios_p2);
        assert!(stats.arabic_chars < MIN_ARABIC_CHARS_FOR_GATE);
        assert!(stats.leading_taa_marbuta >= 5);
        match evaluate_page_gate(&base_input(basilios_p2)) {
            PageRoute::RouteToOcr { reasons } => {
                assert!(
                    reasons.contains(&"reversed_arabic".to_owned()),
                    "reasons={reasons:?}"
                );
            }
            other => panic!("expected RouteToOcr(reversed_arabic), got {other:?}"),
        }

        // Short >= 80 Arabic chars with reversed common particles (`نم`, `ىلع`, `يف`) and 0 forward particles
        let short_particles = "ةسارد ةيملاع يف ريرقتلا يونسلا نم زكرم تاساردلا ىلع ىوتسم قطانملا ةيلحاسلا ىلا ماع نيفلأ";
        assert!(looks_like_reversed_arabic(short_particles));

        // Clean short Arabic title page must stay DigitalClean
        let clean_short = "تقرير استراتيجي شامل حول التحولات الاقتصادية والاجتماعية في المحافظات اليمنية خلال العقد الماضي \
            وأثرها على البنية التحتية والخدمات الأساسية.";
        assert_eq!(
            evaluate_page_gate(&base_input(clean_short)),
            PageRoute::DigitalClean
        );
    }

    #[test]
    fn clean_scientific_prose_overrides_false_garbled_text_flag() {
        let mut nature_p7 = String::from(
            "LETTER\n\nOwing to the sequential nature of making predictions, the total number of \
             positive steps does not directly correspond to the total number of distinct acute \
             kidney injury episodes. ",
        );
        for _ in 0..10 {
            nature_p7.push_str(
                "Multiple positive alerting opportunities occur within each clinically validated \
                 episode across inpatient hospital admissions and longitudinal electronic health \
                 records with calibrated precision-recall trade-offs. ",
            );
        }
        nature_p7.push_str(
            "Author contributions: N.T., X.G., A.M., J.W.R., M.Z., A.S., H.A., J.C., C.O.H., C.R.B., T.B., C.N.",
        );

        let mut input = base_input(&nature_p7);
        input.doc_primary_script = PrimaryScript::Latin;
        input.inspector_needs_ocr = true;
        let reasons_vec = vec!["suspected_garbled_text".to_owned()];
        input.inspector_ocr_reasons = &reasons_vec;

        assert_eq!(evaluate_page_gate(&input), PageRoute::DigitalClean);
    }

    #[test]
    fn genuinely_garbled_text_is_not_overridden() {
        // Case 1: PUA glyphs inside long text -> must NOT override
        let mut pua_text = "Clinical validation results across patient cohorts ".repeat(35);
        pua_text.push_str("\u{E001}\u{E002}\u{E003}");
        let mut input = base_input(&pua_text);
        input.doc_primary_script = PrimaryScript::Latin;
        input.inspector_needs_ocr = true;
        let reasons_vec = vec!["suspected_garbled_text".to_owned()];
        input.inspector_ocr_reasons = &reasons_vec;
        match evaluate_page_gate(&input) {
            PageRoute::RouteToOcr { reasons } => {
                assert!(reasons.contains(&"garbled_text".to_owned()), "reasons={reasons:?}");
            }
            other => panic!("expected RouteToOcr(garbled_text) for PUA text, got {other:?}"),
        }

        // Case 2: Substitution-cipher garbled ASCII (starved vowels + mid-word case flips) -> must NOT override
        let cipher = "8VceZWZTReV xYzPqRstVwX mNbVcXzLkJhG qWrTyPsDfGhJ zXcVbNmKlJhG ".repeat(30);
        let mut cipher_input = base_input(&cipher);
        cipher_input.doc_primary_script = PrimaryScript::Latin;
        cipher_input.inspector_needs_ocr = true;
        cipher_input.inspector_ocr_reasons = &reasons_vec;
        match evaluate_page_gate(&cipher_input) {
            PageRoute::RouteToOcr { reasons } => {
                assert!(reasons.contains(&"garbled_text".to_owned()), "reasons={reasons:?}");
            }
            other => panic!("expected RouteToOcr(garbled_text) for cipher text, got {other:?}"),
        }
    }

    #[test]
    fn unknown_script_scanned_page_emits_script_unknown_not_arabic() {
        let mut input = base_input("");
        input.pdf_type = PdfDocumentType::Scanned;
        input.inspector_needs_ocr = true;
        input.doc_primary_script = PrimaryScript::Unknown;
        let scanned_reasons = vec!["scanned".to_owned()];
        input.inspector_ocr_reasons = &scanned_reasons;

        match evaluate_page_gate(&input) {
            PageRoute::RouteToOcr { reasons } => {
                assert!(reasons.contains(&"scanned".to_owned()), "reasons={reasons:?}");
                assert!(
                    reasons.contains(&"script:unknown".to_owned()),
                    "reasons={reasons:?}"
                );
                assert!(
                    !reasons.contains(&"script:arabic_or_mixed".to_owned()),
                    "unknown scanned page must not default to arabic_or_mixed: {reasons:?}"
                );
            }
            other => panic!("expected RouteToOcr(scanned, script:unknown), got {other:?}"),
        }
    }
}
