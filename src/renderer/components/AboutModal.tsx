import { useCallback, useEffect, useState } from 'react'
import { createPortal } from 'react-dom'
import { useTranslation } from 'react-i18next'
import type { AppUpdateCheckResult } from '../../shared/desktop-api'
import i18n from '../i18n/config'
import { Button } from './ui/button'
import { useShellStore } from '../stores/shell-store'

export default function AboutModal() {
  const open = useShellStore((s) => s.aboutModalOpen)
  const checkUpdatesOnOpen = useShellStore((s) => s.checkUpdatesOnAboutOpen)
  const clearCheckUpdatesOnOpen = useShellStore((s) => s.clearCheckUpdatesOnAboutOpen)
  const setAboutModalOpen = useShellStore((s) => s.setAboutModalOpen)
  const { t } = useTranslation()
  const [meta, setMeta] = useState<{ name?: string; version?: string } | null>(null)
  const [checkingUpdate, setCheckingUpdate] = useState(false)
  const [updateResult, setUpdateResult] = useState<AppUpdateCheckResult | null>(null)
  const product = t('app.productName')

  const handleCheckUpdates = useCallback(async () => {
    if (!window.api?.checkForUpdates) return
    setCheckingUpdate(true)
    try {
      const result = await window.api.checkForUpdates()
      setUpdateResult(result)
    } catch (err) {
      setUpdateResult({
        currentVersion: meta?.version ?? '3.0.0',
        latestVersion: null,
        updateAvailable: false,
        releaseUrl: null,
        releaseNotes: null,
        publishedAt: null,
        status: 'error',
        error: err instanceof Error ? err.message : String(err)
      })
    } finally {
      setCheckingUpdate(false)
    }
  }, [meta?.version])

  useEffect(() => {
    if (!open) return
    let cancelled = false
    setUpdateResult(null)
    void window.api
      ?.getAppAbout()
      .then((m) => {
        if (!cancelled) setMeta(m ?? null)
      })
      .catch(() => {
        if (!cancelled) setMeta(null)
      })
    return () => {
      cancelled = true
    }
  }, [open])

  useEffect(() => {
    if (open && checkUpdatesOnOpen) {
      clearCheckUpdatesOnOpen()
      void handleCheckUpdates()
    }
  }, [checkUpdatesOnOpen, clearCheckUpdatesOnOpen, handleCheckUpdates, open])

  if (!open || typeof document === 'undefined') return null

  return createPortal(
    <div
      className="fixed inset-0 z-[300] flex items-center justify-center bg-black/45 p-4"
      role="dialog"
      aria-modal="true"
      aria-labelledby="about-title"
      onClick={() => setAboutModalOpen(false)}
      onKeyDown={(e) => e.key === 'Escape' && setAboutModalOpen(false)}
    >
      <div
        className="max-h-[90vh] w-full max-w-md overflow-auto rounded-xl border border-border bg-card p-6 shadow-xl"
        dir={i18n.language === 'ar' ? 'rtl' : 'ltr'}
        onClick={(e) => e.stopPropagation()}
      >
        <h2 id="about-title" className="text-lg font-semibold text-foreground">
          {t('about.title', { name: meta?.name ?? product })}
        </h2>
        <p className="mt-1 text-sm font-medium text-foreground">{t('about.subtitle')}</p>
        <dl className="mt-4 space-y-1 text-xs text-muted-foreground">
          <div className="flex gap-2">
            <dt className="font-medium text-foreground">{t('about.versionLabel')}</dt>
            <dd className="font-mono tabular-nums">{meta?.version ?? '—'}</dd>
          </div>
        </dl>

        {window.api?.checkForUpdates ? (
          <div className="mt-4 rounded-lg border border-border bg-background/60 p-3">
            <div className="flex flex-wrap items-center justify-between gap-2">
              <span className="text-xs font-medium text-foreground">{t('about.updates.title')}</span>
              <Button
                type="button"
                size="sm"
                variant="outline"
                disabled={checkingUpdate}
                onClick={() => void handleCheckUpdates()}
              >
                {checkingUpdate ? t('about.updates.checking') : t('about.updates.check')}
              </Button>
            </div>
            {updateResult ? (
              <div className="mt-2 space-y-1.5 text-xs">
                {updateResult.status === 'up_to_date' ? (
                  <p className="text-[var(--verdict-pass)]">
                    {t('about.updates.upToDate', { version: updateResult.currentVersion })}
                  </p>
                ) : null}
                {updateResult.status === 'update_available' ? (
                  <>
                    <p className="font-medium text-foreground">
                      {t('about.updates.available', {
                        version: updateResult.latestVersion ?? ''
                      })}
                    </p>
                    {updateResult.releaseNotes ? (
                      <p className="max-h-24 overflow-auto whitespace-pre-wrap text-[11px] text-muted-foreground">
                        {updateResult.releaseNotes}
                      </p>
                    ) : null}
                    {updateResult.releaseUrl ? (
                      <Button
                        type="button"
                        size="sm"
                        onClick={() => void window.api?.openExternalUrl?.(updateResult.releaseUrl!)}
                      >
                        {t('about.updates.openRelease')}
                      </Button>
                    ) : null}
                  </>
                ) : null}
                {updateResult.status === 'error' ? (
                  <p className="text-[var(--verdict-warn)]">
                    {t('about.updates.error', { message: updateResult.error ?? 'Unknown error' })}
                  </p>
                ) : null}
              </div>
            ) : null}
          </div>
        ) : null}

        <ul className="mt-4 space-y-2 text-sm leading-relaxed text-foreground">
          <li>{t('about.shortBody', { name: meta?.name ?? product })}</li>
          <li>{t('about.shortWorkflow')}</li>
          <li>{t('about.privacyShort')}</li>
        </ul>
        <p className="mt-4 text-xs text-muted-foreground">{t('about.oss')}</p>
        <p className="mt-2 text-xs text-muted-foreground">{t('about.credit')}</p>
        <div className="mt-6 flex justify-end">
          <Button type="button" size="sm" onClick={() => setAboutModalOpen(false)}>
            {t('about.close')}
          </Button>
        </div>
      </div>
    </div>,
    document.body
  )
}
