//! Live integration benchmarks against local EmbeddingGemma-2 (`D:\Models\embeddinggemma-2`,
//! 270M text-only @ 256d MRL) via [`PythonBridgeEmbedder`].
//!
//! Runs all three Phase 5 verification gates on a single persistent bridge instance:
//! 1. 18-query / 88-chunk Sanad hybrid grounding retrieval (`R@1 >= 0.94`, `R@3 == 1.00` at 256d).
//! 2. Real heading classification across `yemen_v3`, `Will_Yemen`, `Egypt_AR`,
//!    `ar_zenodo_15553744`, and `ar_zenodo_23132797` (100% recall, 0 non-CV false positives).
//! 3. Cross-script author-year fallback resolution on `ar_zenodo_13999005.docx`
//!    (`5/5` transliterated resolved, `0/3` missing/wrong-year false-matched).

use std::fs;
use std::path::Path;

use maktab_cite::analyze_document;
use maktab_docx::extract_docx_file;
use maktab_embed::{
    CrossScriptOptions, DEFAULT_MRL_DIM, PythonBridgeEmbedder, RetrieveOptions, SourceChunk,
    build_chunk_index_from_chunks, classify_document_headings, resolve_unmatched_cross_script,
    retrieve_excerpts,
};
use maktab_ir::SemanticRole;
use serde::Deserialize;

