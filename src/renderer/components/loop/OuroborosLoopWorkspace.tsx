import { useCallback, useEffect, useMemo } from 'react'
import { useTranslation } from 'react-i18next'
import { LuX } from 'react-icons/lu'
import { useManuscriptAudit } from '../../hooks/use-manuscript-audit'
import { useOuroborosLoopBootstrap } from '../../hooks/use-ouroboros-loop-bootstrap'
import { useManuscriptAuditStore, type AuditStep } from '../../stores/manuscript-audit-store'
import { useOuroborosLoopStore } from '../../stores/ouroboros-loop-store'
import { useShellStore } from '../../stores/shell-store'
import { Icon } from '../ui/icon'
import LoopAuditDetail from './LoopAuditDetail'
import LoopEditorPane from './LoopEditorPane'
import LoopSourcesTable from './LoopSourcesTable'
import LoopVisualsView from './LoopVisualsView'

const RUNNING_STEPS: AuditStep[] = ['parsing', 'l1', 'l2', 'oa_fetch', 'l3', 'llm']

export default function OuroborosLoopWorkspace() {
  useOuroborosLoopBootstrap()
  const { t } = useTranslation()

  const raw = useManuscriptAuditStore((s) => s.rawManuscriptText)
  const report = useManuscriptAuditStore((s) => s.report)
  const step = useManuscriptAuditStore((s) => s.step)
  const auditProgress = useManuscriptAuditStore((s) => s.auditProgress)
  const selectedBibKey = useOuroborosLoopStore((s) => s.selectedBibKey)
  const setSelectedBibKey = useOuroborosLoopStore((s) => s.setSelectedBibKey)
  const focusMode = useShellStore((s) => s.focusMode)
  const loopTab = useShellStore((s) => s.loopTab)

  const { runAudit, cancel } = useManuscriptAudit()
  const running = RUNNING_STEPS.includes(step)
  const findings = useMemo(() => report?.findings ?? [], [report?.findings])
  const selectedFinding = useMemo(
    () => findings.find((f) => f.bibKey === selectedBibKey) ?? null,
    [findings, selectedBibKey]
  )

  useEffect(() => {
    if (findings.length === 0 || step === 'idle' || step === 'error') {
      setSelectedBibKey(null)
    } else if (selectedBibKey && !findings.some((f) => f.bibKey === selectedBibKey)) {
      setSelectedBibKey(null)
    }
  }, [findings, selectedBibKey, setSelectedBibKey, step])

  const handleRun = useCallback(() => {
    if (!raw.trim() || running) return
    void runAudit(raw)
  }, [raw, runAudit, running])

  const handleReaudit = useCallback(
    (bibKeys: string[]) => {
      if (!raw.trim() || running || bibKeys.length === 0) return
      void runAudit(raw, { bibKeyFilter: bibKeys })
    },
    [raw, runAudit, running]
  )

  if (focusMode) {
    return (
      <div className="flex min-h-0 flex-1 overflow-hidden bg-background">
        <LoopEditorPane running={running} onRun={handleRun} onCancel={cancel} focusMode />
      </div>
    )
  }

  return (
    <div className="flex min-h-0 flex-1 flex-col overflow-hidden lg:flex-row">
      {loopTab === 'manuscript' ? (
        <LoopEditorPane running={running} onRun={handleRun} onCancel={cancel} />
      ) : loopTab === 'table' ? (
        <LoopSourcesTable
          report={report}
          running={running}
          step={step}
          auditProgress={auditProgress}
          onReaudit={handleReaudit}
        />
      ) : (
        <LoopVisualsView report={report} />
      )}

      {/* Contextual On-Demand Slide-Over Evidence Inspector (hidden until clicked!) */}
      {selectedFinding ? (
        <aside
          aria-label={t('shell.inspectorTitle')}
          className="flex min-h-0 w-full shrink-0 flex-col border-t border-border bg-surface-elevated lg:w-[380px] lg:border-s lg:border-t-0"
        >
          <div className="flex shrink-0 items-center justify-between border-b border-border px-4 py-2.5">
            <span className="text-xs font-semibold text-foreground">
              {t('shell.inspectorTitle')}
            </span>
            <button
              type="button"
              aria-label={t('shell.inspectorClose')}
              onClick={() => setSelectedBibKey(null)}
              className="flex h-7 w-7 items-center justify-center rounded-lg bg-surface text-muted-foreground transition-colors hover:bg-accent hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring"
            >
              <Icon icon={LuX} size={14} />
            </button>
          </div>
          <div className="min-h-0 flex-1 overflow-hidden" id="loop-audit-detail" tabIndex={-1}>
            <LoopAuditDetail finding={selectedFinding} onReaudit={handleReaudit} />
          </div>
        </aside>
      ) : null}
    </div>
  )
}
