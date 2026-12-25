import { useMemo } from 'react'
import { useTranslation } from 'react-i18next'
import { useCitationStore } from '../stores/citation-store'
import { useManuscriptAuditStore } from '../stores/manuscript-audit-store'
import { useShellStore } from '../stores/shell-store'
import { bibliographyTaskMessage } from '../utils/bibliography-task-message'
import { previewManuscript } from '../utils/manuscript-preview'

export default function StatusBar() {
  const { t } = useTranslation()
  const appSurface = useShellStore((s) => s.appSurface)
  const loopTab = useShellStore((s) => s.loopTab)
  const bibliographyTask = useShellStore((s) => s.bibliographyTask)
  const citationCount = useCitationStore((s) => s.citations.length)

  const issueCount = useCitationStore((s) => s.issues.length)
  const selectedStyleId = useCitationStore((s) => s.selectedStyleId)
  const predatoryFlags = useCitationStore((s) => s.predatoryFlags)
  const duplicateCount = useCitationStore((s) => s.duplicates.length)

  const raw = useManuscriptAuditStore((s) => s.rawManuscriptText)
  const step = useManuscriptAuditStore((s) => s.step)
  const auditProgress = useManuscriptAuditStore((s) => s.auditProgress)
  const importProgress = useManuscriptAuditStore((s) => s.importProgress)
  const report = useManuscriptAuditStore((s) => s.report)

  const manuscriptPreview = useMemo(() => previewManuscript(raw), [raw])

  const baseClass =
    'flex h-[26px] shrink-0 items-center gap-2.5 overflow-hidden whitespace-nowrap border-t border-border bg-surface px-3 text-xs text-muted-foreground tabular-nums'

  const cellClass = 'border-s border-border ps-2.5 first:border-s-0 first:ps-0 tabular-nums'

  if (appSurface === 'loop') {
    const findingCount = report?.findings.length ?? 0
    const running = step !== 'idle' && step !== 'done' && step !== 'error'
    return (
      <div className={baseClass}>
        {importProgress ? (
          <span role="status" className={cellClass}>
            {importProgress.phase === 'ocr' && importProgress.total > 0
              ? t('manuscriptAudit.importingOcr', {
                  processed: importProgress.processed,
                  total: importProgress.total,
                  percent: Math.min(
                    100,
                    Math.round((importProgress.processed / importProgress.total) * 100)
                  )
                })
              : importProgress.phase === 'checking'
                ? t('manuscriptAudit.importingChecking')
                : t('manuscriptAudit.importingReading')}
          </span>
        ) : null}
        {!importProgress && loopTab !== 'manuscript' && manuscriptPreview.ok ? (
          <span className={cellClass}>
            {t('loop.previewStats', {
              words: manuscriptPreview.wordCount,
              cites: manuscriptPreview.inTextCitationCount
            })}
          </span>
        ) : null}
        {!importProgress && running ? (
          <>
            <span className={cellClass}>{t('manuscriptAudit.phase.' + step)}</span>
            {auditProgress && auditProgress.total > 0 ? (
              <span className={cellClass}>
                {t('manuscriptAudit.progress', {
                  processed: auditProgress.processed,
                  total: auditProgress.total
                })}
              </span>
            ) : null}
          </>
        ) : null}
        {!importProgress && findingCount > 0 ? (
          <span className={`${cellClass} tabular-nums`}>{t('loop.statusFindings', { count: findingCount })}</span>
        ) : null}
      </div>
    )
  }

  const taskMessage = bibliographyTaskMessage(bibliographyTask, t, citationCount)

  return (
    <div className={baseClass}>
      {taskMessage ? <span className={cellClass}>{taskMessage}</span> : null}
      {issueCount > 0 ? (
        <span className={`${cellClass} text-verdict-fail`}>
          {t('statusBar.issues', { count: issueCount })}
        </span>
      ) : null}
      {predatoryFlags.length > 0 ? (
        <span className={`${cellClass} text-verdict-fail`}>
          {t('statusBar.predatory', { count: predatoryFlags.length })}
        </span>
      ) : null}
      {duplicateCount > 0 ? (
        <span className={`${cellClass} tabular-nums`}>{t('statusBar.duplicates', { count: duplicateCount })}</span>
      ) : null}
      {selectedStyleId ? (
        <span className={cellClass}>{t('statusBar.target', { id: selectedStyleId })}</span>
      ) : null}
    </div>
  )
}
