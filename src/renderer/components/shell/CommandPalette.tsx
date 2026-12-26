import { useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useTranslation } from 'react-i18next'
import {
  LuBookMarked, LuCopyCheck, LuDownload, LuFileText, LuInfo, LuLanguages,
  LuLayoutGrid, LuMaximize2, LuMonitor, LuMoon, LuPanelLeft, LuPanelRight,
  LuRedo2, LuSearch, LuSettings, LuShieldCheck, LuSparkles, LuSun,
  LuTable2, LuUndo2, LuUpload
} from 'react-icons/lu'
import { useAppCommands } from '../../hooks/use-app-commands'
import i18n, { setAppLocale } from '../../i18n/config'
import { useCitationStore } from '../../stores/citation-store'
import { useManuscriptAuditStore } from '../../stores/manuscript-audit-store'
import { useShellStore } from '../../stores/shell-store'
import { useThemeStore } from '../../stores/theme-store'
import { Icon } from '../ui/icon'
import { Kbd } from '../ui/kbd'

interface PaletteCommand {
  id: string
  group: string
  label: string
  keywords: string
  icon: typeof LuFileText
  run: () => void
  shortcut?: string
  disabled?: boolean
}

const cmd = (
  id: string, group: string, label: string, keywords: string,
  icon: typeof LuFileText, run: () => void,
  opts?: { shortcut?: string; disabled?: boolean }
): PaletteCommand => ({ id, group, label, keywords, icon, run, ...opts })

