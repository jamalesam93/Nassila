//! Arabic-aware CSL bibliography entry parser.
//!
//! Properly splits inverted author names on BOTH ASCII `,` and Arabic `،`
//! (e.g. `"الغيلي، عبدالمجيد"` → `family = "الغيلي", given = "عبدالمجيد"`),
//! extracts Hijri (`1445هـ`) and Gregorian (`1998م`, `2024`) years, DOIs, URLs,
//! volume/issue/pages, and Arabic/English publishers & document types.

use std::sync::OnceLock;

use maktab_ir::{CslAuthor, CslEntryIr};
use regex::Regex;

use crate::normalize::{count_letters, fold_digits, normalize_arabic};

fn paren_no_date_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)\(\s*(?:د\s*\.?\s*ت\s*\.?|ب\s*\.?\s*ت\s*\.?|بدون\s+تاريخ|دون\s+تاريخ|لا\s+تاريخ|n\s*\.?\s*d\s*\.?|no\s+date|without\s+(?:date|year)|s\s*\.?\s*d\s*\.?)\s*\)",
        )
        .expect("valid regex")
    })
}

fn non_author_chunk_cue_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)(?:^|\b)(?:شرح|كتاب|دراسه|دراسات|الوسيط|الموجز|القانون|قانون|المسؤوليه|مسؤوليه|حقوق|الحقوق|احكام|دروس|محاضرات|القضاء|احترام|التامينات|التأمينات|الطبعه|الناشر|تحقيق|منشورات|دار\s+|مكتبه\s+|مجله\s+|د\.?\s*ط|د\.?\s*ت|بدون\s+تاريخ|سنه\s+\d|ط\s*\d|ص\s*\d|الجزء)",
        )
        .expect("valid regex")
    })
}

fn doi_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(?:https?://(?:dx\.)?doi\.org/|doi:\s*|\b)(10\.\d{4,9}/[^\s,;)\]]+)")
            .expect("valid regex")
    })
}

fn url_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)https?://[^\s<>)\]'،]+").expect("valid regex"))
}

fn paren_hijri_year_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\(\s*[^()]{0,30}?\b(1[234]\d{2})\s*هـ?[^()]{0,20}\)")
            .expect("valid regex")
    })
}

fn bare_hijri_year_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b(1[234]\d{2})\s*هـ?").expect("valid regex"))
}

fn paren_gregorian_year_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?iu)\(\s*(?:[^()]{0,30}?[,،\s])?(1[789]\d{2}|20\d{2})[a-zأ-ي]?م?\s*(?:[,،][^()]{0,25})?\)")
            .expect("valid regex")
    })
}

fn gregorian_m_year_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b(1[789]\d{2}|20\d{2})\s*م(?:\b|$|[^\p{L}])").expect("valid regex"))
}

fn bare_gregorian_year_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\b(1[789]\d{2}|20\d{2})\b").expect("valid regex"))
}

fn vol_issue_pages_en_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\b(\d{1,4})\s*\(\s*(\d{1,4}(?:[-–—]\d{1,4})?)\s*\)\s*[:,]\s*(\d{1,5}(?:\s*[-–—]\s*\d{1,5})?)")
            .expect("valid regex")
    })
}

fn vol_pages_en_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\b(\d{1,4})\s*:\s*(\d{1,5}\s*[-–—]\s*\d{1,5})").expect("valid regex")
    })
}

fn vol_artnum_en_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r";\s*(\d{1,4})(?:\s*\(\s*(\d{1,4}(?:[-–—]\d{1,4})?)\s*\))?\s*:\s*([A-Za-z]?\d{1,7}(?:\s*[-–—]\s*[A-Za-z]?\d{1,7})?)",
        )
        .expect("valid regex")
    })
}

fn ar_vol_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:مج|المجلد|مجلد)\s*[\.(]?\s*(\d{1,4})\)?").expect("valid regex"))
}

fn ar_issue_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?:ع|العدد|عدد)\s*[\.(]?\s*(\d{1,4})\)?").expect("valid regex"))
}

fn ar_pages_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?:ص\s*ص|ص|صفحة|صفحات)\s*[.:]?\s*(\d{1,5}(?:\s*[-–—]\s*\d{1,5})?)")
            .expect("valid regex")
    })
}

fn en_vol_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\b(?:vol\.?|volume)\s*(\d{1,4})\b").expect("valid regex"))
}

fn en_issue_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)\b(?:no\.?|issue)\s*(\d{1,4})\b").expect("valid regex"))
}

fn en_pages_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\bpp?\.?\s*(\d{1,5}(?:\s*[-–—]\s*\d{1,5})?)").expect("valid regex")
    })
}

fn institutional_author_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)(?:^|\b)(?:(?:ال|لل)?(?:منظمه|برنامج|بنك|صندوق|جامعه|وزاره|هيئه|مركز|معهد|مؤسسه|تحالف|امم\s+المتحده|امم\s+متحده|لجنه|مجلس|جمعيه|اتفاقيه|ماده|مرسوم|حكومه|جمهوريه|مملكه|اتحاد|رابطه|مرصد|امانه|مكتب)|united\s+nations|world\s+bank|international\s+crisis\s+group|fema|who|undp|unicef|unesco|imf|oecd|senato|ministry\s+of|department\s+of|institute\b|center\b|centre\b|organization|organisation|commission|committee|authority|agency|association|society|federation)",
        )
        .expect("valid regex")
    })
}

