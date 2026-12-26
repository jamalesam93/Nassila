import { invoke } from '@tauri-apps/api/core'
import { listen } from '@tauri-apps/api/event'
import type {
  AppUpdateCheckResult,
  DesktopApi,
  LlmChatMessage,
  LlmConfig,
  MaktabOcrDownloadProgress,
  MaktabOcrStatus,
  NativeExtractionBundle,
  NetworkStatus,
  StructureTemplate
} from '../../shared/desktop-api'
import type { AppMenuCommand } from '../../shared/app-menu-commands'
import type { ManuscriptAuditPrefsV1 } from '../../shared/manuscript-audit-prefs'
import type { PredatoryList, PredatoryListMeta } from '../../shared/predatory'
import type { LoadedSourceArtifact, SourceArtifact } from '../../shared/source-artifact'
import type { DocumentIr } from '../../engine/manuscript/ir-adapter'
import type { AuditRunProvenance } from '../../engine/manuscript/types'
import { setFetchTransport, tryValidateExternalUrl } from '../../engine/network/http'

interface ProxyFetchResponse {
  ok: boolean
  status: number
  statusText: string
  url: string
  headers: [string, string][]
  bodyBase64: string
}

function bytesToBase64(bytes: Uint8Array): string {
  let binary = ''
  for (let i = 0; i < bytes.length; i += 0x8000) {
    binary += String.fromCharCode(...bytes.subarray(i, i + 0x8000))
  }
  return btoa(binary)
}

function base64ToBytes(base64: string): Uint8Array {
  if (!base64) return new Uint8Array(0)
  const binary = atob(base64)
  const bytes = new Uint8Array(binary.length)
  for (let i = 0; i < binary.length; i++) bytes[i] = binary.charCodeAt(i)
  return bytes
}

function headersToPairs(headers?: HeadersInit): [string, string][] {
  if (!headers) return []
  const pairs: [string, string][] = []
  new Headers(headers).forEach((v, k) => pairs.push([k, v]))
  return pairs
}

async function encodeBodyBase64(body?: BodyInit | null): Promise<string | undefined> {
  if (body == null) return undefined
  if (typeof body === 'string') return bytesToBase64(new TextEncoder().encode(body))
  if (body instanceof Uint8Array) return bytesToBase64(body)
  if (body instanceof ArrayBuffer) return bytesToBase64(new Uint8Array(body))
  if (body instanceof URLSearchParams) return bytesToBase64(new TextEncoder().encode(body.toString()))
  if (body instanceof Blob) return bytesToBase64(new Uint8Array(await body.arrayBuffer()))
  return undefined
}

async function tauriProxyFetch(
  input: string | URL,
  init: RequestInit = {},
  allowHttp = false,
  maxBytes?: number
): Promise<Response> {
  const url = typeof input === 'string' ? input : input.toString()
  const resp = await invoke<ProxyFetchResponse>('http_proxy_fetch', {
    request: {
      url,
      method: init.method ?? 'GET',
      headers: headersToPairs(init.headers),
      bodyBase64: await encodeBodyBase64(init.body),
      allowHttp,
      maxBytes
    }
  })

  const bytes = base64ToBytes(resp.bodyBase64)
  const responseHeaders = new Headers()
  for (const [k, v] of resp.headers) responseHeaders.append(k, v)
  const noBody = resp.status === 204 || resp.status === 205 || resp.status === 304
  const body = noBody ? null : (bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer)
  const response = new Response(body, { status: resp.status, statusText: resp.statusText, headers: responseHeaders })
  Object.defineProperty(response, 'url', { value: resp.url || url, configurable: true })
  return response
}

function asArrayBuffer(raw: ArrayBuffer | Uint8Array | number[]): ArrayBuffer {
  if (raw instanceof ArrayBuffer) return raw
  if (raw instanceof Uint8Array) return raw.buffer.slice(raw.byteOffset, raw.byteOffset + raw.byteLength) as ArrayBuffer
  return new Uint8Array(raw).buffer
}

function listenAsync<T>(eventName: string, handler: (payload: T) => void): () => void {
  let unlisten: (() => void) | null = null
  let disposed = false
  void listen<T>(eventName, (event) => handler(event.payload)).then((fn) => {
    if (disposed) fn()
    else unlisten = fn
  })
  return () => {
    disposed = true
    unlisten?.()
  }
}

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && '__TAURI_INTERNALS__' in window
}

