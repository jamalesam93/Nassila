use std::fs;
use std::path::{Path, PathBuf};

use maktab_ir::PageRoute;
#[cfg(feature = "raster-hayro")]
use maktab_pdf::HayroRasterizer;
use maktab_pdf::{PdfOptions, PdfRasterizer, extract_pdf_file, gate, inspect_pdf};

fn smoke_corpus_dir() -> PathBuf {
    // CARGO_MANIFEST_DIR = .../maktab-rust/maktab-core/crates/maktab-pdf
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("..")
        .join("ocr-ab")
        .join("smoke-corpus")
}

fn find_corpus_pdf(needle: &str) -> PathBuf {
    let dir = smoke_corpus_dir();
    let entries = fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("failed to read smoke-corpus dir {}: {e}", dir.display()));
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.ends_with(".pdf") && name.contains(needle) {
            return entry.path();
        }
    }
    panic!(
        "could not find smoke-corpus PDF matching `{needle}` in {}",
        dir.display()
    );
}

#[test]
fn smoke_corpus_clean_digital_ai_report() {
    let path = find_corpus_pdf("الذكاء");
    let out = extract_pdf_file(&path, &PdfOptions::default()).expect("extract AI report");
    let total = out.document.pages.len();
    assert!(total >= 1);
    assert!(
        !out.document.blocks.is_empty(),
        "clean digital AI report should extract blocks"
    );
    let clean_count = out
        .document
        .pages
        .iter()
        .filter(|p| matches!(p.route, PageRoute::DigitalClean))
        .count();
    assert_eq!(
        clean_count, total,
        "expected all {total} pages of clean AI report to be DigitalClean, got {clean_count}/{total}"
    );
    assert!(out.rasterized_pages.is_empty());
    eprintln!(
        "[ai_report] DigitalClean={clean_count}/{total} blocks={}",
        out.document.blocks.len()
    );
}

#[test]
fn smoke_corpus_clean_digital_mocha_2024() {
    let path = find_corpus_pdf("المخا");
    let out = extract_pdf_file(&path, &PdfOptions::default()).expect("extract Mocha report");
    let total = out.document.pages.len();
    assert!(total >= 1);
    assert!(!out.document.blocks.is_empty());
    let clean_count = out
        .document
        .pages
        .iter()
        .filter(|p| matches!(p.route, PageRoute::DigitalClean))
        .count();
    assert!(
        clean_count * 100 >= total * 99,
        "expected >=99% DigitalClean on Mocha 2024 digital report, got {clean_count}/{total}"
    );
    assert!(out.rasterized_pages.is_empty());
    eprintln!(
        "[mocha_2024] DigitalClean={clean_count}/{total} blocks={}",
        out.document.blocks.len()
    );
}

#[test]
fn smoke_corpus_mojibake_zaidiya_routes_to_ocr() {
    let path = find_corpus_pdf("الزيدية");
    let bytes = fs::read(&path).expect("read Zaidiya pdf");
    let insp = inspect_pdf(&bytes).expect("inspect Zaidiya");
    let out = maktab_pdf::extract_pdf_bytes(&bytes, &PdfOptions::default())
        .expect("extract Zaidiya");

    let total = out.document.pages.len();
    assert!(total >= 1);

    let mojibake_pages = out
        .document
        .pages
        .iter()
        .filter(|p| match &p.route {
            PageRoute::RouteToOcr { reasons } => {
                reasons.iter().any(|r| r == "mojibake")
                    && reasons.iter().any(|r| r == "script:arabic_or_mixed")
            }
            _ => false,
        })
        .count();
    let ocr_pages = out
        .document
        .pages
        .iter()
        .filter(|p| matches!(p.route, PageRoute::RouteToOcr { .. }))
        .count();

    // 530/534 pages use the legacy non-Unicode Arabic font and must route to RouteToOcr(mojibake).
    // The 4 remaining pages (copyright p.3, chapter divider p.19, English refs p.531-532)
    // genuinely use clean Unicode fonts with rare_ar == 0.
    assert!(
        ocr_pages * 100 >= total * 99,
        "expected >=99% of Zaidiya mojibake pages routed to OCR, got {ocr_pages}/{total}"
    );
    assert_eq!(
        mojibake_pages, ocr_pages,
        "every routed page in Zaidiya must carry `mojibake` + `script:arabic_or_mixed`"
    );

    for page in &out.document.pages {
        if matches!(page.route, PageRoute::DigitalClean) {
            let insp_pg = &insp.pages[(page.page - 1) as usize];
            let (rare, _ar, _ratio) = gate::arabic_rare_letter_stats(&insp_pg.markdown);
            assert_eq!(
                rare, 0,
                "DigitalClean page {} in Zaidiya must have 0 rare mojibake glyphs",
                page.page
            );
        }
    }

    eprintln!(
        "[zaidiya_mojibake] RouteToOcr(mojibake)={mojibake_pages}/{total} clean_unicode_pages={} cmap_ratio={:.4}",
        total - ocr_pages,
        insp.cmap_gap_ratio
    );
}

