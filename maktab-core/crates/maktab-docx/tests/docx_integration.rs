//! Integration tests for `maktab-docx` covering all 6 synthetic Arabic OOXML fixtures,
//! in-memory OOXML edge cases (Zotero/EndNote/Mendeley field codes, endnotes, AlternateContent,
//! SDT content controls, visual heading inference), and real-world DOCX papers when present.

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};

use maktab_docx::{DocxError, extract_docx_bytes, extract_docx_file};
use maktab_ir::{
    BlockKind, HeadingSource, InlineSpanKind, ListFormat, PageRoute, PrimaryScript, Provenance,
    SCHEMA_VERSION, SourceFormat,
};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

fn fixtures_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("docx-fixtures")
}

fn external_docx_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("docx-external")
}

fn stress_docx_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..")
        .join("..")
        .join("docx-stress")
}

fn build_zip_docx(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut buf = Cursor::new(Vec::new());
    {
        let mut zip = ZipWriter::new(&mut buf);
        let opts = SimpleFileOptions::default();
        for (name, content) in parts {
            zip.start_file(*name, opts).expect("start zip entry");
            zip.write_all(content.as_bytes()).expect("write zip entry");
        }
        zip.finish().expect("finish zip");
    }
    buf.into_inner()
}

#[test]
fn fixture_01_ar_autonum_refs_preserves_list_prefixes() {
    let path = fixtures_dir().join("01_ar_autonum_refs.docx");
    let doc = extract_docx_file(&path).expect("extract fixture 01");

    assert_eq!(doc.schema_version, SCHEMA_VERSION);
    assert_eq!(doc.source_format, SourceFormat::Docx);
    assert_eq!(doc.sha256.len(), 64);
    assert_eq!(doc.pages.len(), 1);
    assert_eq!(doc.pages[0].route, PageRoute::DocxLogical);
    assert_eq!(doc.language_profile.primary_script, PrimaryScript::Arabic);
    assert!(doc.footnotes.is_empty());
    assert_eq!(doc.blocks.len(), 5);

    // Block 0 & 2: Styled Heading1
    match &doc.blocks[0].kind {
        BlockKind::Heading(h) => {
            assert_eq!(h.level, 1);
            assert_eq!(h.source, HeadingSource::Styled);
            assert_eq!(h.style_id.as_deref(), Some("Heading1"));
        }
        other => panic!("expected Heading1 at block 0, got {other:?}"),
    }
    assert_eq!(doc.blocks[2].text, "قائمة المراجع");

    // Block 3 & 4: ListItem with deterministic prefixes "1. " and "2. " both in ListMeta and text
    match &doc.blocks[3].kind {
        BlockKind::ListItem(meta) => {
            assert_eq!(meta.num_id, "1");
            assert_eq!(meta.level, 0);
            assert_eq!(meta.format, ListFormat::Decimal);
            assert_eq!(meta.prefix, "1. ");
        }
        other => panic!("expected ListItem at block 3, got {other:?}"),
    }
    assert!(doc.blocks[3].text.starts_with("1. الغزي، أحمد بن محمد"));

    match &doc.blocks[4].kind {
        BlockKind::ListItem(meta) => {
            assert_eq!(meta.prefix, "2. ");
            assert_eq!(meta.format, ListFormat::Decimal);
        }
        other => panic!("expected ListItem at block 4, got {other:?}"),
    }
    assert!(doc.blocks[4].text.starts_with("2. المنصور، سارة"));

    // Legacy projection must not double-prefix "1. 1. "
    let legacy = doc.to_legacy_view();
    assert!(!legacy.text.contains("1. 1. "));
    assert!(legacy.text.contains("1. الغزي"));
}