export function installTauriBridge(): void {
  if (!isTauriRuntime()) return

  setFetchTransport((input, init) => tauriProxyFetch(input, init, false))

  const bundledPredatoryPromise = import('../../engine/predatory/data.json').then(
    (m) => m.default as unknown as PredatoryList
  )

  const api: DesktopApi = {
    openFileDialog: (options) => invoke<string[] | null>('dialog_open_file', { options: options ?? {} }),
    saveFileDialog: (options) => invoke<string | null>('dialog_save_file', { options: options ?? {} }),
    readFile: (filePath) => invoke<string>('fs_read_file', { filePath }),
    readFileBinary: async (filePath) => asArrayBuffer(await invoke<ArrayBuffer | Uint8Array | number[]>('fs_read_file_binary', { filePath })),
    writeFile: (filePath, content) => invoke<void>('fs_write_file', { filePath, content }),
    loadPresets: () => invoke<unknown[]>('config_read', { key: 'presets' }),
    savePresets: (presets) => invoke<void>('config_write', { key: 'presets', value: presets }),
    loadSettings: () => invoke<Record<string, unknown>>('config_read', { key: 'settings' }),
    saveSettings: (settings) => invoke<void>('config_write', { key: 'settings', value: settings }),
    getSystemTheme: async () => (window.matchMedia?.('(prefers-color-scheme: dark)').matches ? 'dark' : 'light'),
    setNativeTheme: async () => {},
    onSystemThemeChanged: (callback) => {
      const mq = window.matchMedia?.('(prefers-color-scheme: dark)')
      if (!mq) return () => {}
      const listener = (e: MediaQueryListEvent) => callback(e.matches ? 'dark' : 'light')
      mq.addEventListener('change', listener)
      return () => mq.removeEventListener('change', listener)
    },
    onMenuCommand: (callback) => listenAsync<AppMenuCommand>('menu:command', callback),
    onCloseRequested: (callback) => listenAsync<void>('app:close-requested', () => callback()),
    confirmClose: () => invoke<boolean>('app_confirm_close'),
    checkNetwork: () => invoke<NetworkStatus>('network_check'),
    unpaywall: async (doi, email) => {
      const url = new URL(`https://api.unpaywall.org/v2/${encodeURIComponent(doi.trim())}`)
      if (email?.trim()) url.searchParams.set('email', email.trim())
      const resp = await tauriProxyFetch(url.toString(), { headers: { accept: 'application/json' } }, false)
      if (resp.status === 422) return { doi: doi.trim(), is_oa: false, best_oa_location: null, error: 'unpaywall_422' }
      if (!resp.ok) throw new Error(`Unpaywall request failed: ${resp.status}`)
      return resp.json()
    },
    europePmcJatsByPmcid: async (pmcid) => {
      const url = `https://www.ebi.ac.uk/europepmc/webservices/rest/PMC${pmcid.toUpperCase().replace(/^PMC/, '')}/fullTextXML`
      const resp = await tauriProxyFetch(url, { headers: { accept: 'application/xml,text/xml' } }, false)
      if (!resp.ok) throw new Error(`Europe PMC request failed: ${resp.status}`)
      return { source: 'europe_pmc', url: resp.url || url, jatsXml: await resp.text() }
    },
    fetchOaUrl: async (rawUrl) => {
      const validated = tryValidateExternalUrl(rawUrl, { allowHttp: true })
      if (!validated) return { url: rawUrl, contentType: null, kind: 'unknown', text: '', blocked: true, status: 0 }
      try {
        const resp = await tauriProxyFetch(
          validated.toString(),
          { headers: { accept: 'application/pdf,application/xml,text/xml,text/html;q=0.9,*/*;q=0.5' } },
          true,
          25 * 1024 * 1024
        )
        if (!resp.ok) return { url: resp.url, contentType: null, kind: 'unknown', text: '', blocked: true, status: resp.status }
        const contentType = resp.headers.get('content-type')
        const lower = (contentType ?? '').toLowerCase()
        if (lower.includes('application/pdf')) return { url: resp.url, contentType, kind: 'pdf', pdfBytes: await resp.arrayBuffer() }
        const text = await resp.text()
        const kind = lower.includes('xml') || text.trimStart().startsWith('<?xml') ? 'jats' : lower.includes('html') || /<\/(html|body)>/i.test(text) ? 'html' : 'unknown'
        return { url: resp.url, contentType, kind, text }
      } catch {
        return { url: validated.toString(), contentType: null, kind: 'unknown', text: '', blocked: true, status: 0 }
      }
    },
    maktabExtractDocxPath: (filePath) => invoke<NativeExtractionBundle>('maktab_extract_docx_path', { filePath }),
    maktabExtractDocxBytes: (bytes) => invoke<NativeExtractionBundle>('maktab_extract_docx_bytes', { bytes: Array.from(new Uint8Array(bytes)) }),
    maktabExtractPdfPath: (filePath, options) =>
      invoke<NativeExtractionBundle>('maktab_extract_pdf_path', { filePath, ocrEnabled: options?.ocrEnabled, useLayoutPack: options?.useLayoutPack }),
    maktabExtractPdfBytes: (bytes, options) =>
      invoke<NativeExtractionBundle>('maktab_extract_pdf_bytes', { bytes: Array.from(new Uint8Array(bytes)), ocrEnabled: options?.ocrEnabled, useLayoutPack: options?.useLayoutPack }),
    maktabAnalyzeText: (text) => invoke<NativeExtractionBundle>('maktab_analyze_text', { text }),
    maktabOcrStatus: () => invoke<MaktabOcrStatus>('maktab_ocr_status'),
    maktabOcrDownloadPack: (pack) => invoke<MaktabOcrStatus>('maktab_ocr_download_pack', { pack }),
    maktabOcrRemoveLayoutPack: () => invoke<MaktabOcrStatus>('maktab_ocr_remove_layout_pack'),
    onMaktabOcrDownloadProgress: (callback) => listenAsync<MaktabOcrDownloadProgress>('maktab:ocr-download-progress', callback),
    maktabEmbedPing: (embedUrl) => invoke<boolean>('maktab_embed_ping', { embedUrl }),
    maktabClassifyHeadings: (embedUrl, ir) => invoke<{ ir: DocumentIr; report: Record<string, unknown> }>('maktab_classify_headings', { embedUrl, ir }),
    maktabResolveCrossScript: (embedUrl, ir) => invoke<{ ir: DocumentIr; report: Record<string, unknown> }>('maktab_resolve_cross_script', { embedUrl, ir }),
    maktabRetrieveForSource: (embedUrl, sourceHash, sourceText, pageBoundaries, query, maxExcerptChars) =>
      invoke<{ excerpt: string; pageHint?: string; rankedHits: Record<string, unknown>[] }>('maktab_retrieve_for_source', {
        embedUrl,
        sourceHash,
        sourceText,
        pageBoundaries,
        query,
        maxExcerptChars
      }),
    attachSourcePdf: (filePath) => invoke<SourceArtifact>('maktab_attach_source_pdf', { filePath, ocrEnabled: true }),
    loadSourceArtifact: async (artifact: SourceArtifact): Promise<LoadedSourceArtifact> => {
      const res = await invoke<{ status: 'ready' | 'changed' | 'missing'; actualSha256?: string; text?: string }>('maktab_load_source_artifact', {
        filePath: artifact.path,
        expectedSha256: artifact.sha256
      })
      if (res.status === 'ready') return { status: 'ready', artifact, text: res.text ?? '' }
      if (res.status === 'changed') return { status: 'changed', artifact, actualSha256: res.actualSha256 ?? '' }
      return { status: 'missing', artifact }
    },
    scanPapersFolder: () => invoke('papers_scan_folder'),
    identifyPaperPdf: (filePath) => invoke('maktab_identify_paper_pdf', { filePath }),
    extractionCacheInfo: () => invoke('maktab_cache_info'),
    clearExtractionCache: () => invoke('maktab_clear_cache'),
    isEncryptionAvailable: () => invoke<boolean>('secrets_is_encryption_available'),
    hasLlmKey: () => invoke<boolean>('secrets_has_llm_key'),
    setLlmKey: (apiKey, options) =>
      invoke<void>('secrets_set_llm_key', { apiKey, allowShortPlaceholder: options?.allowShortPlaceholder ?? false }),
    clearLlmKey: () => invoke<void>('secrets_clear_llm_key'),
    llmChat: (config: LlmConfig, messages: LlmChatMessage[]) => invoke<string>('llm_chat', { config, messages }),
    loadManuscriptAuditPrefs: () => invoke<ManuscriptAuditPrefsV1>('config_read', { key: 'manuscript-audit-prefs' }),
    saveManuscriptAuditPrefs: (prefs) => invoke<void>('config_write', { key: 'manuscript-audit-prefs', value: prefs }),
    auditTrailWrite: (runId, content) => invoke<void>('audit_trail_write', { runId, content }),
    provenanceReadRecent: () => invoke<AuditRunProvenance[]>('provenance_read_recent'),
    provenancePersist: (runId, provenance) => invoke<void>('provenance_persist', { runId, provenance }),
    listTemplates: () => invoke<StructureTemplate[]>('templates_list'),
    getAppAbout: () => invoke<{ name: string; version: string }>('app_get_about'),
    checkForUpdates: () => invoke<AppUpdateCheckResult>('app_check_for_updates'),
    openExternalUrl: (url) => invoke<void>('app_open_external_url', { url }),
    setMenuLocale: (locale) => invoke<void>('app_set_menu_locale', { locale }),
    notifyShow: (payload) => invoke<{ shown: boolean }>('notify_show', { payload }),
    predatory: {
      getList: () => bundledPredatoryPromise,
      getStatus: async (): Promise<PredatoryListMeta> => {
        const list = await bundledPredatoryPromise
        return {
          version: list.version,
          sourceUrl: list.sourceUrl,
          fetchedAt: null,
          lastCheckedAt: null,
          lastNetworkAttemptAt: null,
          etag: null,
          entryCount: list.journals.length + list.publishers.length,
          origin: 'bundled',
          updateAvailablePending: false,
          remoteFingerprint: null
        }
      }
    }
  }

  window.api = api
}
