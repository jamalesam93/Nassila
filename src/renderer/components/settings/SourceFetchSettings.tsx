import { useCallback, useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import type { MaktabOcrDownloadProgress, MaktabOcrStatus } from '../../../shared/desktop-api'
import { Button } from '../ui/button'
import { useManuscriptAuditPrefsSync } from '../../hooks/use-manuscript-audit-prefs-sync'
import { useManuscriptAuditStore } from '../../stores/manuscript-audit-store'

function formatMb(bytes: number): string {
  return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
}

export default function SourceFetchSettings() {
  const { t } = useTranslation()
  useManuscriptAuditPrefsSync({ loadOnMount: true, saveEnabled: true })

  const llmPrefsHydrated = useManuscriptAuditStore((s) => s.llmPrefsHydrated)
  const unpaywallEmail = useManuscriptAuditStore((s) => s.unpaywallEmail)
  const setUnpaywallEmail = useManuscriptAuditStore((s) => s.setUnpaywallEmail)
  const enhancedOcr = useManuscriptAuditStore((s) => s.enhancedOcr)
  const setEnhancedOcr = useManuscriptAuditStore((s) => s.setEnhancedOcr)

  const [ocrStatus, setOcrStatus] = useState<MaktabOcrStatus | null>(null)
  const [busyPack, setBusyPack] = useState<'base' | 'layout' | 'remove-layout' | null>(null)
  const [progress, setProgress] = useState<MaktabOcrDownloadProgress | null>(null)
  const [ocrError, setOcrError] = useState<string | null>(null)

  const refreshOcrStatus = useCallback(async () => {
    if (!window.api?.maktabOcrStatus) return
    try {
      const status = await window.api.maktabOcrStatus()
      setOcrStatus(status)
    } catch {
      setOcrStatus(null)
    }
  }, [])

  useEffect(() => {
    void refreshOcrStatus()
    const unlisten = window.api?.onMaktabOcrDownloadProgress?.((evt) => {
      setProgress(evt)
    })
    return () => {
      unlisten?.()
    }
  }, [refreshOcrStatus])

  const handleDownloadPack = useCallback(
    async (pack: 'base' | 'layout') => {
      if (!window.api?.maktabOcrDownloadPack) return
      setBusyPack(pack)
      setOcrError(null)
      setProgress(null)
      try {
        const next = await window.api.maktabOcrDownloadPack(pack)
        setOcrStatus(next)
        if (pack === 'base' && next.baseReady && next.ortReady) {
          setEnhancedOcr(true)
        }
      } catch (err) {
        setOcrError(err instanceof Error ? err.message : String(err))
      } finally {
        setBusyPack(null)
        setProgress(null)
      }
    },
    [setEnhancedOcr]
  )

  const handleRemoveLayoutPack = useCallback(async () => {
    if (!window.api?.maktabOcrRemoveLayoutPack) return
    setBusyPack('remove-layout')
    setOcrError(null)
    try {
      const next = await window.api.maktabOcrRemoveLayoutPack()
      setOcrStatus(next)
    } catch (err) {
      setOcrError(err instanceof Error ? err.message : String(err))
    } finally {
      setBusyPack(null)
    }
  }, [])

  return (
    <section className="border-t border-border pt-6">
      <h3 className="text-sm font-semibold text-foreground">{t('settings.sourceFetch.title')}</h3>
      <p className="mt-1 text-xs leading-relaxed text-muted-foreground">
        {t('settings.sourceFetch.subtitle')}
      </p>
      {typeof window === 'undefined' || !window.api ? (
        <p className="mt-2 rounded-md border border-border bg-surface px-3 py-2 text-[11px] text-muted-foreground">
          {t('settings.sourceFetch.desktopOnlyHint')}
        </p>
      ) : null}

      <label className="mt-4 block text-xs font-medium text-foreground" htmlFor="unpaywall-email">
        {t('settings.sourceFetch.unpaywallEmail')}
      </label>
      <input
        id="unpaywall-email"
        type="email"
        autoComplete="email"
        disabled={!llmPrefsHydrated}
        value={unpaywallEmail}
        onChange={(e) => setUnpaywallEmail(e.target.value)}
        placeholder={t('settings.sourceFetch.unpaywallPlaceholder')}
        className="mt-1.5 w-full rounded-md border border-border bg-background px-3 py-2 text-sm text-foreground outline-none focus-visible:ring-2 focus-visible:ring-ring disabled:opacity-50"
      />
      <p className="mt-2 text-[11px] leading-relaxed text-muted-foreground">
        {t('settings.sourceFetch.privacy')}
      </p>
      <p className="mt-2 text-[11px] leading-relaxed text-muted-foreground">
        {t('settings.sourceFetch.institutionalNote')}
      </p>
      {unpaywallEmail.trim() ? (
        <p className="mt-2 text-[11px] text-muted-foreground">
          {t('settings.sourceFetch.savedHint')}
        </p>
      ) : null}

      <div className="mt-6 border-t border-border pt-5">
        <h4 className="text-sm font-semibold text-foreground">{t('settings.maktabOcr.title')}</h4>
        <label className="mt-2 flex items-start gap-2 text-xs text-foreground">
          <input
            type="checkbox"
            className="mt-0.5"
            disabled={!llmPrefsHydrated}
            checked={enhancedOcr}
            onChange={(e) => setEnhancedOcr(e.target.checked)}
          />
          <span>
            <span className="font-medium">{t('settings.sourceFetch.enhancedOcr')}</span>
            <span className="mt-0.5 block text-[11px] text-muted-foreground">
              {t('settings.sourceFetch.enhancedOcrHint')}
            </span>
          </span>
        </label>

        {ocrStatus ? (
          <div className="mt-4 space-y-2">
            <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-background/60 px-3 py-2.5 text-xs">
              <div className="min-w-0">
                <div className="font-medium text-foreground">
                  {t('settings.maktabOcr.baseTitle')}
                </div>
                <div className="text-[11px] text-muted-foreground">
                  {ocrStatus.baseReady
                    ? t('settings.maktabOcr.readySize', { size: formatMb(ocrStatus.baseTotalBytes) })
                    : t('settings.maktabOcr.baseMissing')}
                </div>
              </div>
              {ocrStatus.baseReady && ocrStatus.ortReady ? (
                <span className="rounded-full bg-[var(--verdict-pass-soft)] px-2 py-0.5 text-[11px] font-medium text-[var(--verdict-pass)]">
                  {t('settings.maktabOcr.badgeReady')}
                </span>
              ) : (
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  disabled={busyPack !== null}
                  onClick={() => void handleDownloadPack('base')}
                >
                  {busyPack === 'base'
                    ? t('settings.maktabOcr.downloading')
                    : t('settings.maktabOcr.download')}
                </Button>
              )}
            </div>

            <div className="flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-background/60 px-3 py-2.5 text-xs">
              <div className="min-w-0">
                <div className="font-medium text-foreground">
                  {t('settings.maktabOcr.layoutTitle')}
                </div>
                <div className="text-[11px] text-muted-foreground">
                  {ocrStatus.layoutReady
                    ? t('settings.maktabOcr.readySize', {
                        size: formatMb(ocrStatus.layoutTotalBytes)
                      })
                    : t('settings.maktabOcr.layoutMissing')}
                </div>
              </div>
              {ocrStatus.layoutReady ? (
                <div className="flex items-center gap-2">
                  <span className="rounded-full bg-[var(--verdict-pass-soft)] px-2 py-0.5 text-[11px] font-medium text-[var(--verdict-pass)]">
                    {t('settings.maktabOcr.badgeReady')}
                  </span>
                  <Button
                    type="button"
                    size="sm"
                    variant="ghost"
                    disabled={busyPack !== null}
                    onClick={() => void handleRemoveLayoutPack()}
                  >
                    {t('settings.maktabOcr.remove')}
                  </Button>
                </div>
              ) : (
                <Button
                  type="button"
                  size="sm"
                  variant="outline"
                  disabled={busyPack !== null}
                  onClick={() => void handleDownloadPack('layout')}
                >
                  {busyPack === 'layout'
                    ? t('settings.maktabOcr.downloading')
                    : t('settings.maktabOcr.download')}
                </Button>
              )}
            </div>

            {!ocrStatus.ortReady ? (
              <p className="text-[11px] text-[var(--verdict-warn)]">
                {t('settings.maktabOcr.ortMissing')}
              </p>
            ) : null}

            {progress ? (
              <p className="font-mono text-[11px] text-muted-foreground tabular-nums">
                {t('settings.maktabOcr.progress', {
                  file: progress.file,
                  completed: progress.completed,
                  total: progress.total,
                  downloaded: formatMb(progress.bytesDownloaded)
                })}
              </p>
            ) : null}

            {ocrError ? (
              <p className="text-[11px] text-[var(--verdict-fail)]">{ocrError}</p>
            ) : null}
          </div>
        ) : null}
      </div>
    </section>
  )
}