const TARGET_PAIRS: [(&str, &str, &str); 18] = [
    // 6 Arabic paraphrased claims -> Arabic source chunks
    (
        "ar_para",
        "بلغ إجمالي التمويلات الدولية المخصصة للاستجابة الإنسانية في اليمن عام ٢٠٢٣ نحو ٤.٣ مليار دولار، خُصص منها قرابة ٦٢٪ لبرامج الأمن الغذائي الطارئ بينما تراجعت حصص التعليم والصحة.",
        "تشير الأرقام إلى أن المساعدات الخارجية لليمن في 2023 وصلت إلى 4.3 مليار دولار ذهب أكثر من ستين بالمئة منها للإغاثة الغذائية مع انخفاض تمويل القطاع الصحي والتعليمي.",
    ),
    (
        "ar_para",
        "تُظهر المراجعة الميدانية أن ضعف التنسيق المؤسسي بين الجهات المحلية والوكالات المانحة أدى إلى تكرار المشاريع في المحافظات الحضرية وتهميش المناطق الريفية النائية.",
        "أدى غياب التكامل بين المؤسسات الوطنية والمانحين إلى تكدس المبادرات في المدن وحرمان الأرياف البعيدة من الخدمات.",
    ),
    (
        "ar_para",
        "اعتمدت الجماعة في توسعها التنظيمي على بناء شبكات تعبئة ثقافية وتعليمية موازية داخل الأحياء السكنية، مما أتاح لها استقطاب فئات عمرية شابة خلال فترة وجيزة.",
        "استطاع التنظيم جذب الشباب سريعاً عبر تأسيس حلقات تربوية وفكرية رديفة في الحارات والمناطق السكنية.",
    ),
    (
        "ar_para",
        "سجلت مؤشرات الذكاء الاصطناعي التوليدي ارتفاعاً ملحوظاً في محاولات استغلال النماذج اللغوية لصياغة رسائل تصيد احتيالي متعددة اللغات يصعب كشفها بالمرشحات التقليدية.",
        "تزايد توظيف الأنظمة الذكية في إنتاج حملات خداع إلكتروني بلغات مختلفة تتجاوز أنظمة الحماية الكلاسيكية.",
    ),
    (
        "ar_para",
        "يشير التقرير الاستراتيجي إلى أن تعطيل الملاحة في مضيق باب المندب رفع تكاليف الشحن البحري والتأمين على السفن التجارية بنسبة تجاوزت ١٤٠٪ خلال الربع الأول.",
        "قفزت أسعار النقل البحري والتأمين بأكثر من الضعف في الأشهر الثلاثة الأولى بسبب اضطرابات الممر الملاحي في باب المندب.",
    ),
    (
        "ar_para",
        "أظهرت نتائج الاستبيان أن ٧٨٪ من الصيادلة السريريين في المستشفيات المرجعية يفتقرون إلى برامج تدريب مستمر في الحركية الدوائية ومراقبة التداخلات العلاجية.",
        "يعاني نحو أربعة أخماس الصيادلة الإكلينيكيين في المراكز الكبرى من غياب التأهيل الدوري لمتابعة تفاعلات الأدوية.",
    ),
    // 6 Arabic manuscript claims -> English source chunks
    (
        "ar_to_en",
        "In a multicenter randomized trial of 1,420 hospitalized patients, early pharmacist-led medication reconciliation reduced preventable adverse drug events by 38% at 30 days.",
        "أثبتت تجربة سريرية متعددة المراكز شملت 1420 مريضاً منوّماً أن مراجعة الأدوية المبكرة بقيادة الصيدلي خفضت الأعراض الدوائية الضارة بنسبة 38% خلال شهر.",
    ),
    (
        "ar_to_en",
        "Meta-analysis of 24 observational cohorts demonstrated that acute kidney injury during ICU admission was independently associated with a 2.4-fold increase in 90-day mortality.",
        "كشف تحليل تلوي لـ 24 دراسة أن الإصابة الكلوية الحادة داخل العناية المركزة ترتبط بزيادة خطر الوفاة خلال تسعين يوماً بأكثر من الضعف.",
    ),
    (
        "ar_to_en",
        "Transformer-based dense retrievers substantially outperform BM25 lexical matching on cross-lingual citation verification when claims are heavily paraphrased.",
        "تتفوق نماذج الاسترجاع الدلالي العصبية بشكل واضح على البحث اللفظي التقليدي عند التحقق من الاستشهادات المعاد صياغتها عبر اللغات.",
    ),
    (
        "ar_to_en",
        "Sub-Saharan and Middle Eastern agricultural yields declined by 11% to 19% per degree Celsius of seasonal warming in rain-fed smallholder farms.",
        "انخفض إنتاج المحاصيل الزراعية البعلية في الشرق الأوسط وأفريقيا بنسبة تتراوح بين 11% و19% مع كل درجة مئوية إضافية من الاحترار.",
    ),
    (
        "ar_to_en",
        "Optical character recognition errors in financial tables frequently corrupt decimal zeros and currency symbols, causing downstream numeric verification checks to fail silently.",
        "تؤدي أخطاء التعرف الضوئي في الجداول المالية إلى تشويه الأصفار العشرية ورموز العملات مما يسبب فشل التحقق الرقمي بصمت.",
    ),
    (
        "ar_to_en",
        "Open-access repositories such as Europe PMC and Unpaywall provide machine-readable full-text XML that avoids PDF layout extraction artifacts.",
        "توفر مستودعات الوصول الحر مثل Europe PMC نصوصاً كاملة منظمة تتفادى مشكلات استخراج التخطيط من ملفات PDF.",
    ),
    // 6 English manuscript claims -> Arabic source chunks
    (
        "en_to_ar",
        "كشفت الدراسة الوبائية في خمس محافظات يمنية أن معدلات مقاومة البكتيريا للمضادات الحيوية من فئة السيفالوسبورينات تجاوزت ٦٥٪ في العينات السريرية المعزولة.",
        "An epidemiological survey across five Yemeni governorates found that bacterial resistance to cephalosporin antibiotics exceeded 65% among clinical isolates.",
    ),
    (
        "en_to_ar",
        "ارتفع عدد الطلاب الملتحقين بكليات الصيدلة الخاصة بنسبة ٢١٠٪ خلال عقد واحد دون توسع مماثل في المختبرات التطبيقية أو مواقع التدريب السريري في المستشفيات.",
        "Enrollment in private pharmacy colleges surged by 210% over a single decade without a proportional expansion in teaching laboratories or hospital clinical training sites.",
    ),
    (
        "en_to_ar",
        "تؤكد المخطوطات التاريخية المحفوظة في مكتبة الجامع الكبير بصنعاء استمرار النسخ اليدوي للكتب الفقهية والعلمية حتى منتصف القرن الرابع عشر الهجري.",
        "Historical manuscripts preserved in the Great Mosque library of Sanaa confirm that hand-copying of legal and scientific treatises continued into the mid-14th Hijri century.",
    ),
    (
        "en_to_ar",
        "خلصت اللجنة الاقتصادية إلى أن ازدواجية سعر الصرف بين عدن وصنعاء أدت إلى تباين حاد في أسعار السلع الأساسية وتآكل القدرة الشرائية للأسر ذات الدخل المحدود.",
        "The economic committee concluded that the dual exchange rate between Aden and Sanaa caused sharp disparities in staple food prices and eroded low-income household purchasing power.",
    ),
    (
        "en_to_ar",
        "أدى الاعتماد المتزايد على الطاقة الشمسية المنزلية إلى تعويض انقطاع الشبكة الكهربائية العمومية في أكثر من ٧٠٪ من المنازل الحضرية منذ عام ٢٠١٦.",
        "Growing adoption of rooftop solar panels compensated for public grid outages in over 70% of urban households since 2016.",
    ),
    (
        "en_to_ar",
        "بيّن تحليل الاستشهادات أن نحو ثلث المراجع العربية في الرسائل الممسوحة ضوئياً تفتقر إلى توحيد علامات الترقيم وتستخدم ترقيماً تلقائياً يضيع عند التحويل النصي.",
        "Citation analysis showed that roughly one-third of Arabic references in scanned theses lack punctuation standardization and rely on auto-numbering lost during text conversion.",
    ),
];