#[test]
fn fixture_02_ar_footnotes_isolates_notes_and_emits_sup_refs() {
    let path = fixtures_dir().join("02_ar_footnotes.docx");
    let doc = extract_docx_file(&path).expect("extract fixture 02");

    assert_eq!(doc.blocks.len(), 5);
    assert_eq!(doc.footnotes.len(), 2);
    assert_eq!(doc.footnotes[0].id, "1");
    assert!(doc.footnotes[0].text.contains("عبدالمجيد الغيلي"));
    assert_eq!(doc.footnotes[1].id, "2");
    assert!(doc.footnotes[1].text.contains("ناصر المخلافي"));

    // Footnotes must NOT be appended to blocks!
    assert!(!doc.blocks.iter().any(|b| b.text.contains("ص 42")));

    // Body paragraph preserves <sup>1</sup>, <sup>2</sup> AND typed FootnoteRef spans
    let body = &doc.blocks[1];
    assert!(body.text.contains("<sup>1</sup>"));
    assert!(body.text.contains("<sup>2</sup>"));

    let fn_spans: Vec<_> = body
        .spans
        .iter()
        .filter(|s| matches!(s.kind, InlineSpanKind::FootnoteRef { .. }))
        .collect();
    assert_eq!(fn_spans.len(), 2);
    assert_eq!(
        fn_spans[0].kind,
        InlineSpanKind::FootnoteRef { id: "1".to_owned() }
    );
    assert_eq!(&body.text[fn_spans[0].start..fn_spans[0].end], "<sup>1</sup>");
    assert_eq!(
        fn_spans[1].kind,
        InlineSpanKind::FootnoteRef { id: "2".to_owned() }
    );
    assert_eq!(&body.text[fn_spans[1].start..fn_spans[1].end], "<sup>2</sup>");
}

#[test]
fn fixture_03_ar_masadir_heading() {
    let path = fixtures_dir().join("03_ar_masadir_heading.docx");
    let doc = extract_docx_file(&path).expect("extract fixture 03");

    assert_eq!(doc.blocks.len(), 5);
    assert!(doc.footnotes.is_empty());
    assert!(matches!(doc.blocks[2].kind, BlockKind::Heading(ref h) if h.level == 1));
    assert_eq!(doc.blocks[2].text, "المصادر والمراجع");
    assert!(doc.blocks.iter().all(|b| b.rtl && b.provenance == Provenance::Ooxml));
}

#[test]
fn fixture_04_ar_author_year() {
    let path = fixtures_dir().join("04_ar_author_year.docx");
    let doc = extract_docx_file(&path).expect("extract fixture 04");

    assert_eq!(doc.blocks.len(), 6);
    assert!(doc.blocks[1].text.contains("(أحمد، 1445هـ)"));
    assert!(doc.blocks[4].text.contains("(1445هـ)"));
}

#[test]
fn fixture_05_ar_superscript_cites_preserves_spans_and_tags() {
    let path = fixtures_dir().join("05_ar_superscript_cites.docx");
    let doc = extract_docx_file(&path).expect("extract fixture 05");

    assert_eq!(doc.blocks.len(), 5);
    let body = &doc.blocks[1];
    assert!(body.text.contains("<sup>1</sup>"));
    assert!(body.text.contains("<sup>2</sup>"));

    let sup_spans: Vec<_> = body
        .spans
        .iter()
        .filter(|s| s.kind == InlineSpanKind::Superscript)
        .collect();
    assert_eq!(sup_spans.len(), 2);
    assert_eq!(&body.text[sup_spans[0].start..sup_spans[0].end], "<sup>1</sup>");
    assert_eq!(&body.text[sup_spans[1].start..sup_spans[1].end], "<sup>2</sup>");
    assert!(sup_spans[0].char_start.is_some());
    assert!(sup_spans[0].char_end.is_some());
}

