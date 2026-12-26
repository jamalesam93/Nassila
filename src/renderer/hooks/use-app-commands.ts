import { useCallback } from 'react'
import { useTranslation } from 'react-i18next'
import { APP_MENU_COMMANDS, type AppMenuCommand } from '../../shared/app-menu-commands'
import { MAX_VERIFICATION_ITEMS } from '../../shared/verification-limits'
import type { ExportFormat } from '../../engine/types'
import type { NativeExtractionBundle } from '../../shared/desktop-api'
import { exportReportJson, exportReportMarkdown } from '../../engine/audit/report'
import { translatePdfImportWarnings } from '../utils/grounding-i18n'
import { setAppLocale } from '../i18n/config'
import { pushToast } from '../lib/notify'
import { useCitationEngine } from './use-citation-engine'
import { useCitationStore } from '../stores/citation-store'
import { useManuscriptAuditStore } from '../stores/manuscript-audit-store'
import { useShellStore } from '../stores/shell-store'
import { useThemeStore } from '../stores/theme-store'
import { manuscriptAuditExportTimestamp } from '../utils/export-timestamp'
import {
  applyNassilaProject,
  clearFullSession,
  markSessionClean,
  parseNassilaProject,
  serializeNassilaProject,
  sessionIsDirty,
  snapshotNassilaProject
} from '../utils/nassila-project-io'

type ThemeMode = 'light' | 'dark' | 'system'

function maybeClassifyHeadings(text: string, bundle: NativeExtractionBundle): void {
  const { embedEnabled, embedBaseUrl } = useManuscriptAuditStore.getState()
  if (!embedEnabled || !embedBaseUrl.trim() || !window.api?.maktabClassifyHeadings) return
  void window.api
    .maktabClassifyHeadings(embedBaseUrl.trim(), bundle.ir)
    .then((res) => {
      if (useManuscriptAuditStore.getState().irTextSignature === text) {
        useManuscriptAuditStore.getState().setDocumentBundle(text, {
          ...bundle,
          ir: res.ir,
          ...(res.bodyText !== undefined ? { bodyText: res.bodyText } : {}),
          ...(res.citationUtf16Spans ? { citationUtf16Spans: res.citationUtf16Spans } : {}),
          ...(res.outline ? { outline: res.outline } : {})
        })
      }
    })
    .catch(() => {})
}

