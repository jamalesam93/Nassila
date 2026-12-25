import { useState } from 'react'
import { useTranslation } from 'react-i18next'
import { LuDownload, LuSearch, LuShieldCheck, LuUpload } from 'react-icons/lu'
import { MAX_VERIFICATION_ITEMS } from '../../../shared/verification-limits'
import { useAppCommands } from '../../hooks/use-app-commands'
import { useCitationStore } from '../../stores/citation-store'
import { requestConfirm } from '../../stores/confirm-store'
import { useManuscriptAuditStore } from '../../stores/manuscript-audit-store'
import { useShellStore, type LoopViewTab } from '../../stores/shell-store'
import { clearFullSession, sessionIsDirty } from '../../utils/nassila-project-io'
import { NetworkStatusIndicator } from '../NetworkStatusIndicator'
import { Button } from '../ui/button'
import { DropdownMenu, DropdownMenuItem, DropdownMenuSeparator } from '../ui/dropdown-menu'
import { Icon } from '../ui/icon'
import { Kbd } from '../ui/kbd'
import { Tooltip } from '../ui/tooltip'
import SanadStatusPill from './SanadStatusPill'

const LOOP_TABS: { id: LoopViewTab; labelKey: string }[] = [
  { id: 'manuscript', labelKey: 'shell.tabs.manuscript' },
  { id: 'table', labelKey: 'shell.tabs.table' },
  { id: 'visuals', labelKey: 'shell.tabs.visuals' }
]