#[test]
fn fixture_06_ar_tables_headings_and_textbox_no_double_count() {
    let path = fixtures_dir().join("06_ar_tables_headings_box.docx");
    let doc = extract_docx_file(&path).expect("extract fixture 06");

    assert_eq!(doc.blocks.len(), 8);
    assert!(matches!(doc.blocks[0].kind, BlockKind::Heading(ref h) if h.level == 1));
    assert!(matches!(doc.blocks[1].kind, BlockKind::Heading(ref h) if h.level == 2));

    // Table block preserves rows + GFM Markdown pipe table
    match &doc.blocks[3].kind {
        BlockKind::Table(tbl) => {
            assert_eq!(tbl.rows.len(), 2);
            assert_eq!(tbl.rows[0], vec!["الجامعة", "العدد"]);
            assert_eq!(tbl.rows[1], vec!["جامعة صنعاء", "60"]);
            assert_eq!(
                tbl.markdown,
                "| الجامعة | العدد |\n| --- | --- |\n| جامعة صنعاء | 60 |"
            );
            assert_eq!(doc.blocks[3].text, tbl.markdown);
        }
        other => panic!("expected Table at block 3, got {other:?}"),
    }

    // TextBox block extracted cleanly once without duplicating into any Paragraph
    assert_eq!(doc.blocks[4].kind, BlockKind::TextBox);
    assert!(doc.blocks[4].text.contains("ملاحظة مهمة داخل مربع نص"));
    let txbx_occurrences = doc
        .blocks
        .iter()
        .filter(|b| b.text.contains("ملاحظة مهمة داخل مربع نص"))
        .count();
    assert_eq!(txbx_occurrences, 1, "textbox text must not be double-counted");
}