const EN_DISTRACTORS: [&str; 20] = [
    "Background: Chronic heart failure remains a leading cause of hospital readmission among elderly patients worldwide.",
    "Methods: All statistical analyses were conducted using R version 4.3 with two-sided alpha set at 0.05.",
    "Results: Baseline demographic characteristics did not differ significantly between the intervention and control arms.",
    "Discussion: Our findings should be interpreted cautiously given the retrospective single-center study design.",
    "Limitations: Unmeasured confounding variables and loss to follow-up may have attenuated the observed effect size.",
    "Conclusion: Further prospective randomized studies are warranted to validate these preliminary biomarker thresholds.",
    "Software architecture: The desktop client communicates with local inference engines over structured IPC channels.",
    "Data availability: De-identified participant datasets are available from the corresponding author upon reasonable request.",
    "Funding: This research received no specific grant from any funding agency in the public, commercial, or not-for-profit sectors.",
    "Ethics approval: The institutional review board waived informed consent because only anonymized archival records were reviewed.",
    "Introduction: Longitudinal registry data enable tracking of rare adverse outcomes across heterogeneous populations.",
    "Sensitivity analysis: Excluding participants with missing baseline creatinine values did not materially alter hazard ratios.",
    "Subgroup evaluation: Treatment effects were broadly consistent across age quartiles, sex, and geographic region.",
    "Quality control: Duplicate laboratory assays exhibited an intra-assay coefficient of variation below four percent.",
    "Conflict of interest: The authors declare no competing financial interests related to the products evaluated herein.",
    "Acknowledgments: We thank the nursing staff and hospital informatics team for facilitating electronic chart abstraction.",
    "Supplementary material: Additional regression tables and forest plots are provided in the online technical appendix.",
    "Trial registration: The study protocol was prospectively registered prior to enrollment of the first participant.",
    "Sample size calculation: Recruiting 600 subjects provided 85% power to detect a 15% absolute risk reduction.",
    "Author contributions: All investigators participated in manuscript drafting and approved the final submitted version.",
];

#[derive(Deserialize)]
struct WaraqaRecord {
    text: String,
}

fn load_arabic_ocr_distractors(limit: usize) -> Vec<String> {
    let waraqa_path = Path::new(r"e:\Antigravity Projects\NassilaAGY\maktab-rust\out-waraqa-fixed.json");
    if waraqa_path.exists()
        && let Ok(raw) = fs::read_to_string(waraqa_path)
        && let Ok(records) = serde_json::from_str::<Vec<WaraqaRecord>>(&raw)
    {
        let mut out = Vec::with_capacity(limit);
        for rec in records {
            let trimmed = rec.text.trim();
            if trimmed.chars().count() > 150 {
                let clipped: String = trimmed.chars().take(450).collect();
                out.push(clipped);
                if out.len() >= limit {
                    break;
                }
            }
        }
        if out.len() == limit {
            return out;
        }
    }

    (0..limit)
        .map(|i| {
            format!(
                "ملحق إحصائي رقم {i}: توثق السجلات الإدارية الإجراءات التنظيمية العامة ومتابعة الجداول الزمنية للمشاريع المحلية دون تفاصيل بحثية إضافية."
            )
        })
        .collect()
}

