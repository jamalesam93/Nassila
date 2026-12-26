//! Multi-topology reference segmentation, hardened AR/EN citation extraction,
//! Arabic-aware CSL bibliography parsing, and citation-to-bibliography mapping (Phase 2B).

pub mod csl;
pub mod intext;
pub mod mapping;
pub mod normalize;
pub mod topology;

use maktab_ir::DocumentIr;
use thiserror::Error;

/// Errors raised during reference segmentation or citation analysis.
#[derive(Debug, Error)]
pub enum CiteError {
    #[error("citation analysis failed: {0}")]
    Analysis(String),
}

/// Runs the full Phase 2B citation analysis pipeline in place on a [`DocumentIr`]:
/// 1. Multi-topology reference segmentation (`topology::segment_document`):
///    - Extracts interleaved Markdown footnote definitions (`[^N]: ...`) into `doc.footnotes`
///      and marks their blocks as `BlockKind::FootnoteDef`.
///    - Detects monolithic and per-chapter heading-scoped reference sections while rejecting
///      decoys (`تسلسل المصادر`, glossaries, TOCs, mid-line `المصادر: ...` captions) and
///      strictly terminating before trailing CVs/appendices.
///    - Parses each bibliography entry with the Arabic-aware CSL parser (`csl::parse_csl_entry`).
///    - Assigns `doc.blocks[*].role` and `doc.topology`.
/// 2. Hardened AR/EN in-text citation extraction (`intext::extract_citations`) over body blocks
///    with year/date/law/list guards and document-level dominant citation-style gating.
/// 3. Normalized citation-to-bibliography/footnote/endnote resolution (`mapping::map_citations`).
pub fn analyze_document(doc: &mut DocumentIr) {
    topology::segment_document(doc);
    intext::extract_citations(doc);
    mapping::map_citations(doc);
}