export function useAppCommands() {
  const { t } = useTranslation()
  const setAboutModalOpen = useShellStore((s) => s.setAboutModalOpen)
  const openAboutForUpdateCheck = useShellStore((s) => s.openAboutForUpdateCheck)
  const setSettingsModalOpen = useShellStore((s) => s.setSettingsModalOpen)
  const setRawManuscriptText = useManuscriptAuditStore((s) => s.setRawManuscriptText)
  const setAuditError = useManuscriptAuditStore((s) => s.setError)
  const setReviewNotice = useManuscriptAuditStore((s) => s.setReviewNotice)
  const setManuscriptSourceFormat = useManuscriptAuditStore((s) => s.setManuscriptSourceFormat)
  const setAppSurface = useShellStore((s) => s.setAppSurface)
  const { importFiles, exportCitations, runAutocorrect, findMissingDoi, refreshVerification } = useCitationEngine()
  const themeMode = useThemeStore((s) => s.mode)
  const setThemeMode = useThemeStore((s) => s.setMode)

  const saveFileWithToast = useCallback(
    async (
      defaultPath: string,
      filters: { name: string; extensions: string[] }[],
      getContent: (selectedPath: string) => Promise<string> | string
    ) => {
      const path = await window.api?.saveFileDialog({ defaultPath, filters })
      if (!path) return
      try {
        await window.api?.writeFile(path, await getContent(path))
        pushToast('success', t('notifications.exported', { file: path.split(/[/\\]/).pop() ?? path }))
      } catch (e) {
        pushToast('error', t('notifications.exportFailed', { message: (e as Error).message }))
      }
    },
    [t]
  )

  const importManuscriptSource = useCallback(
    async (source: { kind: 'path'; path: string } | { kind: 'file'; file: File }) => {
      const name = source.kind === 'path' ? source.path : source.file.name
      const ext = name.split('.').pop()?.toLowerCase()
      let text = ''
      let sourceFormat: 'docx' | 'pdf' | 'text' = 'text'
      const setImportProgress = useManuscriptAuditStore.getState().setImportProgress

      try {
        setImportProgress({ phase: 'reading', processed: 0, total: 0, elapsedMs: 0 })
        setAuditError(null)
        setReviewNotice(null)

        let bundle: NativeExtractionBundle | null = null
        if (ext === 'docx') {
          if (source.kind === 'path') {
            if (!window.api?.maktabExtractDocxPath) throw new Error(t('manuscriptAudit.importBridgeMissing'))
            bundle = await window.api.maktabExtractDocxPath(source.path)
          } else {
            if (!window.api?.maktabExtractDocxBytes) throw new Error(t('manuscriptAudit.importBridgeMissing'))
            bundle = await window.api.maktabExtractDocxBytes(await source.file.arrayBuffer())
          }
          sourceFormat = 'docx'
          if (bundle.legacy.warnings.length > 0) {
            setReviewNotice(t('manuscriptAudit.docxWarnings', { count: bundle.legacy.warnings.length }))
          }
        } else if (ext === 'pdf') {
          setImportProgress({ phase: 'checking', processed: 0, total: 0, elapsedMs: 0 })
          const ocrEnabled = useManuscriptAuditStore.getState().enhancedOcr
          if (source.kind === 'path') {
            if (!window.api?.maktabExtractPdfPath) throw new Error(t('manuscriptAudit.importBridgeMissing'))
            bundle = await window.api.maktabExtractPdfPath(source.path, { ocrEnabled })
          } else {
            if (!window.api?.maktabExtractPdfBytes) throw new Error(t('manuscriptAudit.importBridgeMissing'))
            bundle = await window.api.maktabExtractPdfBytes(await source.file.arrayBuffer(), { ocrEnabled })
          }
          sourceFormat = 'pdf'
          if (bundle.legacy.needsReview) {
            setAuditError(null)
            setReviewNotice(bundle.legacy.warnings.length > 0 ? translatePdfImportWarnings(bundle.legacy.warnings) : t('manuscriptAudit.reviewNeeded'))
          } else if (bundle.legacy.warnings.length > 0) {
            setReviewNotice(null)
            setAuditError(translatePdfImportWarnings(bundle.legacy.warnings))
          }
        } else {
          text = source.kind === 'path' ? ((await window.api?.readFile(source.path)) ?? '') : await source.file.text()
        }

        if (bundle) {
          text = bundle.legacy.text
          useManuscriptAuditStore.getState().setDocumentBundle(text, bundle)
          maybeClassifyHeadings(text, bundle)
        }
        if (!text.trim()) {
          setAuditError(t('manuscriptAudit.importEmpty'))
          return
        }
        setRawManuscriptText(text)
        setManuscriptSourceFormat(sourceFormat)
        setAppSurface('loop')
        if (sourceFormat !== 'pdf') setAuditError(null)
      } catch (e) {
        setAuditError(t('manuscriptAudit.importFailed', { message: (e as Error).message }))
      } finally {
        setImportProgress(null)
      }
    },
    [setAppSurface, setAuditError, setManuscriptSourceFormat, setRawManuscriptText, setReviewNotice, t]
  )

  const importManuscriptFromPath = useCallback((path: string) => importManuscriptSource({ kind: 'path', path }), [importManuscriptSource])
  const importManuscriptFromFile = useCallback((file: File) => importManuscriptSource({ kind: 'file', file }), [importManuscriptSource])

  const importReferences = useCallback(async () => {
    const paths = await window.api?.openFileDialog({ multiSelections: true })
    if (!paths?.length) return
    const setStatus = useShellStore.getState().setBibliographyImportStatus
    setStatus('')
    const summary = await importFiles(paths)
    const fileLabel = paths.length === 1 ? (paths[0].split(/[/\\]/).pop() ?? paths[0]) : t('inputPanel.importMultiFiles', { count: paths.length })
    setStatus(
      summary.totalItems > 0
        ? t('inputPanel.importStatus', { count: summary.totalItems, file: fileLabel })
        : summary.errors.length > 0
          ? t('inputPanel.parseStatusErrors', { errors: summary.errors.join('; ') })
          : t('inputPanel.parseStatusNone')
    )
  }, [importFiles, t])

  const importManuscript = useCallback(async () => {
    try {
      if (!window.api?.openFileDialog) {
        setAuditError(t('manuscriptAudit.importBridgeMissing'))
        return
      }
      const paths = await window.api.openFileDialog({
        filters: [
          { name: 'Manuscript Files', extensions: ['docx', 'pdf', 'txt', 'md'] },
          { name: 'Word Document', extensions: ['docx'] },
          { name: 'PDF', extensions: ['pdf'] },
          { name: 'Plain Text', extensions: ['txt', 'md'] }
        ]
      })
      if (paths?.[0]) await importManuscriptFromPath(paths[0])
    } catch (e) {
      setAuditError(t('manuscriptAudit.importFailed', { message: (e as Error).message }))
    }
  }, [importManuscriptFromPath, setAuditError, t])

  const exportCslJson = useCallback(async () => {
    if (useCitationStore.getState().citations.length === 0) return
    await saveFileWithToast('citations.json', [{ name: 'CSL-JSON', extensions: ['json'] }], () => exportCitations('csl-json'))
  }, [exportCitations, saveFileWithToast])

  const exportBibliographyWithNotify = useCallback(
    async (overrideFormat?: ExportFormat) => {
      if (useCitationStore.getState().citations.length === 0) return
      const defaultPath = overrideFormat === 'bibtex' ? 'references.bib' : overrideFormat === 'csl-json' ? 'references.json' : overrideFormat === 'plain-text' ? 'references.txt' : 'references.ris'
      await saveFileWithToast(
        defaultPath,
        [
          { name: 'RIS Bibliography', extensions: ['ris'] },
          { name: 'BibTeX Bibliography', extensions: ['bib'] },
          { name: 'CSL-JSON', extensions: ['json'] },
          { name: 'Formatted Plain Text', extensions: ['txt'] }
        ],
        (path) => {
          const ext = path.split('.').pop()?.toLowerCase()
          const fmt: ExportFormat = overrideFormat ?? (ext === 'bib' ? 'bibtex' : ext === 'json' ? 'csl-json' : ext === 'txt' ? 'plain-text' : 'ris')
          return exportCitations(fmt)
        }
      )
    },
    [exportCitations, saveFileWithToast]
  )

  const exportRis = useCallback(() => exportBibliographyWithNotify('ris'), [exportBibliographyWithNotify])
  const exportBibtex = useCallback(() => exportBibliographyWithNotify('bibtex'), [exportBibliographyWithNotify])

  const exportManuscriptAuditJson = useCallback(async () => {
    const report = useManuscriptAuditStore.getState().report
    if (!report) return
    await saveFileWithToast(`manuscript-audit_${manuscriptAuditExportTimestamp()}.json`, [{ name: 'JSON', extensions: ['json'] }], () => exportReportJson(report))
  }, [saveFileWithToast])

  const exportManuscriptAuditMarkdown = useCallback(async () => {
    const report = useManuscriptAuditStore.getState().report
    if (!report) return
    await saveFileWithToast(`manuscript-audit_${manuscriptAuditExportTimestamp()}.md`, [{ name: 'Markdown', extensions: ['md'] }], () => exportReportMarkdown(report))
  }, [saveFileWithToast])

  const findMissingDois = useCallback(async () => {
    const store = useCitationStore.getState()
    if (store.networkStatus !== 'online') return pushToast('warn', t('notifications.offline'))
    const missing = store.citations.filter((item) => !item.DOI)
    let found = 0
    for (const item of missing) if ((await findMissingDoi(item.id)).length > 0) found += 1
    pushToast('success', t('notifications.doiFound', { found, total: missing.length }))
  }, [findMissingDoi, t])

  const verifyReferences = useCallback(async () => {
    const store = useCitationStore.getState()
    if (store.networkStatus !== 'online') return pushToast('warn', t('notifications.offline'))
    if (store.citations.length === 0) return
    try {
      await refreshVerification(store.citations)
      pushToast('success', t('notifications.verifyComplete', {
        verified: Math.min(store.citations.length, MAX_VERIFICATION_ITEMS),
        mismatches: useCitationStore.getState().verificationMismatches.length
      }))
    } catch (e) {
      pushToast('error', t('notifications.verifyFailed', { message: (e as Error).message }))
    }
  }, [refreshVerification, t])

  const detectDuplicates = useCallback(() => {
    const store = useCitationStore.getState()
    store.refreshDuplicatesAndPredatory()
    const count = useCitationStore.getState().duplicates.length
    if (count > 0) {
      useShellStore.getState().openRaqimWithFilter('duplicates')
      pushToast('info', t('statusBar.duplicates', { count }))
    } else {
      pushToast('info', t('issues.noDuplicates', { defaultValue: 'No duplicate citations found.' }))
    }
  }, [t])

  const runAutocorrectWithNotify = useCallback(async (useOnline = true) => {
    const log = await runAutocorrect(useOnline)
    pushToast(log.length > 0 ? 'success' : 'info', log.length > 0 ? t('notifications.autocorrectComplete', { count: log.length }) : t('notifications.autocorrectNone'))
    return log
  }, [runAutocorrect, t])

  const cycleTheme = useCallback(() => {
    const next: Record<ThemeMode, ThemeMode> = { system: 'light', light: 'dark', dark: 'system' }
    setThemeMode(next[themeMode])
  }, [setThemeMode, themeMode])

  const executeCommand = useCallback(
    async (command: AppMenuCommand) => {
      const store = useCitationStore.getState()
      switch (command) {
        case APP_MENU_COMMANDS.NEW_SESSION:
          if (sessionIsDirty() && !window.confirm(t('project.newSessionConfirm'))) return
          clearFullSession()
          return
        case APP_MENU_COMMANDS.OPEN_PROJECT: {
          if (sessionIsDirty() && !window.confirm(t('project.openConfirmDirty'))) return
          const paths = await window.api?.openFileDialog({ filters: [{ name: 'Nassila project', extensions: ['nassila', 'json'] }], multiSelections: false })
          if (!paths?.[0] || !window.api) return
          try {
            applyNassilaProject(parseNassilaProject(await window.api.readFile(paths[0])))
            pushToast('success', t('project.opened'))
          } catch (err) {
            pushToast('error', err instanceof Error ? err.message : t('project.openFailed'))
          }
          return
        }
        case APP_MENU_COMMANDS.SAVE_PROJECT: {
          if (!window.api) return
          const path = await window.api.saveFileDialog({ defaultPath: 'manuscript.nassila', filters: [{ name: 'Nassila project', extensions: ['nassila'] }] })
          if (!path) return
          try {
            await window.api.writeFile(path, serializeNassilaProject(snapshotNassilaProject()))
            markSessionClean()
            pushToast('success', t('project.saved'))
          } catch (err) {
            pushToast('error', err instanceof Error ? err.message : t('project.saveFailed'))
          }
          return
        }
        case APP_MENU_COMMANDS.IMPORT_REFERENCES: return importReferences()
        case APP_MENU_COMMANDS.EXPORT_BIBLIOGRAPHY: return exportBibliographyWithNotify()
        case APP_MENU_COMMANDS.EXPORT_CSL_JSON: return exportCslJson()
        case APP_MENU_COMMANDS.UNDO: return store.undo()
        case APP_MENU_COMMANDS.REDO: return store.redo()
        case APP_MENU_COMMANDS.CLEAR_CITATIONS: return store.clearCitations()
        case APP_MENU_COMMANDS.RUN_AUTOCORRECT: await runAutocorrectWithNotify(true); return
        case APP_MENU_COMMANDS.FIND_MISSING_DOIS: return findMissingDois()
        case APP_MENU_COMMANDS.VERIFY_ONLINE: return verifyReferences()
        case APP_MENU_COMMANDS.DETECT_DUPLICATES: return detectDuplicates()
        case APP_MENU_COMMANDS.SELECT_STYLE:
          useShellStore.getState().setAppSurface('bibliography')
          useShellStore.getState().setBibliographyDrawerOpen(true)
          requestAnimationFrame(() => document.querySelector<HTMLInputElement>('[data-style-search-input]')?.focus())
          return
        case APP_MENU_COMMANDS.SET_THEME_SYSTEM: return setThemeMode('system')
        case APP_MENU_COMMANDS.SET_THEME_LIGHT: return setThemeMode('light')
        case APP_MENU_COMMANDS.SET_THEME_DARK: return setThemeMode('dark')
        case APP_MENU_COMMANDS.TOGGLE_THEME: return cycleTheme()
        case APP_MENU_COMMANDS.SHOW_SETTINGS: return setSettingsModalOpen(true)
        case APP_MENU_COMMANDS.CHECK_FOR_UPDATES: return openAboutForUpdateCheck()
        case APP_MENU_COMMANDS.SHOW_ABOUT: return setAboutModalOpen(true)
        case APP_MENU_COMMANDS.SET_LOCALE_EN: return setAppLocale('en')
        case APP_MENU_COMMANDS.SET_LOCALE_AR: return setAppLocale('ar')
        default: return
      }
    },
    [cycleTheme, detectDuplicates, exportBibliographyWithNotify, exportCslJson, findMissingDois, importReferences, openAboutForUpdateCheck, runAutocorrectWithNotify, setAboutModalOpen, setSettingsModalOpen, setThemeMode, t, verifyReferences]
  )

  return {
    cycleTheme,
    detectDuplicates,
    executeCommand,
    exportCslJson,
    exportRis,
    exportBibtex,
    exportBibliography: exportBibliographyWithNotify,
    exportManuscriptAuditJson,
    exportManuscriptAuditMarkdown,
    findMissingDois,
    importManuscript,
    importManuscriptFromFile,
    importManuscriptFromPath,
    importReferences,
    runAutocorrect: runAutocorrectWithNotify,
    verifyReferences
  }
}