/** Keyboard-first Ctrl+K command palette with bilingual fuzzy filtering. */
export default function CommandPalette() {
  const { t } = useTranslation()
  const open = useShellStore((s) => s.commandPaletteOpen)
  const setOpen = useShellStore((s) => s.setCommandPaletteOpen)
  const appSurface = useShellStore((s) => s.appSurface)
  const setAppSurface = useShellStore((s) => s.setAppSurface)
  const setLoopTab = useShellStore((s) => s.setLoopTab)
  const toggleSidebarCollapsed = useShellStore((s) => s.toggleSidebarCollapsed)
  const focusMode = useShellStore((s) => s.focusMode)
  const setFocusMode = useShellStore((s) => s.setFocusMode)
  const toggleBibliographyDrawer = useShellStore((s) => s.toggleBibliographyDrawer)
  const openSettingsModal = useShellStore((s) => s.openSettingsModal)
  const setAboutModalOpen = useShellStore((s) => s.setAboutModalOpen)
  const setThemeMode = useThemeStore((s) => s.setMode)

  const citationCount = useCitationStore((s) => s.citations.length)
  const canUndo = useCitationStore((s) => s.canUndo)
  const canRedo = useCitationStore((s) => s.canRedo)
  const undo = useCitationStore((s) => s.undo)
  const redo = useCitationStore((s) => s.redo)
  const networkStatus = useCitationStore((s) => s.networkStatus)
  const report = useManuscriptAuditStore((s) => s.report)

  const app = useAppCommands()
  const [query, setQuery] = useState('')
  const [activeIndex, setActiveIndex] = useState(0)
  const inputRef = useRef<HTMLInputElement>(null)

  useEffect(() => {
    if (!open) return
    setQuery('')
    setActiveIndex(0)
    const id = requestAnimationFrame(() => inputRef.current?.focus())
    return () => cancelAnimationFrame(id)
  }, [open])

  const commands = useMemo<PaletteCommand[]>(() => {
    const gNav = t('shell.commandGroupNav')
    const gAct = t('shell.commandGroupActions')
    const gExp = t('shell.commandGroupExport')
    const gPref = t('shell.commandGroupPrefs')
    const online = networkStatus === 'online'
    const noCites = citationCount === 0

    return [
      cmd('nav-loop', gNav, t('shell.mode.manuscript'), 'manuscript loop audit مخطوطة تدقيق', LuFileText, () => setLoopTab('manuscript')),
      cmd('nav-table', gNav, t('shell.tabs.table'), 'sources table citations audit جدول مصادر', LuTable2, () => setLoopTab('table')),
      cmd('nav-visuals', gNav, t('shell.tabs.visuals'), 'visuals figures tables shahid مرئيات أشكال جداول شاهد', LuLayoutGrid, () => setLoopTab('visuals')),
      cmd('nav-sidebar', gNav, t('shell.sidebarToggle'), 'sidebar outline collapse طي شريط فهرس', LuPanelLeft, () => toggleSidebarCollapsed()),
      cmd('nav-bib', gNav, t('shell.mode.bibliography'), 'bibliography raqim references مراجع رقيم', LuBookMarked, () => setAppSurface('bibliography')),
      cmd('nav-focus', gNav, focusMode ? t('shell.focusExit') : t('shell.focusEnter'), 'focus distraction free zen reading تركيز قراءة', LuMaximize2, () => {
        if (!focusMode && appSurface !== 'loop') setAppSurface('loop')
        setFocusMode(!focusMode)
      }, { shortcut: 'Ctrl+Shift+F' }),
      cmd('nav-drawer', gNav, t('shell.drawerToggle'), 'style issues drawer panel أسلوب مشكلات لوحة', LuPanelRight, () => {
        if (appSurface !== 'bibliography') setAppSurface('bibliography')
        toggleBibliographyDrawer()
      }),
      cmd('act-import-ms', gAct, t('loop.importManuscript'), 'import manuscript docx pdf markdown استيراد مخطوطة', LuFileText, () => void app.importManuscript()),
      cmd('act-import-refs', gAct, t('toolbar.import'), 'import references ris bibtex json استيراد مراجع', LuUpload, () => void app.importReferences(), { shortcut: 'Ctrl+I' }),
      cmd('act-verify', gAct, t('toolbar.verifyRegistry'), 'verify registry crossref check تحقق سجل', LuShieldCheck, () => void app.verifyReferences(), { shortcut: 'Ctrl+Shift+V', disabled: noCites || !online }),
      cmd('act-dois', gAct, t('toolbar.findDois'), 'find missing doi lookup معرف', LuSearch, () => void app.findMissingDois(), { shortcut: 'Ctrl+Shift+D', disabled: noCites || !online }),
      cmd('act-autocorrect', gAct, t('toolbar.autocorrect'), 'autocorrect fix clean تصحيح', LuSparkles, () => void app.runAutocorrect(true), { shortcut: 'Ctrl+Shift+A', disabled: noCites }),
      cmd('act-duplicates', gAct, t('toolbar.duplicates'), 'duplicates merge dedup مكرر تكرار', LuCopyCheck, () => app.detectDuplicates(), { disabled: citationCount < 2 }),
      cmd('act-undo', gAct, t('toolbar.undo'), 'undo تراجع', LuUndo2, () => undo(), { shortcut: 'Ctrl+Z', disabled: !canUndo }),
      cmd('act-redo', gAct, t('toolbar.redo'), 'redo إعادة', LuRedo2, () => redo(), { shortcut: 'Ctrl+Y', disabled: !canRedo }),
      cmd('exp-ris', gExp, t('toolbar.exportRis', { defaultValue: 'Export RIS (.ris)' }), 'export ris تصدير', LuDownload, () => void app.exportRis(), { disabled: noCites }),
      cmd('exp-bib', gExp, t('toolbar.exportBibtex', { defaultValue: 'Export BibTeX (.bib)' }), 'export bibtex bib تصدير', LuDownload, () => void app.exportBibtex(), { disabled: noCites }),
      cmd('exp-csl', gExp, t('toolbar.exportCslJson', { defaultValue: 'Export CSL-JSON (.json)' }), 'export csl json تصدير', LuDownload, () => void app.exportCslJson(), { shortcut: 'Ctrl+Shift+E', disabled: noCites }),
      cmd('exp-txt', gExp, t('toolbar.exportOther', { defaultValue: 'Export plain text (.txt)' }), 'export plain text txt تصدير نص', LuDownload, () => void app.exportBibliography(), { shortcut: 'Ctrl+E', disabled: noCites }),
      ...(report ? [
        cmd('exp-audit-json', gExp, t('manuscriptAudit.exportJson'), 'export audit json report تصدير تقرير تدقيق', LuDownload, () => void app.exportManuscriptAuditJson()),
        cmd('exp-audit-md', gExp, t('manuscriptAudit.exportMarkdown'), 'export audit markdown report تصدير تقرير تدقيق', LuDownload, () => void app.exportManuscriptAuditMarkdown())
      ] : []),
      cmd('pref-theme-light', gPref, t('shell.themeLabel', { mode: t('shell.themeLight') }), 'theme light paper birch مظهر فاتح ورق', LuSun, () => setThemeMode('light')),
      cmd('pref-theme-dark', gPref, t('shell.themeLabel', { mode: t('shell.themeDark') }), 'theme dark basalt مظهر داكن', LuMoon, () => setThemeMode('dark')),
      cmd('pref-theme-system', gPref, t('shell.themeLabel', { mode: t('shell.themeSystem') }), 'theme system auto مظهر نظام', LuMonitor, () => setThemeMode('system')),
      cmd('pref-lang-en', gPref, t('shell.switchLanguage', { lang: 'English' }), 'language english en لغة إنجليزي', LuLanguages, () => setAppLocale('en')),
      cmd('pref-lang-ar', gPref, t('shell.switchLanguage', { lang: 'العربية' }), 'language arabic ar لغة عربي', LuLanguages, () => setAppLocale('ar')),
      cmd('pref-settings', gPref, t('shell.settingsLabel'), 'settings preferences models ocr إعدادات', LuSettings, () => openSettingsModal()),
      cmd('pref-about', gPref, t('shell.aboutLabel'), 'about version license عن ناسيلا', LuInfo, () => setAboutModalOpen(true))
    ]
  }, [app, appSurface, canRedo, canUndo, citationCount, focusMode, networkStatus, openSettingsModal, redo, report, setAboutModalOpen, setAppSurface, setFocusMode, setLoopTab, setThemeMode, t, toggleBibliographyDrawer, toggleSidebarCollapsed, undo])

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase()
    if (!q) return commands
    return commands.filter((c) => `${c.label} ${c.group} ${c.keywords}`.toLowerCase().includes(q))
  }, [commands, query])

  const safeIndex = filtered.length === 0 ? -1 : Math.min(activeIndex, filtered.length - 1)
  const runCommand = (item: PaletteCommand | undefined) => {
    if (!item || item.disabled) return
    setOpen(false)
    item.run()
  }

  if (!open || typeof document === 'undefined') return null

  return createPortal(
    <div
      className="fixed inset-0 z-[310] flex items-start justify-center bg-foreground/25 p-4 pt-[14vh]"
      onClick={() => setOpen(false)}
    >
      <div
        role="dialog"
        aria-modal="true"
        aria-label={t('shell.commandPaletteAria')}
        dir={i18n.language === 'ar' ? 'rtl' : 'ltr'}
        className="w-full max-w-lg overflow-hidden rounded-lg border border-border bg-surface-elevated shadow-xl"
        onClick={(e) => e.stopPropagation()}
        onKeyDown={(e) => {
          if (e.key === 'Escape') { e.preventDefault(); setOpen(false) }
          else if (e.key === 'ArrowDown' && filtered.length > 0) { e.preventDefault(); setActiveIndex((prev) => (prev + 1) % filtered.length) }
          else if (e.key === 'ArrowUp' && filtered.length > 0) { e.preventDefault(); setActiveIndex((prev) => (prev - 1 + filtered.length) % filtered.length) }
          else if (e.key === 'Enter' && safeIndex >= 0) { e.preventDefault(); runCommand(filtered[safeIndex]) }
        }}
      >
        <div className="flex items-center gap-2 border-b border-border px-3 py-2.5">
          <Icon icon={LuSearch} size={14} className="shrink-0 text-muted-foreground" />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => { setQuery(e.target.value); setActiveIndex(0) }}
            placeholder={t('shell.commandPalettePlaceholder')}
            aria-label={t('shell.commandPalettePlaceholder')}
            className="min-w-0 flex-1 bg-transparent text-sm text-foreground placeholder:text-muted-foreground focus:outline-none"
          />
          <Kbd>Esc</Kbd>
        </div>

        <div className="max-h-80 overflow-y-auto py-1.5" role="listbox">
          {filtered.length === 0 ? (
            <p className="px-3 py-6 text-center text-xs text-muted-foreground">{t('shell.commandPaletteEmpty')}</p>
          ) : (
            filtered.map((item, idx) => {
              const showGroupHeader = idx === 0 || filtered[idx - 1]?.group !== item.group
              const isSelected = idx === safeIndex
              return (
                <div key={item.id}>
                  {showGroupHeader ? (
                    <p className="px-3 pb-1 pt-2 text-[11px] font-medium text-muted-foreground">{item.group}</p>
                  ) : null}
                  <button
                    type="button"
                    role="option"
                    aria-selected={isSelected}
                    disabled={item.disabled}
                    onMouseEnter={() => setActiveIndex(idx)}
                    onClick={() => runCommand(item)}
                    className={[
                      'flex w-full items-center justify-between gap-2 px-3 py-1.5 text-start text-xs transition-colors disabled:cursor-not-allowed disabled:opacity-40',
                      isSelected ? 'bg-accent-warm-soft text-foreground' : 'text-foreground hover:bg-accent/60'
                    ].join(' ')}
                  >
                    <span className="flex min-w-0 items-center gap-2">
                      <Icon icon={item.icon} size={14} className="shrink-0 text-muted-foreground" />
                      <span className="truncate">{item.label}</span>
                    </span>
                    {item.shortcut ? <Kbd>{item.shortcut}</Kbd> : null}
                  </button>
                </div>
              )
            })
          )}
        </div>
      </div>
    </div>,
    document.body
  )
}