/// Fallible wrapper around [`analyze_document`] preserved for CLI/pipeline compatibility.
pub fn analyze_citations(doc: &mut DocumentIr) -> Result<(), CiteError> {
    analyze_document(doc);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use maktab_ir::{
        BlockIr, BlockKind, CitationKind, DocumentTopology, HeadingMeta, HeadingSource, InlineSpan,
        InlineSpanKind, ListFormat, ListMeta, NoteIr, Provenance, SemanticRole, SourceFormat,
    };

    fn make_doc(blocks: Vec<BlockIr>) -> DocumentIr {
        let mut doc = DocumentIr::new(SourceFormat::Docx, "0".repeat(64));
        doc.blocks = blocks;
        doc.recompute_language_profile();
        doc
    }

    fn heading(id: usize, level: u8, text: &str) -> BlockIr {
        BlockIr {
            id,
            page: Some(1),
            kind: BlockKind::Heading(HeadingMeta {
                level,
                source: HeadingSource::Styled,
                style_id: Some(format!("Heading{level}")),
            }),
            role: SemanticRole::Unknown,
            text: text.to_owned(),
            spans: Vec::new(),
            bbox: None,
            provenance: Provenance::Ooxml,
            confidence: None,
            rtl: true,
        }
    }

    fn para(id: usize, text: &str) -> BlockIr {
        BlockIr {
            id,
            page: Some(1),
            kind: BlockKind::Paragraph,
            role: SemanticRole::Unknown,
            text: text.to_owned(),
            spans: Vec::new(),
            bbox: None,
            provenance: Provenance::Ooxml,
            confidence: None,
            rtl: true,
        }
    }

    fn list_item(id: usize, prefix: &str, format: ListFormat, text: &str) -> BlockIr {
        BlockIr {
            id,
            page: Some(1),
            kind: BlockKind::ListItem(ListMeta {
                num_id: "1".to_owned(),
                level: 0,
                format,
                prefix: prefix.to_owned(),
            }),
            role: SemanticRole::Unknown,
            text: text.to_owned(),
            spans: Vec::new(),
            bbox: None,
            provenance: Provenance::Ooxml,
            confidence: None,
            rtl: true,
        }
    }

    #[test]
    fn masadir_wal_maraji_heading_and_arabic_indics_map_cleanly() {
        let mut doc = make_doc(vec![
            heading(0, 1, "المقدمة"),
            para(1, "تناولت الدراسة تطور الاقتصاد اليمني [١] والأمن الغذائي [٢]."),
            para(2, "المصادر: تقرير التنمية البشرية العالمي (2020) — هذا تعليق جدول وليس قائمة مراجع."),
            heading(3, 1, "المصادر والمراجع"),
            para(4, "أولاً: المراجع العربية"),
            list_item(
                5,
                "1. ",
                ListFormat::Decimal,
                "1. الغيلي، عبدالمجيد (2021). اقتصاد اليمن. دار الفكر.",
            ),
            list_item(
                6,
                "2. ",
                ListFormat::Decimal,
                "2. أحمد، محمود بن علي (1445هـ). تاريخ التنمية. مكتبة المعرفة.",
            ),
        ]);

        analyze_document(&mut doc);

        assert_eq!(doc.topology, DocumentTopology::MonolithicRefs);
        assert_eq!(doc.reference_sections.len(), 1);
        assert_eq!(doc.reference_sections[0].header_text, "المصادر والمراجع");
        // Arabic subheading `أولاً: المراجع العربية` must NOT shift positional numbering or count as a bib entry.
        assert_eq!(doc.reference_sections[0].entries.len(), 2);
        assert_eq!(doc.blocks[4].role, SemanticRole::ReferenceHeader);
        assert_eq!(doc.blocks[2].role, SemanticRole::Body);

        assert_eq!(doc.citations.len(), 2);
        assert_eq!(doc.citations[0].raw, "[١]");
        assert_eq!(doc.citations[0].numbers, vec![1]);
        assert_eq!(
            &doc.blocks[1].text[doc.citations[0].start..doc.citations[0].end],
            "[١]"
        );
        assert_eq!(doc.citations[1].raw, "[٢]");
        assert_eq!(doc.citations[1].numbers, vec![2]);

        assert_eq!(doc.citation_mappings.len(), 2);
        assert_eq!(doc.citation_mappings[0].matched_keys, vec!["ref-1"]);
        assert_eq!(doc.citation_mappings[1].matched_keys, vec!["ref-2"]);
        assert!(doc.citation_mappings.iter().all(|m| m.warning.is_none()));
    }

    #[test]
    fn trailing_cv_appendix_stops_ref_section_and_preserves_ref_74() {
        let mut blocks = vec![
            heading(0, 1, "الفصل الأول"),
            para(1, "تشير الدراسات الحديثة [1] و[73] و[74] خلال الفترة (2026–2031) إلى تحولات هيكلية."),
            heading(2, 1, "قائمة المراجع والمصادر (Academic Bibliography)"),
            para(3, "منهجية التوثيق العلمي: تم إعداد هذه القائمة وفق نظام فانكوفر."),
        ];
        for n in 1..=74 {
            blocks.push(para(
                3 + n,
                &format!("[{n}] Author{n} AB. Paper title number {n}. Journal of Studies. 2020;10(2):1-15."),
            ));
        }
        let cv_start_id = blocks.len();
        blocks.push(heading(cv_start_id, 1, "ملحق السيرة الذاتية الأكاديمية (Condition 1)"));
        blocks.push(heading(cv_start_id + 1, 1, "السيرة الذاتية الأكاديمية والمهنية"));
        blocks.push(para(cv_start_id + 2, "منشورات الباحث (2022) [99] يجب ألا تُحسب كاستشهاد متن."));

        let mut doc = make_doc(blocks);
        analyze_document(&mut doc);

        assert_eq!(doc.topology, DocumentTopology::MonolithicRefs);
        assert_eq!(doc.reference_sections.len(), 1);
        assert_eq!(doc.reference_sections[0].entries.len(), 74);
        assert_eq!(doc.reference_sections[0].entries[73].key, "ref-74");
        assert!(doc.reference_sections[0].entries[73].raw.contains("Author74"));

        // Methodology preamble skipped from entries and CV appendix excluded from body citations!
        assert_eq!(doc.blocks[3].role, SemanticRole::ReferenceHeader);
        assert_eq!(doc.blocks[cv_start_id].role, SemanticRole::CvAppendix);
        assert_eq!(doc.blocks[cv_start_id + 2].role, SemanticRole::CvAppendix);

        // Year range (2026–2031) rejected; [99] inside CV ignored; [1], [73], [74] all matched!
        assert_eq!(doc.citations.len(), 3);
        assert_eq!(doc.citation_mappings[0].matched_keys, vec!["ref-1"]);
        assert_eq!(doc.citation_mappings[1].matched_keys, vec!["ref-73"]);
        assert_eq!(doc.citation_mappings[2].matched_keys, vec!["ref-74"]);
    }

    #[test]
    fn wp_and_closing_note_terminate_basic_references() {
        let mut doc = make_doc(vec![
            heading(0, 1, "المقدمة"),
            para(1, "يرتكز الإطار على معايير دولية [1] و[7]."),
            heading(2, 1, "المراجع الأساسية"),
            para(3, "1. ISO 22320. Security and resilience. 2018."),
            para(4, "7. FEMA. Integrated Public Alert and Warning System (IPAWS). 2022."),
            para(5, "WP1: System Requirements — تحويل المفهوم إلى متطلبات."),
            para(6, "WP6: Pilot Protocol — بروتوكول تجربة محدودة [99]."),
            para(7, "ملاحظة ختامية: هذه الورقة تقترح إطاراً بحثياً."),
        ]);

        analyze_document(&mut doc);

        assert_eq!(doc.topology, DocumentTopology::MonolithicRefs);
        assert_eq!(doc.reference_sections.len(), 1);
        assert_eq!(doc.reference_sections[0].entries.len(), 2);
        assert_eq!(doc.blocks[5].role, SemanticRole::CvAppendix);
        assert_eq!(doc.blocks[6].role, SemanticRole::CvAppendix);
        assert_eq!(doc.blocks[7].role, SemanticRole::CvAppendix);
        assert_eq!(doc.citations.len(), 2);
        assert_eq!(doc.citation_mappings[0].matched_keys, vec!["ref-1"]);
        assert_eq!(doc.citation_mappings[1].matched_keys, vec!["ref-7"]);
    }

    #[test]
    fn nineteen_per_chapter_reference_sections_and_chapter_scoped_resolution() {
        let mut blocks = Vec::new();
        let mut next_id = 0;

        for ch in 1..=19 {
            blocks.push(heading(next_id, 1, &format!("Chapter {ch}: Analysis")));
            next_id += 1;
            blocks.push(para(
                next_id,
                &format!(
                    "Historical trends during (1962–1990) and (1918–1962) show shift (Smith{ch}, 2020) and [1]."
                ),
            ));
            next_id += 1;
            blocks.push(heading(next_id, 2, &format!("References — Chapter {ch}")));
            next_id += 1;
            blocks.push(para(
                next_id,
                &format!("[1] Smith{ch}, John (2020). Yemen Chapter {ch} Report. Sanaa Press."),
            ));
            next_id += 1;
            blocks.push(para(
                next_id,
                &format!("[2] Jones{ch}, Alice (2021). Regional Dynamics {ch}. Oxford University Press."),
            ));
            next_id += 1;
        }

        let mut doc = make_doc(blocks);
        analyze_document(&mut doc);

        assert_eq!(doc.topology, DocumentTopology::PerChapterRefs);
        assert_eq!(doc.reference_sections.len(), 19);
        assert_eq!(
            doc.reference_sections[0].chapter_hint.as_deref(),
            Some("Chapter 1")
        );
        assert_eq!(
            doc.reference_sections[18].chapter_hint.as_deref(),
            Some("Chapter 19")
        );

        // Zero bogus year-range cites; 19 author-year + 19 numeric = 38 cites, all chapter-scoped!
        assert_eq!(doc.citations.len(), 38);
        for (i, mapping) in doc.citation_mappings.iter().enumerate() {
            let ch = (i / 2) + 1;
            assert_eq!(
                mapping.matched_keys,
                vec![format!("ch{ch}-ref-1")],
                "citation {i} in chapter {ch} must resolve to its own chapter"
            );
        }
    }

    #[test]
    fn interleaved_markdown_footnotes_and_month_law_guards() {
        let mut blocks = vec![
            heading(0, 1, "التحليل الاقتصادي والسياسي"),
            para(1, "تسلسل المصادر (Source Hierarchy)"),
            para(
                2,
                "شهدت مصر تحولات خلال (1981–2011) وفي (يونيو 2010) و(March 2011) بموجب (القانون رقم 162 لسنة 1958) و(دستور 2012) وبيانات (2005، 2007) كما ورد في[^1] و[^2] و[^3,4] و[^5].",
            ),
        ];
        for n in 1..=6 {
            blocks.push(para(
                2 + n,
                &format!("[^{n}]: البنك المركزي المصري، التقرير السنوي رقم {n}، القاهرة، 2022."),
            ));
        }

        let mut doc = make_doc(blocks);
        analyze_document(&mut doc);

        assert_eq!(doc.topology, DocumentTopology::InterleavedMdFootnotes);
        assert_eq!(doc.reference_sections.len(), 0);
        assert_eq!(doc.footnotes.len(), 6);
        assert_eq!(doc.blocks[1].role, SemanticRole::GlossaryDecoy);
        assert!(matches!(
            doc.blocks[3].kind,
            BlockKind::FootnoteDef { ref id } if id == "1"
        ));

        // Only [^1], [^2], [^3,4], [^5] should be extracted — zero false positives on months/laws/years!
        assert_eq!(doc.citations.len(), 4);
        assert!(
            doc.citations
                .iter()
                .all(|c| c.kind == CitationKind::MarkdownFootnote)
        );
        assert_eq!(doc.citation_mappings[0].matched_keys, vec!["fn-1"]);
        assert_eq!(doc.citation_mappings[1].matched_keys, vec!["fn-2"]);
        assert_eq!(doc.citation_mappings[2].matched_keys, vec!["fn-3", "fn-4"]);
        assert_eq!(doc.citation_mappings[3].matched_keys, vec!["fn-5"]);
    }

    #[test]
    fn dominant_style_gate_suppresses_sample_count_parens_when_superscripts_dominate() {
        let mut doc = make_doc(vec![
            para(
                0,
                "بلغت عينة الدراسة (120) طالباً و(40) معلماً، كما بينت الدراسات<sup>1</sup> و<sup>2</sup> و<sup>3</sup> نتائج متسقة.",
            ),
            para(1, "قائمة المراجع:"),
            list_item(2, "1. ", ListFormat::Decimal, "1. المرجع الأول (1998م). دار النشر."),
            list_item(3, "2. ", ListFormat::Decimal, "2. المرجع الثاني (2000م). دار الفكر."),
            list_item(4, "3. ", ListFormat::Decimal, "3. المرجع الثالث (2005). دار المعرفة."),
        ]);

        analyze_document(&mut doc);

        assert_eq!(doc.topology, DocumentTopology::MonolithicRefs);
        assert_eq!(doc.reference_sections.len(), 1);
        assert_eq!(doc.reference_sections[0].entries.len(), 3);

        // (120) and (40) suppressed because <sup> dominates (>= 3 hits)!
        assert_eq!(doc.citations.len(), 3);
        assert!(
            doc.citations
                .iter()
                .all(|c| c.kind == CitationKind::NumericSuperscript)
        );
        assert_eq!(doc.citation_mappings[0].matched_keys, vec!["ref-1"]);
        assert_eq!(doc.citation_mappings[1].matched_keys, vec!["ref-2"]);
        assert_eq!(doc.citation_mappings[2].matched_keys, vec!["ref-3"]);
    }

    #[test]
    fn numeric_parens_preserved_when_dominant_style_is_vancouver_paren() {
        let mut doc = make_doc(vec![
            para(
                0,
                "توضح الملاحظة ما يلي: (1) النقطة الأولى. وقد أكدت الدراسات ذلك (1) و(2) و(1-2).",
            ),
            heading(1, 1, "References"),
            para(2, "1. Alpha A. Study one. 2020."),
            para(3, "2. Beta B. Study two. 2021."),
        ]);

        analyze_document(&mut doc);

        // Enumerated `: (1)` rejected; the three real Vancouver parens `(1)`, `(2)`, `(1-2)` kept!
        assert_eq!(doc.citations.len(), 3);
        assert!(
            doc.citations
                .iter()
                .all(|c| c.kind == CitationKind::NumericParen)
        );
        assert_eq!(doc.citation_mappings[0].matched_keys, vec!["ref-1"]);
        assert_eq!(doc.citation_mappings[1].matched_keys, vec!["ref-2"]);
        assert_eq!(
            doc.citation_mappings[2].matched_keys,
            vec!["ref-1", "ref-2"]
        );
    }

    #[test]
    fn arabic_author_year_hijri_al_alef_multicite_and_prefix_stripping() {
        let mut doc = make_doc(vec![
            para(
                0,
                "يرى (الغيلي 2021: 45) و(أحمد، 1445هـ) و(الغزي، 2020) ما تؤكده أبحاث (Elwood, 2010; Young, 2018) و(مثل Leszczynski, 2013) و(مثل Goodman and Rowe, 2014) و(Salemink et al., 2017).",
            ),
            heading(1, 1, "المراجع والمصادر"),
            para(2, "الغيلي، عبدالمجيد (2021). اقتصاد اليمن. دار الفكر."),
            para(3, "احمد، محمود بن علي (1445هـ). أصول البحث التاريخي. مكتبة التراث."),
            para(4, "غزي، سامي (2020). التحول الرقمي العربي. مجلة الدراسات، مج(12)، ع(3)، ص 10-30."),
            para(5, "Elwood S (2010). Geographic information science. Progress in Human Geography. 34(3): 349-357."),
            para(6, "Young, J. C. (2018). Politics of knowledge. Routledge."),
            para(7, "Leszczynski A (2013). Situating the geoweb in political economy. Progress in Human Geography."),
            para(8, "Goodman, S., and Rowe, L. (2014). Talking about prejudice. Discourse & Society."),
            para(9, "Salemink, K., Strijker, D., & Bosworth, G. (2017). Rural development in the digital age. Journal of Rural Studies. 54: 360-371."),
        ]);

        analyze_document(&mut doc);

        assert_eq!(doc.citations.len(), 8);

        // Verify no-comma + colon locator
        assert_eq!(doc.citations[0].authors, vec!["الغيلي"]);
        assert_eq!(doc.citations[0].year, Some(2021));
        assert_eq!(doc.citations[0].locator.as_deref(), Some("45"));

        // Verify Hijri year
        assert_eq!(doc.citations[1].authors, vec!["أحمد"]);
        assert_eq!(doc.citations[1].year, Some(1445));
        assert!(doc.citations[1].is_hijri);

        // Verify multi-cite `;` split into Elwood 2010 and Young 2018
        assert_eq!(doc.citations[3].authors, vec!["Elwood"]);
        assert_eq!(doc.citations[3].year, Some(2010));
        assert_eq!(doc.citations[4].authors, vec!["Young"]);
        assert_eq!(doc.citations[4].year, Some(2018));

        // Verify prefix stripping `مثل`
        assert_eq!(doc.citations[5].authors, vec!["Leszczynski"]);
        assert_eq!(doc.citations[6].authors, vec!["Goodman", "Rowe"]);

        // Verify `et al.` stripped cleanly
        assert_eq!(doc.citations[7].authors, vec!["Salemink"]);

        // Verify ALL 8 mapped unambiguously (including Alef `أحمد`->`احمد` and `الـ` `الغزي`->`غزي`)!
        let expected = [
            "ref-1", "ref-2", "ref-3", "ref-4", "ref-5", "ref-6", "ref-7", "ref-8",
        ];
        for (i, exp_key) in expected.iter().enumerate() {
            assert_eq!(
                doc.citation_mappings[i].matched_keys,
                vec![*exp_key],
                "citation {i} ({}) failed to map to {exp_key}",
                doc.citations[i].raw
            );
            assert!(doc.citation_mappings[i].warning.is_none());
        }
    }

    #[test]
    fn arabic_csl_comma_splitting_hijri_gregorian_and_metadata() {
        let csl1 = csl::parse_csl_entry(
            "1. الغيلي، عبدالمجيد (2021). اقتصاد اليمن الحديث. دار الفكر. https://example.org/book",
        );
        assert_eq!(csl1.entry_type, "book");
        assert_eq!(csl1.authors.len(), 1);
        assert_eq!(csl1.authors[0].family.as_deref(), Some("الغيلي"));
        assert_eq!(csl1.authors[0].given.as_deref(), Some("عبدالمجيد"));
        assert_eq!(csl1.year.as_deref(), Some("2021"));
        assert!(!csl1.is_hijri);
        assert_eq!(csl1.title.as_deref(), Some("اقتصاد اليمن الحديث"));
        assert_eq!(csl1.publisher.as_deref(), Some("دار الفكر"));
        assert_eq!(csl1.url.as_deref(), Some("https://example.org/book"));

        let csl2 = csl::parse_csl_entry(
            "احمد، محمود بن علي (1445هـ). أصول التوثيق. مكتبة المعرفة.",
        );
        assert_eq!(csl2.authors[0].family.as_deref(), Some("احمد"));
        assert_eq!(csl2.authors[0].given.as_deref(), Some("محمود بن علي"));
        assert_eq!(csl2.year.as_deref(), Some("1445"));
        assert!(csl2.is_hijri);
        assert_eq!(csl2.publisher.as_deref(), Some("مكتبة المعرفة"));
        assert_eq!(csl2.entry_type, "book");

        let csl3 = csl::parse_csl_entry(
            "25. تتيسر الدوبك وزملاؤه (1998م). أسس الإدارة التربوية. مجلة التربية، مج(14)، ع(2)، ص 45-68. doi:10.1234/edu.1998.02",
        );
        assert_eq!(csl3.year.as_deref(), Some("1998"));
        assert!(!csl3.is_hijri);
        assert_eq!(csl3.volume.as_deref(), Some("14"));
        assert_eq!(csl3.issue.as_deref(), Some("2"));
        assert_eq!(csl3.pages.as_deref(), Some("45-68"));
        assert_eq!(csl3.doi.as_deref(), Some("10.1234/edu.1998.02"));
        assert_eq!(csl3.entry_type, "article-journal");

        let csl4 = csl::parse_csl_entry(
            "مركز الدراسات الاستراتيجية (2023). تقرير التنمية المستدامة. مؤسسة الأبحاث.",
        );
        assert_eq!(
            csl4.authors[0].literal.as_deref(),
            Some("مركز الدراسات الاستراتيجية")
        );
        assert_eq!(csl4.entry_type, "report");
    }

    #[test]
    fn native_word_footnotes_and_prelabeled_ref_header_hint() {
        let body_text = "النص القانوني يوثق المعاهدة<sup>1</sup> ويشير إلى مصدر ثان<sup>2</sup>.".to_owned();
        let s1 = body_text.find("<sup>1</sup>").unwrap();
        let e1 = s1 + "<sup>1</sup>".len();
        let s2 = body_text.find("<sup>2</sup>").unwrap();
        let e2 = s2 + "<sup>2</sup>".len();

        let mut p0 = para(0, &body_text);
        p0.spans = vec![
            InlineSpan::from_byte_range(&body_text, s1, e1, InlineSpanKind::FootnoteRef { id: "1".to_owned() }),
            InlineSpan::from_byte_range(&body_text, s2, e2, InlineSpanKind::FootnoteRef { id: "2".to_owned() }),
        ];

        // Pre-labeled SemanticRole::ReferenceHeader hint (e.g. from EmbeddingGemma-2) on an unseen title
        let mut custom_hdr = heading(1, 1, "البيبليوغرافيا المختارة");
        custom_hdr.role = SemanticRole::ReferenceHeader;

        let mut doc = make_doc(vec![
            p0,
            custom_hdr,
            para(2, "المواقع الالكترونية:"),
            list_item(3, "- ", ListFormat::Bullet, "- التحالف الإسلامي (2024). برامج التأهيل."),
        ]);
        doc.footnotes = vec![
            NoteIr {
                id: "1".to_owned(),
                text: "اتفاقية التعاون القضائي لسنة 1999.".to_owned(),
                spans: Vec::new(),
            },
            NoteIr {
                id: "2".to_owned(),
                text: "المرسوم الرئاسي رقم 06-93.".to_owned(),
                spans: Vec::new(),
            },
        ];

        analyze_document(&mut doc);

        assert_eq!(doc.topology, DocumentTopology::MonolithicRefs);
        assert_eq!(doc.reference_sections.len(), 1);
        assert_eq!(doc.reference_sections[0].header_text, "البيبليوغرافيا المختارة");
        // `المواقع الالكترونية:` subheading skipped from entries
        assert_eq!(doc.reference_sections[0].entries.len(), 1);
        assert_eq!(doc.blocks[2].role, SemanticRole::ReferenceHeader);

        // Word footnotes must not be double-counted by the `<sup>` regex pass!
        assert_eq!(doc.citations.len(), 2);
        assert_eq!(doc.citations[0].kind, CitationKind::WordFootnote);
        assert_eq!(doc.citations[1].kind, CitationKind::WordFootnote);
        assert_eq!(doc.citation_mappings[0].matched_keys, vec!["fn-1"]);
        assert_eq!(doc.citation_mappings[1].matched_keys, vec!["fn-2"]);
    }

    #[test]
    fn word_footnotes_only_topology_and_dedupe_aliasing() {
        // 1. WordFootnotes-only topology (no bibliography heading)
        let text = "معلومة موثقة بالحاشية<sup>1</sup>.".to_owned();
        let s1 = text.find("<sup>1</sup>").unwrap();
        let e1 = s1 + "<sup>1</sup>".len();
        let mut p = para(0, &text);
        p.spans.push(InlineSpan::from_byte_range(
            &text,
            s1,
            e1,
            InlineSpanKind::FootnoteRef { id: "1".to_owned() },
        ));
        let mut fn_doc = make_doc(vec![p]);
        fn_doc.footnotes.push(NoteIr {
            id: "1".to_owned(),
            text: "حاشية أصلية في وورد.".to_owned(),
            spans: Vec::new(),
        });
        analyze_document(&mut fn_doc);
        assert_eq!(fn_doc.topology, DocumentTopology::WordFootnotes);
        assert_eq!(fn_doc.citation_mappings[0].matched_keys, vec!["fn-1"]);

        // 2. Duplicate bibliography entries alias cleanly to canonical key without ambiguity
        let mut dup_doc = make_doc(vec![
            para(0, "ذكر ذلك (الغيلي، 2021)."),
            heading(1, 1, "المراجع"),
            para(2, "1. الغيلي، عبدالمجيد (2021). اقتصاد اليمن الحديث. دار الفكر."),
            para(3, "2. الغيلي، عبدالمجيد (2021). اقتصاد اليمن الحديث. دار الفكر."),
        ]);
        analyze_document(&mut dup_doc);
        assert_eq!(dup_doc.citation_mappings.len(), 1);
        assert_eq!(dup_doc.citation_mappings[0].matched_keys, vec!["ref-1"]);
        assert!(dup_doc.citation_mappings[0].ambiguous_candidates.is_empty());
        assert!(dup_doc.citation_mappings[0].warning.is_none());
    }

    #[test]
    fn accidental_heading_bib_entry_url_continuation_and_idempotency() {
        let mut doc = make_doc(vec![
            para(0, "يستعرض النص الاستعمار الرقمي (كويت، 2021) وتقرير (الأمم المتحدة، 2024) و(القبلان، 2017) و(Gates, 2012)."),
            para(1, "المراجع والمصادر:"),
            list_item(
                2,
                "13. ",
                ListFormat::Decimal,
                "13. القبلان، كمال محمد محمود، و القضاة، محمد حسين محمد (2017). التعاون الدولي. دار الثقافة.",
            ),
            // Accidentally styled as Heading 1 in Word (like ar_zenodo_13999005 block 222)
            heading(
                3,
                1,
                "14. مقابلة: خبير الذكاء الاصطناعي يحذر من الاستعمار الرقمي في إفريقيا (2024). أخبار الأمم المتحدة.",
            ),
            list_item(
                4,
                "15. ",
                ListFormat::Decimal,
                "15. كويت، م. (2021). الاستعمار الرقمي: تطور الإمبراطورية الأمريكية. تم الاسترجاع من:",
            ),
            para(5, "https://longreads.tni.org/ar/digital-colonialism"),
            list_item(
                6,
                "16. ",
                ListFormat::Decimal,
                "16. Gates S, Hegre H, Nygard HM, Strand H. Development consequences of armed conflict. World Development. 2012;40(9):1713-1722.",
            ),
        ]);

        analyze_document(&mut doc);

        assert_eq!(doc.reference_sections.len(), 1);
        // All 4 entries preserved (heading #14 did NOT cut off #15-#16, and bare URL merged into #15)
        assert_eq!(doc.reference_sections[0].entries.len(), 4);
        let e13 = doc.reference_sections[0].entries[0].csl.as_ref().unwrap();
        assert_eq!(e13.authors.len(), 2);
        assert_eq!(e13.authors[0].family.as_deref(), Some("القبلان"));
        assert_eq!(e13.authors[1].family.as_deref(), Some("القضاة"));

        let e15 = &doc.reference_sections[0].entries[2];
        assert!(e15.raw.contains("https://longreads.tni.org/ar/digital-colonialism"));
        assert_eq!(
            e15.csl.as_ref().unwrap().url.as_deref(),
            Some("https://longreads.tni.org/ar/digital-colonialism")
        );

        let e16 = doc.reference_sections[0].entries[3].csl.as_ref().unwrap();
        assert_eq!(e16.authors.len(), 4);
        assert_eq!(e16.authors[0].family.as_deref(), Some("Gates"));
        assert_eq!(e16.authors[0].given.as_deref(), Some("S"));
        assert_eq!(e16.volume.as_deref(), Some("40"));
        assert_eq!(e16.issue.as_deref(), Some("9"));
        assert_eq!(e16.pages.as_deref(), Some("1713-1722"));

        // Verify all 4 citations map cleanly and DocumentIr serializes to JSON cleanly
        assert_eq!(doc.citation_mappings.len(), 4);
        assert!(doc.citation_mappings.iter().all(|m| m.matched_keys.len() == 1));
        let json1 = serde_json::to_string(&doc).unwrap();

        // Idempotency check
        analyze_document(&mut doc);
        let json2 = serde_json::to_string(&doc).unwrap();
        assert_eq!(json1, json2);
    }

    #[test]
    fn arabic_semicolon_multicite_hijri_month_guard_ranges_and_endnotes() {
        let body = "بدأت الدراسة في (رمضان 1445هـ) واستندت إلى (الغيلي، 2021؛ الغزي، 2020) وإلى [1-3] و[۱، ۴] وحاشية ختامية<sup>1</sup>.".to_owned();
        let en_start = body.find("<sup>1</sup>").unwrap();
        let en_end = en_start + "<sup>1</sup>".len();
        let mut p0 = para(0, &body);
        p0.spans.push(InlineSpan::from_byte_range(
            &body,
            en_start,
            en_end,
            InlineSpanKind::EndnoteRef { id: "1".to_owned() },
        ));

        let mut doc = make_doc(vec![
            heading(0, 1, "جدول المحتويات"),
            para(1, "ملحق السيرة الذاتية ........... 99"),
            heading(2, 1, "المقدمة"),
            BlockIr { id: 3, ..p0 },
            heading(4, 1, "ثبت المصادر"),
            para(5, "[1] الغيلي، عبدالمجيد (2021). اقتصاد اليمن. دار الفكر."),
            para(6, "[2] غزي، سامي (2020). التحول الرقمي. دار الشروق."),
            para(7, "[3] سميث، جون (2019). منهجية البحث. دار المعرفة."),
            para(8, "[4] علي، حسن (2022). دراسات حديثة. مكتبة النهضة."),
        ]);
        doc.endnotes.push(NoteIr {
            id: "1".to_owned(),
            text: "تعليق ختامي إضافي.".to_owned(),
            spans: Vec::new(),
        });

        analyze_document(&mut doc);

        // TOC line mentioning `ملحق السيرة الذاتية` must stay Toc and NOT trigger CvAppendix!
        assert_eq!(doc.blocks[0].role, SemanticRole::Toc);
        assert_eq!(doc.blocks[1].role, SemanticRole::Toc);
        assert_eq!(doc.blocks[3].role, SemanticRole::Body);
        assert_eq!(doc.reference_sections.len(), 1);
        assert_eq!(doc.reference_sections[0].entries.len(), 4);

        // `(رمضان 1445هـ)` rejected; 2 author-year from Arabic `؛` + `[1-3]` + `[۱، ۴]` + Endnote `1` = 5 cites!
        assert_eq!(doc.citations.len(), 5);
        assert_eq!(doc.citations[0].authors, vec!["الغيلي"]);
        assert_eq!(doc.citations[1].authors, vec!["الغزي"]);
        assert_eq!(doc.citations[2].numbers, vec![1, 2, 3]);
        assert_eq!(doc.citations[3].numbers, vec![1, 4]);
        assert_eq!(doc.citations[4].kind, CitationKind::Endnote);

        assert_eq!(doc.citation_mappings[0].matched_keys, vec!["ref-1"]);
        assert_eq!(doc.citation_mappings[1].matched_keys, vec!["ref-2"]);
        assert_eq!(
            doc.citation_mappings[2].matched_keys,
            vec!["ref-1", "ref-2", "ref-3"]
        );
        assert_eq!(doc.citation_mappings[3].matched_keys, vec!["ref-1", "ref-4"]);
        assert_eq!(doc.citation_mappings[4].matched_keys, vec!["en-1"]);
    }

    #[test]
    fn csl_fixes_honorific_particles_arabic_vancouver_institutions_and_doi_articles() {
        // 1 & 3: Honorific guard (`Dreischulte` untouched) + Latin Vancouver particle surnames (`van den Bemt`)
        let csl_van = csl::parse_csl_entry(
            "2. Dreischulte T, van den Bemt B, Steurbaut S. European Society of Clinical Pharmacy definition. Int J Clin Pharm. 2022;44:837-842.",
        );
        assert_eq!(csl_van.authors.len(), 3);
        assert_eq!(csl_van.authors[0].family.as_deref(), Some("Dreischulte"));
        assert_eq!(csl_van.authors[0].given.as_deref(), Some("T"));
        assert_eq!(csl_van.authors[1].family.as_deref(), Some("van den Bemt"));
        assert_eq!(csl_van.authors[1].given.as_deref(), Some("B"));
        assert_eq!(csl_van.authors[2].family.as_deref(), Some("Steurbaut"));
        assert_eq!(csl_van.authors[2].given.as_deref(), Some("S"));
        assert_eq!(csl_van.entry_type, "article-journal");

        // Ensure real honorifics `Dr. ` / `Dr ` / `Prof. ` are still stripped
        let dr_auth = csl::parse_authors("Dr. John Smith");
        assert_eq!(dr_auth.len(), 1);
        assert_eq!(dr_auth[0].family.as_deref(), Some("Smith"));
        assert_eq!(dr_auth[0].given.as_deref(), Some("John"));

        // 2: Arabic Vancouver initials (`الشرجبي ع م.`, `أبو بكر ح ش ع.`, `باحشوان ف.`)
        let ar1 = csl::parse_csl_entry("18. الشرجبي ع م. التحولات الاقتصادية في اليمن. صنعاء: 2020.");
        assert_eq!(ar1.authors.len(), 1);
        assert_eq!(ar1.authors[0].family.as_deref(), Some("الشرجبي"));
        assert_eq!(ar1.authors[0].given.as_deref(), Some("ع م"));

        let ar2 = csl::parse_csl_entry("36. أبو بكر ح ش ع. التنمية المستدامة في حضرموت. عدن: 2021.");
        assert_eq!(ar2.authors.len(), 1);
        assert_eq!(ar2.authors[0].family.as_deref(), Some("أبو بكر"));
        assert_eq!(ar2.authors[0].given.as_deref(), Some("ح ش ع"));

        let ar3 = csl::parse_csl_entry("37. باحشوان ف. البنية التحتية والتعليم. المكلا: 2022.");
        assert_eq!(ar3.authors.len(), 1);
        assert_eq!(ar3.authors[0].family.as_deref(), Some("باحشوان"));
        assert_eq!(ar3.authors[0].given.as_deref(), Some("ف"));

        // 4a: Arabic institutional authors with `ال`/`لل` prefixes & `الجمعية`
        let inst1 = csl::parse_csl_entry(
            "48. البرنامج السعودي لتنمية وإعمار اليمن. التقرير السنوي للمشاريع التنموية. الرياض: 2023.",
        );
        assert_eq!(
            inst1.authors[0].literal.as_deref(),
            Some("البرنامج السعودي لتنمية وإعمار اليمن")
        );
        assert!(inst1.authors[0].family.is_none());

        let inst2 = csl::parse_csl_entry(
            "58. الجمعية العامة للأمم المتحدة. قرار التنمية المستدامة 2030. نيويورك: 2015.",
        );
        assert_eq!(
            inst2.authors[0].literal.as_deref(),
            Some("الجمعية العامة للأمم المتحدة")
        );
        assert!(inst2.authors[0].family.is_none());

        // 4b: DOI electronic journal article (`2026;11:105662. https://doi.org/...`) -> `article-journal`
        let doi_art = csl::parse_csl_entry(
            "2. Phu Tran NT, Nguyen TH. Renal outcomes in clinical practice. Kidney Int Rep 2026;11:105662. https://doi.org/10.1016/j.ekir.2026.105662.",
        );
        assert_eq!(doi_art.authors.len(), 2);
        assert_eq!(doi_art.authors[0].family.as_deref(), Some("Phu Tran"));
        assert_eq!(doi_art.authors[0].given.as_deref(), Some("NT"));
        assert_eq!(doi_art.volume.as_deref(), Some("11"));
        assert_eq!(doi_art.pages.as_deref(), Some("105662"));
        assert_eq!(doi_art.doi.as_deref(), Some("10.1016/j.ekir.2026.105662"));
        assert_eq!(doi_art.entry_type, "article-journal");
    }

    #[test]
    fn bug1_toc_and_early_outline_do_not_swallow_body_prose() {
        // Case A: TOC / research outline (`هيكل البحث`) + leader-dot TOC entry + real `أهم المراجع` at tail.
        let mut blocks = vec![
            heading(0, 1, "مقدمة"),
            para(1, "تمهيد الدراسة."),
            heading(2, 2, "هيكل البحث"),
            para(3, "المحور الأول: نبذة عن الأدب"),
            para(4, "الخاتمة"),
            para(5, "المصادر والمراجع"),
            heading(6, 2, "المحور الأول: نبذة عن الأدب"),
            para(7, "المصادر والمراجع ........... 45"),
            para(8, "المراجع\t46"),
            para(9, "تناول البحث الأدب المقارن وأهميته الثقافية (الزوزني، 1995)."),
            para(10, "أهم المراجع"),
            list_item(
                11,
                "1- ",
                ListFormat::Decimal,
                "1- الزوزني، شرح المعلقات العشرة، مكتبة الحياة، 1995م.",
            ),
            list_item(
                12,
                "2- ",
                ListFormat::Decimal,
                "2- العمدة في محاسن الشعر وآدابه، بن رشيق، دار الجيل، 1401هـ.",
            ),
        ];
        let mut doc = make_doc(blocks.clone());
        analyze_document(&mut doc);

        assert_eq!(doc.topology, DocumentTopology::MonolithicRefs);
        assert_eq!(doc.reference_sections.len(), 1);
        assert_eq!(doc.reference_sections[0].header_text, "أهم المراجع");
        assert_eq!(doc.reference_sections[0].entries.len(), 2);
        assert_eq!(doc.blocks[5].role, SemanticRole::Toc);
        assert_eq!(doc.blocks[9].role, SemanticRole::Body);
        assert_eq!(doc.citations.len(), 1);
        assert_eq!(doc.citation_mappings[0].matched_keys, vec!["ref-1"]);

        // Case B: Unheaded early `المصادر والمراجع` in first 35% of a 24-block doc followed by body prose.
        blocks.clear();
        blocks.push(heading(0, 1, "المقدمة"));
        blocks.push(para(1, "نظرة عامة حول الدراسة وأهدافها."));
        blocks.push(para(2, "المصادر والمراجع")); // 2/24 = 8.3% (< 35%) followed by body prose
        blocks.push(heading(3, 2, "الفصل الأول: الإطار النظري"));
        for idx in 4..20 {
            blocks.push(para(
                idx,
                "فقرة تحليلية مطولة تتناول الجوانب المنهجية واللغوية دون أن تكون مرجعاً ببليوغرافياً على الإطلاق.",
            ));
        }
        blocks.push(heading(20, 2, "الخاتمة والتوصيات"));
        blocks.push(para(21, "وأكدت النتائج ما ورد لدى (الغيلي، 2021)."));
        blocks.push(para(22, "المراجع"));
        blocks.push(para(23, "1. الغيلي، عبدالمجيد (2021). اقتصاد اليمن. دار الفكر."));

        let mut doc2 = make_doc(blocks);
        analyze_document(&mut doc2);

        assert_eq!(doc2.topology, DocumentTopology::MonolithicRefs);
        assert_eq!(doc2.reference_sections.len(), 1);
        assert_eq!(doc2.reference_sections[0].header_block_id, Some(22));
        assert_eq!(doc2.reference_sections[0].entries.len(), 1);
        assert_eq!(doc2.blocks[21].role, SemanticRole::Body);
        assert_eq!(doc2.citations.len(), 1);
        assert_eq!(doc2.citation_mappings[0].matched_keys, vec!["ref-1"]);
    }

    #[test]
    fn bug2_decorative_symbol_ornaments_on_reference_headings() {
        for hdr in [
            "✦ المراجع:",
            "✦ المراجع",
            "❖ قائمة المراجع ❖",
            "◆ المصادر والمراجع ◆",
            "🔹 References 🔹",
        ] {
            let mut doc = make_doc(vec![
                para(0, "أشارت الدراسة إلى النتائج السابقة [1]."),
                para(1, hdr),
                para(2, "1.\tCohen, Avner (1998). Israel and the Bomb. Columbia University Press."),
                para(3, "2.\tElBaradei, Mohamed (2011). The Age of Deception. Metropolitan Books."),
            ]);
            analyze_document(&mut doc);

            assert_eq!(
                doc.topology,
                DocumentTopology::MonolithicRefs,
                "heading {hdr:?} must trigger MonolithicRefs"
            );
            assert_eq!(doc.reference_sections.len(), 1);
            assert_eq!(doc.reference_sections[0].entries.len(), 2);
            assert_eq!(doc.citations.len(), 1);
            assert_eq!(doc.citation_mappings[0].matched_keys, vec!["ref-1"]);
        }
    }

    #[test]
    fn bug3_unheaded_tail_numbered_endnotes_and_recommendations_guard() {
        // Positive case: `(1)..(4)` after `* * *` at document tail with bibliographic cues.
        let mut blocks = Vec::new();
        for idx in 0..10 {
            blocks.push(para(
                idx,
                if idx == 3 {
                    "أكدت الدراسة جمالية العربية (1) ومكانتها (2) وشواهدها (3) وتاريخها (4)."
                } else {
                    "فقرة أدبية تحليلية في صلب المقال."
                },
            ));
        }
        blocks.push(para(10, "* * *"));
        blocks.push(para(
            11,
            "(1) المعلقات العشر، شرح: عبدالعزيز الفيصل، الطبعة الأولى، الرياض، 1423هـ، ص57.",
        ));
        blocks.push(para(
            12,
            "(2) الأغاني، أبو الفرج الأصفهاني، تحقيق: إحسان عباس، دار صادر، بيروت، (د.ت)، ص14.",
        ));
        blocks.push(para(
            13,
            "(3) دراسات في فقه اللغة، صبحي الصالح، دار العلم للملايين، بيروت، 1981م، ص142.",
        ));
        blocks.push(para(14, "(4) السابق، ص154."));

        let mut doc = make_doc(blocks);
        analyze_document(&mut doc);

        assert_eq!(doc.topology, DocumentTopology::MonolithicRefs);
        assert_eq!(doc.reference_sections.len(), 1);
        assert_eq!(doc.reference_sections[0].entries.len(), 4);
        assert_eq!(doc.blocks[10].role, SemanticRole::ReferenceHeader);
        assert_eq!(doc.citations.len(), 4);
        assert_eq!(doc.citation_mappings[0].matched_keys, vec!["ref-1"]);
        assert_eq!(doc.citation_mappings[1].matched_keys, vec!["ref-2"]);
        assert_eq!(doc.citation_mappings[2].matched_keys, vec!["ref-3"]);
        assert_eq!(doc.citation_mappings[3].matched_keys, vec!["ref-4"]);

        // Negative case: numbered recommendations list at tail with no bibliographic cues stays None.
        let mut rec_blocks = Vec::new();
        for idx in 0..10 {
            rec_blocks.push(para(idx, "فقرة تحليلية في الدراسة."));
        }
        rec_blocks.push(para(10, "1. يجب تعزيز التعاون المؤسسي بين الجامعات."));
        rec_blocks.push(para(11, "2. ضرورة تطوير المناهج التعليمية الحديثة."));
        rec_blocks.push(para(12, "3. أهمية إنشاء مراكز تدريب متخصصة."));

        let mut rec_doc = make_doc(rec_blocks);
        analyze_document(&mut rec_doc);
        assert_eq!(rec_doc.topology, DocumentTopology::None);
        assert!(rec_doc.reference_sections.is_empty());
    }

    #[test]
    fn bug4_arabic_signal_prefixes_and_compound_name_spacing() {
        let mut doc = make_doc(vec![
            para(
                0,
                "ورد في الدراسات (ينظر : أبوسيف ،2008: ص29 وما بعدها) و(راجع: عبدالله، 2020) و(للمزيد انظر: عبدالرحمن، 2019) و(نقلاً عن: ابنسينا، 2015) و(انظر أيضاً: بن سينا، 2015) و(كما ورد في: أبو سيف، 2008).",
            ),
            heading(1, 1, "المراجع"),
            para(2, "7- أبو سيف، ساندي سالم ( 2008): الرواية العربية وإشكالية التصنيف، دار الشروق."),
            para(3, "8- عبد الله، خالد (2020). اللسانيات الحديثة. دار الفكر."),
            para(4, "9- عبد الرحمن، طه (2019). فلسفة المعرفة. المركز الثقافي."),
            para(5, "10- ابن سينا، الحسين (2015). القانون في الطب. مكتبة التراث."),
        ]);

        analyze_document(&mut doc);

        assert_eq!(doc.citations.len(), 6);
        assert_eq!(doc.citations[0].authors, vec!["أبوسيف"]);
        assert_eq!(doc.citations[1].authors, vec!["عبدالله"]);
        assert_eq!(doc.citations[2].authors, vec!["عبدالرحمن"]);
        assert_eq!(doc.citations[3].authors, vec!["ابنسينا"]);
        assert_eq!(doc.citations[4].authors, vec!["بن سينا"]);
        assert_eq!(doc.citations[5].authors, vec!["أبو سيف"]);

        assert_eq!(doc.citation_mappings[0].matched_keys, vec!["ref-7"]);
        assert_eq!(doc.citation_mappings[1].matched_keys, vec!["ref-8"]);
        assert_eq!(doc.citation_mappings[2].matched_keys, vec!["ref-9"]);
        assert_eq!(doc.citation_mappings[3].matched_keys, vec!["ref-10"]);
        assert_eq!(doc.citation_mappings[4].matched_keys, vec!["ref-10"]);
        assert_eq!(doc.citation_mappings[5].matched_keys, vec!["ref-7"]);
        assert!(doc.citation_mappings.iter().all(|m| m.warning.is_none()));
    }

    #[test]
    fn bug5_rejects_vol_issue_and_arabic_dates_while_keeping_author_month_year() {
        let mut doc = make_doc(vec![
            para(
                0,
                "American Journal of Physics, 57(2), 117-120; Physical Review Letters, 84(1), 1-5; الفيزياء الرياضية، 36(11)، 6377-6396. ولد (الموافق ۲ فبراير ۱۸۹۸م) وفي (الخميس 12 يناير 2020) وفي (في 3 مارس 2021). بينما أشارت دراسة (Shader, January 2003, P 03) وبحث (أحمد رمضان، 2020) إلى ذلك.",
            ),
            heading(1, 1, "References"),
            para(2, "1. Shader, Michael. (January 2003). Risk Factors for Delinquency. OJP."),
            para(3, "2. رمضان، أحمد (2020). المنهج العلمي. دار المعرفة."),
        ]);

        analyze_document(&mut doc);

        // Zero false positives on 57(2), 84(1), 36(11), (الموافق ۲ فبراير ۱۸۹۸م), (الخميس 12 يناير 2020), (في 3 مارس 2021).
        // Both real citations `(Shader, January 2003, P 03)` and `(أحمد رمضان، 2020)` are preserved and matched!
        assert_eq!(doc.citations.len(), 2);
        assert_eq!(doc.citations[0].year, Some(2003));
        assert_eq!(doc.citations[1].year, Some(2020));
        assert_eq!(doc.citation_mappings[0].matched_keys, vec!["ref-1"]);
        assert_eq!(doc.citation_mappings[1].matched_keys, vec!["ref-2"]);
    }

    #[test]
    fn bug6_first_author_preferred_over_coauthor_in_swapped_author_lists() {
        let mut doc = make_doc(vec![
            para(
                0,
                "Reporting guidelines (Gagnier et al., 2025) and elaboration documents (de Arruda et al., 2025) differ, while two same-lead-author reports (IOM, 2011) remain genuinely ambiguous.",
            ),
            heading(1, 1, "References"),
            para(
                2,
                "1. de Arruda, G. T., Terwee, C. B., Gagnier, J. J., & Mokkink, L. B. (2025). Explanation & elaboration document of COSMIN 2.0. J Clin Epidemiol.",
            ),
            para(
                3,
                "2. Gagnier, J. J., de Arruda, G. T., Terwee, C. B., & Mokkink, L. B. (2025). COSMIN reporting guideline. J Clin Epidemiol.",
            ),
            para(4, "3. IOM (2011). World Migration Report A. Geneva."),
            para(5, "4. IOM (2011). World Migration Report B. Geneva."),
        ]);

        analyze_document(&mut doc);

        assert_eq!(doc.citations.len(), 3);
        assert_eq!(doc.citation_mappings[0].matched_keys, vec!["ref-2"]);
        assert!(doc.citation_mappings[0].warning.is_none());
        assert_eq!(doc.citation_mappings[1].matched_keys, vec!["ref-1"]);
        assert!(doc.citation_mappings[1].warning.is_none());
        // Genuine ambiguity (same 1st author + same year) stays ambiguous.
        assert!(doc.citation_mappings[2].matched_keys.is_empty());
        assert_eq!(
            doc.citation_mappings[2].ambiguous_candidates,
            vec!["ref-3", "ref-4"]
        );
    }

    #[test]
    fn bug7_csl_five_parsing_fixes() {
        // 7.1 Long >140-char biomedical multi-author list
        let long_bio = csl::parse_csl_entry(
            "Damiani, S., Cavicchioli, M., Guiot, C., Donadeo, A., Scalabrini, A., Grecuzzo, V., Bergamaschini, I., Provenzani, U., Politi, P., & Fusar-Poli, P. (2024). The noise in our brain: A systematic review. NeuroImage.",
        );
        assert_eq!(long_bio.authors.len(), 10);
        assert_eq!(long_bio.authors[0].family.as_deref(), Some("Damiani"));
        assert_eq!(long_bio.authors[9].family.as_deref(), Some("Fusar-Poli"));
        assert_eq!(long_bio.year.as_deref(), Some("2024"));

        // 7.2 Proclitic Arabic `، و` without trailing space — while protecting `الغيلي، وليد`
        let proc1 = csl::parse_csl_entry(
            "جودمان ، س. ، ورو ، ل. (2014). التفاوض على العنصرية. الخطاب والمجتمع، 25 (1)، 32-46.",
        );
        assert_eq!(proc1.authors.len(), 2);
        assert_eq!(proc1.authors[0].family.as_deref(), Some("جودمان"));
        assert_eq!(proc1.authors[1].family.as_deref(), Some("رو"));

        let proc2 = csl::parse_csl_entry(
            "مويما ، إي ، وبرهان ، أ. (2024). الكابلات البحرية في أفريقيا. مجلة التقنية.",
        );
        assert_eq!(proc2.authors.len(), 2);
        assert_eq!(proc2.authors[0].family.as_deref(), Some("مويما"));
        assert_eq!(proc2.authors[1].family.as_deref(), Some("برهان"));

        let proc3 = csl::parse_csl_entry("أحمد، ومحمد (2020). دراسة حديثة. دار الفكر.");
        assert_eq!(proc3.authors.len(), 2);
        assert_eq!(proc3.authors[0].family.as_deref(), Some("أحمد"));
        assert_eq!(proc3.authors[1].family.as_deref(), Some("محمد"));

        let walid = csl::parse_csl_entry("الغيلي، وليد أحمد (2021). اقتصاد اليمن. دار الفكر.");
        assert_eq!(walid.authors.len(), 1);
        assert_eq!(walid.authors[0].family.as_deref(), Some("الغيلي"));
        assert_eq!(walid.authors[0].given.as_deref(), Some("وليد أحمد"));

        // 7.3 `(د.ت.)` / `(د. ت)` / `(بدون تاريخ)` / `(n.d.)` / `(without year)` -> year=None, never family
        for raw in [
            "مشروع تاريخ ICANN (د.ت.). تم الاسترجاع من: https://www.icann.org/ar/history",
            "الغيلي، عبدالمجيد (د. ت). كتاب التراث. دار المعرفة.",
            "سليمان، علي (بدون تاريخ). شرح القانون المدني. دار صادر.",
            "Smith, John (n.d.). Archival Notes. Oxford University Press.",
            "12Revealing Reality, (without year). Research into risk factors. https://example.org (01/12/2023).",
        ] {
            let parsed = csl::parse_csl_entry(raw);
            assert!(parsed.year.is_none(), "expected year=None for {raw}");
            assert!(!parsed.authors.is_empty(), "expected author for {raw}");
            for a in &parsed.authors {
                let fam = a.family.as_deref().unwrap_or("");
                assert!(
                    !fam.contains("د.ت") && !fam.contains("n.d") && !fam.contains("تاريخ"),
                    "no-date marker leaked into family {fam:?} for {raw}"
                );
            }
        }

        // 7.4 No-space leading entry numbers (`2.زرارقة`, `.3Burchinal`, `7- أبو سيف`, `-عبد الله`)
        let ns1 = csl::parse_csl_entry("2.زرارقة، فيروز (2004). الأسرة والحدث المراهق. جامعة منتوري.");
        assert_eq!(ns1.authors[0].family.as_deref(), Some("زرارقة"));
        assert_eq!(ns1.authors[0].given.as_deref(), Some("فيروز"));

        let ns2 = csl::parse_csl_entry(
            ".3Burchinal, Margaret. (February 2006). Social Risk Factors. Developmental Psychology.",
        );
        assert_eq!(ns2.authors[0].family.as_deref(), Some("Burchinal"));

        let ns3 = csl::parse_csl_entry(
            "7- أبو سيف، ساندي سالم (2008): الرواية العربية. دار الشروق.",
        );
        assert_eq!(ns3.authors[0].family.as_deref(), Some("أبو سيف"));

        let ns4 = csl::parse_csl_entry(
            "-عبد الله أوهايبية، شرح قانون العقوبات، ط2، الجزائر، 2022.",
        );
        assert_eq!(ns4.authors[0].family.as_deref(), Some("أوهايبية"));
        assert_eq!(ns4.authors[0].given.as_deref(), Some("عبد الله"));

        // 7.5 Unparenthesized Arabic legal/humanities entries NOT misclassified as institutional literals
        let law1 = csl::parse_csl_entry(
            "السنهوري، عبدالرزاق: الوسيط في شرح القانون المدني الجديد، منشورات الحلبي الحقوقية، الطبعة الثالثة، سنة 1998م.",
        );
        assert_eq!(law1.authors.len(), 1);
        assert_eq!(law1.authors[0].family.as_deref(), Some("السنهوري"));
        assert_eq!(law1.authors[0].given.as_deref(), Some("عبدالرزاق"));
        assert!(law1.authors[0].literal.is_none());
        assert_eq!(law1.year.as_deref(), Some("1998"));

        let law2 = csl::parse_csl_entry(
            "المزوغ، عبدالسلام، الحقوق العينية التبعية، منشورات الجامعة المفتوحة، الطبعة الأولى، سنة 1993م.",
        );
        assert_eq!(law2.authors.len(), 1);
        assert_eq!(law2.authors[0].family.as_deref(), Some("المزوغ"));
        assert_eq!(law2.authors[0].given.as_deref(), Some("عبدالسلام"));
        assert!(law2.authors[0].literal.is_none());
        assert_eq!(law2.year.as_deref(), Some("1993"));

        let law3 = csl::parse_csl_entry(
            "ثائر خالد عبد الله العقاد، حقوق الضحايا في ضوء أحكام القانون الدولي الجنائي، مركز الدراسات العربية ط 1، مصر، 2017.",
        );
        assert_eq!(law3.authors.len(), 1);
        assert_eq!(law3.authors[0].family.as_deref(), Some("العقاد"));
        assert_eq!(law3.authors[0].given.as_deref(), Some("ثائر خالد عبد الله"));
        assert!(law3.authors[0].literal.is_none());
        assert_eq!(law3.year.as_deref(), Some("2017"));
    }

    #[test]
    fn handles_north_african_ref_headers_prisma_textboxes_detached_markers_and_affiliations() {
        use maktab_ir::{HeadingMeta, HeadingSource, Provenance};

        let mut doc = DocumentIr::new(SourceFormat::Docx, "302-regressions".to_owned());
        doc.blocks = vec![
            BlockIr {
                id: 0,
                page: Some(1),
                kind: BlockKind::Heading(HeadingMeta {
                    level: 2,
                    source: HeadingSource::Styled,
                    style_id: None,
                }),
                role: SemanticRole::Unknown,
                text: "Gamal Esam Ahmed Alsakkaf<sup>1</sup>".to_owned(),
                spans: Vec::new(),
                bbox: None,
                provenance: Provenance::PdfDigital,
                confidence: None,
                rtl: false,
            },
            BlockIr {
                id: 1,
                page: Some(1),
                kind: BlockKind::Paragraph,
                role: SemanticRole::Unknown,
                text: "<sup>1</sup>Department of Clinical Pharmacy, Faculty of Pharmacy, Near East University".to_owned(),
                spans: Vec::new(),
                bbox: None,
                provenance: Provenance::PdfDigital,
                confidence: None,
                rtl: false,
            },
            BlockIr {
                id: 2,
                page: Some(1),
                kind: BlockKind::Paragraph,
                role: SemanticRole::Unknown,
                text: "Clinical outcomes improved significantly [14].".to_owned(),
                spans: Vec::new(),
                bbox: None,
                provenance: Provenance::PdfDigital,
                confidence: None,
                rtl: false,
            },
            BlockIr {
                id: 3,
                page: Some(2),
                kind: BlockKind::Heading(HeadingMeta {
                    level: 1,
                    source: HeadingSource::Styled,
                    style_id: None,
                }),
                role: SemanticRole::Unknown,
                text: "لائحة المصادر والمراجع".to_owned(),
                spans: Vec::new(),
                bbox: None,
                provenance: Provenance::PdfDigital,
                confidence: None,
                rtl: true,
            },
            BlockIr {
                id: 4,
                page: Some(2),
                kind: BlockKind::Heading(HeadingMeta {
                    level: 2,
                    source: HeadingSource::Styled,
                    style_id: None,
                }),
                role: SemanticRole::Unknown,
                text: "1- المراجع باللغة العربية:".to_owned(),
                spans: Vec::new(),
                bbox: None,
                provenance: Provenance::PdfDigital,
                confidence: None,
                rtl: true,
            },
            BlockIr {
                id: 5,
                page: Some(2),
                kind: BlockKind::Paragraph,
                role: SemanticRole::Unknown,
                text: "[14]".to_owned(),
                spans: Vec::new(),
                bbox: None,
                provenance: Provenance::PdfDigital,
                confidence: None,
                rtl: false,
            },
            BlockIr {
                id: 6,
                page: Some(2),
                kind: BlockKind::Paragraph,
                role: SemanticRole::Unknown,
                text: "Smith J. Clinical trials in Yemen. Lancet. 2024;400(1):10-20.".to_owned(),
                spans: Vec::new(),
                bbox: None,
                provenance: Provenance::PdfDigital,
                confidence: None,
                rtl: false,
            },
            BlockIr {
                id: 7,
                page: Some(3),
                kind: BlockKind::TextBox,
                role: SemanticRole::Unknown,
                text: "Records identified from databases (n = 312)".to_owned(),
                spans: Vec::new(),
                bbox: None,
                provenance: Provenance::PdfDigital,
                confidence: None,
                rtl: false,
            },
        ];

        analyze_document(&mut doc);

        // Front-matter author/affiliation <sup>1</sup> must NOT be treated as a citation.
        assert_eq!(doc.citations.len(), 1);
        assert_eq!(doc.citations[0].raw, "[14]");

        // `لائحة المصادر والمراجع` recognized, `1- المراجع باللغة العربية:` treated as subheading,
        // detached `[14]` merged with block 6 into `ref-14`, and PRISMA TextBox skipped.
        assert_eq!(doc.reference_sections.len(), 1);
        assert_eq!(doc.reference_sections[0].entries.len(), 1);
        assert_eq!(doc.reference_sections[0].entries[0].key, "ref-14");
        assert!(doc.reference_sections[0].entries[0].raw.contains("Smith J."));
        assert_eq!(doc.citation_mappings[0].matched_keys, vec!["ref-14".to_owned()]);
    }
}
