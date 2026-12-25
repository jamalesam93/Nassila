import { useMemo } from 'react'
import { useTranslation } from 'react-i18next'
import { LuMinimize2 } from 'react-icons/lu'
import { useManuscriptAuditStore } from '../../stores/manuscript-audit-store'
import { useShellStore } from '../../stores/shell-store'
import { previewManuscript } from '../../utils/manuscript-preview'
import { Icon } from '../ui/icon'
import { Kbd } from '../ui/kbd'

/** Minimal floating control shown while Focus Mode hides the workbench chrome. */
export default function FocusModeBar() {
  const { t } = useTranslation()
  const appSurface = useShellStore((s) => s.appSurface)
  const setFocusMode = useShellStore((s) => s.setFocusMode)
  const raw = useManuscriptAuditStore((s) => s.rawManuscriptText)

  const preview = useMemo(() => previewManuscript(raw), [raw])

  return (
    <div
      role="region"
      aria-label={t('shell.focusEnter')}
      className="fixed end-4 top-3 z-40 flex items-center gap-2.5 rounded-md border border-border bg-surface-elevated/95 px-2.5 py-1.5 text-xs text-muted-foreground shadow-md backdrop-blur-sm"
    >
      {appSurface === 'loop' && preview.ok ? (
        <span className="whitespace-nowrap border-e border-border pe-2.5 tabular-nums">
          {t('loop.previewStats', {
            words: preview.wordCount,
            cites: preview.inTextCitationCount
          })}
        </span>
      ) : null}
      <button
        type="button"
        onClick={() => setFocusMode(false)}
        className="inline-flex items-center gap-1.5 whitespace-nowrap rounded px-1.5 py-0.5 text-xs font-medium text-foreground transition-colors hover:bg-accent focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
      >
        <Icon icon={LuMinimize2} size={12} />
        <span>{t('shell.focusExit')}</span>
        <Kbd>Esc</Kbd>
      </button>
    </div>
  )
}
