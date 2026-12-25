import type { AppMenuCommand } from './app-menu-commands'
import type { ManuscriptAuditPrefsV1 } from './manuscript-audit-prefs'
import type {
  ManuscriptAuditProgressEvent,
  ManuscriptAuditStartRequest
} from './manuscript-audit-contract'
import type { AuditReport } from '../engine/manuscript/types'
import type { PredatoryList, PredatoryListMeta, UpdateCheckResult } from './predatory'
import type { MaktabExtractionResult, SourceArtifact } from './source-artifact'
import type { RaqimLookupRequest, RaqimResolveCandidate } from './raqim-resolve'

export type ThemeMode = 'light' | 'dark' | 'system'
export type NetworkStatus = 'online' | 'offline'
export type LlmChatMessage = { role: 'system' | 'user' | 'assistant'; content: string }
export type LlmConfig = { baseUrl: string; model: string }
export type StructureTemplate = { id: string; name: string; headings: Record<string, string[]> }

export type JournalSearchResult = {
  title: string
  publisher: string
  issn: string[]
  subjects: string[]
  totalDois: number
}

export interface NativeExtractionBundle {
  legacy: MaktabExtractionResult
  ir: Record<string, unknown>
}

export interface MaktabOcrStatus {
  modelDir: string
  ortReady: boolean
  ortPath: string | null
  baseReady: boolean
  baseTotalBytes: number
  layoutReady: boolean
  layoutTotalBytes: number
  effectiveAutoMode: string | null
}

export interface MaktabOcrDownloadProgress {
  pack: string
  file: string
  completed: number
  total: number
  bytesDownloaded: number
  totalBytes?: number | null
}

export interface AppUpdateCheckResult {
  currentVersion: string
  latestVersion: string | null
  updateAvailable: boolean
  releaseUrl: string | null
  releaseNotes: string | null
  publishedAt: string | null
  status: 'up_to_date' | 'update_available' | 'error'
  error: string | null
}

export interface PdfExtractOptions {
  ocrEnabled?: boolean
  useLayoutPack?: boolean
}

export interface DesktopApi {
  // ── File Dialogs ──────────────────────────────────────────────────────
  openFileDialog: (options?: {
    filters?: { name: string; extensions: string[] }[]
    multiSelections?: boolean
  }) => Promise<string[] | null>
  saveFileDialog: (options?: {
    defaultPath?: string
    filters?: { name: string; extensions: string[] }[]
  }) => Promise<string | null>

  // ── File I/O ──────────────────────────────────────────────────────────
  readFile: (filePath: string) => Promise<string>
  readFileBinary: (filePath: string) => Promise<ArrayBuffer>
  writeFile: (filePath: string, content: string) => Promise<void>

  // ── Presets & Settings ────────────────────────────────────────────────
  loadPresets: () => Promise<unknown[]>
  savePresets: (presets: unknown[]) => Promise<void>
  loadSettings: () => Promise<Record<string, unknown>>
  saveSettings: (settings: Record<string, unknown>) => Promise<void>

  // ── Theme ─────────────────────────────────────────────────────────────
  getSystemTheme: () => Promise<'light' | 'dark'>
  setNativeTheme: (mode: ThemeMode) => Promise<void>
  onSystemThemeChanged: (callback: (theme: 'light' | 'dark') => void) => () => void

  // ── Application Menu & Close Guard ────────────────────────────────────
  onMenuCommand: (callback: (command: AppMenuCommand) => void) => () => void
  onCloseRequested: (callback: () => void) => () => void
  confirmClose: () => Promise<boolean>

  // ── Network & Registry ────────────────────────────────────────────────
  checkNetwork: (opts?: { reset?: boolean }) => Promise<NetworkStatus>
  searchJournals: (query: string, rows?: number) => Promise<JournalSearchResult[]>
  verifyUnifiedRegistry: (
    citations: unknown[],
    maxItems: number
  ) => Promise<{
    nextCitations: unknown[]
    remainingMismatches: unknown[]
    layersByCitationId: Record<string, unknown>
  }>
  lookupRaqimCandidates: (request: RaqimLookupRequest) => Promise<RaqimResolveCandidate[]>
  resolveManuscriptRegistry: (
    item: unknown
  ) => Promise<{
    source: 'crossref' | 'pubmed' | 'openalex' | 'none'
    canonical: unknown | null
    l1: unknown
  }>
  alignManuscriptMetadata: (
    userItem: unknown,
    canonical: unknown,
    source: 'crossref' | 'pubmed' | 'openalex' | 'none'
  ) => Promise<{ l2: unknown; mismatchedFields: string[] }>

  // ── Open Access ───────────────────────────────────────────────────────
  unpaywall: (doi: string, email?: string) => Promise<unknown>
  europePmcJatsByPmcid: (
    pmcid: string
  ) => Promise<{ source: 'europe_pmc'; url: string; jatsXml: string }>
  fetchOaUrl: (url: string) => Promise<{
    url: string
    contentType: string | null
    kind: string
    text?: string
    pdfBytes?: ArrayBuffer
    blocked?: boolean
    status?: number
  }>
  fetchHtml: (url: string) => Promise<{
    ok: boolean
    status: number
    contentType: string | null
    finalUrl: string
    html: string
    error?: string
  }>

