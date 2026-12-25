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
import {
  sanitizeManuscriptAuditStartRequest,
  type ManuscriptAuditProgressEvent,
  type ManuscriptAuditStartRequest
} from '../../shared/manuscript-audit-contract'
import type { PredatoryList, PredatoryListMeta, UpdateCheckResult } from '../../shared/predatory'
import type { LoadedSourceArtifact, SourceArtifact } from '../../shared/source-artifact'
import type { RaqimLookupRequest, RaqimResolveCandidate } from '../../shared/raqim-resolve'
import type { AuditReport, AuditRunProvenance } from '../../engine/manuscript/types'
import type { CslItem } from '../../engine/types'
import { setFetchTransport, tryValidateExternalUrl } from '../../engine/network/http'
import { HTML_FETCH_URL_POLICY, OA_FETCH_URL_POLICY } from '../../engine/network/url-policies'
import { MAX_VERIFICATION_ITEMS } from '../../shared/verification-limits'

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
  const chunkSize = 0x8000
  for (let i = 0; i < bytes.length; i += chunkSize) {
    binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize))
  }
  return btoa(binary)
}

function base64ToBytes(base64: string): Uint8Array {
  if (!base64) return new Uint8Array(0)
  const binary = atob(base64)
  const bytes = new Uint8Array(binary.length)
  for (let i = 0; i < binary.length; i++) {
    bytes[i] = binary.charCodeAt(i)
  }
  return bytes
}

function headersToPairs(headers?: HeadersInit): [string, string][] {
  if (!headers) return []
  const h = new Headers(headers)
  const pairs: [string, string][] = []
  h.forEach((value, key) => {
    pairs.push([key, value])
  })
  return pairs
}

async function encodeBodyBase64(body?: BodyInit | null): Promise<string | undefined> {
  if (body == null) return undefined
  if (typeof body === 'string') {
    return bytesToBase64(new TextEncoder().encode(body))
  }
  if (body instanceof Uint8Array) {
    return bytesToBase64(body)
  }
  if (body instanceof ArrayBuffer) {
    return bytesToBase64(new Uint8Array(body))
  }
  if (body instanceof URLSearchParams) {
    return bytesToBase64(new TextEncoder().encode(body.toString()))
  }
  if (body instanceof Blob) {
    return bytesToBase64(new Uint8Array(await body.arrayBuffer()))
  }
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
  for (const [k, v] of resp.headers) {
    responseHeaders.append(k, v)
  }

  const noBodyStatus = resp.status === 204 || resp.status === 205 || resp.status === 304
  const body = noBodyStatus ? null : (bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer)
  const response = new Response(body, {
    status: resp.status,
    statusText: resp.statusText,
    headers: responseHeaders
  })
  Object.defineProperty(response, 'url', { value: resp.url || url, configurable: true })
  return response
}

function asArrayBuffer(raw: ArrayBuffer | Uint8Array | number[]): ArrayBuffer {
  if (raw instanceof ArrayBuffer) return raw
  if (raw instanceof Uint8Array) {
    return raw.buffer.slice(raw.byteOffset, raw.byteOffset + raw.byteLength) as ArrayBuffer
  }
  return new Uint8Array(raw).buffer
}

