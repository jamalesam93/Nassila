import type { CslItem, NetworkStatus } from '../engine/types'
import type { AuditReport, AuditRunProvenance, CitationFinding, UserAction } from '../engine/manuscript/types'
import type { DocumentIr } from '../engine/manuscript/ir-adapter'
import { isSourceArtifact, type SourceArtifact } from './source-artifact'

export type ManuscriptAuditItemStage = 'queued' | 'registry' | 'metadata' | 'source' | 'grounding' | 'done' | 'failed'

export interface ManuscriptAuditStartRequest {
  runId: string
  rawText: string
  manuscriptSourceFormat: 'docx' | 'pdf' | 'paste'
  referenceSource: 'manuscript' | 'bibliography'
  libraryCitations: CslItem[]
  userActionsByBibKey: Record<string, UserAction>
  networkStatus: NetworkStatus
  template: {
    selectedId: string
    strict: boolean
    templates: { id: string; name: string; headings: Record<string, string[]> }[]
  }
  llm: { enabled: boolean; presetId: string; baseUrl: string; model: string }
  unpaywallEmail: string
  sourceArtifactsByBibKey?: Record<string, SourceArtifact>
  bibKeyFilter?: string[]
  priorRuns?: AuditRunProvenance[]
  documentIr?: DocumentIr
  irBodyText?: string
  irCitationSpans?: [number, number][]
  embed?: { enabled: boolean; baseUrl: string }
}

export type ManuscriptAuditProgressEvent =
  | { runId: string; kind: 'started'; total: number; shell: Omit<AuditReport, 'findings' | 'generatedAt'>; bibKeyFilter?: string[] }
  | { runId: string; kind: 'item-stage'; index: number; bibKey: string; stage: ManuscriptAuditItemStage }
  | { runId: string; kind: 'finding'; index: number; finding: CitationFinding; processed: number; total: number }
  | { runId: string; kind: 'completed'; report: AuditReport; bibKeyFilter?: string[] }
  | { runId: string; kind: 'cancelled' }
  | { runId: string; kind: 'failed'; message: string; partialReport?: AuditReport }

export function normalizeBibKeyFilter(raw: unknown): string[] | null | undefined {
  if (raw === undefined) return undefined
  const list = Array.isArray(raw) ? raw : [raw]
  if (list.length === 0 || list.length > 50) return null
  return list.every((item): item is string => typeof item === 'string' && item.length > 0 && item.length <= 500)
    ? list
    : null
}

export function isValidAuditRunId(value: unknown): value is string {
  return typeof value === 'string' && /^[a-zA-Z0-9_-]{8,100}$/.test(value)
}

export function sanitizeManuscriptAuditStartRequest(raw: unknown): ManuscriptAuditStartRequest | null {
  if (!raw || typeof raw !== 'object') return null
  const v = raw as Partial<ManuscriptAuditStartRequest>
  const isRec = (x: unknown): x is Record<string, unknown> => Boolean(x && typeof x === 'object' && !Array.isArray(x))
  if (!isValidAuditRunId(v.runId)) return null
  if (typeof v.rawText !== 'string' || v.rawText.length > 20_000_000) return null
  if (v.manuscriptSourceFormat !== 'docx' && v.manuscriptSourceFormat !== 'pdf' && v.manuscriptSourceFormat !== 'paste') return null
  if (v.referenceSource !== 'manuscript' && v.referenceSource !== 'bibliography') return null
  if (!Array.isArray(v.libraryCitations) || v.libraryCitations.length > 2_000) return null
  if (!v.libraryCitations.every((c) => isRec(c) && typeof c.id === 'string' && c.id.trim().length > 0)) return null
  if (v.networkStatus !== 'online' && v.networkStatus !== 'offline') return null
  if (!isRec(v.userActionsByBibKey)) return null
  if (!isRec(v.template) || !isRec(v.llm) || typeof v.unpaywallEmail !== 'string' || v.unpaywallEmail.length > 320) return null
  if (v.sourceArtifactsByBibKey !== undefined && (!isRec(v.sourceArtifactsByBibKey) || !Object.values(v.sourceArtifactsByBibKey).every(isSourceArtifact))) return null
  const bibKeyFilter = normalizeBibKeyFilter(v.bibKeyFilter)
  if (bibKeyFilter === null) return null
  return { ...(v as ManuscriptAuditStartRequest), ...(bibKeyFilter !== undefined ? { bibKeyFilter } : {}) }
}