#[test]
fn synthetic_field_codes_endnotes_sdt_alt_content_and_visual_headings() {
    let doc_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
    <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
                xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships"
                xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006"
                xmlns:wps="http://schemas.microsoft.com/office/word/2010/wordprocessingShape"
                xmlns:v="urn:schemas-microsoft-com:vml">
      <w:body>
        <w:p>
          <w:pPr><w:bidi/></w:pPr>
          <w:r><w:rPr><w:b/><w:bCs/><w:sz w:val="28"/><w:szCs w:val="28"/></w:rPr><w:t>المقدمة:</w:t></w:r>
        </w:p>
        <w:p>
          <w:pPr><w:bidi/></w:pPr>
          <w:r><w:rPr><w:sz w:val="24"/><w:szCs w:val="24"/></w:rPr><w:t xml:space="preserve">فقرة علمية تتضمن استشهاداً من زوتيرو </w:t></w:r>
          <w:r><w:fldChar w:fldCharType="begin"/></w:r>
          <w:r><w:instrText xml:space="preserve"> ADDIN ZOTERO_ITEM CSL_CITATION {"id":"z1"} </w:instrText></w:r>
          <w:r><w:fldChar w:fldCharType="separate"/></w:r>
          <w:r><w:rPr><w:sz w:val="24"/><w:szCs w:val="24"/></w:rPr><w:t>(Smith, 2024)</w:t></w:r>
          <w:r><w:fldChar w:fldCharType="end"/></w:r>
          <w:r><w:rPr><w:sz w:val="24"/><w:szCs w:val="24"/></w:rPr><w:t xml:space="preserve"> وإحالة ختامية</w:t></w:r>
          <w:r><w:endnoteReference w:id="1"/></w:r>
          <w:r><w:t>.</w:t></w:r>
        </w:p>
        <w:sdt>
          <w:sdtContent>
            <w:p>
              <w:pPr><w:bidi/></w:pPr>
              <w:r><w:rPr><w:sz w:val="24"/><w:szCs w:val="24"/></w:rPr><w:t xml:space="preserve">نص داخل عنصر تحكم </w:t></w:r>
              <w:r><w:fldChar w:fldCharType="begin"/></w:r>
              <w:r><w:instrText> ADDIN EN.CITE &lt;EndNote/&gt; </w:instrText></w:r>
              <w:r><w:fldChar w:fldCharType="separate"/></w:r>
              <w:r><w:t>[1]</w:t></w:r>
              <w:r><w:fldChar w:fldCharType="end"/></w:r>
              <w:r><w:t>.</w:t></w:r>
            </w:p>
          </w:sdtContent>
        </w:sdt>
        <w:p>
          <w:pPr><w:bidi/></w:pPr>
          <w:r><w:rPr><w:sz w:val="24"/><w:szCs w:val="24"/></w:rPr><w:t>فقرة أب تحتوي على مربع نص.</w:t></w:r>
          <w:r>
            <mc:AlternateContent>
              <mc:Choice Requires="wps">
                <w:drawing><wps:txbx><w:txbxContent><w:p><w:r><w:t>مربع نص فريد</w:t></w:r></w:p></w:txbxContent></wps:txbx></w:drawing>
              </mc:Choice>
              <mc:Fallback>
                <w:pict><v:shape><v:textbox><w:txbxContent><w:p><w:r><w:t>مربع نص فريد</w:t></w:r></w:p></w:txbxContent></v:textbox></v:shape></w:pict>
              </mc:Fallback>
            </mc:AlternateContent>
          </w:r>
        </w:p>
        <w:p>
          <w:pPr><w:bidi/></w:pPr>
          <w:r><w:rPr><w:b/><w:bCs/><w:sz w:val="24"/><w:szCs w:val="24"/></w:rPr><w:t>قائمة المراجع:</w:t></w:r>
        </w:p>
      </w:body>
    </w:document>"#;

    let endnotes_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
    <w:endnotes xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">
      <w:endnote w:type="separator" w:id="-1"><w:p><w:r><w:separator/></w:r></w:p></w:endnote>
      <w:endnote w:id="1"><w:p><w:r><w:endnoteRef/></w:r><w:r><w:t>مرجع ختامي مهم.</w:t></w:r></w:p></w:endnote>
    </w:endnotes>"#;

    let bytes = build_zip_docx(&[
        ("word/document.xml", doc_xml),
        ("word/endnotes.xml", endnotes_xml),
    ]);

    let doc = extract_docx_bytes(&bytes).expect("extract synthetic docx");

    // Endnotes isolated
    assert_eq!(doc.endnotes.len(), 1);
    assert_eq!(doc.endnotes[0].id, "1");
    assert_eq!(doc.endnotes[0].text, "مرجع ختامي مهم.");

    // Block 0: VisualInferred heading (bold + larger font 28 > median 24)
    match &doc.blocks[0].kind {
        BlockKind::Heading(h) => {
            assert_eq!(h.source, HeadingSource::VisualInferred);
            assert_eq!(h.level, 1);
        }
        other => panic!("expected VisualInferred heading at block 0, got {other:?}"),
    }

    // Block 1: Zotero FieldCode + EndnoteRef; instruction text NOT leaked into visible text
    let b1 = &doc.blocks[1];
    assert!(!b1.text.contains("ZOTERO_ITEM"));
    assert!(b1.text.contains("(Smith, 2024)"));
    assert!(b1.text.contains("<sup>1</sup>"));
    assert!(b1.spans.iter().any(|s| matches!(
        &s.kind,
        InlineSpanKind::FieldCode { instruction } if instruction.contains("ADDIN ZOTERO_ITEM")
    )));
    assert!(b1.spans.iter().any(|s| s.kind == InlineSpanKind::EndnoteRef { id: "1".to_owned() }));

    // Block 2 (inside w:sdt): EndNote FieldCode preserved
    let b2 = &doc.blocks[2];
    assert!(b2.text.contains("[1]"));
    assert!(b2.spans.iter().any(|s| matches!(
        &s.kind,
        InlineSpanKind::FieldCode { instruction } if instruction.contains("ADDIN EN.CITE")
    )));

    // Block 3 + 4: parent paragraph does NOT contain textbox text; AlternateContent textbox appears ONCE
    assert_eq!(doc.blocks[3].text, "فقرة أب تحتوي على مربع نص.");
    assert_eq!(doc.blocks[4].kind, BlockKind::TextBox);
    assert_eq!(doc.blocks[4].text, "مربع نص فريد");
    assert_eq!(
        doc.blocks.iter().filter(|b| b.text.contains("مربع نص فريد")).count(),
        1
    );

    // Block 5: VisualInferred all-bold heading "قائمة المراجع:"
    assert!(matches!(
        doc.blocks[5].kind,
        BlockKind::Heading(ref h) if h.source == HeadingSource::VisualInferred
    ));
    assert_eq!(doc.blocks[5].text, "قائمة المراجع:");
}