  // ── Native In-Process Maktab Core (Rust) ──────────────────────────────
  maktabExtractDocxPath: (filePath: string) => Promise<NativeExtractionBundle>
  maktabExtractDocxBytes: (bytes: ArrayBuffer) => Promise<NativeExtractionBundle>
  maktabExtractPdfPath: (
    filePath: string,
    options?: PdfExtractOptions
  ) => Promise<NativeExtractionBundle>
  maktabExtractPdfBytes: (
    bytes: ArrayBuffer,
    options?: PdfExtractOptions
  ) => Promise<NativeExtractionBundle>
  maktabOcrStatus?: () => Promise<MaktabOcrStatus>
  maktabOcrDownloadPack?: (pack: 'base' | 'layout') => Promise<MaktabOcrStatus>
  maktabOcrRemoveLayoutPack?: () => Promise<MaktabOcrStatus>
  onMaktabOcrDownloadProgress?: (
    callback: (progress: MaktabOcrDownloadProgress) => void
  ) => () => void
  maktabClassifyHeadings?: (
    embedUrl: string,
    ir: Record<string, unknown>
  ) => Promise<{ ir: Record<string, unknown>; report: Record<string, unknown> }>
  maktabResolveCrossScript?: (
    embedUrl: string,
    ir: Record<string, unknown>
  ) => Promise<{ ir: Record<string, unknown>; report: Record<string, unknown> }>
  maktabRetrieveExcerpts?: (
    embedUrl: string,
    chunks: Record<string, unknown>[],
    query: string,
    maxExcerptChars?: number
  ) => Promise<{ excerpt: string; pageHint?: string; rankedHits: Record<string, unknown>[] }>

  attachSourcePdf: (filePath: string) => Promise<SourceArtifact>
  scanPapersFolder: () => Promise<{
    root: string | null
    files: { path: string; name: string; sizeBytes: number }[]
  }>
  identifyPaperPdf: (filePath: string) => Promise<{ doi?: string; title?: string }>
  extractionCacheInfo: () => Promise<{ count: number; bytes: number }>
  clearExtractionCache: () => Promise<{ clearedCount: number; freedBytes: number }>

  // ── Secrets & LLM ─────────────────────────────────────────────────────
  isEncryptionAvailable: () => Promise<boolean>
  hasLlmKey: () => Promise<boolean>
  setLlmKey: (apiKey: string, options?: { allowShortPlaceholder?: boolean }) => Promise<void>
  clearLlmKey: () => Promise<void>
  llmChat: (config: LlmConfig, messages: LlmChatMessage[]) => Promise<string>

  // ── Manuscript Audit ──────────────────────────────────────────────────
  loadManuscriptAuditPrefs: () => Promise<ManuscriptAuditPrefsV1>
  saveManuscriptAuditPrefs: (prefs: ManuscriptAuditPrefsV1) => Promise<void>
  startManuscriptAudit: (request: ManuscriptAuditStartRequest) => Promise<AuditReport | null>
  cancelManuscriptAudit: (runId: string) => Promise<boolean>
  readAuditTrail: (runId: string) => Promise<string | null>
  exportAuditTrailBundle: (runId: string, report: AuditReport) => Promise<string | null>
  onManuscriptAuditProgress: (callback: (progress: ManuscriptAuditProgressEvent) => void) => () => void

  // ── Templates, App Metadata, Locale, Notify ───────────────────────────
  listTemplates: () => Promise<StructureTemplate[]>
  saveTemplate: (template: StructureTemplate) => Promise<void>
  deleteTemplate: (id: string) => Promise<void>
  getAppAbout: () => Promise<{ name: string; version: string }>
  checkForUpdates?: () => Promise<AppUpdateCheckResult>
  openExternalUrl?: (url: string) => Promise<void>
  setMenuLocale: (locale: 'en' | 'ar') => Promise<void>
  notifyShow: (payload: { title: string; body: string }) => Promise<{ shown: boolean }>

  // ── Predatory List ────────────────────────────────────────────────────
  predatory: {
    getList: () => Promise<PredatoryList>
    getStatus: () => Promise<PredatoryListMeta>
    checkForUpdates: () => Promise<UpdateCheckResult>
    applyUpdate: () => Promise<{ meta: PredatoryListMeta; list: PredatoryList }>
  }

  // ── Webpage / Wayback / Enhance / Identifiers ─────────────────────────
  resolveWebpageMetadata: (rawUrl: string) => Promise<unknown>
  checkWaybackAvailability: (rawUrl: string) => Promise<{ timestamp: string; url: string } | null>
  enhanceCitations: (items: unknown) => Promise<unknown>
  resolveIdentifiers: (inputs: string[]) => Promise<unknown>
}

export type ElectronApi = DesktopApi