fn honorific_prefix_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?iu)^(?:(?:أ\.د\.|ا\.د\.|د\.|أ\.|prof\.|dr\.)\s*|(?:prof|dr)\s+)")
            .expect("valid regex")
    })
}

fn et_al_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?iu)(?:\s*[,،]?\s*(?:et\s+al\.?|وآخرون|واخرون|وآخرين|واخرين|وزملاؤه|وزملاؤة))\s*$")
            .expect("valid regex")
    })
}

fn vancouver_author_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"^(?:[a-z]{1,4}\s+)*[A-Z][a-zA-Z'\-]+(?:\s+(?:[a-z]{1,4}\s+)*[A-Z][a-zA-Z'\-]+){0,2}\s+[A-Z]{1,4}$",
        )
        .expect("valid regex")
    })
}

fn arabic_publisher_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)(?:دار\s+\S+|مكتبه\s+\S+|مركز\s+\S+|مؤسسه\s+\S+|مطبعه\s+\S+|الهيئه\s+\S+|منشورات\s+\S+|عالم\s+الكتب|الشبكه\s+العربيه|المنظمه\s+\S+|معهد\s+\S+)",
        )
        .expect("valid regex")
    })
}

fn english_publisher_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?i)(?:press|mcgraw-hill|knopf|routledge|springer|elsevier|wiley|sage|palgrave|pearson|cambridge\s+university|oxford\s+university|harvard\s+university|publishers?|publications?)",
        )
        .expect("valid regex")
    })
}

fn journal_cue_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)(?:مجله\s+|المجله\s+|حوليه\s+|دوريه\s+|الفكر\s+الشرطي|journal|review|studies|quarterly|science|politics|development|geography|bulletin|proceedings|annals|transactions)",
        )
        .expect("valid regex")
    })
}

fn thesis_cue_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?iu)(?:رساله\s+ماجستير|رساله\s+دكتوراه|اطروحه|thesis|dissertation)")
            .expect("valid regex")
    })
}

fn report_cue_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)(?:تقرير|تقارير|ورقه\s+عمل|سلسله\s+دراسات|report|working\s+paper|policy\s+paper|brief|assessment|guidance|مركز\s+|مؤسسه\s+|برنامج\s+|البنك\s+|united\s+nations|world\s+bank|international\s+crisis\s+group|fema)",
        )
        .expect("valid regex")
    })
}

fn book_cue_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r"(?iu)(?:دار\s+|مكتبه\s+|مطبعه\s+|الطبعه\s+|\bط\s*\d|press|mcgraw-hill|knopf|routledge|springer|oxford\s+university|cambridge\s+university)",
        )
        .expect("valid regex")
    })
}

/// Parses a single raw bibliography entry string into a structured [`CslEntryIr`].
#[must_use]
pub fn parse_csl_entry(raw: &str) -> CslEntryIr {
    let trimmed = raw.trim();
    let folded_full = fold_digits(trimmed);
    let clean = strip_leading_marker(trimmed);
    let clean_folded = fold_digits(clean);

    // 1. DOI and URL
    let doi = doi_re()
        .captures(&clean_folded)
        .map(|c| trim_trailing_punct(&c[1]).to_owned());
    let url = url_re()
        .find(&clean_folded)
        .map(|m| trim_trailing_punct(m.as_str()).to_owned());

    // Mask URLs/DOIs before scanning for years, volume/issue/pages, and sentences.
    let no_urls = url_re().replace_all(&clean_folded, " ");
    let no_urls = doi_re().replace_all(&no_urls, " ");

    // 2. Year & Hijri detection (also capture byte offset of parenthesized year or no-date marker).
    let (year, is_hijri, year_span_in_folded) = extract_year(&clean_folded, &no_urls);

    // 3. Volume, Issue, Pages
    let (volume, issue, pages) = extract_vol_issue_pages(&no_urls);

    // 4. Split author segment vs remainder (title / container / publisher)
    let (author_part, remainder) = split_author_and_remainder(clean, year_span_in_folded);
    let authors = parse_authors(author_part);

    // 5. Title, container_title, publisher
    let (title, container_title, publisher) = parse_title_container_publisher(remainder);

    let mut entry = CslEntryIr {
        entry_type: String::new(),
        authors,
        year,
        is_hijri,
        title,
        container_title,
        publisher,
        doi,
        url,
        volume,
        issue,
        pages,
    };
    entry.entry_type = classify_entry_type(&folded_full, &entry);
    entry
}

