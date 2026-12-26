import { useCallback, useEffect, useMemo, useRef, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { LuUpload } from 'react-icons/lu'
import { useAppCommands } from '../../hooks/use-app-commands'
import { useBibliographyBridge } from '../../hooks/use-bibliography-bridge'
import { pushToast } from '../../lib/notify'
import { useCitationStore } from '../../stores/citation-store'
import { useManuscriptAuditStore } from '../../stores/manuscript-audit-store'
import { useShellStore } from '../../stores/shell-store'
import { previewManuscript } from '../../utils/manuscript-preview'
import { Icon } from '../ui/icon'

interface LoopEditorPaneProps {
  running: boolean
  onRun: () => void
  onCancel: () => void
  focusMode?: boolean
}

export default function LoopEditorPane({
  running,
  onRun,
  onCancel,
  focusMode = false
}: LoopEditorPaneProps) {
  const { t } = useTranslation()

  const raw = useManuscriptAuditStore((s) => s.rawManuscriptText)
  const setRaw = useManuscriptAuditStore((s) => s.setRawManuscriptText)
  const report = useManuscriptAuditStore((s) => s.report)
  const step = useManuscriptAuditStore((s) => s.step)
  const auditProgress = useManuscriptAuditStore((s) => s.auditProgress)
  const importProgress = useManuscriptAuditStore((s) => s.importProgress)
  const error = useManuscriptAuditStore((s) => s.error)
  const reviewNotice = useManuscriptAuditStore((s) => s.reviewNotice)
  const setReviewNotice = useManuscriptAuditStore((s) => s.setReviewNotice)
  const networkStatus = useCitationStore((s) => s.networkStatus)
  const auditReferenceSource = useManuscriptAuditStore((s) => s.auditReferenceSource)
  const setAuditReferenceSource = useManuscriptAuditStore((s) => s.setAuditReferenceSource)
  const bibliographyCount = useCitationStore((s) => s.citations.length)
  const manuscriptSourceFormat = useManuscriptAuditStore((s) => s.manuscriptSourceFormat)
  const documentIr = useManuscriptAuditStore((s) => s.documentIr)
  const irTextSignature = useManuscriptAuditStore((s) => s.irTextSignature)
  const setDocumentBundle = useManuscriptAuditStore((s) => s.setDocumentBundle)
  const embedEnabled = useManuscriptAuditStore((s) => s.embedEnabled)
  const embedBaseUrl = useManuscriptAuditStore((s) => s.embedBaseUrl)
  const selectedTemplateId = useManuscriptAuditStore((s) => s.selectedTemplateId)
  const setSelectedTemplateId = useManuscriptAuditStore((s) => s.setSelectedTemplateId)
  const templateStrict = useManuscriptAuditStore((s) => s.templateStrict)
  const setTemplateStrict = useManuscriptAuditStore((s) => s.setTemplateStrict)
  const templates = useManuscriptAuditStore((s) => s.templates)

  const { importManuscript, importManuscriptFromFile, importManuscriptFromPath } = useAppCommands()
  const { exportManuscriptRefsToBibliography } = useBibliographyBridge()
  const setLoopTab = useShellStore((s) => s.setLoopTab)
  const manuscriptJumpTarget = useShellStore((s) => s.manuscriptJumpTarget)
  const clearManuscriptJumpTarget = useShellStore((s) => s.clearManuscriptJumpTarget)

  const textareaRef = useRef<HTMLTextAreaElement>(null)
  const [dragOver, setDragOver] = useState(false)
  const [bridgeMessage, setBridgeMessage] = useState<string | null>(null)

  useEffect(() => {
    if (!manuscriptJumpTarget) return
    const el = textareaRef.current
    if (!el) return

    const { offset, length } = manuscriptJumpTarget
    const clampedStart = Math.max(0, Math.min(offset, raw.length))
    const clampedEnd = Math.max(clampedStart, Math.min(clampedStart + length, raw.length))

    el.focus()
    el.setSelectionRange(clampedStart, clampedEnd)

    // Measure exact wrapped Y position of `clampedStart` via a detached mirror matching textarea metrics.
    const cs = window.getComputedStyle(el)
    if (el.clientWidth > 0 && cs.fontFamily) {
      const mirror = document.createElement('div')
      mirror.style.position = 'fixed'
      mirror.style.top = '-9999px'
      mirror.style.left = '-9999px'
      mirror.style.visibility = 'hidden'
      mirror.style.whiteSpace = 'pre-wrap'
      mirror.style.overflowWrap = 'break-word'
      mirror.style.wordBreak = 'break-word'
      mirror.style.boxSizing = cs.boxSizing
      mirror.style.width = `${el.clientWidth}px`
      mirror.style.fontFamily = cs.fontFamily
      mirror.style.fontSize = cs.fontSize
      mirror.style.fontWeight = cs.fontWeight
      mirror.style.lineHeight = cs.lineHeight
      mirror.style.letterSpacing = cs.letterSpacing
      mirror.style.paddingLeft = cs.paddingLeft
      mirror.style.paddingRight = cs.paddingRight
      mirror.style.paddingTop = cs.paddingTop
      mirror.style.paddingBottom = '0px'
      mirror.dir = el.dir || 'auto'
      mirror.textContent = raw.slice(0, clampedStart)
      const marker = document.createElement('span')
      marker.textContent = '\u200b'
      mirror.appendChild(marker)
      document.body.appendChild(mirror)
      const targetTop = Math.max(0, marker.offsetTop - 20)
      document.body.removeChild(mirror)
      el.scrollTop = targetTop
    } else if (raw.length > 0 && el.scrollHeight > el.clientHeight) {
      el.scrollTop = Math.floor((clampedStart / raw.length) * el.scrollHeight)
    }

    clearManuscriptJumpTarget()
  }, [clearManuscriptJumpTarget, manuscriptJumpTarget, raw])

  useEffect(() => {
    if (!raw.trim() || irTextSignature === raw || !window.api?.maktabAnalyzeText) return
    let cancelled = false
    const timer = setTimeout(() => {
      void window.api
        .maktabAnalyzeText?.(raw)
        .then((bundle) => {
          if (cancelled || !bundle) return
          if (useManuscriptAuditStore.getState().rawManuscriptText !== raw) return
          setDocumentBundle(raw, bundle)
          if (embedEnabled && embedBaseUrl.trim() && window.api.maktabClassifyHeadings) {
            void window.api
              .maktabClassifyHeadings(embedBaseUrl.trim(), bundle.ir)
              .then((res) => {
                if (!cancelled && useManuscriptAuditStore.getState().irTextSignature === raw) {
                  setDocumentBundle(raw, { ...bundle, ir: res.ir })
                }
              })
              .catch(() => {})
          }
        })
        .catch(() => {})
    }, 220)
    return () => {
      cancelled = true
      clearTimeout(timer)
    }
  }, [embedBaseUrl, embedEnabled, irTextSignature, raw, setDocumentBundle])

  const preview = useMemo(
    () =>
      previewManuscript(raw, {
        auditReferenceSource,
        bibliographyCount,
        documentIr,
        irTextSignature
      }),
    [auditReferenceSource, bibliographyCount, documentIr, irTextSignature, raw]
  )

  const hasEmbeddedReferences = useMemo(() => {
    if (!raw.trim()) return false
    if (preview.ok && preview.referenceSource === 'embedded') return true
    if (documentIr && irTextSignature === raw) {
      return documentIr.reference_sections.some((s) => s.entries.length > 0)
    }
    return false
  }, [documentIr, irTextSignature, preview, raw])

  const handleExportRefs = useCallback(async () => {
    setBridgeMessage(null)
    const result = await exportManuscriptRefsToBibliography(raw)
    if (!result.ok) {
      if (result.reason === 'no_references') {
        setBridgeMessage(t('loop.previewNoReferences'))
      } else if (result.reason === 'no_parsed_items') {
        setBridgeMessage(t('loop.exportRefsNoItems'))
      }
      return
    }
    setBridgeMessage(t('loop.exportRefsDone', { count: result.count }))
    pushToast('success', t('notifications.bridgeComplete', { count: result.count }))
  }, [exportManuscriptRefsToBibliography, raw, t])

  const onDrop = useCallback(
    (e: React.DragEvent) => {
      e.preventDefault()
      setDragOver(false)
      const file = e.dataTransfer.files[0]
      if (!file) return
      const legacyPath = (file as File & { path?: string }).path
      if (legacyPath) {
        void importManuscriptFromPath(legacyPath)
      } else {
        void importManuscriptFromFile(file)
      }
    },
    [importManuscriptFromFile, importManuscriptFromPath]
  )

  return (
    <section
      className="flex min-h-0 flex-1 flex-col overflow-hidden bg-background"
      onDragOver={(e) => {
        e.preventDefault()
        setDragOver(true)
      }}
      onDragLeave={() => setDragOver(false)}
      onDrop={onDrop}
    >
      {/* Active transient banners only (zero permanent noise!) */}
      {running ? (
        <div className="flex shrink-0 items-center justify-between gap-3 border-b border-border bg-surface-elevated px-6 py-2 text-xs">
          <div className="flex items-center gap-2 text-foreground">
            <span
              className="inline-block h-2 w-2 animate-pulse rounded-full bg-primary motion-reduce:animate-none"
              aria-hidden="true"
            />
            <span className="font-medium">{t('manuscriptAudit.phase.' + step)}</span>
            {auditProgress && auditProgress.total > 0 ? (
              <span className="rounded-md bg-surface px-2 py-0.5 font-mono text-xs text-muted-foreground tabular-nums">
                {t('manuscriptAudit.progress', {
                  processed: auditProgress.processed,
                  total: auditProgress.total
                })}
              </span>
            ) : null}
          </div>
          <button
            type="button"
            className="rounded-lg border border-border bg-surface px-2.5 py-1 text-xs font-medium text-foreground hover:bg-accent"
            onClick={() => onCancel()}
          >
            {t('manuscriptAudit.cancel')}
          </button>
        </div>
      ) : null}

      {importProgress ? (
        <p
          className="shrink-0 border-b border-border bg-surface-elevated px-6 py-2 text-xs text-foreground"
          role="status"
          aria-live="polite"
        >
          {importProgress.phase === 'reading'
            ? t('manuscriptAudit.importingReading')
            : importProgress.phase === 'checking'
              ? t('manuscriptAudit.importingChecking')
              : (() => {
                  const percent =
                    importProgress.total > 0
                      ? Math.min(
                          100,
                          Math.round((importProgress.processed / importProgress.total) * 100)
                        )
                      : 0
                  let eta = ''
                  if (
                    importProgress.processed > 0 &&
                    importProgress.total > importProgress.processed &&
                    importProgress.elapsedMs > 0
                  ) {
                    const msPerPage = importProgress.elapsedMs / importProgress.processed
                    const remainingMs =
                      msPerPage * (importProgress.total - importProgress.processed)
                    const minutes = Math.max(1, Math.ceil(remainingMs / 60_000))
                    eta = t('manuscriptAudit.importingOcrEta', { minutes })
                  }
                  return (
                    <>
                      {t('manuscriptAudit.importingOcr', {
                        processed: importProgress.processed,
                        total: importProgress.total,
                        percent
                      })}
                      {eta}
                      {importProgress.total > 0 ? (
                        <span
                          className="mt-1.5 block h-1 overflow-hidden rounded-full bg-border"
                          aria-hidden
                        >
                          <span
                            className="block h-full rounded-full bg-primary transition-[width] duration-300"
                            style={{ width: `${percent}%` }}
                          />
                        </span>
                      ) : null}
                    </>
                  )
                })()}
        </p>
      ) : null}

      {error ? (
        <p className="shrink-0 border-b border-border border-s-2 border-s-verdict-fail bg-verdict-fail-soft px-6 py-2 text-xs text-verdict-fail">
          {error}
        </p>
      ) : null}

      {reviewNotice ? (
        <div className="flex shrink-0 items-start gap-2 border-b border-border border-s-2 border-s-verdict-warn bg-verdict-warn-soft px-6 py-2 text-xs text-verdict-warn">
          <p className="min-w-0 flex-1">{reviewNotice}</p>
          <button
            type="button"
            aria-label={t('manuscriptAudit.dismissReview')}
            className="shrink-0 rounded px-1 text-xs leading-none hover:bg-accent"
            onClick={() => setReviewNotice(null)}
          >
            ×
          </button>
        </div>
      ) : null}

      {networkStatus === 'offline' ? (
        <p className="shrink-0 border-b border-border border-s-2 border-s-verdict-warn bg-verdict-warn-soft px-6 py-2 text-xs text-verdict-warn">
          {t('loop.offlineHint')}
        </p>
      ) : null}

      {/* Centered Editorial Studio Paper Canvas */}
      <div
        className={[
          'mx-auto flex min-h-0 w-full flex-1 flex-col px-6 py-5',
          focusMode ? 'max-w-[74ch] pt-12' : 'max-w-3xl',
          dragOver ? 'bg-accent-warm-soft/30' : ''
        ].join(' ')}
      >
        {!focusMode && !raw.trim() && !running ? (
          <div className="mb-3 flex flex-wrap items-center justify-between gap-3 rounded-xl border border-dashed border-border bg-surface-elevated px-4 py-3">
            <div>
              <p className="text-sm font-medium text-foreground">{t('shell.dropCanvasTitle')}</p>
              <p className="text-xs text-muted-foreground">{t('shell.dropCanvasHint')}</p>
            </div>
            <button
              type="button"
              onClick={() => void importManuscript()}
              className="inline-flex items-center gap-1.5 rounded-lg border border-border bg-surface px-3 py-1.5 text-xs font-medium text-foreground transition-colors hover:bg-accent focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
            >
              <Icon icon={LuUpload} size={14} />
              <span>{t('loop.importManuscript')}</span>
            </button>
          </div>
        ) : null}

        <textarea
          ref={textareaRef}
          className="font-prose min-h-[220px] w-full max-w-none flex-1 resize-none rounded-xl border border-border bg-surface-elevated px-6 py-5 text-[15px] leading-7 text-foreground shadow-sm placeholder:text-muted-foreground/65 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
          dir={raw.trim() ? 'auto' : undefined}
          value={raw}
          onChange={(e) => setRaw(e.target.value)}
          onKeyDown={(e) => {
            if ((e.ctrlKey || e.metaKey) && e.key === 'Enter') {
              e.preventDefault()
              if (preview.ok && !running) onRun()
            }
          }}
          placeholder={t('manuscriptAudit.editorPlaceholder')}
          disabled={running}
        />

        {/* Quiet Studio Action Strip below paper */}
        <footer className="mt-3 flex shrink-0 flex-wrap items-center justify-between gap-3">
          <div className="flex min-w-0 flex-wrap items-center gap-2 text-xs text-muted-foreground">
            {manuscriptSourceFormat ? (
              <span className="rounded-md bg-surface px-2 py-0.5 font-mono text-xs font-medium text-foreground">
                {manuscriptSourceFormat}
              </span>
            ) : null}

            {preview.ok ? (
              <span className="inline-flex flex-wrap items-center gap-2 font-mono text-xs tabular-nums">
                <span>
                  {t('loop.previewStats', {
                    words: preview.wordCount,
                    cites: preview.inTextCitationCount
                  })}
                </span>
                {preview.referenceSource === 'bibliography' ? (
                  <span className="border-s border-border ps-2 font-sans">
                    {t('loop.previewBibliographySource')}
                  </span>
                ) : null}
              </span>
            ) : raw.trim() ? (
              <span>
                {preview.reason === 'no_references'
                  ? t('loop.previewNoReferences')
                  : preview.reason === 'no_intext_cites'
                    ? t('loop.previewNoInTextCites')
                    : null}
              </span>
            ) : null}

            {!report && !running && hasEmbeddedReferences ? (
              <button
                type="button"
                className="font-medium text-primary hover:underline disabled:opacity-50"
                disabled={running}
                onClick={() => void handleExportRefs()}
              >
                {t('loop.exportRefsToBibliography')}
              </button>
            ) : null}
            {bridgeMessage ? <span className="text-muted-foreground">{bridgeMessage}</span> : null}

            {!report && !running && bibliographyCount > 0 ? (
              <label className="inline-flex cursor-pointer items-center gap-1.5 rounded-md bg-surface px-2 py-0.5 text-xs text-foreground">
                <input
                  type="checkbox"
                  checked={auditReferenceSource === 'bibliography'}
                  disabled={running}
                  onChange={(e) =>
                    setAuditReferenceSource(e.target.checked ? 'bibliography' : 'manuscript')
                  }
                  className="accent-primary"
                />
                <span>{t('loop.useBibliographyForAudit')}</span>
              </label>
            ) : null}

            {report && report.findings.length > 0 && !focusMode ? (
              <button
                type="button"
                onClick={() => setLoopTab('table')}
                className="font-medium text-primary hover:underline"
              >
                {t('shell.tabs.table')} ({report.findings.length})
              </button>
            ) : null}
          </div>

          <div className="flex shrink-0 items-center gap-2">
            {templates.length > 0 ? (
              <>
                <select
                  className="h-8 rounded-lg border border-border bg-surface-elevated px-2.5 text-xs text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
                  value={selectedTemplateId}
                  disabled={running}
                  onChange={(e) => setSelectedTemplateId(e.target.value)}
                  title={t('manuscriptAudit.structureTitle')}
                >
                  {templates.map((tpl) => (
                    <option key={tpl.id} value={tpl.id}>
                      {tpl.name}
                    </option>
                  ))}
                </select>
                <label
                  className="flex cursor-pointer items-center gap-1.5 text-xs text-muted-foreground"
                  title={t('manuscriptAudit.strictMode')}
                >
                  <input
                    type="checkbox"
                    checked={templateStrict}
                    disabled={running}
                    onChange={(e) => setTemplateStrict(e.target.checked)}
                    className="rounded border-input accent-primary"
                  />
                  <span>{t('manuscriptAudit.strictMode')}</span>
                </label>
              </>
            ) : null}

            <button
              type="button"
              className="h-8 whitespace-nowrap rounded-lg bg-primary px-4 text-xs font-semibold text-primary-foreground transition-colors hover:bg-primary/90 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:cursor-not-allowed disabled:opacity-50"
              disabled={running || !preview.ok}
              onClick={onRun}
            >
              {running ? t('loop.running') : t('loop.runAudit')}
            </button>
          </div>
        </footer>
      </div>
    </section>
  )
}
