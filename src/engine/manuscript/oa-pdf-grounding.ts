import type { MaktabExtractionResult } from '../../shared/source-artifact'
import type { EvidenceSnippet } from './types'

export type OaPdfFullTextSource = {
  kind: 'full_text'
  text: string
  coverage: 'full_text_oa_unpaywall'
  snippetSource: Extract<EvidenceSnippet['source'], 'unpaywall'>
  url: string
  extractionTier: 'pdf_embedded_text' | 'pdf_ocr'
}

type ExtractFn = (
  buffer: ArrayBuffer,
  options?: { mode?: 'auto' | 'embedded_only' | 'ocr_preferred' }
) => Promise<MaktabExtractionResult>

async function defaultNativeExtractPdf(buffer: ArrayBuffer): Promise<MaktabExtractionResult> {
  const api = (globalThis as { window?: { api?: { maktabExtractPdfBytes?: (b: ArrayBuffer) => Promise<{ legacy: MaktabExtractionResult }> } } }).window?.api
  if (!api?.maktabExtractPdfBytes) {
    throw new Error('Native maktab-core PDF extractor is unavailable')
  }
  const bundle = await api.maktabExtractPdfBytes(buffer)
  return bundle.legacy
}

/**
 * Masdar-lite: turn OA PDF bytes into full-text grounding input via native maktab-core.
 */
export async function fullTextFromOaPdfBytes(
  pdfBytes: ArrayBuffer,
  url: string,
  extract: ExtractFn = defaultNativeExtractPdf
): Promise<OaPdfFullTextSource | null> {
  if (!pdfBytes?.byteLength) return null

  const extracted = await extract(pdfBytes, { mode: 'auto' })
  const text = extracted.text.trim()
  if (!text) return null

  return {
    kind: 'full_text',
    text,
    coverage: 'full_text_oa_unpaywall',
    snippetSource: 'unpaywall',
    url,
    extractionTier: extracted.tier === 'ocr' ? 'pdf_ocr' : 'pdf_embedded_text'
  }
}