fn verify_sanad_retrieval_88_chunks(embedder: &PythonBridgeEmbedder) {
    let ar_distractors = load_arabic_ocr_distractors(50);
    let mut chunks = Vec::with_capacity(88);

    for (idx, (_, doc_text, _)) in TARGET_PAIRS.iter().enumerate() {
        chunks.push(SourceChunk {
            chunk_index: idx,
            heading_title: None,
            page_start: Some((idx + 1) as u32),
            page_end: Some((idx + 1) as u32),
            block_ids: vec![idx],
            char_start: idx * 500,
            char_end: idx * 500 + doc_text.chars().count(),
            text: (*doc_text).to_owned(),
        });
    }
    for text in ar_distractors {
        let idx = chunks.len();
        chunks.push(SourceChunk {
            chunk_index: idx,
            heading_title: None,
            page_start: Some((idx + 1) as u32),
            page_end: Some((idx + 1) as u32),
            block_ids: vec![idx],
            char_start: idx * 500,
            char_end: idx * 500 + text.chars().count(),
            text,
        });
    }
    for text in EN_DISTRACTORS {
        let idx = chunks.len();
        chunks.push(SourceChunk {
            chunk_index: idx,
            heading_title: None,
            page_start: Some((idx + 1) as u32),
            page_end: Some((idx + 1) as u32),
            block_ids: vec![idx],
            char_start: idx * 500,
            char_end: idx * 500 + text.chars().count(),
            text: text.to_owned(),
        });
    }
    assert_eq!(chunks.len(), 88, "benchmark must have exactly 88 chunks");

    let index = build_chunk_index_from_chunks("bench-sanad-88", chunks, embedder, DEFAULT_MRL_DIM)
        .expect("build 256d index");

    let opts = RetrieveOptions {
        dense_weight: 0.85,
        max_excerpt_chars: 4200,
        top_k: 88,
    };

    let mut r1 = 0usize;
    let mut r3 = 0usize;
    let mut mrr = 0.0_f64;

    for (gold_idx, (cat, _, query)) in TARGET_PAIRS.iter().enumerate() {
        let res = retrieve_excerpts(&index, query, embedder, &opts).expect("retrieve");
        let rank = res
            .ranked_hits
            .iter()
            .position(|h| h.chunk_index == gold_idx)
            .map(|p| p + 1)
            .expect("gold chunk must appear in hits");
        if rank == 1 {
            r1 += 1;
        }
        if rank <= 3 {
            r3 += 1;
        }
        mrr += 1.0 / (rank as f64);
        assert!(
            res.page_hint.is_some(),
            "expected non-empty page_hint for query {gold_idx} ({cat})"
        );
    }

    let n = TARGET_PAIRS.len() as f64;
    let r1_rate = (r1 as f64) / n;
    let r3_rate = (r3 as f64) / n;
    let mrr_val = mrr / n;

    eprintln!(
        "[LIVE-RETRIEVE 256d] 18 queries / 88 chunks -> R@1={r1}/18 ({r1_rate:.4}), R@3={r3}/18 ({r3_rate:.4}), MRR={mrr_val:.4}"
    );
    assert!(
        r1_rate >= 0.94,
        "expected Sanad retrieval R@1 >= 0.94 at 256d, got {r1_rate:.4} ({r1}/18)"
    );
    assert!(
        (r3_rate - 1.0).abs() < 1e-9,
        "expected Sanad retrieval R@3 == 1.00 at 256d, got {r3_rate:.4} ({r3}/18)"
    );
}

