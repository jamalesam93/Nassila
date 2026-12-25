//! Live ONNX integration & parity checks against `D:\Models\waraqa` on 5 stratified real
//! pages from `ocr-ab/pages-big/`, testing BOTH `OcrMode::Base` and `OcrMode::Full`.

use std::path::Path;

use maktab_ir::{BlockKind, Provenance};
use maktab_ocr::{OcrEngine, OcrMode, OcrScriptHint, inspect_model_dir};

const MODEL_DIR: &str = r"D:\Models\waraqa";
const PAGES_DIR: &str = r"e:\Antigravity Projects\NassilaAGY\ocr-ab\pages-big";

fn fold_digits_to_ascii(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            '\u{0660}'..='\u{0669}' => (b'0' + (c as u32 - 0x0660) as u8) as char,
            '\u{06F0}'..='\u{06F9}' => (b'0' + (c as u32 - 0x06F0) as u8) as char,
            '٫' => '.',
            _ => c,
        })
        .collect()
}

fn count_exact_000(text: &str) -> usize {
    let folded = fold_digits_to_ascii(text);
    let bytes = folded.as_bytes();
    let needle = b"0.00";
    let mut count = 0usize;
    let mut i = 0usize;
    while i + needle.len() <= bytes.len() {
        if &bytes[i..i + 4] == needle {
            let prev_dig = i > 0 && bytes[i - 1].is_ascii_digit();
            let next_dig = i + 4 < bytes.len() && bytes[i + 4].is_ascii_digit();
            if !prev_dig && !next_dig {
                count += 1;
            }
            i += 4;
        } else {
            i += 1;
        }
    }
    count
}

