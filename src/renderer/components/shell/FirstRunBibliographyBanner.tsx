import { useEffect, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { useShellStore } from '../../stores/shell-store'

const STORAGE_KEY = 'nassila.firstRunBannerDismissed'

export default function FirstRunBibliographyBanner() {
  const { t } = useTranslation()
  const appSurface = useShellStore((s) => s.appSurface)
  const setAppSurface = useShellStore((s) => s.setAppSurface)
  const [visible, setVisible] = useState(false)

  useEffect(() => {
    try {
      setVisible(localStorage.getItem(STORAGE_KEY) !== '1')
    } catch {
      setVisible(true)
    }
  }, [])

  if (!visible || appSurface === 'bibliography') return null

  const dismiss = () => {
    try {
      localStorage.setItem(STORAGE_KEY, '1')
    } catch {
      /* ignore */
    }
    setVisible(false)
  }

  return (
    <div
      className="flex flex-wrap items-center gap-3 border-b border-border bg-accent-warm-soft/60 px-4 py-1.5 text-xs text-foreground"
      role="status"
    >
      <p className="min-w-0 flex-1">{t('shell.firstRunBanner')}</p>
      <button
        type="button"
        className="shrink-0 whitespace-nowrap rounded-md border border-border bg-surface-elevated px-2.5 py-1 text-xs font-medium text-foreground transition-colors hover:bg-accent focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        onClick={() => {
          setAppSurface('bibliography')
          dismiss()
        }}
      >
        {t('shell.firstRunOpenBib')}
      </button>
      <button
        type="button"
        className="shrink-0 whitespace-nowrap text-xs text-muted-foreground underline-offset-2 hover:text-foreground hover:underline focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        onClick={dismiss}
      >
        {t('shell.firstRunDismiss')}
      </button>
    </div>
  )
}