fn verify_real_headings_classification(embedder: &PythonBridgeEmbedder) {
    let cases = [
        (
            "yemen_v3",
            r"E:\Antigravity Projects\competition\yemen_development_stability_paper_v3.docx",
            1usize,
            Some("قائمة المراجع والمصادر"),
            true,
        ),
        (
            "Will_Yemen",
            r"E:\Antigravity Projects\ME\YEM\analysis\Will_Yemen_Know_Peace_Assessment.docx",
            19usize,
            Some("References — Chapter"),
            false,
        ),
        (
            "Egypt_AR",
            r"E:\Antigravity Projects\ME\EGY\analysis\Egypt_Analysis_AR_Formatted.docx",
            0usize,
            None,
            false,
        ),
        (
            "ar_zenodo_15553744",
            r"e:\Antigravity Projects\NassilaAGY\maktab-rust\docx-external\ar_zenodo_15553744.docx",
            1usize,
            Some("المراجع"),
            false,
        ),
        (
            "ar_zenodo_23132797",
            r"e:\Antigravity Projects\NassilaAGY\maktab-rust\docx-external\ar_zenodo_23132797.docx",
            1usize,
            Some("المراجع الأساسية"),
            true,
        ),
    ];

    let mut total_headings = 0usize;
    let mut total_true_refs = 0usize;
    let mut total_pred_refs = 0usize;

    for (label, path_str, expected_refs, must_contain, expect_cv) in cases {
        let path = Path::new(path_str);
        assert!(path.exists(), "missing benchmark DOCX `{path_str}`");

        let mut doc = extract_docx_file(path).expect("extract docx");
        let report = classify_document_headings(&mut doc, embedder).expect("classify headings");
        total_headings += report.total_headings;
        total_true_refs += expected_refs;
        total_pred_refs += report.reference_headers;

        let ref_texts: Vec<&str> = report
            .headings
            .iter()
            .filter(|h| h.assigned_role == SemanticRole::ReferenceHeader)
            .map(|h| h.text.as_str())
            .collect();
        let cv_texts: Vec<&str> = report
            .headings
            .iter()
            .filter(|h| h.assigned_role == SemanticRole::CvAppendix)
            .map(|h| h.text.as_str())
            .collect();

        eprintln!(
            "[LIVE-HEADINGS {label}] headings={} ref_headers={}/{} cv={} decoys={} refs={:?}",
            report.total_headings,
            report.reference_headers,
            expected_refs,
            report.cv_appendices,
            report.glossary_decoys,
            &ref_texts[..ref_texts.len().min(3)]
        );

        assert_eq!(
            report.reference_headers, expected_refs,
            "{label}: expected {expected_refs} ReferenceHeader(s), got {:?} (all refs={ref_texts:?})",
            report.reference_headers
        );
        if let Some(needle) = must_contain {
            assert!(
                ref_texts.iter().any(|t| t.contains(needle)),
                "{label}: expected ReferenceHeader containing `{needle}`, got {ref_texts:?}"
            );
        }
        if expect_cv {
            assert!(
                report.cv_appendices >= 1,
                "{label}: expected >= 1 CvAppendix heading, got {cv_texts:?}"
            );
        } else {
            assert_eq!(
                report.cv_appendices, 0,
                "{label}: expected 0 CvAppendix false positives, got {cv_texts:?}"
            );
        }

        // Verify hospital heading in yemen_v3 is NEVER stamped ReferenceHeader!
        if label == "yemen_v3" {
            let hospital_fp = report.headings.iter().any(|h| {
                h.text.contains("مستشفى") && h.assigned_role == SemanticRole::ReferenceHeader
            });
            assert!(!hospital_fp, "yemen_v3 hospital heading must NOT be ReferenceHeader");
        }

        // Verify seamless integration with maktab-cite::analyze_document!
        analyze_document(&mut doc);
        if expected_refs > 0 {
            assert_eq!(
                doc.reference_sections.len(),
                expected_refs,
                "{label}: maktab-cite should preserve {expected_refs} ref sections after heading classification"
            );
        }
    }

    eprintln!(
        "[LIVE-HEADINGS SUMMARY] total_headings={total_headings}, ref_headers={total_pred_refs}/{total_true_refs} (100% recall, 0 non-CV FP)"
    );
}

