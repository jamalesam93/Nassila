import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import {
  LuBookMarked,
  LuFileText,
  LuInfo,
  LuMaximize2,
  LuMonitor,
  LuMoon,
  LuPanelLeftClose,
  LuPanelLeftOpen,
  LuSettings,
  LuSun
} from 'react-icons/lu'
import { useAppCommands } from '../../hooks/use-app-commands'
import i18n, { setAppLocale } from '../../i18n/config'
import { useManuscriptAuditStore } from '../../stores/manuscript-audit-store'
import { useShellStore, type AppSurface } from '../../stores/shell-store'
import { useThemeStore } from '../../stores/theme-store'
import { Icon } from '../ui/icon'
import { Tooltip } from '../ui/tooltip'

const SURFACES: { id: AppSurface; labelKey: string; icon: typeof LuFileText }[] = [
  { id: 'loop', labelKey: 'shell.mode.manuscript', icon: LuFileText },
  { id: 'bibliography', labelKey: 'shell.mode.bibliography', icon: LuBookMarked }
]

interface OutlineItem {
  label: string
  offset: number
  length: number
}

const KNOWN_HEADING_RE =
  /^(?:#{1,3}\s+.+|(?:\d+|[٠-٩]+)[.)]\s+\S.{1,60}|(?:abstract|introduction|background|methods|methodology|results|discussion|conclusion|conclusions|references|bibliography|ملخص|الملخص|مقدمة|المقدمة|منهجية|المنهجية|النتائج|المناقشة|الخاتمة|المراجع)\s*:?)$/i

function extractOutline(text: string): OutlineItem[] {
  if (!text.trim()) return []
  const out: OutlineItem[] = []
  const seen = new Set<string>()
  const lineRe = /[^\r\n]+/g
  let match: RegExpExecArray | null
  while ((match = lineRe.exec(text)) !== null) {
    const rawLine = match[0]
    const trimmed = rawLine.trim()
    if (!trimmed || trimmed.length > 72) continue
    if (!KNOWN_HEADING_RE.test(trimmed)) continue
    const clean = trimmed.replace(/^#{1,3}\s+/, '').trim()
    if (seen.has(clean.toLowerCase())) continue
    seen.add(clean.toLowerCase())
    const leadingWs = rawLine.indexOf(trimmed)
    out.push({
      label: clean,
      offset: match.index + Math.max(0, leadingWs),
      length: trimmed.length
    })
    if (out.length >= 24) break
  }
  return out
}

/**
 * Collapsible Editorial Studio sidebar (w-56 expanded, w-12 collapsed).
 * Auto-mirrors cleanly to the right edge in RTL via logical CSS.
 */
export default function AppRail() {
  const { t } = useTranslation()
  const appSurface = useShellStore((s) => s.appSurface)
  const setAppSurface = useShellStore((s) => s.setAppSurface)
  const loopTab = useShellStore((s) => s.loopTab)
  const setLoopTab = useShellStore((s) => s.setLoopTab)
  const jumpToManuscriptOffset = useShellStore((s) => s.jumpToManuscriptOffset)
  const sidebarCollapsed = useShellStore((s) => s.sidebarCollapsed)
  const [activeOutlineOffset, setActiveOutlineOffset] = useState<number | null>(null)
  const toggleSidebarCollapsed = useShellStore((s) => s.toggleSidebarCollapsed)
  const focusMode = useShellStore((s) => s.focusMode)
  const setFocusMode = useShellStore((s) => s.setFocusMode)
  const openSettingsModal = useShellStore((s) => s.openSettingsModal)
  const setAboutModalOpen = useShellStore((s) => s.setAboutModalOpen)
  const themeMode = useThemeStore((s) => s.mode)
  const rawManuscriptText = useManuscriptAuditStore((s) => s.rawManuscriptText)
  const irOutline = useManuscriptAuditStore((s) => s.irOutline)
  const irTextSignature = useManuscriptAuditStore((s) => s.irTextSignature)
  const report = useManuscriptAuditStore((s) => s.report)
  const { cycleTheme } = useAppCommands()

  const outline = useMemo<OutlineItem[]>(() => {
    if (irTextSignature === rawManuscriptText && irOutline.length > 0) {
      return irOutline.map((item) => ({
        label: item.label,
        offset: item.utf16Offset,
        length: item.utf16Length
      }))
    }
    return extractOutline(rawManuscriptText)
  }, [irOutline, irTextSignature, rawManuscriptText])
  const findingCount = report?.findings.length ?? 0

  const isArabic = i18n.language === 'ar'
  const themeIcon = themeMode === 'light' ? LuSun : themeMode === 'dark' ? LuMoon : LuMonitor
  const themeLabel =
    themeMode === 'light'
      ? t('shell.themeLight')
      : themeMode === 'dark'
        ? t('shell.themeDark')
        : t('shell.themeSystem')

  const utilityBtn =
    'flex h-8 w-8 items-center justify-center rounded-lg text-muted-foreground transition-colors hover:bg-accent hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring'

  return (
    <aside
      aria-label={t('shell.railAria')}
      className={[
        'flex shrink-0 flex-col justify-between border-e border-border bg-surface py-3 transition-[width] duration-150',
        sidebarCollapsed ? 'w-12 items-center px-1.5' : 'w-56 px-3'
      ].join(' ')}
    >
      <div className="flex min-h-0 w-full flex-1 flex-col">
        {/* Brand & Collapse Toggle */}
        <div
          className={
            sidebarCollapsed
              ? 'flex flex-col items-center gap-2'
              : 'flex items-center justify-between gap-2 px-1'
          }
        >
          <div className="flex items-center gap-2.5 min-w-0">
            <div
              aria-hidden="true"
              className="flex h-7 w-7 shrink-0 select-none items-center justify-center rounded-lg bg-primary text-xs font-bold text-primary-foreground"
            >
              {isArabic ? 'ن' : 'N'}
            </div>
            {!sidebarCollapsed ? (
              <span className="truncate text-sm font-semibold text-foreground">
                {t('app.productName')}
              </span>
            ) : null}
          </div>
          <Tooltip label={t('shell.sidebarToggle')} side={sidebarCollapsed ? 'end' : 'bottom'}>
            <button
              type="button"
              aria-label={t('shell.sidebarToggle')}
              onClick={toggleSidebarCollapsed}
              className="flex h-7 w-7 shrink-0 items-center justify-center rounded-lg text-muted-foreground transition-colors hover:bg-accent hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
            >
              <Icon icon={sidebarCollapsed ? LuPanelLeftOpen : LuPanelLeftClose} size={14} />
            </button>
          </Tooltip>
        </div>

        {/* Workspace Navigation */}
        <nav
          aria-label={t('loop.surface.navAria')}
          className="mt-4 flex w-full flex-col gap-1"
        >
          {SURFACES.map((surface) => {
            const isActive = appSurface === surface.id
            const button = (
              <button
                key={surface.id}
                type="button"
                aria-label={t(surface.labelKey)}
                aria-current={isActive ? 'page' : undefined}
                onClick={() => {
                  if (surface.id === 'loop') {
                    setAppSurface('loop')
                    if (loopTab === 'visuals' && !report) setLoopTab('manuscript')
                  } else {
                    setAppSurface('bibliography')
                  }
                }}
                className={[
                  'flex w-full items-center gap-2.5 rounded-lg text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring',
                  sidebarCollapsed ? 'h-9 w-9 justify-center px-0' : 'px-2.5 py-2',
                  isActive
                    ? 'bg-accent-warm-soft text-accent-warm'
                    : 'text-muted-foreground hover:bg-accent hover:text-foreground'
                ].join(' ')}
              >
                <Icon icon={surface.icon} size={16} />
                {!sidebarCollapsed ? <span className="truncate">{t(surface.labelKey)}</span> : null}
              </button>
            )

            return sidebarCollapsed ? (
              <Tooltip key={surface.id} label={t(surface.labelKey)} side="end">
                {button}
              </Tooltip>
            ) : (
              button
            )
          })}
        </nav>

        {/* Live Document Outline (Expanded Manuscript Mode) */}
        {!sidebarCollapsed && appSurface === 'loop' ? (
          <div className="mt-6 min-h-0 flex-1 overflow-y-auto px-1">
            <p className="px-1.5 text-xs font-semibold text-muted-foreground">
              {t('shell.outlineTitle')}
            </p>
            {outline.length === 0 && findingCount === 0 ? (
              <p className="mt-2 px-1.5 text-xs leading-relaxed text-muted-foreground/75">
                {t('shell.outlineEmpty')}
              </p>
            ) : (
              <ul className="mt-2 space-y-0.5 text-xs">
                {outline.map((item) => {
                  const isSelected = loopTab === 'manuscript' && activeOutlineOffset === item.offset
                  return (
                    <li key={`${item.offset}-${item.label}`}>
                      <button
                        type="button"
                        onClick={() => {
                          setActiveOutlineOffset(item.offset)
                          jumpToManuscriptOffset(item.offset, item.length)
                        }}
                        className={[
                          'block w-full truncate rounded-lg px-2 py-1.5 text-start transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring',
                          isSelected
                            ? 'bg-accent font-medium text-foreground'
                            : 'text-muted-foreground hover:bg-accent hover:text-foreground'
                        ].join(' ')}
                        title={item.label}
                      >
                        {item.label}
                      </button>
                    </li>
                  )
                })}
                {findingCount > 0 ? (
                  <li>
                    <button
                      type="button"
                      onClick={() => setLoopTab('table')}
                      className={[
                        'flex w-full items-center justify-between rounded-lg px-2 py-1.5 text-start transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring',
                        loopTab === 'table'
                          ? 'bg-accent text-foreground font-medium'
                          : 'text-muted-foreground hover:bg-accent hover:text-foreground'
                      ].join(' ')}
                    >
                      <span className="truncate">{t('shell.tabs.table')}</span>
                      <span className="font-mono text-xs tabular-nums">{findingCount}</span>
                    </button>
                  </li>
                ) : null}
              </ul>
            )}
          </div>
        ) : (
          <div className="flex-1" />
        )}
      </div>

      {/* Bottom Utility Strip */}
      <div
        className={
          sidebarCollapsed
            ? 'flex w-full flex-col items-center gap-1 pt-2'
            : 'mt-3 flex w-full items-center justify-between gap-1 border-t border-border pt-2.5'
        }
      >
        <Tooltip label={t('shell.focusHint')} side={sidebarCollapsed ? 'end' : 'top'}>
          <button
            type="button"
            aria-label={t('shell.focusEnter')}
            aria-pressed={focusMode}
            onClick={() => {
              if (appSurface !== 'loop') setAppSurface('loop')
              setFocusMode(!focusMode)
            }}
            className={utilityBtn}
          >
            <Icon icon={LuMaximize2} size={14} />
          </button>
        </Tooltip>

        <Tooltip
          label={t('shell.themeLabel', { mode: themeLabel })}
          side={sidebarCollapsed ? 'end' : 'top'}
        >
          <button
            type="button"
            aria-label={t('shell.themeLabel', { mode: themeLabel })}
            onClick={() => cycleTheme()}
            className={utilityBtn}
          >
            <Icon icon={themeIcon} size={14} />
          </button>
        </Tooltip>

        <Tooltip
          label={t('shell.switchLanguage', { lang: isArabic ? 'EN' : 'AR' })}
          side={sidebarCollapsed ? 'end' : 'top'}
        >
          <button
            type="button"
            aria-label={t('shell.switchLanguage', { lang: isArabic ? 'EN' : 'AR' })}
            onClick={() => setAppLocale(isArabic ? 'en' : 'ar')}
            className={`${utilityBtn} text-xs font-semibold`}
          >
            {isArabic ? 'EN' : 'ع'}
          </button>
        </Tooltip>

        <Tooltip label={t('shell.settingsLabel')} side={sidebarCollapsed ? 'end' : 'top'}>
          <button
            type="button"
            aria-label={t('shell.settingsLabel')}
            onClick={() => openSettingsModal()}
            className={utilityBtn}
          >
            <Icon icon={LuSettings} size={14} />
          </button>
        </Tooltip>

        <Tooltip label={t('shell.aboutLabel')} side={sidebarCollapsed ? 'end' : 'top'}>
          <button
            type="button"
            aria-label={t('shell.aboutLabel')}
            onClick={() => setAboutModalOpen(true)}
            className={utilityBtn}
          >
            <Icon icon={LuInfo} size={14} />
          </button>
        </Tooltip>
      </div>
    </aside>
  )
}