fn strip_leading_marker(s: &str) -> &str {
    let (folded, map) = crate::normalize::fold_digits_with_map(s);
    let lead = folded.len() - folded.trim_start().len();
    let rest = &folded[lead..];
    if rest.is_empty() {
        return s;
    }

    // 1. `[N]` or `(N)` (1..=999, optional space)
    if let Some(close) = rest
        .strip_prefix('[')
        .map(|_| ']')
        .or_else(|| rest.strip_prefix('(').map(|_| ')'))
    {
        let inner = &rest[1..];
        let dlen = inner.bytes().take_while(u8::is_ascii_digit).count();
        if (1..=3).contains(&dlen)
            && inner[dlen..].starts_with(close)
            && inner[..dlen].parse::<u32>().is_ok_and(|n| (1..=999).contains(&n))
        {
            let after = &inner[dlen + 1..];
            let ws = after.len() - after.trim_start().len();
            let pos = lead + 1 + dlen + 1 + ws;
            if pos < folded.len() {
                return &s[map[pos]..];
            }
        }
    }

    // 2. `.NText` (RTL bidi artifact like `.3Burchinal`)
    if let Some(after_dot) = rest.strip_prefix('.') {
        let dlen = after_dot.bytes().take_while(u8::is_ascii_digit).count();
        if (1..=3).contains(&dlen)
            && after_dot[..dlen]
                .parse::<u32>()
                .is_ok_and(|n| (1..=999).contains(&n))
        {
            let after = &after_dot[dlen..];
            let ws = after.len() - after.trim_start().len();
            let body = &after[ws..];
            if body.chars().next().is_some_and(char::is_alphabetic) {
                return &s[map[lead + 1 + dlen + ws]..];
            }
        }
    }

    // 3. `N.`, `N)`, `N- `, no-space `2.زرارقة`, `4.Castro`, or `12Revealing`
    let dlen = rest.bytes().take_while(u8::is_ascii_digit).count();
    if (1..=3).contains(&dlen) && rest[..dlen].parse::<u32>().is_ok_and(|n| (1..=999).contains(&n))
    {
        let after_digits = &rest[dlen..];
        if let Some(first_ch) = after_digits.chars().next() {
            let delim_len = first_ch.len_utf8();
            match first_ch {
                '.' | ')' => {
                    let after_delim = &after_digits[delim_len..];
                    let ws = after_delim.len() - after_delim.trim_start().len();
                    let body = &after_delim[ws..];
                    if !body.is_empty()
                        && (ws > 0 || !body.chars().next().is_some_and(|c| c.is_ascii_digit()))
                    {
                        return &s[map[lead + dlen + delim_len + ws]..];
                    }
                }
                '-' | '–' | '—' => {
                    let after_delim = &after_digits[delim_len..];
                    let ws = after_delim.len() - after_delim.trim_start().len();
                    if ws > 0 && lead + dlen + delim_len + ws < folded.len() {
                        return &s[map[lead + dlen + delim_len + ws]..];
                    }
                }
                c if c.is_ascii_uppercase() => {
                    // Glued entry number before capitalized Latin name (e.g. `12Revealing Reality`).
                    let mut chars = after_digits.chars();
                    let _ = chars.next();
                    if chars.next().is_some_and(|c2| c2.is_ascii_lowercase()) {
                        return &s[map[lead + dlen]..];
                    }
                }
                _ => {}
            }
        }
    }

    // 4. Leading bullet/dash (`- `, `-عبد الله`, `• `)
    if let Some(first_ch) = rest.chars().next()
        && matches!(first_ch, '-' | '•' | '▪' | '◦' | '–' | '—')
    {
        let delim_len = first_ch.len_utf8();
        let after = &rest[delim_len..];
        let ws = after.len() - after.trim_start().len();
        let body = &after[ws..];
        if body
            .chars()
            .next()
            .is_some_and(|c| c.is_alphabetic() || c == '"' || c == '«')
        {
            return &s[map[lead + delim_len + ws]..];
        }
    }

    s
}

fn trim_trailing_punct(s: &str) -> &str {
    s.trim_end_matches(['.', ',', '،', ';', '؛', ')', ']'])
}

fn extract_year(
    clean_folded: &str,
    no_urls: &str,
) -> (Option<String>, bool, Option<(usize, usize)>) {
    // Check for explicit no-date markers like `(د.ت.)`, `(د. ت)`, `(بدون تاريخ)`, `(n.d.)`, `(without year)`.
    let no_date_span = paren_no_date_re()
        .find(clean_folded)
        .map(|m| (m.start(), m.end()));

    // Prefer parenthesized Hijri year `(1445هـ)`
    if let Some(caps) = paren_hijri_year_re().captures(clean_folded) {
        let m = caps.get(0).expect("match 0");
        return (Some(caps[1].to_owned()), true, Some((m.start(), m.end())));
    }
    // Parenthesized Gregorian year `(2021)`, `(1998م)`, `(3 February، 2018)`
    if let Some(caps) = paren_gregorian_year_re().captures(clean_folded) {
        let m = caps.get(0).expect("match 0");
        // If a `(د.ت.)` / `(without year)` marker precedes a trailing access date like `(01/12/2023)`,
        // treat the entry as no-date and use the no-date span to split author vs title!
        if let Some((ns, ne)) = no_date_span
            && ns < m.start()
        {
            return (None, false, Some((ns, ne)));
        }
        return (Some(caps[1].to_owned()), false, Some((m.start(), m.end())));
    }
    if let Some(span) = no_date_span {
        return (None, false, Some(span));
    }
    // Bare Hijri year `1445هـ`
    if let Some(caps) = bare_hijri_year_re().captures(no_urls) {
        return (Some(caps[1].to_owned()), true, None);
    }
    // Bare Gregorian year with `م` suffix `1998م`
    if let Some(caps) = gregorian_m_year_re().captures(no_urls) {
        return (Some(caps[1].to_owned()), false, None);
    }
    // Bare Gregorian year `1979`, `2024`
    if let Some(caps) = bare_gregorian_year_re().captures(no_urls) {
        return (Some(caps[1].to_owned()), false, None);
    }
    (None, false, None)
}