#[test]
fn missing_document_xml_returns_error() {
    let bytes = build_zip_docx(&[("word/styles.xml", "<w:styles/>")]);
    let err = extract_docx_bytes(&bytes).expect_err("must fail without document.xml");
    assert!(matches!(err, DocxError::MissingDocumentXml));
}

#[test]
fn real_papers_smoke_test() {
    let yemen = Path::new(r"E:\Antigravity Projects\competition\yemen_development_stability_paper_v3.docx");
    if yemen.exists() {
        let doc = extract_docx_file(yemen).expect("extract yemen paper");
        assert!(doc.blocks.len() > 100);
        assert_eq!(doc.language_profile.primary_script, PrimaryScript::Arabic);
        let styled_h = doc
            .blocks
            .iter()
            .filter(|b| matches!(b.kind, BlockKind::Heading(ref h) if h.source != HeadingSource::VisualInferred))
            .count();
        let visual_h = doc
            .blocks
            .iter()
            .filter(|b| matches!(b.kind, BlockKind::Heading(ref h) if h.source == HeadingSource::VisualInferred))
            .count();
        let tables = doc
            .blocks
            .iter()
            .filter(|b| matches!(b.kind, BlockKind::Table(_)))
            .count();
        let lists = doc
            .blocks
            .iter()
            .filter(|b| matches!(b.kind, BlockKind::ListItem(_)))
            .count();
        assert!(styled_h > 5);
        println!(
            "[REAL] yemen_v3: blocks={} styled_h={} visual_h={} lists={} tables={} footnotes={}",
            doc.blocks.len(),
            styled_h,
            visual_h,
            lists,
            tables,
            doc.footnotes.len()
        );
    }

    let will_yemen = Path::new(r"E:\Antigravity Projects\ME\YEM\analysis\Will_Yemen_Know_Peace_Assessment.docx");
    if will_yemen.exists() {
        let doc = extract_docx_file(will_yemen).expect("extract Will_Yemen paper");
        assert!(doc.blocks.len() > 100);
        let styled_h = doc
            .blocks
            .iter()
            .filter(|b| matches!(b.kind, BlockKind::Heading(ref h) if h.source != HeadingSource::VisualInferred))
            .count();
        let visual_h = doc
            .blocks
            .iter()
            .filter(|b| matches!(b.kind, BlockKind::Heading(ref h) if h.source == HeadingSource::VisualInferred))
            .count();
        println!(
            "[REAL] will_yemen: blocks={} styled_h={} visual_h={} footnotes={}",
            doc.blocks.len(),
            styled_h,
            visual_h,
            doc.footnotes.len()
        );
    }

    let egypt = Path::new(r"E:\Antigravity Projects\ME\EGY\analysis\Egypt_Analysis_AR_Formatted.docx");
    if egypt.exists() {
        let doc = extract_docx_file(egypt).expect("extract egypt paper");
        assert!(doc.blocks.len() > 100);
        assert_eq!(doc.language_profile.primary_script, PrimaryScript::Arabic);
        let styled_h = doc
            .blocks
            .iter()
            .filter(|b| matches!(b.kind, BlockKind::Heading(ref h) if h.source != HeadingSource::VisualInferred))
            .count();
        let visual_h = doc
            .blocks
            .iter()
            .filter(|b| matches!(b.kind, BlockKind::Heading(ref h) if h.source == HeadingSource::VisualInferred))
            .count();
        println!(
            "[REAL] egypt_ar: blocks={} styled_h={} visual_h={} footnotes={} ar_ratio={:.3}",
            doc.blocks.len(),
            styled_h,
            visual_h,
            doc.footnotes.len(),
            doc.language_profile.ar_ratio
        );
    }

    let zenodo_fn = external_docx_dir().join("ar_zenodo_15553744.docx");
    if zenodo_fn.exists() {
        let doc = extract_docx_file(&zenodo_fn).expect("extract ar_zenodo_15553744");
        assert_eq!(
            doc.footnotes.len(),
            58,
            "ar_zenodo_15553744.docx must isolate all 58 footnotes"
        );
        let fn_ref_count: usize = doc
            .blocks
            .iter()
            .flat_map(|b| b.spans.iter())
            .filter(|s| matches!(s.kind, InlineSpanKind::FootnoteRef { .. }))
            .count();
        assert_eq!(fn_ref_count, 58);
        println!(
            "[REAL] ar_zenodo_15553744: blocks={} footnotes={} fn_refs={}",
            doc.blocks.len(),
            doc.footnotes.len(),
            fn_ref_count
        );
    }

    let zenodo_unstyled = external_docx_dir().join("ar_zenodo_11393662.docx");
    if zenodo_unstyled.exists() {
        let doc = extract_docx_file(&zenodo_unstyled).expect("extract ar_zenodo_11393662");
        let ref_heading = doc.blocks.iter().find(|b| b.text.trim() == "قائمة المراجع:");
        let ref_heading = ref_heading.expect("must contain 'قائمة المراجع:' block");
        match &ref_heading.kind {
            BlockKind::Heading(h) => {
                assert_eq!(
                    h.source,
                    HeadingSource::VisualInferred,
                    "unstyled 'قائمة المراجع:' must be detected via VisualInferred"
                );
            }
            other => panic!("expected VisualInferred Heading on 'قائمة المراجع:', got {other:?}"),
        }
        let visual_headings = doc
            .blocks
            .iter()
            .filter(|b| {
                matches!(
                    b.kind,
                    BlockKind::Heading(ref h) if h.source == HeadingSource::VisualInferred
                )
            })
            .count();
        println!(
            "[REAL] ar_zenodo_11393662: blocks={} visual_headings={} ref_heading={:?}",
            doc.blocks.len(),
            visual_headings,
            ref_heading.kind
        );
    }

    let zenodo_ar_alpha = external_docx_dir().join("ar_zenodo_13999005.docx");
    if zenodo_ar_alpha.exists() {
        let doc = extract_docx_file(&zenodo_ar_alpha).expect("extract ar_zenodo_13999005");
        let ref_heading = doc
            .blocks
            .iter()
            .find(|b| b.text.trim() == "المراجع والمصادر:");
        assert!(
            matches!(
                ref_heading.map(|b| &b.kind),
                Some(BlockKind::Heading(h)) if h.source == HeadingSource::VisualInferred
            ),
            "expected VisualInferred heading on 'المراجع والمصادر:' in ar_zenodo_13999005.docx"
        );
        let ar_alpha_items = doc
            .blocks
            .iter()
            .filter(|b| matches!(b.kind, BlockKind::ListItem(ref m) if m.format == ListFormat::ArabicAlpha))
            .count();
        println!(
            "[REAL] ar_zenodo_13999005: blocks={} ar_alpha_lists={} endnotes={}",
            doc.blocks.len(),
            ar_alpha_items,
            doc.endnotes.len()
        );
    }

    let zenodo_23 = external_docx_dir().join("ar_zenodo_23132797.docx");
    if zenodo_23.exists() {
        let doc = extract_docx_file(&zenodo_23).expect("extract ar_zenodo_23132797");
        assert!(doc.blocks.len() > 20);
        println!(
            "[REAL] ar_zenodo_23132797: blocks={} ar_ratio={:.3}",
            doc.blocks.len(),
            doc.language_profile.ar_ratio
        );
    }
}