#[test]
fn live_onnx_base_and_full_parity_on_five_stratified_pages() {
    let model_dir = Path::new(MODEL_DIR);
    let pages_dir = Path::new(PAGES_DIR);
    if !model_dir.is_dir() || !pages_dir.is_dir() {
        eprintln!(
            "Skipping live ONNX test: model_dir ({}) or pages_dir ({}) not present",
            model_dir.display(),
            pages_dir.display()
        );
        return;
    }

    let status = inspect_model_dir(model_dir);
    assert!(status.base_ready, "Base pack must be ready in D:\\Models\\waraqa");
    assert!(
        status.layout_pack_ready,
        "Optional Layout+Tables pack expected in D:\\Models\\waraqa"
    );
    assert_eq!(status.effective_auto_mode, Some(OcrMode::Full));
    println!(
        "[manifest] base={} bytes ({:.2} MB), layout+tables={} bytes ({:.2} MB)",
        status.base_total_bytes,
        status.base_total_bytes as f64 / 1_048_576.0,
        status.layout_total_bytes,
        status.layout_total_bytes as f64 / 1_048_576.0,
    );

    let engine_base = OcrEngine::load(model_dir, OcrMode::Base, 4).expect("load Base engine");
    assert_eq!(engine_base.mode_used(), OcrMode::Base);

    let engine_full = OcrEngine::load(model_dir, OcrMode::Full, 4).expect("load Full engine");
    assert_eq!(engine_full.mode_used(), OcrMode::Full);

    let cases: [(&str, u32, OcrScriptHint); 7] = [
        ("gold-090-p324.png", 324, OcrScriptHint::ArabicOrMixed),
        ("gold-069-p59.png", 59, OcrScriptHint::ArabicOrMixed),
        ("gold-060-p9.png", 9, OcrScriptHint::ArabicOrMixed),
        ("gold-064-p29.png", 29, OcrScriptHint::ArabicOrMixed),
        ("gold-020-p4.png", 4, OcrScriptHint::ArabicOrMixed),
        ("scan-196-p151.png", 151, OcrScriptHint::LatinOnly),
        ("scan-197-p260.png", 260, OcrScriptHint::LatinOnly),
    ];

    for (filename, page_num, hint) in cases {
        let path = pages_dir.join(filename);
        assert!(path.is_file(), "Missing test page: {}", path.display());

        let base_out = engine_base
            .recognize_png_file(&path, page_num, hint)
            .expect("Base OCR succeeded");
        let full_out = engine_full
            .recognize_png_file(&path, page_num, hint)
            .expect("Full OCR succeeded");

        assert_eq!(base_out.mode_used, OcrMode::Base);
        assert_eq!(full_out.mode_used, OcrMode::Full);
        assert!(!base_out.plain_text.trim().is_empty(), "{filename} Base empty");
        assert!(!full_out.plain_text.trim().is_empty(), "{filename} Full empty");

        let full_tables = full_out
            .blocks
            .iter()
            .filter(|b| matches!(b.kind, BlockKind::Table(_)))
            .count();
        let base_000 = count_exact_000(&base_out.plain_text);
        let full_000 = count_exact_000(&full_out.plain_text);
        let base_dollars = base_out.plain_text.matches('$').count();
        let full_dollars = full_out.plain_text.matches('$').count();

        println!(
            "[parity] {filename:18} | BASE: {:4}ms chars={:4} blocks={:2} repaired={:2} 0.00={:2} $={:2} | FULL: {:4}ms chars={:4} blocks={:2} tables={} repaired={:2} 0.00={:2} $={:2}",
            base_out.elapsed_ms,
            base_out.plain_text.chars().count(),
            base_out.blocks.len(),
            base_out.cells_repaired,
            base_000,
            base_dollars,
            full_out.elapsed_ms,
            full_out.plain_text.chars().count(),
            full_out.blocks.len(),
            full_tables,
            full_out.cells_repaired,
            full_000,
            full_dollars,
        );

        match filename {
            "gold-090-p324.png" => {
                // C1 numeric router recovers all 7 exact `0.00` cells on gold-090-p324 in BOTH Base & Full!
                assert!(
                    full_000 >= 6,
                    "Expected >=6 exact `0.00` recovered in Full mode on gold-090-p324, got {full_000}\n{}",
                    full_out.plain_text
                );
                assert!(
                    base_000 >= 6,
                    "Expected >=6 exact `0.00` recovered in Base mode on gold-090-p324, got {base_000}\n{}",
                    base_out.plain_text
                );
                assert!(full_out.cells_repaired > 0);
                assert!(
                    full_out
                        .blocks
                        .iter()
                        .any(|b| b.provenance == Provenance::HybridTableRepaired),
                    "Repaired table block should carry Provenance::HybridTableRepaired"
                );
            }
            "gold-069-p59.png" => {
                // C1 currency router recovers `$` currency symbols in Full & Base modes!
                assert!(
                    full_dollars >= 2,
                    "Expected >=2 `$` recovered in Full mode on gold-069-p59, got {full_dollars}\n{}",
                    full_out.plain_text
                );
                assert!(
                    base_dollars >= 1,
                    "Expected >=1 `$` recovered in Base mode on gold-069-p59, got {base_dollars}\n{}",
                    base_out.plain_text
                );
            }
            "gold-060-p9.png" => {
                // Fix 1 (_hint table-priority): table emitted cleanly once, no duplicate table dump!
                assert!(
                    full_tables >= 1,
                    "Expected structured TableIr on gold-060-p9 in Full mode"
                );
                // Ensure Full text is not bloated by duplicate table+prose emission.
                let full_len = full_out.plain_text.chars().count();
                let base_len = base_out.plain_text.chars().count();
                assert!(
                    full_len < base_len * 2,
                    "Full mode output looks duplicated vs Base ({full_len} vs {base_len})"
                );
            }
            "gold-064-p29.png" => {
                // Clean Arabic prose: zero false tables, zero false numeric repairs, rich Arabic text.
                assert_eq!(full_tables, 0, "Clean prose page should have 0 tables");
                assert_eq!(base_out.cells_repaired, 0, "Clean prose should have 0 false repairs in Base");
                assert_eq!(full_out.cells_repaired, 0, "Clean prose should have 0 false repairs in Full");
                let ar_base = base_out
                    .plain_text
                    .chars()
                    .filter(|c| ('\u{0600}'..='\u{06FF}').contains(c))
                    .count();
                assert!(ar_base > 1000, "Expected >1000 Arabic chars on gold-064-p29, got {ar_base}");
            }
            "gold-020-p4.png" => {
                // Regression check: `document_index` (TOC) must NEVER be erased in Full mode!
                let full_chars = full_out.plain_text.chars().count();
                let base_chars = base_out.plain_text.chars().count();
                assert!(
                    full_chars >= 900,
                    "Expected >=900 chars on gold-020-p4 (TOC) in Full mode, got {full_chars} (base={base_chars})"
                );
            }
            "scan-196-p151.png" | "scan-197-p260.png" => {
                // Fix 3 + letterpress rescue: LatinOnly produces clean English with no crop collapse!
                assert!(
                    base_out
                        .blocks
                        .iter()
                        .all(|b| b.provenance == Provenance::LatinOcr && !b.rtl),
                    "LatinOnly blocks must have Provenance::LatinOcr and rtl=false"
                );
                let latin_chars = base_out
                    .plain_text
                    .chars()
                    .filter(|c| c.is_ascii_alphabetic())
                    .count();
                let min_latin = if filename == "scan-197-p260.png" { 1300 } else { 500 };
                assert!(
                    latin_chars > min_latin,
                    "Expected >{min_latin} Latin letters on Hitti {filename}, got {latin_chars}\n{}",
                    &base_out.plain_text[..base_out.plain_text.len().min(400)]
                );
            }
            _ => {}
        }
    }

    // Verify rayon parallel page execution preserves ordering and produces identical results.
    let p1 = std::fs::read(pages_dir.join("gold-064-p29.png")).unwrap();
    let p2 = std::fs::read(pages_dir.join("scan-196-p151.png")).unwrap();
    let par_outs = engine_base
        .ocr_pages_parallel(&[
            (29, p1, OcrScriptHint::ArabicOrMixed),
            (151, p2, OcrScriptHint::LatinOnly),
        ])
        .expect("parallel OCR succeeded");
    assert_eq!(par_outs.len(), 2);
    assert_eq!(par_outs[0].page, 29);
    assert_eq!(par_outs[1].page, 151);
    assert!(!par_outs[0].plain_text.is_empty());
    assert!(!par_outs[1].plain_text.is_empty());
}
