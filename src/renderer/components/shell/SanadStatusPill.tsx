import { useEffect, useLayoutEffect, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useTranslation } from 'react-i18next'
import { useManuscriptAuditPrefsSync } from '../../hooks/use-manuscript-audit-prefs-sync'
import { useSanadSetupPrompt } from '../../hooks/use-sanad-setup-prompt'
import { useManuscriptAuditStore } from '../../stores/manuscript-audit-store'
import { useShellStore } from '../../stores/shell-store'
import {
  CLOUD_LLM_PRESET_ID,
  defaultBaseUrlForPreset,
  getLlmPreset,
  isLocalRunnerPreset,
  modelForSanadTier,
  presetLabelKey
} from '../../utils/llm-config-utils'

/**
 * Compact header pill replacing the permanent ManuscriptSanadBar strip.
 * Clicking opens a clean popover for grounding toggle, setup, and configuration.
 */
export default function SanadStatusPill() {
  const { t } = useTranslation()
  useManuscriptAuditPrefsSync({ saveEnabled: true })
  const { maybeOpenSanadSetup } = useSanadSetupPrompt()

  const [open, setOpen] = useState(false)
  const [coords, setCoords] = useState<{ top: number; left: number } | null>(null)
  const [verifiedOnline, setVerifiedOnline] = useState<boolean | null>(null)
  const triggerRef = useRef<HTMLButtonElement>(null)
  const popoverRef = useRef<HTMLDivElement>(null)
  const prevEnabledRef = useRef<boolean | null>(null)

  const llmEnabled = useManuscriptAuditStore((s) => s.llmEnabled)
  const llmPresetId = useManuscriptAuditStore((s) => s.llmPresetId)
  const llmBaseUrl = useManuscriptAuditStore((s) => s.llmBaseUrl)
  const llmModel = useManuscriptAuditStore((s) => s.llmModel)
  const setLlmEnabled = useManuscriptAuditStore((s) => s.setLlmEnabled)
  const setLlmBaseUrl = useManuscriptAuditStore((s) => s.setLlmBaseUrl)
  const setLlmModel = useManuscriptAuditStore((s) => s.setLlmModel)
  const openSettingsModal = useShellStore((s) => s.openSettingsModal)
  const openSanadSetup = useShellStore((s) => s.openSanadSetup)

  const showLocalTier = isLocalRunnerPreset(llmPresetId)
  const providerShort = t(presetLabelKey(llmPresetId), {
    defaultValue: getLlmPreset(llmPresetId).label
  })
  const modelSummary = llmModel.length > 26 ? `${llmModel.slice(0, 24)}…` : llmModel

  useEffect(() => {
    const prev = prevEnabledRef.current
    prevEnabledRef.current = llmEnabled
    if (prev === false && llmEnabled) {
      void maybeOpenSanadSetup()
    }
  }, [llmEnabled, maybeOpenSanadSetup])

  useEffect(() => {
    if (!open) return
    const onPointerDown = (e: PointerEvent) => {
      const target = e.target as Node
      if (!triggerRef.current?.contains(target) && !popoverRef.current?.contains(target)) {
        setOpen(false)
      }
    }
    const onKeyDown = (e: KeyboardEvent) => {
      if (e.key === 'Escape') setOpen(false)
    }
    const onResize = () => setOpen(false)
    document.addEventListener('pointerdown', onPointerDown)
    document.addEventListener('keydown', onKeyDown)
    window.addEventListener('resize', onResize)
    return () => {
      document.removeEventListener('pointerdown', onPointerDown)
      document.removeEventListener('keydown', onKeyDown)
      window.removeEventListener('resize', onResize)
    }
  }, [open])

  // Check whether user has previously verified Sanad connection in persisted prefs.
  useEffect(() => {
    let cancelled = false
    if (!llmEnabled) {
      setVerifiedOnline(null)
      return
    }
    void window.api
      ?.loadManuscriptAuditPrefs()
      .then((prefs) => {
        if (!cancelled) {
          setVerifiedOnline(Boolean((prefs as { sanadConnectionTested?: boolean } | null)?.sanadConnectionTested))
        }
      })
      .catch(() => {
        if (!cancelled) setVerifiedOnline(false)
      })
    return () => {
      cancelled = true
    }
  }, [llmEnabled, open])

  useLayoutEffect(() => {
    if (!open || !triggerRef.current) {
      setCoords(null)
      return
    }
    const rect = triggerRef.current.getBoundingClientRect()
    const popoverWidth = 256
    const margin = 8
    const isRtl = document.documentElement.dir === 'rtl'
    const preferredLeft = isRtl ? rect.left : rect.right - popoverWidth
    const clampedLeft = Math.max(margin, Math.min(preferredLeft, window.innerWidth - popoverWidth - margin))
    const top = Math.min(rect.bottom + 6, Math.max(margin, window.innerHeight - 220))
    setCoords({ top, left: clampedLeft })
  }, [open])

  const useRecommended7b = () => {
    setLlmModel(modelForSanadTier())
    if (!llmBaseUrl.trim()) {
      setLlmBaseUrl(defaultBaseUrlForPreset(llmPresetId) || defaultBaseUrlForPreset('llamacpp'))
    }
  }

  const dotClass = !llmEnabled
    ? 'bg-verdict-muted'
    : verifiedOnline === true
      ? 'bg-verdict-pass'
      : 'bg-verdict-warn'

  return (
    <div className="relative">
      <button
        ref={triggerRef}
        type="button"
        aria-expanded={open}
        onClick={() => setOpen((v) => !v)}
        className="inline-flex h-8 items-center gap-1.5 whitespace-nowrap rounded-lg bg-surface px-2.5 text-xs font-medium text-foreground transition-colors hover:bg-accent focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        <span className={`h-1.5 w-1.5 rounded-full ${dotClass}`} aria-hidden="true" />
        <span>{t('shell.sanadPill')}</span>
      </button>

      {open && coords && typeof document !== 'undefined'
        ? createPortal(
            <div
              ref={popoverRef}
              style={{ position: 'fixed', top: coords.top, left: coords.left }}
              className="z-50 w-64 rounded-xl border border-border bg-surface-elevated p-3.5 text-xs shadow-md"
            >
              <label className="flex cursor-pointer items-center justify-between gap-2">
                <span className="font-semibold text-foreground">{t('loop.sanadBar.grounding')}</span>
                <input
                  type="checkbox"
                  checked={llmEnabled}
                  onChange={(e) => setLlmEnabled(e.target.checked)}
                  className="rounded border-input accent-primary"
                />
              </label>

              <p className="mt-1.5 truncate text-muted-foreground" title={llmModel}>
                {showLocalTier
                  ? llmEnabled
                    ? `${t('loop.sanadBar.tier.7b')} — ${t('loop.sanadBar.statusOn')}`
                    : t('loop.sanadBar.statusOff')
                  : llmPresetId === CLOUD_LLM_PRESET_ID
                    ? providerShort
                    : `${providerShort} — ${modelSummary}`}
              </p>

              {showLocalTier && llmEnabled ? (
                <button
                  type="button"
                  onClick={useRecommended7b}
                  className="mt-2 w-full rounded-lg bg-accent-warm-soft px-2.5 py-1.5 text-start font-medium text-accent-warm transition-colors hover:opacity-90"
                >
                  {t('loop.sanadBar.tier.7b')}
                </button>
              ) : null}

              <div className="mt-3 flex items-center gap-2 border-t border-border pt-2.5">
                <button
                  type="button"
                  onClick={() => {
                    setOpen(false)
                    openSanadSetup()
                  }}
                  className="flex-1 rounded-lg border border-border bg-surface px-2 py-1.5 font-medium text-foreground transition-colors hover:bg-accent"
                >
                  {t('loop.sanadBar.setup')}
                </button>
                <button
                  type="button"
                  onClick={() => {
                    setOpen(false)
                    openSettingsModal('localModels')
                  }}
                  className="flex-1 rounded-lg border border-border bg-surface px-2 py-1.5 font-medium text-foreground transition-colors hover:bg-accent"
                >
                  {t('loop.sanadBar.configure')}
                </button>
              </div>
            </div>,
            document.body
          )
        : null}
    </div>
  )
}