#[test]
fn smoke_corpus_scanned_alamut_routes_to_ocr() {
    let path = find_corpus_pdf("ألموت");
    let out = extract_pdf_file(&path, &PdfOptions::default()).expect("extract Alamut");
    let total = out.document.pages.len();
    assert!(total >= 1);
    let scanned_pages = out
        .document
        .pages
        .iter()
        .filter(|p| match &p.route {
            PageRoute::RouteToOcr { reasons } => {
                reasons.iter().any(|r| r == "scanned")
                    && reasons.iter().any(|r| r == "script:arabic_or_mixed")
            }
            _ => false,
        })
        .count();
    assert_eq!(
        scanned_pages, total,
        "expected 100% of Alamut scanned pages routed to RouteToOcr(scanned), got {scanned_pages}/{total}"
    );
    assert!(out.document.blocks.is_empty());
    eprintln!("[alamut_scanned] RouteToOcr(scanned)={scanned_pages}/{total}");
}

#[cfg(feature = "raster-hayro")]
#[test]
fn hayro_rasterizes_scanned_and_digital_arabic_page_1() {
    let rasterizer = HayroRasterizer::new();

    for (label, needle) in [("alamut_scanned", "ألموت"), ("ai_digital", "الذكاء")] {
        let path = find_corpus_pdf(needle);
        let bytes = fs::read(&path).expect("read pdf");
        let rendered = rasterizer
            .rasterize_page(&bytes, 1, 150)
            .unwrap_or_else(|e| panic!("hayro rasterize failed for {label}: {e}"));

        assert_eq!(rendered.page, 1);
        assert!(rendered.width >= 200, "{label} width={}", rendered.width);
        assert!(rendered.height >= 200, "{label} height={}", rendered.height);
        assert!(
            rendered.png_bytes.len() > 1024,
            "{label} png_bytes too small: {}",
            rendered.png_bytes.len()
        );
        assert_eq!(&rendered.png_bytes[..8], b"\x89PNG\r\n\x1a\n");

        let img = image::load_from_memory_with_format(&rendered.png_bytes, image::ImageFormat::Png)
            .unwrap_or_else(|e| panic!("{label} produced invalid PNG: {e}"));
        assert_eq!(img.width(), rendered.width);
        assert_eq!(img.height(), rendered.height);

        eprintln!(
            "[hayro:{label}] page=1 {}x{} png={} bytes",
            rendered.width,
            rendered.height,
            rendered.png_bytes.len()
        );
    }

    // Error handling checks: dpi == 0 and out-of-bounds page number
    let ai_bytes = fs::read(find_corpus_pdf("الذكاء")).expect("read ai pdf");
    assert!(rasterizer.rasterize_pages(&ai_bytes, &[1], 0).is_err());
    assert!(rasterizer.rasterize_pages(&ai_bytes, &[0], 150).is_err());
    assert!(rasterizer.rasterize_pages(&ai_bytes, &[9999], 150).is_err());
    assert!(
        rasterizer
            .rasterize_pages(&ai_bytes, &[], 150)
            .expect("empty page list")
            .is_empty()
    );
}

