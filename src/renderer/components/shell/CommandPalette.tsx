import { useEffect, useMemo, useRef, useState } from 'react'
import { createPortal } from 'react-dom'
import { useTranslation } from 'react-i18next'
import {
  LuBookMarked,
  LuCopyCheck,
  LuDownload,
  LuFileText,
  LuInfo,
  LuLanguages,
  LuLayoutGrid,
  LuMaximize2,
  LuMonitor,
  LuMoon,
  LuPanelLeft,
  LuPanelRight,
  LuRedo2,
  LuSearch,
  LuSettings,
  LuShieldCheck,
  LuSparkles,
  LuSun,
  LuTable2,
  LuUndo2,
  LuUpload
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
  shortcut?: string
  icon: typeof LuFileText
  disabled?: boolean
  run: () => void
}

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

  const {
    detectDuplicates,
    exportBibliography,
    exportBibtex,
    exportCslJson,
    exportManuscriptAuditJson,
    exportManuscriptAuditMarkdown,
    exportRis,
    findMissingDois,
    importManuscript,
    importReferences,
    runAutocorrect,
    verifyReferences
  } = useAppCommands()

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

    const list: PaletteCommand[] = [
      {
        id: 'nav-loop',
        group: gNav,
        label: t('shell.mode.manuscript'),
        keywords: 'manuscript loop audit مخطوطة تدقيق',
        icon: LuFileText,
        run: () => setLoopTab('manuscript')
      },
      {
        id: 'nav-table',
        group: gNav,
        label: t('shell.tabs.table'),
        keywords: 'sources table citations audit جدول مصادر',
        icon: LuTable2,
        run: () => setLoopTab('table')
      },
      {
        id: 'nav-visuals',
        group: gNav,
        label: t('shell.tabs.visuals'),
        keywords: 'visuals figures tables shahid مرئيات أشكال جداول شاهد',
        icon: LuLayoutGrid,
        run: () => setLoopTab('visuals')
      },
      {
        id: 'nav-sidebar',
        group: gNav,
        label: t('shell.sidebarToggle'),
        keywords: 'sidebar outline collapse طي شريط فهرس',
        icon: LuPanelLeft,
        run: () => toggleSidebarCollapsed()
      },
      {
        id: 'nav-bib',
        group: gNav,
        label: t('shell.mode.bibliography'),
        keywords: 'bibliography raqim references مراجع رقيم',
        icon: LuBookMarked,
        run: () => setAppSurface('bibliography')
      },
      {
        id: 'nav-focus',
        group: gNav,
        label: focusMode ? t('shell.focusExit') : t('shell.focusEnter'),
        keywords: 'focus distraction free zen reading تركيز قراءة',
        shortcut: 'Ctrl+Shift+F',
        icon: LuMaximize2,
        run: () => {
          if (!focusMode && appSurface !== 'loop') setAppSurface('loop')
          setFocusMode(!focusMode)
        }
      },
      {
        id: 'nav-drawer',
        group: gNav,
        label: t('shell.drawerToggle'),
        keywords: 'style issues drawer panel أسلوب مشكلات لوحة',
        icon: LuPanelRight,
        run: () => {
          if (appSurface !== 'bibliography') setAppSurface('bibliography')
          toggleBibliographyDrawer()
        }
      },
      {
        id: 'act-import-ms',
        group: gAct,
        label: t('loop.importManuscript'),
        keywords: 'import manuscript docx pdf markdown استيراد مخطوطة',
        icon: LuFileText,
        run: () => void importManuscript()
      },
      {
        id: 'act-import-refs',
        group: gAct,
        label: t('toolbar.import'),
        keywords: 'import references ris bibtex json استيراد مراجع',
        shortcut: 'Ctrl+I',
        icon: LuUpload,
        run: () => void importReferences()
      },
      {
        id: 'act-verify',
        group: gAct,
        label: t('toolbar.verifyRegistry'),
        keywords: 'verify registry crossref check تحقق سجل',
        shortcut: 'Ctrl+Shift+V',
        icon: LuShieldCheck,
        disabled: citationCount === 0 || !online,
        run: () => void verifyReferences()
      },
      {
        id: 'act-dois',
        group: gAct,
        label: t('toolbar.findDois'),
        keywords: 'find missing doi lookup معرف',
        shortcut: 'Ctrl+Shift+D',
        icon: LuSearch,
        disabled: citationCount === 0 || !online,
        run: () => void findMissingDois()
      },
      {
        id: 'act-autocorrect',
        group: gAct,
        label: t('toolbar.autocorrect'),
        keywords: 'autocorrect fix clean تصحيح',
        shortcut: 'Ctrl+Shift+A',
        icon: LuSparkles,
        disabled: citationCount === 0,
        run: () => void runAutocorrect(true)
      },
      {
        id: 'act-duplicates',
        group: gAct,
        label: t('toolbar.duplicates'),
        keywords: 'duplicates merge dedup مكرر تكرار',
        icon: LuCopyCheck,
        disabled: citationCount < 2,
        run: () => detectDuplicates()
      },
      {
        id: 'act-undo',
        group: gAct,
        label: t('toolbar.undo'),
        keywords: 'undo تراجع',
        shortcut: 'Ctrl+Z',
        icon: LuUndo2,
        disabled: !canUndo,
        run: () => undo()
      },
      {
        id: 'act-redo',
        group: gAct,
        label: t('toolbar.redo'),
        keywords: 'redo إعادة',
        shortcut: 'Ctrl+Y',
        icon: LuRedo2,
        disabled: !canRedo,
        run: () => redo()
      },
      {
        id: 'exp-ris',
        group: gExp,
        label: t('toolbar.exportRis', { defaultValue: 'Export RIS (.ris)' }),
        keywords: 'export ris تصدير',
        icon: LuDownload,
        disabled: citationCount === 0,
        run: () => void exportRis()
      },
      {
        id: 'exp-bib',
        group: gExp,
        label: t('toolbar.exportBibtex', { defaultValue: 'Export BibTeX (.bib)' }),
        keywords: 'export bibtex bib تصدير',
        icon: LuDownload,
        disabled: citationCount === 0,
        run: () => void exportBibtex()
      },
      {
        id: 'exp-csl',
        group: gExp,
        label: t('toolbar.exportCslJson', { defaultValue: 'Export CSL-JSON (.json)' }),
        keywords: 'export csl json تصدير',
        shortcut: 'Ctrl+Shift+E',
        icon: LuDownload,
        disabled: citationCount === 0,
        run: () => void exportCslJson()
      },
      {
        id: 'exp-txt',
        group: gExp,
        label: t('toolbar.exportOther', { defaultValue: 'Export plain text (.txt)' }),
        keywords: 'export plain text txt تصدير نص',
        shortcut: 'Ctrl+E',
        icon: LuDownload,
        disabled: citationCount === 0,
        run: () => void exportBibliography()
      }
    ]

    if (report) {
      list.push(
        {
          id: 'exp-audit-json',
          group: gExp,
          label: t('manuscriptAudit.exportJson'),
          keywords: 'export audit json report تصدير تقرير تدقيق',
          icon: LuDownload,
          run: () => void exportManuscriptAuditJson()
        },
        {
          id: 'exp-audit-md',
          group: gExp,
          label: t('manuscriptAudit.exportMarkdown'),
          keywords: 'export audit markdown report تصدير تقرير تدقيق',
          icon: LuDownload,
          run: () => void exportManuscriptAuditMarkdown()
        }
      )
    }

    list.push(
      {
        id: 'pref-theme-light',
        group: gPref,
        label: t('shell.themeLabel', { mode: t('shell.themeLight') }),
        keywords: 'theme light paper birch مظهر فاتح ورق',
        icon: LuSun,
        run: () => setThemeMode('light')
      },
      {
        id: 'pref-theme-dark',
        group: gPref,
        label: t('shell.themeLabel', { mode: t('shell.themeDark') }),
        keywords: 'theme dark basalt مظهر داكن',
        icon: LuMoon,
        run: () => setThemeMode('dark')
      },
      {
        id: 'pref-theme-system',
        group: gPref,
        label: t('shell.themeLabel', { mode: t('shell.themeSystem') }),
        keywords: 'theme system auto مظهر نظام',
        icon: LuMonitor,
        run: () => setThemeMode('system')
      },
      {
        id: 'pref-lang-en',
        group: gPref,
        label: t('shell.switchLanguage', { lang: 'English' }),
        keywords: 'language english en لغة إنجليزي',
        icon: LuLanguages,
        run: () => setAppLocale('en')
      },
      {
        id: 'pref-lang-ar',
        group: gPref,
        label: t('shell.switchLanguage', { lang: 'العربية' }),
        keywords: 'language arabic ar لغة عربي',
        icon: LuLanguages,
        run: () => setAppLocale('ar')
      },
      {
        id: 'pref-settings',
        group: gPref,
        label: t('shell.settingsLabel'),
        keywords: 'settings preferences models ocr إعدادات',
        icon: LuSettings,
        run: () => openSettingsModal()
      },
      {
        id: 'pref-about',
        group: gPref,
        label: t('shell.aboutLabel'),
        keywords: 'about version license عن ناسيلا',
        icon: LuInfo,
        run: () => setAboutModalOpen(true)
      }
    )

    return list
  }, [
    appSurface,
    canRedo,
    canUndo,
    citationCount,
    detectDuplicates,
    exportBibliography,
    exportBibtex,
    exportCslJson,
    exportManuscriptAuditJson,
    exportManuscriptAuditMarkdown,
    exportRis,
    findMissingDois,
    focusMode,
    importManuscript,
    importReferences,
    networkStatus,
    openSettingsModal,
    redo,
    report,
    runAutocorrect,
    setAboutModalOpen,
    setAppSurface,
    setFocusMode,
    setLoopTab,
    setThemeMode,
    t,
    toggleBibliographyDrawer,
    toggleSidebarCollapsed,
    undo,
    verifyReferences
  ])

  const filtered = useMemo(() => {
    const q = query.trim().toLowerCase()
    if (!q) return commands
    return commands.filter(
      (cmd) =>
        cmd.label.toLowerCase().includes(q) ||
        cmd.group.toLowerCase().includes(q) ||
        cmd.keywords.toLowerCase().includes(q)
    )
  }, [commands, query])

  const safeIndex = filtered.length === 0 ? -1 : Math.min(activeIndex, filtered.length - 1)

  const runCommand = (cmd: PaletteCommand | undefined) => {
    if (!cmd || cmd.disabled) return
    setOpen(false)
    cmd.run()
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
          if (e.key === 'Escape') {
            e.preventDefault()
            setOpen(false)
          } else if (e.key === 'ArrowDown' && filtered.length > 0) {
            e.preventDefault()
            setActiveIndex((prev) => (prev + 1) % filtered.length)
          } else if (e.key === 'ArrowUp' && filtered.length > 0) {
            e.preventDefault()
            setActiveIndex((prev) => (prev - 1 + filtered.length) % filtered.length)
          } else if (e.key === 'Enter' && safeIndex >= 0) {
            e.preventDefault()
            runCommand(filtered[safeIndex])
          }
        }}
      >
        <div className="flex items-center gap-2 border-b border-border px-3 py-2.5">
          <Icon icon={LuSearch} size={14} className="shrink-0 text-muted-foreground" />
          <input
            ref={inputRef}
            type="text"
            value={query}
            onChange={(e) => {
              setQuery(e.target.value)
              setActiveIndex(0)
            }}
            placeholder={t('shell.commandPalettePlaceholder')}
            aria-label={t('shell.commandPalettePlaceholder')}
            className="min-w-0 flex-1 bg-transparent text-sm text-foreground placeholder:text-muted-foreground focus:outline-none"
          />
          <Kbd>Esc</Kbd>
        </div>

        <div className="max-h-80 overflow-y-auto py-1.5" role="listbox">
          {filtered.length === 0 ? (
            <p className="px-3 py-6 text-center text-xs text-muted-foreground">
              {t('shell.commandPaletteEmpty')}
            </p>
          ) : (
            filtered.map((cmd, idx) => {
              const showGroupHeader = idx === 0 || filtered[idx - 1]?.group !== cmd.group
              const isSelected = idx === safeIndex
              return (
                <div key={cmd.id}>
                  {showGroupHeader ? (
                    <p className="px-3 pb-1 pt-2 text-[11px] font-medium text-muted-foreground">
                      {cmd.group}
                    </p>
                  ) : null}
                  <button
                    type="button"
                    role="option"
                    aria-selected={isSelected}
                    disabled={cmd.disabled}
                    onMouseEnter={() => setActiveIndex(idx)}
                    onClick={() => runCommand(cmd)}
                    className={[
                      'flex w-full items-center justify-between gap-2 px-3 py-1.5 text-start text-xs transition-colors disabled:cursor-not-allowed disabled:opacity-40',
                      isSelected
                        ? 'bg-accent-warm-soft text-foreground'
                        : 'text-foreground hover:bg-accent/60'
                    ].join(' ')}
                  >
                    <span className="flex min-w-0 items-center gap-2">
                      <Icon icon={cmd.icon} size={14} className="shrink-0 text-muted-foreground" />
                      <span className="truncate">{cmd.label}</span>
                    </span>
                    {cmd.shortcut ? <Kbd>{cmd.shortcut}</Kbd> : null}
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