function listenAsync<T>(eventName: string, handler: (payload: T) => void): () => void {
  let unlisten: (() => void) | null = null
  let disposed = false
  void listen<T>(eventName, (event) => handler(event.payload)).then((fn) => {
    if (disposed) {
      fn()
    } else {
      unlisten = fn
    }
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

  const activeAuditRuns = new Map<string, AbortController>()
  const auditProgressListeners = new Set<(event: ManuscriptAuditProgressEvent) => void>()
  const emitAuditProgress = (event: ManuscriptAuditProgressEvent): void => {
    for (const listener of auditProgressListeners) {
      listener(event)
    }
  }
  let cachedEncryptionAvailable = false
  void invoke<boolean>('secrets_is_encryption_available')
    .then((ok) => {
      cachedEncryptionAvailable = Boolean(ok)
    })
    .catch(() => {
      cachedEncryptionAvailable = false
    })

  const api: DesktopApi = {
    // ── File Dialogs ──────────────────────────────────────────────────────
    openFileDialog: (options) => invoke<string[] | null>('dialog_open_file', { options: options ?? {} }),
    saveFileDialog: (options) => invoke<string | null>('dialog_save_file', { options: options ?? {} }),

    // ── File I/O ──────────────────────────────────────────────────────────
    readFile: (filePath) => invoke<string>('fs_read_file', { filePath }),
    readFileBinary: async (filePath) => {
      const raw = await invoke<ArrayBuffer | Uint8Array | number[]>('fs_read_file_binary', { filePath })
      return asArrayBuffer(raw)
    },
    writeFile: (filePath, content) => invoke<void>('fs_write_file', { filePath, content }),

    // ── Presets & Settings ────────────────────────────────────────────────
    loadPresets: () => invoke<unknown[]>('presets_load'),
    savePresets: (presets) => invoke<void>('presets_save', { presets }),
    loadSettings: () => invoke<Record<string, unknown>>('settings_load'),
    saveSettings: (settings) => invoke<void>('settings_save', { settings }),

    // ── Theme ─────────────────────────────────────────────────────────────
    getSystemTheme: async () =>
      window.matchMedia?.('(prefers-color-scheme: dark)').matches ? 'dark' : 'light',
    setNativeTheme: async () => {
      // Handled via data-theme class in WebView2; kept for API parity.
    },
    onSystemThemeChanged: (callback) => {
      const mq = window.matchMedia?.('(prefers-color-scheme: dark)')
      if (!mq) return () => {}
      const listener = (e: MediaQueryListEvent) => callback(e.matches ? 'dark' : 'light')
      mq.addEventListener('change', listener)
      return () => mq.removeEventListener('change', listener)
    },

    // ── Menu & Close Guard ────────────────────────────────────────────────
    onMenuCommand: (callback) => listenAsync<AppMenuCommand>('menu:command', callback),
    onCloseRequested: (callback) => listenAsync<void>('app:close-requested', () => callback()),
    confirmClose: () => invoke<boolean>('app_confirm_close'),

    // ── Network & Registry (Bucket 2 TS via Rust SSRF-safe reqwest proxy) ─
    checkNetwork: () => invoke<NetworkStatus>('network_check'),
    searchJournals: async (query, rows) => {
      const q = query.trim().slice(0, 200)
      if (q.length < 2) return []
      const { searchJournalsCrossRef } = await import('../../engine/resolver/journal-search')
      return searchJournalsCrossRef(q, rows ?? 15)
    },
    verifyUnifiedRegistry: async (citations, maxItems) => {
      const items = (Array.isArray(citations) ? citations : []) as CslItem[]
      const cap = Math.min(MAX_VERIFICATION_ITEMS, Math.max(1, Math.floor(maxItems || MAX_VERIFICATION_ITEMS)))
      const { verifyUnifiedRegistryWithPatches } = await import('../../engine/verifier/verify-and-apply')
      return verifyUnifiedRegistryWithPatches(items, cap) as Promise<{
        nextCitations: unknown[]
        remainingMismatches: unknown[]
        layersByCitationId: Record<string, unknown>
      }>
    },
    lookupRaqimCandidates: async (request: RaqimLookupRequest): Promise<RaqimResolveCandidate[]> => {
      const { lookupRaqimCandidates } = await import('../../engine/resolver/raqim-resolve')
      return lookupRaqimCandidates(request)
    },
    resolveManuscriptRegistry: async (item) => {
      const { resolveRegistry } = await import('../../engine/manuscript/verify')
      return (await resolveRegistry(item as CslItem)) as {
        source: 'crossref' | 'pubmed' | 'openalex' | 'none'
        canonical: unknown | null
        l1: unknown
      }
    },
    alignManuscriptMetadata: async (userItem, canonical, source) => {
      const { alignMetadata } = await import('../../engine/manuscript/verify')
      return alignMetadata(userItem as CslItem, canonical as CslItem, source)
    },

    // ── Open Access (routed through Rust SSRF-safe proxy) ─────────────────
    unpaywall: async (doi, email) => {
      const url = new URL(`https://api.unpaywall.org/v2/${encodeURIComponent(doi.trim())}`)
      if (email?.trim()) url.searchParams.set('email', email.trim())
      const resp = await tauriProxyFetch(url.toString(), { headers: { accept: 'application/json' } }, false)
      if (resp.status === 422) {
        return { doi: doi.trim(), is_oa: false, best_oa_location: null, error: 'unpaywall_422' }
      }
      if (!resp.ok) throw new Error(`Unpaywall request failed: ${resp.status}`)
      return resp.json()
    },
    europePmcJatsByPmcid: async (pmcid) => {
      const normalized = pmcid.toUpperCase().replace(/^PMC/, '')
      const url = `https://www.ebi.ac.uk/europepmc/webservices/rest/PMC${normalized}/fullTextXML`
      const resp = await tauriProxyFetch(url, { headers: { accept: 'application/xml,text/xml' } }, false)
      if (!resp.ok) throw new Error(`Europe PMC request failed: ${resp.status}`)
      return { source: 'europe_pmc', url: resp.url || url, jatsXml: await resp.text() }
    },
    fetchOaUrl: async (rawUrl) => {
      const validated = tryValidateExternalUrl(rawUrl, OA_FETCH_URL_POLICY)
      if (!validated) {
        return { url: rawUrl, contentType: null, kind: 'unknown', text: '', blocked: true, status: 0 }
      }
      try {
        const resp = await tauriProxyFetch(
          validated.toString(),
          { headers: { accept: 'application/pdf,application/xml,text/xml,text/html;q=0.9,*/*;q=0.5' } },
          true,
          25 * 1024 * 1024
        )
        if (!resp.ok) {
          return { url: resp.url, contentType: null, kind: 'unknown', text: '', blocked: true, status: resp.status }
        }
        const contentType = resp.headers.get('content-type')
        const lower = (contentType ?? '').toLowerCase()
        if (lower.includes('application/pdf')) {
          return { url: resp.url, contentType, kind: 'pdf', pdfBytes: await resp.arrayBuffer() }
        }
        const text = await resp.text()
        const kind = lower.includes('xml') || text.trimStart().startsWith('<?xml')
          ? 'jats'
          : lower.includes('html') || /<\/(html|body)>/i.test(text)
            ? 'html'
            : 'unknown'
        return { url: resp.url, contentType, kind, text }
      } catch {
        return { url: validated.toString(), contentType: null, kind: 'unknown', text: '', blocked: true, status: 0 }
      }
    },
    fetchHtml: async (rawUrl) => {
      const validated = tryValidateExternalUrl(rawUrl, HTML_FETCH_URL_POLICY)
      if (!validated) {
        return { ok: false, status: 0, contentType: null, finalUrl: rawUrl, html: '', error: 'url_not_allowed' }
      }
      try {
        const resp = await tauriProxyFetch(
          validated.toString(),
          { headers: { accept: 'text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8' } },
          false,
          2 * 1024 * 1024
        )
        const contentType = resp.headers.get('content-type')
        return {
          ok: resp.ok,
          status: resp.status,
          contentType,
          finalUrl: resp.url || validated.toString(),
          html: resp.ok ? await resp.text() : ''
        }
      } catch (e) {
        return { ok: false, status: 0, contentType: null, finalUrl: rawUrl, html: '', error: (e as Error).message }
      }
    },

    // ── Native In-Process Maktab Core ─────────────────────────────────────
    maktabExtractDocxPath: (filePath) =>
      invoke<NativeExtractionBundle>('maktab_extract_docx_path', { filePath }),
    maktabExtractDocxBytes: (bytes) =>
      invoke<NativeExtractionBundle>('maktab_extract_docx_bytes', {
        bytes: Array.from(new Uint8Array(bytes))
      }),
    maktabExtractPdfPath: (filePath, options) =>
      invoke<NativeExtractionBundle>('maktab_extract_pdf_path', {
        filePath,
        ocrEnabled: options?.ocrEnabled,
        useLayoutPack: options?.useLayoutPack
      }),
    maktabExtractPdfBytes: (bytes, options) =>
      invoke<NativeExtractionBundle>('maktab_extract_pdf_bytes', {
        bytes: Array.from(new Uint8Array(bytes)),
        ocrEnabled: options?.ocrEnabled,
        useLayoutPack: options?.useLayoutPack
      }),
    maktabOcrStatus: () => invoke<MaktabOcrStatus>('maktab_ocr_status'),
    maktabOcrDownloadPack: (pack) => invoke<MaktabOcrStatus>('maktab_ocr_download_pack', { pack }),
    maktabOcrRemoveLayoutPack: () => invoke<MaktabOcrStatus>('maktab_ocr_remove_layout_pack'),
    onMaktabOcrDownloadProgress: (callback) =>
      listenAsync<MaktabOcrDownloadProgress>('maktab:ocr-download-progress', callback),
    maktabClassifyHeadings: (embedUrl, ir) =>
      invoke<{ ir: Record<string, unknown>; report: Record<string, unknown> }>(
        'maktab_classify_headings',
        { embedUrl, ir }
      ),
    maktabResolveCrossScript: (embedUrl, ir) =>
      invoke<{ ir: Record<string, unknown>; report: Record<string, unknown> }>(
        'maktab_resolve_cross_script',
        { embedUrl, ir }
      ),
    maktabRetrieveExcerpts: (embedUrl, chunks, query, maxExcerptChars) =>
      invoke<{ excerpt: string; pageHint?: string; rankedHits: Record<string, unknown>[] }>(
        'maktab_retrieve_excerpts',
        { embedUrl, chunks, query, maxExcerptChars }
      ),
    attachSourcePdf: (filePath) =>
      invoke<SourceArtifact>('maktab_attach_source_pdf', {
        filePath,
        ocrEnabled: true
      }),
    scanPapersFolder: () => invoke('papers_scan_folder'),
    identifyPaperPdf: (filePath) => invoke('maktab_identify_paper_pdf', { filePath }),
    extractionCacheInfo: () => invoke('maktab_cache_info'),
    clearExtractionCache: () => invoke('maktab_clear_cache'),

    // ── Secrets / LLM (OS Keyring + Rust reqwest) ─────────────────────────
    isEncryptionAvailable: () => invoke<boolean>('secrets_is_encryption_available'),
    hasLlmKey: () => invoke<boolean>('secrets_has_llm_key'),
    setLlmKey: (apiKey, options) =>
      invoke<void>('secrets_set_llm_key', {
        apiKey,
        allowShortPlaceholder: options?.allowShortPlaceholder ?? false
      }),
    clearLlmKey: () => invoke<void>('secrets_clear_llm_key'),
    llmChat: (config: LlmConfig, messages: LlmChatMessage[]) =>
      invoke<string>('llm_chat', { config, messages }),

    // ── Manuscript Audit (WebView2 TS Runner + Rust Persistence) ──────────
    loadManuscriptAuditPrefs: () => invoke<ManuscriptAuditPrefsV1>('manuscript_audit_load_prefs'),
    saveManuscriptAuditPrefs: (prefs) => invoke<void>('manuscript_audit_save_prefs', { prefs }),
    startManuscriptAudit: async (rawRequest: ManuscriptAuditStartRequest): Promise<AuditReport | null> => {
      const request = sanitizeManuscriptAuditStartRequest(rawRequest)
      if (!request) throw new Error('Invalid manuscript audit request')

      const prev = activeAuditRuns.get(request.runId)
      if (prev) prev.abort()
      const controller = new AbortController()
      activeAuditRuns.set(request.runId, controller)

      const [
        { ManuscriptAuditInputError, runManuscriptAudit },
        { AuditTrailRecorder, withAuditTrail },
        { mergePriorRuns },
        { alignMetadata, resolveRegistry }
      ] = await Promise.all([
        import('../../engine/manuscript/audit-runner'),
        import('../../engine/manuscript/audit-trail'),
        import('../../engine/manuscript/prior-runs'),
        import('../../engine/manuscript/verify')
      ])

      const recorder = new AuditTrailRecorder(request.runId)
      const about = await api.getAppAbout().catch(() => ({ name: 'Nassila', version: '3.0.0' }))
      cachedEncryptionAvailable = await invoke<boolean>('secrets_is_encryption_available').catch(
        () => cachedEncryptionAvailable
      )

      const baseServices = {
        appVersion: about.version,
        resolveRegistry,
        alignMetadata,
        europePmcJats: (pmcid: string) => api.europePmcJatsByPmcid(pmcid),
        unpaywall: (doi: string, email: string | undefined) => api.unpaywall(doi, email),
        fetchOaUrl: (url: string) => api.fetchOaUrl(url),
        encryptionAvailable: () => cachedEncryptionAvailable,
        llmChat: (config: LlmConfig, messages: LlmChatMessage[]) => api.llmChat(config, messages),
        loadSourceArtifact: async (artifact: SourceArtifact): Promise<LoadedSourceArtifact> => {
          const res = await invoke<{
            status: 'ready' | 'changed' | 'missing'
            actualSha256?: string
            text?: string
          }>('maktab_load_source_artifact', {
            filePath: artifact.path,
            expectedSha256: artifact.sha256
          })
          if (res.status === 'ready') {
            return { status: 'ready', artifact, text: res.text ?? '' }
          }
          if (res.status === 'changed') {
            return { status: 'changed', artifact, actualSha256: res.actualSha256 ?? '' }
          }
          return { status: 'missing', artifact }
        }
      }
      const services = withAuditTrail(baseServices, recorder, request.runId)

      try {
        const persisted = await invoke<AuditRunProvenance[]>('provenance_read_recent').catch(() => [])
        const mergedPriorRuns = mergePriorRuns(request.priorRuns, persisted)
        const runRequest =
          mergedPriorRuns.length > 0 ? { ...request, priorRuns: mergedPriorRuns } : request

        const report = await runManuscriptAudit(runRequest, services, {
          signal: controller.signal,
          onProgress: (event) => {
            if (activeAuditRuns.get(request.runId) === controller && !controller.signal.aborted) {
              emitAuditProgress(event)
            }
          },
          recorder
        })

        await invoke('provenance_persist', {
          runId: runRequest.runId,
          provenance: {
            runId: runRequest.runId,
            generatedAt: report.generatedAt,
            appVersion: report.appVersion,
            promptContractVersion: report.promptContractVersion,
            ...(runRequest.bibKeyFilter !== undefined ? { bibKeyFilter: runRequest.bibKeyFilter } : {})
          }
        }).catch(() => {})

        await invoke('audit_trail_write', {
          runId: request.runId,
          content: recorder.toNdjson()
        }).catch(() => {})

        emitAuditProgress({
          runId: request.runId,
          kind: 'completed',
          report,
          bibKeyFilter: request.bibKeyFilter
        })
        return report
      } catch (error) {
        if (controller.signal.aborted || (error instanceof Error && error.name === 'AbortError')) {
          emitAuditProgress({ runId: request.runId, kind: 'cancelled' })
          return null
        }
        const message = error instanceof ManuscriptAuditInputError
          ? error.code
          : error instanceof Error
            ? error.message
            : String(error)
        emitAuditProgress({ runId: request.runId, kind: 'failed', message })
        throw error
      } finally {
        if (activeAuditRuns.get(request.runId) === controller) {
          activeAuditRuns.delete(request.runId)
        }
      }
    },
    cancelManuscriptAudit: async (runId) => {
      const active = activeAuditRuns.get(runId)
      if (!active) return false
      active.abort()
      activeAuditRuns.delete(runId)
      emitAuditProgress({ runId, kind: 'cancelled' })
      return true
    },
    readAuditTrail: (runId) => invoke<string | null>('audit_trail_read', { runId }),
    exportAuditTrailBundle: async (runId, report) => {
      const target = await api.saveFileDialog({
        defaultPath: `audit-trail-${runId}.json`,
        filters: [{ name: 'JSON', extensions: ['json'] }]
      })
      if (!target) return null
      const trail = await api.readAuditTrail(runId)
      await api.writeFile(target, JSON.stringify({ runId, report, trail }, null, 2))
      return target
    },
    onManuscriptAuditProgress: (callback) => {
      auditProgressListeners.add(callback)
      const unlistenRemote = listenAsync<ManuscriptAuditProgressEvent>(
        'manuscript-audit:progress',
        callback
      )
      return () => {
        auditProgressListeners.delete(callback)
        unlistenRemote()
      }
    },

    // ── Templates & About & Locale & Notify ───────────────────────────────
    listTemplates: () => invoke<StructureTemplate[]>('templates_list'),
    saveTemplate: (template) => invoke<void>('templates_save', { template }),
    deleteTemplate: (id) => invoke<void>('templates_delete', { id }),
    getAppAbout: () => invoke<{ name: string; version: string }>('app_get_about'),
    checkForUpdates: () => invoke<AppUpdateCheckResult>('app_check_for_updates'),
    openExternalUrl: (url) => invoke<void>('app_open_external_url', { url }),
    setMenuLocale: (locale) => invoke<void>('app_set_menu_locale', { locale }),
    notifyShow: (payload) => invoke<{ shown: boolean }>('notify_show', { payload }),

    // ── Predatory List (bundled baseline in 3.0.0) ────────────────────────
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
      },
      checkForUpdates: async (): Promise<UpdateCheckResult> => {
        const list = await bundledPredatoryPromise
        return {
          upToDate: true,
          remoteVersion: list.version,
          localVersion: list.version,
          updateAvailable: false
        }
      },
      applyUpdate: async () => {
        const list = await bundledPredatoryPromise
        const meta = await api.predatory.getStatus()
        return { meta, list }
      }
    },

    // ── Webpage / Wayback / Enhance / Identifiers ─────────────────────────
    resolveWebpageMetadata: async (rawUrl) => {
      const { resolveWebpageMetadata } = await import('../../engine/resolver/webpage-metadata')
      return resolveWebpageMetadata(rawUrl.trim())
    },
    checkWaybackAvailability: async (rawUrl) => {
      const { queryWaybackSnapshot } = await import('../../engine/resolver/webpage-metadata')
      return queryWaybackSnapshot(rawUrl.trim())
    },
    enhanceCitations: async (items) => {
      const { enhanceCitationsOnline } = await import('../../engine/autocorrect/enhance')
      const list = (Array.isArray(items) ? items : []).slice(0, MAX_VERIFICATION_ITEMS) as CslItem[]
      return enhanceCitationsOnline(list)
    },
    resolveIdentifiers: async (inputs) => {
      const { batchResolve } = await import('../../engine/resolver/index')
      return batchResolve(inputs)
    }
  }

  window.api = api
}
