import type { AppMenuCommand } from './app-menu-commands'
import type { ManuscriptAuditPrefsV1 } from './manuscript-audit-prefs'
import type { AuditRunProvenance } from '../engine/manuscript/types'
import type { PredatoryList, PredatoryListMeta } from './predatory'
import type { LoadedSourceArtifact, MaktabExtractionResult, SourceArtifact, SourcePageBoundary } from './source-artifact'
import type { DocumentIr, IrOutlineItem } from '../engine/manuscript/ir-adapter'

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
  ir: DocumentIr
  bodyText?: string
  citationUtf16Spans?: [number, number][]
  outline?: IrOutlineItem[]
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
  openFileDialog: (options?: {
    filters?: { name: string; extensions: string[] }[]
    multiSelections?: boolean
  }) => Promise<string[] | null>
  saveFileDialog: (options?: {
    defaultPath?: string
    filters?: { name: string; extensions: string[] }[]
  }) => Promise<string | null>
  readFile: (filePath: string) => Promise<string>
  readFileBinary: (filePath: string) => Promise<ArrayBuffer>
  writeFile: (filePath: string, content: string) => Promise<void>
  loadPresets: () => Promise<unknown[]>
  savePresets: (presets: unknown[]) => Promise<void>
  loadSettings: () => Promise<Record<string, unknown>>
  saveSettings: (settings: Record<string, unknown>) => Promise<void>
  getSystemTheme: () => Promise<'light' | 'dark'>
  setNativeTheme: (mode: ThemeMode) => Promise<void>
  onSystemThemeChanged: (callback: (theme: 'light' | 'dark') => void) => () => void
  onMenuCommand: (callback: (command: AppMenuCommand) => void) => () => void
  onCloseRequested: (callback: () => void) => () => void
  confirmClose: () => Promise<boolean>
  checkNetwork: (opts?: { reset?: boolean }) => Promise<NetworkStatus>
  unpaywall: (doi: string, email?: string) => Promise<unknown>
  europePmcJatsByPmcid: (pmcid: string) => Promise<{ source: 'europe_pmc'; url: string; jatsXml: string }>
  fetchOaUrl: (url: string) => Promise<{
    url: string
    contentType: string | null
    kind: string
    text?: string
    pdfBytes?: ArrayBuffer
    blocked?: boolean
    status?: number
  }>
  maktabExtractDocxPath: (filePath: string) => Promise<NativeExtractionBundle>
  maktabExtractDocxBytes: (bytes: ArrayBuffer) => Promise<NativeExtractionBundle>
  maktabExtractPdfPath: (filePath: string, options?: PdfExtractOptions) => Promise<NativeExtractionBundle>
  maktabExtractPdfBytes: (bytes: ArrayBuffer, options?: PdfExtractOptions) => Promise<NativeExtractionBundle>
  maktabAnalyzeText?: (text: string) => Promise<NativeExtractionBundle>
  maktabOcrStatus?: () => Promise<MaktabOcrStatus>
  maktabOcrDownloadPack?: (pack: 'base' | 'layout') => Promise<MaktabOcrStatus>
  maktabOcrRemoveLayoutPack?: () => Promise<MaktabOcrStatus>
  onMaktabOcrDownloadProgress?: (callback: (progress: MaktabOcrDownloadProgress) => void) => () => void
  maktabEmbedPing?: (embedUrl: string) => Promise<boolean>
  maktabClassifyHeadings?: (embedUrl: string, ir: DocumentIr) => Promise<{
    ir: DocumentIr
    report: Record<string, unknown>
    bodyText?: string
    citationUtf16Spans?: [number, number][]
    outline?: IrOutlineItem[]
  }>
  maktabResolveCrossScript?: (embedUrl: string, ir: DocumentIr) => Promise<{ ir: DocumentIr; report: Record<string, unknown> }>
  maktabRetrieveForSource?: (
    embedUrl: string,
    sourceHash: string,
    sourceText: string,
    pageBoundaries: SourcePageBoundary[] | undefined,
    query: string,
    maxExcerptChars?: number
  ) => Promise<{ excerpt: string; pageHint?: string; rankedHits: Record<string, unknown>[] }>
  attachSourcePdf: (filePath: string) => Promise<SourceArtifact>
  loadSourceArtifact?: (artifact: SourceArtifact) => Promise<LoadedSourceArtifact>
  scanPapersFolder: () => Promise<{
    root: string | null
    files: { path: string; name: string; sizeBytes: number }[]
  }>
  identifyPaperPdf: (filePath: string) => Promise<{ doi?: string; title?: string }>
  extractionCacheInfo: () => Promise<{ count: number; bytes: number }>
  clearExtractionCache: () => Promise<{ clearedCount: number; freedBytes: number }>
  isEncryptionAvailable: () => Promise<boolean>
  hasLlmKey: () => Promise<boolean>
  setLlmKey: (apiKey: string, options?: { allowShortPlaceholder?: boolean }) => Promise<void>
  clearLlmKey: () => Promise<void>
  llmChat: (config: LlmConfig, messages: LlmChatMessage[]) => Promise<string>
  loadManuscriptAuditPrefs: () => Promise<ManuscriptAuditPrefsV1>
  saveManuscriptAuditPrefs: (prefs: ManuscriptAuditPrefsV1) => Promise<void>
  auditTrailWrite?: (runId: string, content: string) => Promise<void>
  provenanceReadRecent?: () => Promise<AuditRunProvenance[]>
  provenancePersist?: (runId: string, provenance: AuditRunProvenance) => Promise<void>
  listTemplates: () => Promise<StructureTemplate[]>
  getAppAbout: () => Promise<{ name: string; version: string }>
  checkForUpdates?: () => Promise<AppUpdateCheckResult>
  openExternalUrl?: (url: string) => Promise<void>
  setMenuLocale: (locale: 'en' | 'ar') => Promise<void>
  notifyShow: (payload: { title: string; body: string }) => Promise<{ shown: boolean }>
  predatory: {
    getList: () => Promise<PredatoryList>
    getStatus: () => Promise<PredatoryListMeta>
  }
}

export type ElectronApi = DesktopApi
