//! Arabic and Unicode text normalization helpers for citation and bibliography matching.

use unicode_normalization::UnicodeNormalization;

/// Folds a single Arabic-Indic (`٠-٩`) or Eastern Arabic-Indic (`۰-۹`) digit to ASCII `0-9`.
#[must_use]
pub fn fold_digit_char(c: char) -> char {
    match c {
        '\u{0660}'..='\u{0669}' => char::from(b'0' + (c as u32 - 0x0660) as u8),
        '\u{06F0}'..='\u{06F9}' => char::from(b'0' + (c as u32 - 0x06F0) as u8),
        _ => c,
    }
}

/// Folds Arabic-Indic and Eastern Arabic-Indic digits to ASCII digits across `s`.
#[must_use]
pub fn fold_digits(s: &str) -> String {
    s.chars().map(fold_digit_char).collect()
}

/// Folds Arabic-Indic and Eastern Arabic-Indic digits to ASCII while preserving an exact
/// byte-offset mapping from every byte in the folded string back to the original UTF-8 byte
/// offset in `s`.
///
/// The returned `Vec<usize>` has length `folded.len() + 1`, with `map[folded.len()] == s.len()`,
/// so any char-boundary slice `folded[a..b]` maps safely to `s[map[a]..map[b]]`.
#[must_use]
pub fn fold_digits_with_map(s: &str) -> (String, Vec<usize>) {
    let mut folded = String::with_capacity(s.len());
    let mut byte_map = Vec::with_capacity(s.len() + 1);
    let mut buf = [0u8; 4];

    for (orig_idx, ch) in s.char_indices() {
        let fc = fold_digit_char(ch);
        let encoded = fc.encode_utf8(&mut buf);
        folded.push_str(encoded);
        for _ in 0..encoded.len() {
            byte_map.push(orig_idx);
        }
    }
    byte_map.push(s.len());
    (folded, byte_map)
}

/// Returns `true` if `c` is an Arabic diacritic (harakat/tashkeel/quranic annotation mark).
#[must_use]
pub fn is_arabic_diacritic(c: char) -> bool {
    matches!(
        c,
        '\u{0610}'..='\u{061A}'
            | '\u{064B}'..='\u{065F}'
            | '\u{0670}'
            | '\u{06D6}'..='\u{06ED}'
    )
}

/// Returns `true` if `c` is a basic Arabic letter (`ء` through `ي` plus extended Alef/Persian forms).
#[must_use]
pub fn is_arabic_letter(c: char) -> bool {
    matches!(
        c,
        '\u{0621}'..='\u{063A}'
            | '\u{0641}'..='\u{064A}'
            | '\u{0671}'..='\u{06D3}'
    )
}

/// Counts ASCII Latin and Arabic alphabetic characters in `s`.
#[must_use]
pub fn count_letters(s: &str) -> usize {
    s.chars()
        .filter(|&c| c.is_ascii_alphabetic() || is_arabic_letter(c))
        .count()
}

/// Strips Arabic diacritics and tatweel (`ـ`, `U+0640`) from `s`.
#[must_use]
pub fn strip_diacritics_and_tatweel(s: &str) -> String {
    s.chars()
        .filter(|&c| c != '\u{0640}' && !is_arabic_diacritic(c))
        .collect()
}

/// Full Arabic/Unicode normalization for canonical matching:
/// - NFKC normalization
/// - ASCII & Unicode lowercase
/// - Arabic-Indic (`٠-٩`) & Eastern Arabic-Indic (`۰-۹`) digit folding
/// - Diacritic and tatweel (`ـ`) stripping
/// - Alef unification (`أ`, `إ`, `آ`, `ٱ` → `ا`)
/// - Alef Maqsura unification (`ى` → `ي`)
/// - Teh Marbuta unification (`ة` → `ه`)
#[must_use]
pub fn normalize_arabic(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.nfkc() {
        let c = fold_digit_char(c);
        if c == '\u{0640}' || is_arabic_diacritic(c) {
            continue;
        }
        let mapped = match c {
            '\u{0622}' | '\u{0623}' | '\u{0625}' | '\u{0671}' => '\u{0627}', // آأإٱ -> ا
            '\u{0649}' => '\u{064A}',                                       // ى -> ي
            '\u{0629}' => '\u{0647}',                                       // ة -> ه
            other => other,
        };
        for lc in mapped.to_lowercase() {
            out.push(lc);
        }
    }
    out
}