export default function AppHeader() {
  const { t } = useTranslation()
  const appSurface = useShellStore((s) => s.appSurface)
  const loopTab = useShellStore((s) => s.loopTab)
  const setLoopTab = useShellStore((s) => s.setLoopTab)
  const toggleBibliographyDrawer = useShellStore((s) => s.toggleBibliographyDrawer)
  const setBibliographyTask = useShellStore((s) => s.setBibliographyTask)
  const setCommandPaletteOpen = useShellStore((s) => s.setCommandPaletteOpen)

  const canUndo = useCitationStore((s) => s.canUndo)
  const canRedo = useCitationStore((s) => s.canRedo)
  const undo = useCitationStore((s) => s.undo)
  const redo = useCitationStore((s) => s.redo)
  const citationCount = useCitationStore((s) => s.citations.length)
  const networkStatus = useCitationStore((s) => s.networkStatus)
  const report = useManuscriptAuditStore((s) => s.report)

  const {
    detectDuplicates,
    exportBibliography,
    exportRis,
    exportBibtex,
    exportCslJson,
    exportManuscriptAuditJson,
    exportManuscriptAuditMarkdown,
    findMissingDois,
    importManuscript,
    importReferences,
    runAutocorrect,
    verifyReferences
  } = useAppCommands()

  const [autocorrecting, setAutocorrecting] = useState(false)
  const [findingDois, setFindingDois] = useState(false)
  const [verifying, setVerifying] = useState(false)

  const showBibActions = appSurface === 'bibliography'
  const showManuscriptActions = appSurface === 'loop'
  const findingCount = report?.findings.length ?? 0
  const visualsCount =
    report?.findings.reduce((sum, f) => sum + (f.shahidEvidence?.length ?? 0), 0) ?? 0

  const handleAutocorrect = async () => {
    setAutocorrecting(true)
    setBibliographyTask('autocorrect')
    try {
      await runAutocorrect(true)
    } finally {
      setAutocorrecting(false)
      setBibliographyTask('idle')
    }
  }

  const handleFindDois = async () => {
    setFindingDois(true)
    setBibliographyTask('doi')
    try {
      await findMissingDois()
    } finally {
      setFindingDois(false)
      setBibliographyTask('idle')
    }
  }

  const handleVerify = async () => {
    setVerifying(true)
    setBibliographyTask('verify')
    try {
      await verifyReferences()
    } finally {
      setVerifying(false)
      setBibliographyTask('idle')
    }
  }

  const handleClearAll = async () => {
    if (!sessionIsDirty()) return
    const ok = await requestConfirm(t('project.newSessionConfirm'))
    if (ok) clearFullSession()
  }

  return (
    <header className="flex min-h-12 shrink-0 flex-wrap items-center justify-between gap-2 border-b border-border bg-surface-elevated px-4 py-1.5">
      <div className="flex min-w-0 flex-wrap items-center gap-2">
        {showManuscriptActions ? (
          <div
            role="tablist"
            aria-label={t('shell.mode.manuscript')}
            className="inline-flex shrink-0 items-center gap-0.5 rounded-xl bg-surface p-1"
          >
            {LOOP_TABS.map((tab) => {
              const active = loopTab === tab.id
              const badge =
                tab.id === 'table' && findingCount > 0
                  ? findingCount
                  : tab.id === 'visuals' && visualsCount > 0
                    ? visualsCount
                    : null
              return (
                <button
                  key={tab.id}
                  type="button"
                  role="tab"
                  aria-selected={active}
                  onClick={() => setLoopTab(tab.id)}
                  className={[
                    'inline-flex items-center gap-1.5 whitespace-nowrap rounded-lg px-3 py-1 text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring',
                    active
                      ? 'bg-surface-elevated text-foreground shadow-sm'
                      : 'text-muted-foreground hover:text-foreground'
                  ].join(' ')}
                >
                  <span>{t(tab.labelKey)}</span>
                  {badge !== null ? (
                    <span className="font-mono text-xs text-muted-foreground tabular-nums">
                      {badge}
                    </span>
                  ) : null}
                </button>
              )
            })}
          </div>
        ) : null}

        {showBibActions ? (
          <div className="flex min-w-0 items-center gap-2">
            <h1 className="whitespace-nowrap text-sm font-semibold text-foreground">
              {t('shell.mode.bibliography')}
            </h1>
            <span className="h-4 w-px shrink-0 bg-border" aria-hidden="true" />
            <Tooltip label={t('toolbar.importHint')} side="bottom">
              <Button
                onClick={() => void importReferences()}
                onMouseDown={(e) => e.preventDefault()}
                size="sm"
                variant="outline"
                className="h-8 rounded-lg"
              >
                <Icon icon={LuUpload} size={14} className="me-1.5" />
                {t('toolbar.import')}
              </Button>
            </Tooltip>
            <Tooltip
              label={t('toolbar.verifyRegistryHint', { maxItems: MAX_VERIFICATION_ITEMS })}
              side="bottom"
            >
              <Button
                onClick={() => void handleVerify()}
                disabled={citationCount === 0 || verifying || networkStatus !== 'online'}
                size="sm"
                className="h-8 rounded-lg"
              >
                <Icon icon={LuShieldCheck} size={14} className="me-1.5" />
                {verifying ? t('toolbar.verifyingBusy') : t('toolbar.verifyRegistry')}
              </Button>
            </Tooltip>
            <DropdownMenu
              label={
                <span className="flex items-center gap-1.5 whitespace-nowrap">
                  <Icon icon={LuDownload} size={14} />
                  {t('toolbar.export')}
                </span>
              }
              align="start"
              disabled={citationCount === 0}
            >
              <DropdownMenuItem onSelect={() => void exportRis()}>
                {t('toolbar.exportRis', { defaultValue: 'Export RIS (.ris)' })}
              </DropdownMenuItem>
              <DropdownMenuItem onSelect={() => void exportBibtex()}>
                {t('toolbar.exportBibtex', { defaultValue: 'Export BibTeX (.bib)' })}
              </DropdownMenuItem>
              <DropdownMenuItem onSelect={() => void exportCslJson()}>
                {t('toolbar.exportCslJson', { defaultValue: 'Export CSL-JSON (.json)' })}
              </DropdownMenuItem>
              <DropdownMenuItem onSelect={() => void exportBibliography()}>
                {t('toolbar.exportOther', { defaultValue: 'Export plain text (.txt)' })}
              </DropdownMenuItem>
            </DropdownMenu>
            <DropdownMenu label={t('toolbar.more')} align="start">
              <DropdownMenuItem
                disabled={citationCount === 0 || autocorrecting}
                onSelect={() => void handleAutocorrect()}
              >
                {autocorrecting ? t('toolbar.autocorrectBusy') : t('toolbar.autocorrect')}
              </DropdownMenuItem>
              <DropdownMenuItem
                disabled={citationCount === 0 || findingDois || networkStatus !== 'online'}
                onSelect={() => void handleFindDois()}
              >
                {findingDois ? t('toolbar.findingDoisBusy') : t('toolbar.findDois')}
              </DropdownMenuItem>
              <DropdownMenuItem disabled={citationCount < 2} onSelect={() => detectDuplicates()}>
                {t('toolbar.duplicates')}
              </DropdownMenuItem>
              <DropdownMenuSeparator />
              <DropdownMenuItem disabled={!canUndo} onSelect={() => undo()}>
                {t('toolbar.undo')}
              </DropdownMenuItem>
              <DropdownMenuItem disabled={!canRedo} onSelect={() => redo()}>
                {t('toolbar.redo')}
              </DropdownMenuItem>
              <DropdownMenuItem
                destructive
                disabled={citationCount === 0}
                onSelect={() => void handleClearAll()}
              >
                {t('toolbar.clearAll')}
              </DropdownMenuItem>
            </DropdownMenu>
            <Button
              type="button"
              variant="ghost"
              size="sm"
              className="h-8 rounded-lg"
              onClick={toggleBibliographyDrawer}
            >
              {t('shell.drawerToggle')}
            </Button>
          </div>
        ) : null}
      </div>

      <div className="flex shrink-0 items-center gap-2">
        {showManuscriptActions ? (
          <>
            <SanadStatusPill />
            <Button
              onClick={() => void importManuscript()}
              onMouseDown={(e) => e.preventDefault()}
              size="sm"
              variant="outline"
              className="h-8 rounded-lg"
              aria-label={t('loop.importManuscript')}
            >
              <Icon icon={LuUpload} size={14} className="xl:me-1.5" />
              <span className="hidden xl:inline">{t('loop.importManuscript')}</span>
            </Button>
            {report ? (
              <DropdownMenu label={t('shell.exportAudit')} align="end">
                <DropdownMenuItem onSelect={() => void exportManuscriptAuditJson()}>
                  {t('manuscriptAudit.exportJson')}
                </DropdownMenuItem>
                <DropdownMenuItem onSelect={() => void exportManuscriptAuditMarkdown()}>
                  {t('manuscriptAudit.exportMarkdown')}
                </DropdownMenuItem>
              </DropdownMenu>
            ) : null}
          </>
        ) : null}

        <button
          type="button"
          onClick={() => setCommandPaletteOpen(true)}
          aria-label={t('shell.commandPaletteTrigger')}
          className="inline-flex h-8 items-center gap-2 whitespace-nowrap rounded-lg bg-surface px-2.5 text-xs text-muted-foreground transition-colors hover:bg-accent hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
        >
          <Icon icon={LuSearch} size={12} />
          <span className="hidden xl:inline">{t('shell.commandPaletteTrigger')}</span>
          <Kbd className="hidden sm:inline-flex">Ctrl+K</Kbd>
        </button>

        <NetworkStatusIndicator />
      </div>
    </header>
  )
}
