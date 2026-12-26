import type { CslItem } from '../types'
import type { ParseResult } from './index'
import { resolveDoi, searchCrossRef } from '../resolver/crossref'
import { bibEntriesFromDocumentIr, type DocumentIr } from '../manuscript/ir-adapter'

const MAX_DOCUMENT_BYTES = 15 * 1024 * 1024
const MAX_EXTRACTED_TEXT_CHARS = 2_000_000

interface ExtractedBundleLike {
  legacy: { text: string; warnings: string[] }
  ir: DocumentIr
}

async function parseBundleReferences(
  bundle: ExtractedBundleLike,
  sourceFormat: 'docx' | 'pdf'
): Promise<{ items: CslItem[]; errors: string[]; text: string }> {
  const text = bundle.legacy.text
  const errors: string[] = [...bundle.legacy.warnings]

  if (text.length > MAX_EXTRACTED_TEXT_CHARS) {
    return { items: [], errors: [`${sourceFormat.toUpperCase()} text extraction exceeded the safe size limit`], text }
  }
  if (!text.trim()) {
    return { items: [], errors: [sourceFormat === 'docx' ? 'Empty document' : 'Empty PDF or could not extract text'], text }
  }

  const entries = await bibEntriesFromDocumentIr(bundle.ir)
  const items = entries
    .map((e) => e.item)
    .filter((item): item is CslItem => Boolean(item))
    .map((item) => ({ ...item, _sourceFormat: sourceFormat }))

  return { items, errors, text }
}

export async function parseDocx(buffer: ArrayBuffer): Promise<ParseResult> {
  if (buffer.byteLength > MAX_DOCUMENT_BYTES) {
    return { items: [], errors: ['DOCX file is too large to parse safely'], format: 'docx' }
  }
  const api = (globalThis as { window?: { api?: { maktabExtractDocxBytes?: (b: ArrayBuffer) => Promise<ExtractedBundleLike> } } }).window?.api
  if (!api?.maktabExtractDocxBytes) {
    return { items: [], errors: ['Native maktab-core DOCX extractor is unavailable'], format: 'docx' }
  }
  try {
    const bundle = await api.maktabExtractDocxBytes(buffer)
    const { items, errors } = await parseBundleReferences(bundle, 'docx')
    if (items.length === 0 && errors.length === 0) {
      errors.push('Could not locate a references/bibliography section')
    }
    return { items, errors, format: 'docx' }
  } catch (e) {
    return { items: [], errors: [`DOCX parse error: ${(e as Error).message}`], format: 'docx' }
  }
}

export async function parsePdf(buffer: ArrayBuffer): Promise<ParseResult> {
  if (buffer.byteLength > MAX_DOCUMENT_BYTES) {
    return { items: [], errors: ['PDF file is too large to parse safely'], format: 'pdf' }
  }
  const api = (globalThis as { window?: { api?: { maktabExtractPdfBytes?: (b: ArrayBuffer) => Promise<ExtractedBundleLike> } } }).window?.api
  if (!api?.maktabExtractPdfBytes) {
    return { items: [], errors: ['Native maktab-core PDF extractor is unavailable'], format: 'pdf' }
  }
  try {
    const bundle = await api.maktabExtractPdfBytes(buffer)
    const { items, errors, text } = await parseBundleReferences(bundle, 'pdf')
    if (items.length === 0) {
      const resolved = await extractCitationFromPdfText(text)
      if (resolved) {
        items.push({ ...resolved, _sourceFormat: 'pdf' })
      } else {
        errors.push('Could not extract citation metadata from this PDF')
      }
    }
    return { items, errors, format: 'pdf' }
  } catch (e) {
    return { items: [], errors: [(e as Error).message], format: 'pdf' }
  }
}

async function extractCitationFromPdfText(text: string): Promise<CslItem | null> {
  const doiMatch = text.match(/\b(10\.\d{4,}\/[^\s,;)}\]]+)/i)
  if (doiMatch) {
    const doi = doiMatch[1].replace(/[.)]+$/, '')
    const item = await resolveDoi(doi)
    if (item) return item
  }

  const firstPage = text.slice(0, 3000)
  const lines = firstPage.split('\n').map((l) => l.trim()).filter((l) => l.length > 10)
  const titleCandidate = lines.find((l) =>
    l.length > 20 && l.length < 300 && !/^(abstract|introduction|doi|http|volume|issue)/i.test(l)
  )

  if (titleCandidate) {
    const results = await searchCrossRef(titleCandidate, 1)
    if (results.length > 0) return results[0]
  }

  return null
}