fn extract_vol_issue_pages(no_urls: &str) -> (Option<String>, Option<String>, Option<String>) {
    let mut volume = None;
    let mut issue = None;
    let mut pages = None;

    if let Some(caps) = vol_issue_pages_en_re().captures(no_urls) {
        volume = Some(caps[1].to_owned());
        issue = Some(caps[2].to_owned());
        pages = Some(caps[3].trim().to_owned());
    } else if let Some(caps) = vol_artnum_en_re().captures(no_urls) {
        volume = Some(caps[1].to_owned());
        issue = caps.get(2).map(|m| m.as_str().to_owned());
        pages = Some(caps[3].trim().to_owned());
    } else if let Some(caps) = vol_pages_en_re().captures(no_urls) {
        volume = Some(caps[1].to_owned());
        pages = Some(caps[2].trim().to_owned());
    }

    if volume.is_none() {
        volume = ar_vol_re()
            .captures(no_urls)
            .or_else(|| en_vol_re().captures(no_urls))
            .map(|c| c[1].to_owned());
    }
    if issue.is_none() {
        issue = ar_issue_re()
            .captures(no_urls)
            .or_else(|| en_issue_re().captures(no_urls))
            .map(|c| c[1].to_owned());
    }
    if pages.is_none() {
        pages = ar_pages_re()
            .captures(no_urls)
            .or_else(|| en_pages_re().captures(no_urls))
            .map(|c| c[1].trim().to_owned());
    }

    (volume, issue, pages)
}

fn looks_like_long_author_list(prefix: &str) -> bool {
    let char_len = prefix.chars().count();
    if char_len > 600 {
        return false;
    }
    let sep_count = prefix
        .chars()
        .filter(|&c| matches!(c, ',' | '،' | ';' | '؛' | '·'))
        .count();
    sep_count >= 3 && find_author_period(prefix).is_none()
}

fn split_author_and_remainder(
    clean: &str,
    paren_year_span_folded: Option<(usize, usize)>,
) -> (&str, &str) {
    let (_, map) = crate::normalize::fold_digits_with_map(clean);

    // If a parenthesized year (or no-date marker) appears after the author segment,
    // accept prefixes up to 140 chars unconditionally, or up to 600 chars for multi-author lists.
    if let Some((ys, ye)) = paren_year_span_folded {
        let orig_ys = map[ys];
        let orig_ye = map[ye];
        let prefix = clean[..orig_ys].trim().trim_end_matches(['.', ',', '،', ' ']);
        if !prefix.is_empty()
            && (prefix.chars().count() <= 140 || looks_like_long_author_list(prefix))
        {
            let rest = clean[orig_ye..]
                .trim_start_matches(['.', ',', '،', ':', ' ', '\t'])
                .trim();
            return (prefix, rest);
        }
    }

    // Otherwise split on the first sentence period `. ` (Vancouver / Arabic unparenthesized),
    // provided there is actual remainder content after that period.
    if let Some(pos) = find_author_period(clean) {
        let auth = clean[..pos].trim();
        let rest = clean[pos + 1..].trim();
        if count_letters(rest) >= 3
            && !auth.is_empty()
            && (auth.chars().count() <= 140 || looks_like_long_author_list(auth))
        {
            return (auth, rest);
        }
    }

    // Fallback for unparenthesized Arabic legal/humanities and comma-separated entries
    // that have no period between author and title (e.g. `المؤلف، الاسم: العنوان، دار النشر، 1998م.`
    // or `المؤلف، الاسم، العنوان، دار النشر، 1993م.` or `Avner Cohen, Title, Press, 1998.`).
    if let Some((auth, rest)) = split_unparenthesized_author_remainder(clean) {
        return (auth, rest);
    }

    // Last resort: if a trailing period exists and prefix is short enough.
    if let Some(pos) = find_author_period(clean) {
        let auth = clean[..pos].trim();
        let rest = clean[pos + 1..].trim();
        if !auth.is_empty() && auth.chars().count() <= 140 {
            return (auth, rest);
        }
    }

    ("", clean)
}

fn is_short_arabic_surname_chunk(chunk: &str) -> bool {
    let words: Vec<&str> = chunk.split_whitespace().collect();
    let norm = normalize_arabic(chunk);
    if non_author_chunk_cue_re().is_match(&norm) || institutional_author_re().is_match(&norm) {
        return false;
    }
    match words.len() {
        1 => chunk.chars().count() <= 25,
        2 => {
            let w0 = normalize_arabic(words[0]);
            matches!(
                w0.as_str(),
                "ابو" | "ابي" | "ابن" | "بن" | "عبد" | "ال" | "ذو" | "de" | "van" | "von" | "al"
            )
        }
        _ => false,
    }
}

fn is_short_given_name_chunk(chunk: &str) -> bool {
    let trimmed = chunk.trim();
    if trimmed.is_empty() || trimmed.chars().count() > 28 {
        return false;
    }
    let words: Vec<&str> = trimmed.split_whitespace().collect();
    if !(1..=3).contains(&words.len()) {
        return false;
    }
    let norm = normalize_arabic(trimmed);
    if non_author_chunk_cue_re().is_match(&norm) || institutional_author_re().is_match(&norm) {
        return false;
    }
    // Reject obvious definite-article title nouns when > 1 word (e.g. `الحقوق العينية`),
    // while allowing personal names like `شمس الدين`, `عبد الرزاق`, `عبد الله`, `جمعة`.
    if words.len() >= 2 && words[0].starts_with("ال") && !matches!(words[0], "الدين") {
        return false;
    }
    true
}

