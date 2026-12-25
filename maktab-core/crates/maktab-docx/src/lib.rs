//! Direct OOXML Arabic-first DOCX parser (Phase 2A) emitting `maktab-ir` [`DocumentIr`].

// Workspace-scaffolded dependencies retained in Cargo.toml without modifying Cargo.lock.
use regex as _;
use serde as _;
use serde_json as _;
use unicode_normalization as _;

mod document;
mod notes;
mod numbering;
mod styles;
mod xml_util;

use std::collections::HashMap;
use std::fs;
use std::io::Cursor;
use std::path::Path;

use maktab_ir::{DocumentIr, PageIr, PageRoute, SourceFormat, sha256_hex};
use thiserror::Error;
use zip::ZipArchive;

use crate::numbering::NumberingRegistry;
use crate::styles::StyleSheet;
use crate::xml_util::{parse_rels, read_zip_part};

/// Errors raised while extracting a `.docx` archive.
#[derive(Debug, Error)]
pub enum DocxError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("ZIP archive error: {0}")]
    Zip(#[from] zip::result::ZipError),
    #[error("XML parse error: {0}")]
    Xml(#[from] quick_xml::Error),
    #[error("UTF-8 decode error: {0}")]
    Utf8(#[from] std::string::FromUtf8Error),
    #[error("missing required OOXML part: word/document.xml")]
    MissingDocumentXml,
}

/// Extracts a `.docx` payload in memory into a structured [`DocumentIr`].
///
/// Populates `sha256`, `SourceFormat::Docx`, a single logical [`PageIr`]
/// (`PageRoute::DocxLogical`), reading-order blocks (headings, paragraphs, numbered/bulleted
/// list items, structured Markdown tables, isolated textboxes), isolated footnotes/endnotes,
/// and recomputes `language_profile`.
pub fn extract_docx_bytes(bytes: &[u8]) -> Result<DocumentIr, DocxError> {
    let sha256 = sha256_hex(bytes);
    let mut archive = ZipArchive::new(Cursor::new(bytes))?;

    let styles = match read_zip_part(&mut archive, "word/styles.xml")? {
        Some(xml) => StyleSheet::parse(&xml)?,
        None => StyleSheet::default(),
    };

    let mut numbering = match read_zip_part(&mut archive, "word/numbering.xml")? {
        Some(xml) => NumberingRegistry::parse(&xml)?,
        None => NumberingRegistry::default(),
    };

    let doc_rels: HashMap<String, String> =
        match read_zip_part(&mut archive, "word/_rels/document.xml.rels")? {
            Some(xml) => parse_rels(&xml)?,
            None => HashMap::new(),
        };

    let footnote_rels: HashMap<String, String> =
        match read_zip_part(&mut archive, "word/_rels/footnotes.xml.rels")? {
            Some(xml) => parse_rels(&xml)?,
            None => HashMap::new(),
        };

    let endnote_rels: HashMap<String, String> =
        match read_zip_part(&mut archive, "word/_rels/endnotes.xml.rels")? {
            Some(xml) => parse_rels(&xml)?,
            None => HashMap::new(),
        };

    let footnotes = match read_zip_part(&mut archive, "word/footnotes.xml")? {
        Some(xml) => notes::parse_footnotes(&xml, &footnote_rels)?,
        None => Vec::new(),
    };

    let endnotes = match read_zip_part(&mut archive, "word/endnotes.xml")? {
        Some(xml) => notes::parse_endnotes(&xml, &endnote_rels)?,
        None => Vec::new(),
    };

    let doc_xml = read_zip_part(&mut archive, "word/document.xml")?
        .ok_or(DocxError::MissingDocumentXml)?;

    let (blocks, warnings) =
        document::parse_document(&doc_xml, &styles, &mut numbering, &doc_rels)?;

    let block_ids: Vec<usize> = blocks.iter().map(|b| b.id).collect();
    let mut doc = DocumentIr::new(SourceFormat::Docx, sha256);
    doc.pages.push(PageIr {
        page: 1,
        route: PageRoute::DocxLogical,
        width_pt: None,
        height_pt: None,
        block_ids,
        confidence: None,
    });
    doc.blocks = blocks;
    doc.footnotes = footnotes;
    doc.endnotes = endnotes;
    doc.warnings = warnings;
    doc.recompute_language_profile();

    Ok(doc)
}

/// Reads a `.docx` file from disk and extracts it into a [`DocumentIr`].
pub fn extract_docx_file(path: &Path) -> Result<DocumentIr, DocxError> {
    let bytes = fs::read(path)?;
    extract_docx_bytes(&bytes)
}

/// Alias for [`extract_docx_bytes`] retained for CLI compatibility.
pub fn parse_docx_bytes(bytes: &[u8]) -> Result<DocumentIr, DocxError> {
    extract_docx_bytes(bytes)
}