/// Strips a leading Arabic definite article `ال` from an already-normalized token when the
/// remaining stem has at least 3 characters (e.g. `"الغزي"` → `Some("غزي")`, `"الغيلي"` → `Some("غيلي")`).
#[must_use]
pub fn strip_al_prefix(norm_token: &str) -> Option<&str> {
    let rest = norm_token.strip_prefix("ال")?;
    if rest.chars().count() >= 3 {
        Some(rest)
    } else {
        None
    }
}

/// Produces deduplicated normalized family-name stem variants (including `الـ`-stripped stems)
/// for Arabic/Latin author matching.
#[must_use]
pub fn family_stem_variants(raw: &str) -> Vec<String> {
    let norm = normalize_arabic(raw);
    let mut out = Vec::new();
    let trimmed = norm
        .trim_matches(|c: char| !c.is_alphanumeric() && !is_arabic_letter(c))
        .trim();
    if trimmed.is_empty() {
        return out;
    }

    push_unique(&mut out, trimmed.to_owned());
    if let Some(stem) = strip_al_prefix(trimmed) {
        push_unique(&mut out, stem.to_owned());
    }

    let tokens: Vec<&str> = trimmed
        .split(|c: char| !c.is_alphanumeric() && !is_arabic_letter(c))
        .filter(|t| !t.is_empty())
        .collect();

    // Normalize Arabic compound-name spacing in both directions:
    // - Spaced -> joined: `أبو سيف` -> `ابوسيف`, `عبد الله` -> `عبدالله`, `عبد الرحمن` -> `عبدالرحمن`, `ابن سينا` -> `ابنسينا`
    // - Joined -> spaced: `ابوسيف` -> `ابو سيف`, `عبدالله` -> `عبد الله`, `عبدالرحمن` -> `عبد الرحمن`, `ابنسينا` -> `ابن سينا`
    for pair in tokens.windows(2) {
        if is_arabic_compound_prefix(pair[0]) && pair[1].chars().count() >= 2 {
            push_unique(&mut out, format!("{}{}", pair[0], pair[1]));
            push_unique(&mut out, format!("{} {}", pair[0], pair[1]));
        }
    }

    for &tok in &tokens {
        for &prefix in &["ابو", "ابي", "عبد", "ابن"] {
            if let Some(rest) = tok.strip_prefix(prefix)
                && rest.chars().count() >= 3
            {
                push_unique(&mut out, format!("{prefix} {rest}"));
            }
        }
        if tok.chars().count() < 3 {
            continue;
        }
        if is_arabic_connector(tok) {
            continue;
        }
        push_unique(&mut out, tok.to_owned());
        if let Some(stem) = strip_al_prefix(tok) {
            push_unique(&mut out, stem.to_owned());
        }
    }

    out
}

fn is_arabic_compound_prefix(tok: &str) -> bool {
    matches!(tok, "ابو" | "ابي" | "عبد" | "ابن" | "بن")
}

fn is_arabic_connector(tok: &str) -> bool {
    matches!(
        tok,
        "بن" | "ابن" | "ابو" | "ابي" | "عبد" | "وآخرون" | "واخرون" | "واخرين" | "and" | "the"
    )
}

fn push_unique(vec: &mut Vec<String>, item: String) {
    if !item.is_empty() && !vec.contains(&item) {
        vec.push(item);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folds_arabic_and_persian_digits_with_exact_byte_map() {
        let src = "شهدت اليمن[١٢] وعام ۱۴۰۵";
        let (folded, map) = fold_digits_with_map(src);
        assert_eq!(folded, "شهدت اليمن[12] وعام 1405");
        let start = folded.find("[12]").unwrap();
        let end = start + "[12]".len();
        assert_eq!(&src[map[start]..map[end]], "[١٢]");

        let y_start = folded.find("1405").unwrap();
        let y_end = y_start + 4;
        assert_eq!(&src[map[y_start]..map[y_end]], "۱۴۰۵");
    }

    #[test]
    fn normalizes_arabic_letters_diacritics_and_al_stem() {
        assert_eq!(normalize_arabic("أَحْمَدُـ إِبْرَاهِيم آدَم ٱلْمَدِينَةُ مُصْطَفَى"), "احمد ابراهيم ادم المدينه مصطفي");
        assert_eq!(strip_al_prefix("الغزي"), Some("غزي"));
        assert_eq!(strip_al_prefix("الغيلي"), Some("غيلي"));
        assert_eq!(strip_al_prefix("المد"), None);
        let variants = family_stem_variants("الغَزّي");
        assert!(variants.contains(&"الغزي".to_owned()));
        assert!(variants.contains(&"غزي".to_owned()));
    }
}