fn split_unparenthesized_author_remainder(clean: &str) -> Option<(&str, &str)> {
    let trimmed = clean.trim().trim_end_matches('.');
    if trimmed.is_empty() {
        return None;
    }

    // Rule A: `Author: Title, Publisher, Year` (colon within first 70 chars, not URL/DOI/label).
    if let Some(colon_pos) = trimmed.find([':', '：']) {
        let lhs = trimmed[..colon_pos].trim();
        let colon_len = trimmed[colon_pos..].chars().next()?.len_utf8();
        let rhs = trimmed[colon_pos + colon_len..].trim();
        let lhs_norm = normalize_arabic(lhs);
        let lhs_words = lhs.split_whitespace().count();
        if !rhs.starts_with("//")
            && !lhs_norm.ends_with("http")
            && !lhs_norm.ends_with("https")
            && !lhs_norm.ends_with("doi")
            && (1..=6).contains(&lhs_words)
            && lhs.chars().count() <= 70
            && count_letters(rhs) >= 6
            && !non_author_chunk_cue_re().is_match(&lhs_norm)
        {
            return Some((lhs, rhs));
        }
    }

    // Rule B: Comma-separated `Author, Title, Publisher, Year` (`>= 3` comma-separated chunks).
    let mut chunks: Vec<(usize, usize, &str)> = Vec::new();
    let mut seg_start = 0usize;
    for (idx, ch) in trimmed.char_indices() {
        if ch == ',' || ch == '،' {
            let slice = trimmed[seg_start..idx].trim();
            if !slice.is_empty() {
                chunks.push((seg_start, idx, slice));
            }
            seg_start = idx + ch.len_utf8();
        }
    }
    let tail_slice = trimmed[seg_start..].trim();
    if !tail_slice.is_empty() {
        chunks.push((seg_start, trimmed.len(), tail_slice));
    }

    if chunks.len() < 3 {
        return None;
    }

    let c0 = chunks[0].2;
    let c0_norm = normalize_arabic(c0);

    // Case B1: First chunk is itself an institutional author (`البنك المركزي المصري، التقرير...`).
    if institutional_author_re().is_match(&c0_norm) && c0.chars().count() <= 80 {
        let rest = trimmed[chunks[0].1..].trim_start_matches([',', '،', ' ']);
        if count_letters(rest) >= 6 {
            return Some((c0, rest));
        }
    }

    // Case B2: Inverted `Family، Given، Title، Publisher...` (or 2 inverted authors `F1، G1، F2، G2، Title...`).
    if is_short_arabic_surname_chunk(c0) && is_short_given_name_chunk(chunks[1].2) {
        let mut split_idx = 1;
        if chunks.len() >= 5
            && is_short_arabic_surname_chunk(chunks[2].2)
            && is_short_given_name_chunk(chunks[3].2)
        {
            split_idx = 3;
        }
        let auth = trimmed[..chunks[split_idx].1].trim();
        let rest = trimmed[chunks[split_idx].1..].trim_start_matches([',', '،', ' ']);
        if count_letters(rest) >= 6 {
            return Some((auth, rest));
        }
    }

    // Case B3: Uninverted full personal name `First Middle Last، Title، Publisher، Year`.
    let c0_words = c0.split_whitespace().count();
    if (2..=6).contains(&c0_words)
        && c0.chars().count() <= 60
        && !c0.contains([':', '：'])
        && !non_author_chunk_cue_re().is_match(&c0_norm)
    {
        let rest = trimmed[chunks[0].1..].trim_start_matches([',', '،', ' ']);
        if count_letters(rest) >= 6 {
            return Some((c0, rest));
        }
    }

    // Case B4: Title-first Arabic legal entry `Title، Author Full Name، Publisher، Year`.
    if non_author_chunk_cue_re().is_match(&c0_norm) && chunks.len() >= 4 {
        let c1 = chunks[1].2;
        let c1_norm = normalize_arabic(c1);
        let c1_words = c1.split_whitespace().count();
        if (2..=5).contains(&c1_words)
            && c1.chars().count() <= 50
            && !non_author_chunk_cue_re().is_match(&c1_norm)
            && !institutional_author_re().is_match(&c1_norm)
        {
            return Some((c1, c0));
        }
    }

    None
}

fn find_author_period(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'.' {
            let before = s[..i].trim();
            let tokens: Vec<&str> = before.split_whitespace().collect();
            let last_tok = tokens.last().copied().unwrap_or("");
            let prev_tok = tokens.len().checked_sub(2).map(|k| tokens[k]);
            let is_honorific = matches!(last_tok, "د" | "أ" | "ا" | "Dr" | "Prof");
            let is_leading_or_inverted_initial = last_tok.chars().count() == 1
                && last_tok.chars().all(|c| c.is_alphabetic())
                && match prev_tok {
                    None => true, // e.g. "J. Smith"
                    Some(prev) => prev.ends_with([',', '،', '.']), // e.g. "Young, J. C." or "كويت، م."
                };
            let next_is_space_or_end = i + 1 == bytes.len()
                || s[i + 1..].starts_with(char::is_whitespace)
                || s[i + 1..].starts_with('"')
                || s[i + 1..].starts_with('«');
            if !is_honorific
                && !is_leading_or_inverted_initial
                && next_is_space_or_end
                && before.chars().count() >= 3
            {
                return Some(i);
            }
        }
        i += 1;
    }
    None
}

