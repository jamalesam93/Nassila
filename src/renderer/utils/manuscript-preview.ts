import type { DocumentIr } from '../../engine/manuscript/ir-adapter'
import type { AuditReferenceSource } from '../stores/manuscript-audit-store'

export type ManuscriptPreview =
  | { ok: false; reason: 'empty' | 'no_references' | 'no_intext_cites' }
  | {
      ok: true
      wordCount: number
      inTextCitationCount: number
      hasBody: boolean
      referenceSource: 'embedded' | 'bibliography'
    }

const FALLBACK_REF_HEADING_RE =
  /^\s*(?:#{1,6}\s+)?(?:\d+(?:\.\d+)*\.?\s+)?(?:references|bibliography|works\s+cited|literature\s+cited|المراجع|المصادر|قائمة\s+المراجع|لائحة\s+المصادر\s+والمراجع)\s*:?\s*$/im

export function previewManuscript(
  raw: string,
  options?: {
    auditReferenceSource?: AuditReferenceSource
    bibliographyCount?: number
    documentIr?: DocumentIr | null
    irTextSignature?: string | null
  }
): ManuscriptPreview {
  const trimmed = raw.trim()
  if (!trimmed) return { ok: false, reason: 'empty' }

  const bibliographyCount = options?.bibliographyCount ?? 0
  const useBibliography = options?.auditReferenceSource === 'bibliography' && bibliographyCount > 0
  const wordCount = trimmed.split(/\s+/).filter(Boolean).length

  if (options?.documentIr && options.irTextSignature === raw) {
    const ir = options.documentIr
    const hasRefs = ir.reference_sections.some((s) => s.entries.length > 0)
    const inTextCitationCount = ir.citations.length
    const hasBody = ir.blocks.some((b) => b.role === 'body' || b.role === 'unknown')
    if (useBibliography) {
      if (inTextCitationCount === 0) return { ok: false, reason: 'no_intext_cites' }
      return { ok: true, wordCount, inTextCitationCount, hasBody, referenceSource: 'bibliography' }
    }
    if (!hasRefs) return { ok: false, reason: 'no_references' }
    return { ok: true, wordCount, inTextCitationCount, hasBody, referenceSource: 'embedded' }
  }

  // Lightweight fallback used only before native maktab-core responds or in jsdom tests.
  const hasRefHeading = FALLBACK_REF_HEADING_RE.test(trimmed)
  const inTextCitationCount =
    (trimmed.match(/\[\d{1,3}(?:\s*[-–,]\s*\d{1,3})*\]/g)?.length ?? 0) +
    (trimmed.match(/\([A-Z\p{Script=Arabic}][^()]{1,40}(?:19|20)\d{2}[a-z]?\)/gu)?.length ?? 0)

  if (useBibliography) {
    if (inTextCitationCount === 0) return { ok: false, reason: 'no_intext_cites' }
    return { ok: true, wordCount, inTextCitationCount, hasBody: true, referenceSource: 'bibliography' }
  }
  if (!hasRefHeading) return { ok: false, reason: 'no_references' }
  return { ok: true, wordCount, inTextCitationCount, hasBody: true, referenceSource: 'embedded' }
}