#[test]
fn table_cells_preserve_field_code_and_hyperlink_spans() {
    let doc_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
    <w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
                xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
      <w:body>
        <w:tbl>
          <w:tr>
            <w:tc><w:p><w:r><w:t>Study</w:t></w:r></w:p></w:tc>
            <w:tc><w:p><w:r><w:t>Link</w:t></w:r></w:p></w:tc>
          </w:tr>
          <w:tr>
            <w:tc>
              <w:p>
                <w:r><w:t xml:space="preserve">Finding </w:t></w:r>
                <w:r><w:fldChar w:fldCharType="begin"/></w:r>
                <w:r><w:instrText> ADDIN EN.CITE &lt;EndNote&gt;&lt;Cite&gt;&lt;Author&gt;Al-Ghamdi&lt;/Author&gt;&lt;/Cite&gt;&lt;/EndNote&gt; </w:instrText></w:r>
                <w:r><w:fldChar w:fldCharType="separate"/></w:r>
                <w:r><w:t>(Al-Ghamdi, 2024)</w:t></w:r>
                <w:r><w:fldChar w:fldCharType="end"/></w:r>
              </w:p>
            </w:tc>
            <w:tc>
              <w:p>
                <w:hyperlink r:id="rIdLink1">
                  <w:r><w:t>DOI</w:t></w:r>
                </w:hyperlink>
              </w:p>
            </w:tc>
          </w:tr>
        </w:tbl>
      </w:body>
    </w:document>"#;

    let rels_xml = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
    <Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
      <Relationship Id="rIdLink1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://doi.org/10.1234/example" TargetMode="External"/>
    </Relationships>"#;

    let bytes = build_zip_docx(&[
        ("word/document.xml", doc_xml),
        ("word/_rels/document.xml.rels", rels_xml),
    ]);
    let doc = extract_docx_bytes(&bytes).expect("extract table span docx");
    assert_eq!(doc.blocks.len(), 1);
    let blk = &doc.blocks[0];
    assert!(matches!(blk.kind, BlockKind::Table(_)));
    assert!(!blk.text.contains("ADDIN EN.CITE"));

    let fc = blk
        .spans
        .iter()
        .find(|s| {
            matches!(
                &s.kind,
                InlineSpanKind::FieldCode { instruction } if instruction.contains("ADDIN EN.CITE")
            )
        })
        .expect("FieldCode span must survive inside table block");
    assert_eq!(&blk.text[fc.start..fc.end], "(Al-Ghamdi, 2024)");

    let hl = blk
        .spans
        .iter()
        .find(|s| {
            s.kind
                == InlineSpanKind::Hyperlink {
                    url: "https://doi.org/10.1234/example".to_owned(),
                }
        })
        .expect("Hyperlink span must survive inside table block");
    assert_eq!(&blk.text[hl.start..hl.end], "DOI");
}