#[test]
fn regression_phase35_four_structural_pdf_bugs() {
    // 1. Basilios: p2 reversed_arabic + p3-p18 replacement_chars
    let basilios = Path::new(r"E:\AR-Books-to-OCR\ليسوا ثلاثة آلهة - باسيليوس القيصري.pdf");
    if basilios.exists() {
        let out = extract_pdf_file(basilios, &PdfOptions::default()).expect("extract basilios");
        assert_eq!(out.document.pages.len(), 18);
        match &out.document.pages[1].route {
            PageRoute::RouteToOcr { reasons } => {
                assert!(
                    reasons.iter().any(|r| r == "reversed_arabic"),
                    "basilios p2 must route as reversed_arabic, got {reasons:?}"
                );
            }
            other => panic!("basilios p2 must route to OCR, got {other:?}"),
        }
        for page in &out.document.pages[2..18] {
            match &page.route {
                PageRoute::RouteToOcr { reasons } => {
                    assert!(
                        reasons.iter().any(|r| r == "replacement_chars"),
                        "basilios p{} must route as replacement_chars, got {reasons:?}",
                        page.page
                    );
                }
                other => panic!("basilios p{} must route to OCR, got {other:?}", page.page),
            }
        }
    }

    // 2. Haqaeq: all 33 previously dropped born-digital table pages retain text & pass DigitalClean
    let haqaeq = Path::new(r"E:\AR-Books-to-OCR\حقائق التمويلات الدولية لليمن.pdf");
    if haqaeq.exists() {
        let out = extract_pdf_file(haqaeq, &PdfOptions::default()).expect("extract haqaeq");
        let recovered_pages: &[u32] = &[
            28, 49, 58, 60, 61, 63, 64, 65, 120, 130, 140, 141, 152, 153, 154, 155, 173, 176,
            178, 183, 190, 239, 240, 241, 242, 243, 244, 245, 246, 247, 248, 249, 250,
        ];
        for &pg in recovered_pages {
            let page_ir = &out.document.pages[(pg - 1) as usize];
            assert_eq!(
                page_ir.route,
                PageRoute::DigitalClean,
                "Haqaeq p{pg} should be DigitalClean, got {:?}",
                page_ir.route
            );
            assert!(
                !page_ir.block_ids.is_empty(),
                "Haqaeq p{pg} should contain extracted blocks"
            );
        }
    }

    // 3. Nature 2019 p7: spotless 10.9k-char page must pass DigitalClean (21/21)
    let nature = Path::new(
        r"E:\Cursor Projects\Nassila\docs\pdf\anotherpaper\07_plain-6_10.1038_s41586-019-1390-1.pdf",
    );
    if nature.exists() {
        let out = extract_pdf_file(nature, &PdfOptions::default()).expect("extract nature 2019");
        assert_eq!(out.document.pages.len(), 21);
        let p7 = &out.document.pages[6];
        assert_eq!(
            p7.route,
            PageRoute::DigitalClean,
            "Nature 2019 p7 must pass DigitalClean, got {:?}",
            p7.route
        );
        assert!(!p7.block_ids.is_empty());
    }

    // 4. History of The Arabs & Wiley 1981: never tagged script:arabic_or_mixed
    let hitti = Path::new(r"E:\AR-Books-to-OCR\History of The Arabs - Philip K. Hitti.pdf");
    if hitti.exists() {
        let out = extract_pdf_file(hitti, &PdfOptions::default()).expect("extract Hitti");
        assert_eq!(out.document.pages.len(), 845);
        for page in &out.document.pages {
            match &page.route {
                PageRoute::RouteToOcr { reasons } => {
                    assert!(
                        reasons.iter().any(|r| r == "script:latin_only"),
                        "Hitti p{} expected script:latin_only, got {reasons:?}",
                        page.page
                    );
                    assert!(
                        !reasons.iter().any(|r| r == "script:arabic_or_mixed"),
                        "Hitti p{} must not be tagged arabic_or_mixed",
                        page.page
                    );
                }
                other => panic!("Hitti p{} expected RouteToOcr, got {other:?}", page.page),
            }
        }
    }

    let wiley = Path::new(
        r"E:\Cursor Projects\Nassila\docs\pdf\03_plain-2_10.1002_j.1552-4604.1981.tb05699.x.pdf",
    );
    if wiley.exists() {
        let out = extract_pdf_file(wiley, &PdfOptions::default()).expect("extract Wiley 1981");
        assert_eq!(out.document.pages.len(), 3);
        for page in &out.document.pages {
            match &page.route {
                PageRoute::RouteToOcr { reasons } => {
                    assert!(
                        reasons.iter().any(|r| r == "invisible_text_layer"),
                        "Wiley p{} expected invisible_text_layer, got {reasons:?}",
                        page.page
                    );
                    assert!(
                        reasons.iter().any(|r| r == "script:latin_only"),
                        "Wiley p{} expected script:latin_only, got {reasons:?}",
                        page.page
                    );
                }
                other => panic!("Wiley p{} expected RouteToOcr, got {other:?}", page.page),
            }
        }
    }
}