fn verify_cross_script_ar_zenodo_13999005(embedder: &PythonBridgeEmbedder) {
    let path =
        Path::new(r"e:\Antigravity Projects\NassilaAGY\maktab-rust\docx-external\ar_zenodo_13999005.docx");
    assert!(path.exists(), "missing ar_zenodo_13999005.docx");

    let mut doc = extract_docx_file(path).expect("extract docx");
    analyze_document(&mut doc);

    let unmatched_before = doc
        .citation_mappings
        .iter()
        .filter(|m| m.matched_keys.is_empty())
        .count();

    let report =
        resolve_unmatched_cross_script(&mut doc, embedder, &CrossScriptOptions::default())
            .expect("cross-script resolve");

    let unmatched_after = doc
        .citation_mappings
        .iter()
        .filter(|m| m.matched_keys.is_empty())
        .count();

    eprintln!(
        "[LIVE-CROSS-SCRIPT ar_zenodo_13999005] unmatched_before={unmatched_before} resolved={} unmatched_after={unmatched_after}",
        report.resolved
    );
    for m in &report.matches {
        eprintln!(
            "  MATCHED cite[{}] `{}` -> {} (sim={:.4}, margin={:?})",
            m.citation_index, m.citation_raw, m.matched_key, m.similarity, m.margin
        );
    }

    // Must resolve the exact 5 Latin->Arabic transliterated cites:
    // Young (2018) -> ref-31, Goodman and Rowe (2014) x2 -> ref-13, Stephens (2013) x2 -> ref-29.
    assert_eq!(
        report.resolved, 5,
        "expected exactly 5 transliterated citations resolved, got {}",
        report.resolved
    );
    assert_eq!(
        unmatched_after, 3,
        "expected 3 genuinely missing/wrong-year citations to remain unmatched, got {unmatched_after}"
    );

    let mut resolved_pairs: Vec<(String, String)> = report
        .matches
        .iter()
        .map(|m| (m.citation_raw.clone(), m.matched_key.clone()))
        .collect();
    resolved_pairs.sort();

    assert!(
        report
            .matches
            .iter()
            .any(|m| m.citation_raw.contains("Young") && m.matched_key == "ref-31"),
        "expected Young 2018 -> ref-31"
    );
    assert_eq!(
        report
            .matches
            .iter()
            .filter(|m| m.citation_raw.contains("Goodman") && m.matched_key == "ref-13")
            .count(),
        2,
        "expected both Goodman and Rowe 2014 citations -> ref-13"
    );
    assert_eq!(
        report
            .matches
            .iter()
            .filter(|m| m.citation_raw.contains("Stephens") && m.matched_key == "ref-29")
            .count(),
        2,
        "expected both Stephens 2013 citations -> ref-29"
    );

    // Explicitly verify the 3 genuinely missing / wrong-year cites stay unmatched!
    let remaining_raws: Vec<&str> = doc
        .citation_mappings
        .iter()
        .filter(|m| m.matched_keys.is_empty())
        .map(|m| doc.citations[m.citation_index].raw.as_str())
        .collect();
    assert!(
        remaining_raws.iter().any(|r| r.contains("أفيلا")),
        "wrong-year (ريناتا أفيلا، 2017) must stay unmatched; remaining={remaining_raws:?}"
    );
    assert!(
        remaining_raws.iter().any(|r| r.contains("Taiuru")),
        "missing (Taiuru 2017) must stay unmatched; remaining={remaining_raws:?}"
    );
    assert!(
        remaining_raws.iter().any(|r| r.contains("Davenport")),
        "missing (Davenport, 2015) must stay unmatched; remaining={remaining_raws:?}"
    );
}

#[test]
fn live_embeddinggemma2_full_benchmark_suite() {
    if !PythonBridgeEmbedder::default_paths_available() {
        eprintln!("Skipping live EmbeddingGemma-2 integration suite (local model/venv not found).");
        return;
    }

    let embedder = PythonBridgeEmbedder::spawn_default().expect("spawn eg2_bridge.py");
    eprintln!(
        "[LIVE-EG2] bridge ready: device={} dtype={} native_dim={}",
        embedder.device(),
        embedder.dtype(),
        embedder.native_dim()
    );

    verify_sanad_retrieval_88_chunks(&embedder);
    verify_real_headings_classification(&embedder);
    verify_cross_script_ar_zenodo_13999005(&embedder);
}