#[test]
fn stress_endnote_5599399_preserves_table_field_code_spans() {
    let path = stress_docx_dir().join("fc_endnote_zenodo_5599399.docx");
    if !path.exists() {
        return;
    }

    let doc = extract_docx_file(&path).expect("extract fc_endnote_zenodo_5599399.docx");
    let table_blocks: Vec<_> = doc
        .blocks
        .iter()
        .filter(|b| matches!(b.kind, BlockKind::Table(_)))
        .collect();
    assert!(!table_blocks.is_empty(), "expected EndNote table block");

    let mut total_field_codes = 0usize;
    for blk in table_blocks {
        assert!(
            !blk.text.contains("ADDIN EN.CITE"),
            "EndNote field instruction must not leak into table markdown"
        );
        for sp in &blk.spans {
            assert!(
                sp.start <= sp.end && sp.end <= blk.text.len(),
                "span out of bounds: {sp:?} for len {}",
                blk.text.len()
            );
            assert!(blk.text.is_char_boundary(sp.start));
            assert!(blk.text.is_char_boundary(sp.end));
            assert_eq!(sp.char_start, Some(blk.text[..sp.start].chars().count()));
            assert_eq!(sp.char_end, Some(blk.text[..sp.end].chars().count()));
            if matches!(&sp.kind, InlineSpanKind::FieldCode { instruction } if instruction.contains("ADDIN EN.CITE"))
            {
                total_field_codes += 1;
            }
        }
    }

    assert!(
        total_field_codes >= 61,
        "expected >= 61 EndNote FieldCode spans inside 5599399 table, got {total_field_codes}"
    );
    println!("[STRESS] fc_endnote_zenodo_5599399: table ADDIN EN.CITE spans={total_field_codes}");
}