/// Parses an author segment string into structured [`CslAuthor`] entries.
#[must_use]
pub fn parse_authors(author_str: &str) -> Vec<CslAuthor> {
    let stripped_nd = paren_no_date_re().replace_all(author_str, "");
    let trimmed = stripped_nd.trim().trim_matches(['.', ',', '،', ' ']);
    if trimmed.is_empty() || count_letters(trimmed) < 2 {
        return Vec::new();
    }
    if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        return Vec::new();
    }

    // Institutional / corporate author check (guarded against full-citation blobs with edition/year cues).
    let norm_trimmed = normalize_arabic(trimmed);
    if trimmed.chars().count() <= 120
        && !non_author_chunk_cue_re().is_match(&norm_trimmed)
        && institutional_author_re().is_match(&norm_trimmed)
    {
        return vec![CslAuthor {
            family: None,
            given: None,
            literal: Some(trimmed.to_owned()),
        }];
    }

    let cleaned = et_al_re().replace(trimmed, "");
    let cleaned = cleaned.trim().trim_matches([',', '،', '.', ' ']);
    if cleaned.is_empty() {
        return Vec::new();
    }

    // Case 1: Semicolon- or middle-dot-separated authors (`;`, `؛`, `·`)
    if cleaned.contains(';') || cleaned.contains('؛') || cleaned.contains('·') {
        return cleaned
            .split([';', '؛', '·'])
            .filter_map(|p| parse_single_author(p.trim()))
            .collect();
    }

    // Case 2: Vancouver comma-separated Latin or Arabic initials
    // e.g. `Gates S, Hegre H, Nygard HM, Strand H`
    //      `Dreischulte T, van den Bemt B, Steurbaut S`
    //      `الشرجبي ع م، باحشوان ف`
    let comma_chunks: Vec<&str> = cleaned
        .split([',', '،'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .collect();
    if comma_chunks.len() >= 2
        && comma_chunks
            .iter()
            .all(|c| vancouver_author_re().is_match(c) || is_arabic_vancouver_author(c))
    {
        return comma_chunks
            .into_iter()
            .filter_map(parse_single_author)
            .collect();
    }

    // Case 3: Arabic/English multiple authors joined by `، و ` / `، و<name>` / `, & ` / `, and ` / ` & ` / ` و `
    if let Some(parts) = split_multi_author_conjunction(cleaned) {
        let mut out = Vec::new();
        for part in parts {
            // Handle leftover pairs like `الطحان، فراس، زكريا، جاسم محمد` (even comma-separated pairs)
            if let Some(sub) = split_even_comma_pairs(part) {
                for s in sub {
                    if let Some(a) = parse_single_author(&s) {
                        out.push(a);
                    }
                }
            } else if let Some(a) = parse_single_author(part) {
                out.push(a);
            }
        }
        if !out.is_empty() {
            return out;
        }
    }

    // Case 4: Even comma-separated inverted author pairs without explicit conjunction
    // (e.g. `أبو السعود، رمضان، زهران، همام`)
    if let Some(sub) = split_even_comma_pairs(cleaned) {
        let out: Vec<CslAuthor> = sub.iter().filter_map(|s| parse_single_author(s)).collect();
        if out.len() >= 2 {
            return out;
        }
    }

    parse_single_author(cleaned).into_iter().collect()
}

fn split_multi_author_conjunction(s: &str) -> Option<Vec<&str>> {
    // Explicit whitespace-delimited multi-author connectors.
    static EXPLICIT_RE: OnceLock<Regex> = OnceLock::new();
    let explicit_re = EXPLICIT_RE.get_or_init(|| {
        Regex::new(r"(?iu)(?:\s*[,،]\s*(?:&|\band\b|و)\s+|\s+(?:&|\band\b)\s+|\s+و\s+)")
            .expect("valid regex")
    });
    // Proclitic Arabic `، و<name>` without trailing space (e.g. `جودمان ، س. ، ورو ، ل.` or `أحمد، ومحمد`).
    static PROCLITIC_WAW_RE: OnceLock<Regex> = OnceLock::new();
    let proclitic_re = PROCLITIC_WAW_RE
        .get_or_init(|| Regex::new(r"\s*[,،]\s*و(?:\p{Arabic})").expect("valid regex"));

    let mut split_spans: Vec<(usize, usize)> = explicit_re
        .find_iter(s)
        .map(|m| (m.start(), m.end()))
        .collect();

    for m in proclitic_re.find_iter(s) {
        // The match includes the first Arabic letter after `و`; stop the delimiter right after `و`.
        let matched = m.as_str();
        let last_char_len = matched.chars().next_back().map_or(0, char::len_utf8);
        let delim_end = m.end() - last_char_len;
        if split_spans
            .iter()
            .any(|&(a, b)| m.start() < b && a < delim_end)
        {
            continue;
        }
        let lhs = s[..m.start()].trim();
        let rhs = s[delim_end..].trim();
        if should_split_proclitic_waw(lhs, rhs) {
            split_spans.push((m.start(), delim_end));
        }
    }

    if split_spans.is_empty() {
        return None;
    }
    split_spans.sort_by_key(|&(start, _)| start);

    let mut parts = Vec::new();
    let mut cursor = 0usize;
    for (start, end) in split_spans {
        if start >= cursor {
            let p = s[cursor..start].trim().trim_matches([',', '،', ' ']);
            if count_letters(p) >= 2 {
                parts.push(p);
            }
            cursor = end;
        }
    }
    let tail = s[cursor..].trim().trim_matches([',', '،', ' ']);
    if count_letters(tail) >= 2 {
        parts.push(tail);
    }

    if parts.len() >= 2 {
        Some(parts)
    } else {
        None
    }
}

fn should_split_proclitic_waw(lhs: &str, rhs: &str) -> bool {
    if count_letters(lhs) < 2 || count_letters(rhs) < 2 {
        return false;
    }
    // 1. Either side already has an internal comma (e.g. `جودمان ، س. ، ورو ، ل.`, `مويما ، إي ، وبرهان ، أ.`).
    if lhs.contains([',', '،']) || rhs.contains([',', '،']) {
        return true;
    }
    // 2. Both sides are multi-word full names (`أحمد صالح، ومحمد علي`).
    if lhs.split_whitespace().count() >= 2 && rhs.split_whitespace().count() >= 2 {
        return true;
    }
    // 3. Unambiguous Arabic name prefixes that cannot form a `و`-initial given name (guards `الغيلي، وليد`).
    let norm_rhs = normalize_arabic(rhs);
    let first_word = norm_rhs.split_whitespace().next().unwrap_or("");
    matches!(
        first_word,
        w if w.starts_with("عبد")
            || w.starts_with("محمد")
            || w.starts_with("احمد")
            || w.starts_with("ابو")
            || w.starts_with("ابراهيم")
            || w.starts_with("ال")
            || matches!(
                w,
                "علي" | "حسن" | "حسين" | "خالد" | "سعيد" | "طارق" | "عمر" | "فاطمه" | "يوسف" | "صالح" | "محمود" | "مصطفي" | "ناصر"
            )
    )
}

fn split_even_comma_pairs(s: &str) -> Option<Vec<String>> {
    let chunks: Vec<&str> = s
        .split([',', '،'])
        .map(str::trim)
        .filter(|c| !c.is_empty())
        .collect();
    if chunks.len() >= 4 && chunks.len().is_multiple_of(2) {
        let mut pairs = Vec::with_capacity(chunks.len() / 2);
        for pair in chunks.chunks(2) {
            pairs.push(format!("{}, {}", pair[0], pair[1]));
        }
        Some(pairs)
    } else {
        None
    }
}

fn parse_single_author(raw: &str) -> Option<CslAuthor> {
    let cleaned = honorific_prefix_re().replace(raw.trim(), "");
    let s = cleaned.trim().trim_matches(['.', ' ']);
    if s.is_empty() || count_letters(s) < 2 {
        return None;
    }

    // Split on BOTH ASCII `,` and Arabic `،`!
    // e.g. `"الغيلي، عبدالمجيد"` -> family="الغيلي", given="عبدالمجيد"
    // e.g. `"احمد، محمود بن علي"` -> family="احمد", given="محمود بن علي"
    if let Some(comma_pos) = s.find([',', '،']) {
        let family = s[..comma_pos].trim().trim_matches(['.', ' ']);
        let given = s[comma_pos..]
            .trim_start_matches([',', '،', ' '])
            .trim()
            .trim_end_matches([',', '،', ' ']);
        if !family.is_empty() {
            return Some(CslAuthor {
                family: Some(family.to_owned()),
                given: if given.is_empty() {
                    None
                } else {
                    Some(given.to_owned())
                },
                literal: None,
            });
        }
    }

    // Vancouver `Morgenthau HJ`, `van den Bemt B`, `Phu Tran NT`, or `Elwood S`
    if vancouver_author_re().is_match(s) {
        let mut tokens: Vec<&str> = s.split_whitespace().collect();
        let given = tokens.pop().map(str::to_owned);
        let family = Some(tokens.join(" "));
        return Some(CslAuthor {
            family,
            given,
            literal: None,
        });
    }

    // Arabic Vancouver initials: `الشرجبي ع م`, `أبو بكر ح ش ع`, `باحشوان ف`
    if let Some((family, given)) = split_arabic_vancouver_author(s) {
        return Some(CslAuthor {
            family: Some(family),
            given: Some(given),
            literal: None,
        });
    }

    // Uninverted personal name: last token = family, preceding tokens = given
    let tokens: Vec<&str> = s.split_whitespace().collect();
    if tokens.len() == 1 {
        Some(CslAuthor {
            family: Some(tokens[0].to_owned()),
            given: None,
            literal: None,
        })
    } else {
        let family = tokens.last().copied().map(str::to_owned);
        let given = Some(tokens[..tokens.len() - 1].join(" "));
        Some(CslAuthor {
            family,
            given,
            literal: None,
        })
    }
}

fn parse_title_container_publisher(
    remainder: &str,
) -> (Option<String>, Option<String>, Option<String>) {
    let cleaned = url_re().replace_all(remainder, " ");
    let cleaned = doi_re().replace_all(&cleaned, " ");
    let trimmed = cleaned.trim();
    if trimmed.is_empty() {
        return (None, None, None);
    }

    // Check for quoted title `"..."` or `«...»` first.
    let mut quoted_title: Option<String> = None;
    let mut after_quote = trimmed;
    if let Some(rest) = trimmed.strip_prefix('"').or_else(|| trimmed.strip_prefix('«'))
        && let Some(end_q) = rest.find(['"', '»'])
    {
        let qt = rest[..end_q].trim().trim_end_matches('.');
        if !qt.is_empty() {
            quoted_title = Some(qt.to_owned());
            after_quote = rest[end_q + 1..].trim_start_matches(['.', ',', '،', ' ']).trim();
        }
    }

    let mut segments: Vec<&str> = after_quote
        .split('.')
        .map(str::trim)
        .filter(|s| count_letters(s) >= 2)
        .collect();

    // For comma-delimited entries with no internal periods (e.g. Arabic legal/humanities books),
    // split on commas so title and publisher/container are separated cleanly.
    if quoted_title.is_none() && segments.len() <= 1 && after_quote.matches([',', '،']).count() >= 1
    {
        let comma_segs: Vec<&str> = after_quote
            .split([',', '،'])
            .map(str::trim)
            .filter(|s| count_letters(s) >= 2)
            .collect();
        if comma_segs.len() >= 2 {
            segments = comma_segs;
        }
    }

    let (title, tail_segments): (Option<String>, &[&str]) = if quoted_title.is_some() {
        (quoted_title, &segments)
    } else if let Some((first, rest)) = segments.split_first() {
        (Some((*first).to_owned()), rest)
    } else {
        (None, &[])
    };

    let mut container_title = None;
    let mut publisher = None;

    for &seg in tail_segments {
        let norm = normalize_arabic(seg);
        if publisher.is_none() && (arabic_publisher_re().is_match(&norm) || english_publisher_re().is_match(seg)) {
            publisher = Some(extract_publisher_from_segment(seg));
            continue;
        }
        if container_title.is_none() && journal_cue_re().is_match(&norm) {
            container_title = Some(clean_container_segment(seg));
            continue;
        }
        // `City: Publisher` pattern (e.g. `القاهرة: دار الفكر`, `New York: Alfred A. Knopf`)
        if publisher.is_none()
            && let Some(colon) = seg.find([':', '：'])
        {
            let rhs = seg[colon + 1..].trim().trim_end_matches([';', ',', '،', ' ']);
            if count_letters(rhs) >= 3 && !rhs.starts_with("//") {
                publisher = Some(rhs.to_owned());
            }
        }
    }

    (title, container_title, publisher)
}

fn extract_publisher_from_segment(seg: &str) -> String {
    if let Some(colon) = seg.find([':', '：']) {
        let rhs = seg[colon + 1..].trim();
        if count_letters(rhs) >= 3 {
            return rhs.trim_end_matches([';', ',', '،', '.']).trim().to_owned();
        }
    }
    seg.trim_end_matches([';', ',', '،', '.']).trim().to_owned()
}

fn clean_container_segment(seg: &str) -> String {
    // Trim trailing volume/issue/page tail after Arabic or ASCII comma when present.
    let mut best = seg.trim();
    if let Some(idx) = best.find(['،', ',']) {
        let lhs = best[..idx].trim();
        if count_letters(lhs) >= 4 {
            best = lhs;
        }
    }
    best.trim_end_matches(['.', ':', ';']).trim().to_owned()
}

fn is_arabic_vancouver_author(s: &str) -> bool {
    split_arabic_vancouver_author(s).is_some()
}

fn split_arabic_vancouver_author(s: &str) -> Option<(String, String)> {
    let tokens: Vec<&str> = s.split_whitespace().collect();
    if tokens.len() < 2 {
        return None;
    }

    let mut initial_count = 0usize;
    for &tok in tokens.iter().rev() {
        let stripped = tok.trim_end_matches('.');
        let mut chars = stripped.chars();
        if let (Some(ch), None) = (chars.next(), chars.next())
            && crate::normalize::is_arabic_letter(ch)
        {
            initial_count += 1;
        } else {
            break;
        }
    }

    if !(1..=4).contains(&initial_count) || initial_count == tokens.len() {
        return None;
    }

    let surname_tokens = &tokens[..tokens.len() - initial_count];
    let has_arabic_surname = surname_tokens.iter().any(|t| {
        t.chars().count() >= 2 && t.chars().any(crate::normalize::is_arabic_letter)
    });
    if !has_arabic_surname {
        return None;
    }

    let family = surname_tokens.join(" ");
    let given = tokens[tokens.len() - initial_count..].join(" ");
    Some((family, given))
}

fn classify_entry_type(folded_full: &str, entry: &CslEntryIr) -> String {
    let norm = normalize_arabic(folded_full);
    if thesis_cue_re().is_match(&norm) {
        return "thesis".to_owned();
    }
    if entry.container_title.is_some()
        || (entry.volume.is_some() && (entry.issue.is_some() || entry.pages.is_some()))
        || journal_cue_re().is_match(&norm)
    {
        return "article-journal".to_owned();
    }
    if book_cue_re().is_match(&norm) {
        return "book".to_owned();
    }
    if report_cue_re().is_match(&norm) {
        return "report".to_owned();
    }
    if entry.publisher.is_some() {
        return "book".to_owned();
    }
    if entry.doi.is_some() {
        return "article-journal".to_owned();
    }
    if entry.url.is_some() {
        return "webpage".to_owned();
    }
    "document".to_owned()
}
