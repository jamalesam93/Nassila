import { useMemo, useState } from 'react'
import { useTranslation } from 'react-i18next'
import { LuFileUp, LuPaperclip } from 'react-icons/lu'
import type { AuditReport } from '../../../engine/manuscript/types'
import {
  matchPaperIdentity,
  targetsFromItems,
  type PaperMatch
} from '../../../engine/papers/match'
import { MAX_PAPERS_SCAN_FILES } from '../../../shared/papers-limits'
import { useManuscriptAuditStore, type AuditStep } from '../../stores/manuscript-audit-store'
import { useOuroborosLoopStore } from '../../stores/ouroboros-loop-store'
import { useShellStore } from '../../stores/shell-store'
import { Icon } from '../ui/icon'
import SharhLitePanel from './SharhLitePanel'

interface PaperCandidate {
  path: string
  name: string
  sizeBytes: number
}

type AttachPapersPhase = 'idle' | 'scanning' | 'review'

interface AttachPapersReview {
  matches: (PaperMatch & { candidate: PaperCandidate })[]
}

type StatusFilter = 'all' | 'pass' | 'warn' | 'fail'

interface LoopSourcesTableProps {
  report: AuditReport | null
  running: boolean
  step: AuditStep
  auditProgress: { processed: number; total: number } | null
  onReaudit: (bibKeys: string[]) => void
}

function statusPillClass(status: string): string {
  switch (status) {
    case 'pass':
      return 'bg-verdict-pass-soft text-verdict-pass'
    case 'fail':
      return 'bg-verdict-fail-soft text-verdict-fail'
    case 'warn':
      return 'bg-verdict-warn-soft text-verdict-warn'
    default:
      return 'bg-surface text-verdict-muted'
  }
}

function statusDotClass(status: string): string {
  switch (status) {
    case 'pass':
      return 'bg-verdict-pass'
    case 'fail':
      return 'bg-verdict-fail'
    case 'warn':
      return 'bg-verdict-warn'
    default:
      return 'bg-verdict-muted'
  }
}

function coverageLabelKey(coverage: string): string {
  switch (coverage) {
    case 'full_text_oa_europe_pmc':
      return 'loop.coverage.fullTextEpmc'
    case 'full_text_oa_unpaywall':
      return 'loop.coverage.fullTextOa'
    case 'full_text_attached_pdf':
      return 'loop.pdfAttached'
    case 'abstract_only_closed':
      return 'loop.coverage.abstractOnly'
    default:
      return 'loop.coverage.unavailable'
  }
}

/**
 * Full-width Editorial Studio Sources & Citations Data Table.
 * Clicking a row opens the on-demand Slide-Over Evidence Inspector.
 */
export default function LoopSourcesTable({
  report,
  running,
  step,
  auditProgress,
  onReaudit
}: LoopSourcesTableProps) {
  const { t } = useTranslation()
  const unpaywallEmail = useManuscriptAuditStore((s) => s.unpaywallEmail)
  const openSettingsModal = useShellStore((s) => s.openSettingsModal)
  const selectedBibKey = useOuroborosLoopStore((s) => s.selectedBibKey)
  const setSelectedBibKey = useOuroborosLoopStore((s) => s.setSelectedBibKey)
  const attachSourcePdf = useOuroborosLoopStore((s) => s.attachSourcePdf)

  const [filter, setFilter] = useState<StatusFilter>('all')
  const [showSharh, setShowSharh] = useState(false)
  const [papersPhase, setPapersPhase] = useState<AttachPapersPhase>('idle')
  const [papersReview, setPapersReview] = useState<AttachPapersReview | null>(null)

  const findings = useMemo(() => report?.findings ?? [], [report?.findings])

  const counts = useMemo(() => {
    let pass = 0
    let warn = 0
    let fail = 0
    let other = 0
    for (const f of findings) {
      const s = f.layers.passage.status
      if (s === 'pass') pass++
      else if (s === 'warn') warn++
      else if (s === 'fail') fail++
      else other++
    }
    return { all: findings.length, pass, warn, fail, other }
  }, [findings])

  const filtered = useMemo(() => {
    if (filter === 'all') return findings
    return findings.filter((f) => f.layers.passage.status === filter)
  }, [filter, findings])

  const startAttachPapers = async () => {
    if (!window.api?.scanPapersFolder || !report || running) return
    setPapersPhase('scanning')
    try {
      const scan = await window.api.scanPapersFolder()
      if (!scan.root || scan.files.length === 0) {
        setPapersPhase('idle')
        return
      }
      const targets = targetsFromItems(
        findings.map((f) => ({ bibKey: f.bibKey, item: f.resolvedItem }))
      )
      const files = scan.files.slice(0, MAX_PAPERS_SCAN_FILES)
      const matches: AttachPapersReview['matches'] = []
      for (const candidate of files) {
        try {
          const signals = await window.api.identifyPaperPdf(candidate.path)
          const match = matchPaperIdentity({ ...signals, fileName: candidate.name }, targets)
          matches.push({ ...match, candidate })
        } catch {
          matches.push({
            bibKeys: [],
            kind: 'unmatched',
            matchedBy: null,
            candidate
          })
        }
      }
      setPapersReview({ matches })
      setPapersPhase('review')
    } catch {
      setPapersPhase('idle')
    }
  }

  const confirmAttachPapers = async () => {
    if (!papersReview) return
    const matched = papersReview.matches.filter((m) => m.kind === 'matched' && m.bibKeys[0])
    for (const match of matched) {
      try {
        const artifact = await window.api?.attachSourcePdf(match.candidate.path)
        if (artifact) attachSourcePdf(match.bibKeys[0], artifact)
      } catch {
        // Skip failed attaches; review can be re-run.
      }
    }
    setPapersPhase('idle')
    setPapersReview(null)
    onReaudit(matched.map((m) => m.bibKeys[0]))
  }

  const totalForBar = Math.max(1, counts.all)

  if (!report && !running) {
    return (
      <section className="flex min-h-0 flex-1 flex-col items-center justify-center bg-background p-8 text-center">
        <p className="text-sm font-medium text-foreground">{t('shell.tableEmptyTitle')}</p>
        <p className="mt-1 max-w-sm text-xs leading-relaxed text-muted-foreground">
          {t('shell.tableEmptyHint')}
        </p>
      </section>
    )
  }

  return (
    <section className="flex min-h-0 flex-1 flex-col overflow-hidden bg-background">
      {/* Toolbar: Filters + Visual Audit Proportion Bar + Secondary Actions */}
      <div className="flex shrink-0 flex-wrap items-center justify-between gap-3 border-b border-border bg-surface-elevated px-5 py-3">
        <div className="flex flex-wrap items-center gap-1.5">
          {(
            [
              ['all', 'shell.tableFilterAll', counts.all],
              ['pass', 'shell.tableFilterPass', counts.pass],
              ['warn', 'shell.tableFilterWarn', counts.warn],
              ['fail', 'shell.tableFilterFail', counts.fail]
            ] as const
          ).map(([id, labelKey, count]) => {
            const active = filter === id
            return (
              <button
                key={id}
                type="button"
                onClick={() => setFilter(id)}
                className={[
                  'inline-flex items-center gap-1.5 rounded-lg px-2.5 py-1 text-xs font-medium transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring',
                  active
                    ? 'bg-primary text-primary-foreground'
                    : 'bg-surface text-muted-foreground hover:bg-accent hover:text-foreground'
                ].join(' ')}
              >
                <span>{t(labelKey)}</span>
                <span className="font-mono text-xs opacity-80 tabular-nums">{count}</span>
              </button>
            )
          })}
        </div>

        <div className="flex flex-wrap items-center gap-3">
          {counts.all > 0 ? (
            <div className="hidden items-center gap-2 text-xs sm:flex">
              <span className="text-muted-foreground tabular-nums">
                {t('shell.tableSummary', { count: counts.all })}
              </span>
              <div className="flex h-2 w-28 overflow-hidden rounded-full bg-surface">
                {counts.pass > 0 ? (
                  <div
                    className="h-full bg-verdict-pass"
                    style={{ width: `${(counts.pass / totalForBar) * 100}%` }}
                  />
                ) : null}
                {counts.warn > 0 ? (
                  <div
                    className="h-full bg-verdict-warn"
                    style={{ width: `${(counts.warn / totalForBar) * 100}%` }}
                  />
                ) : null}
                {counts.fail > 0 ? (
                  <div
                    className="h-full bg-verdict-fail"
                    style={{ width: `${(counts.fail / totalForBar) * 100}%` }}
                  />
                ) : null}
              </div>
            </div>
          ) : null}

          {report && !running ? (
            <button
              type="button"
              onClick={() => void startAttachPapers()}
              className="inline-flex h-7 items-center gap-1.5 rounded-lg border border-border bg-surface px-2.5 text-xs font-medium text-foreground transition-colors hover:bg-accent"
            >
              <Icon icon={LuPaperclip} size={12} />
              <span>{t('loop.attachPapers')}</span>
            </button>
          ) : null}

          {report && !running ? (
            <button
              type="button"
              onClick={() => setShowSharh((v) => !v)}
              className={[
                'inline-flex h-7 items-center gap-1.5 rounded-lg px-2.5 text-xs font-medium transition-colors',
                showSharh
                  ? 'bg-accent-warm-soft text-accent-warm'
                  : 'border border-border bg-surface text-foreground hover:bg-accent'
              ].join(' ')}
            >
              <span>{t('shell.sharhToggle')}</span>
            </button>
          ) : null}
        </div>
      </div>

      {/* Inline Attach Papers Review Panel */}
      {papersPhase === 'scanning' ? (
        <div className="shrink-0 border-b border-border bg-surface px-5 py-2 text-xs text-muted-foreground">
          {t('loop.attachPapersBusy')}
        </div>
      ) : null}

      {papersPhase === 'review' && papersReview ? (
        <div className="shrink-0 space-y-2 border-b border-border bg-surface px-5 py-3 text-xs">
          <p className="text-muted-foreground">{t('loop.papersHint')}</p>
          {(['matched', 'ambiguous', 'unmatched'] as const).map((bucket) => {
            const rows = papersReview.matches.filter((m) => m.kind === bucket)
            if (rows.length === 0) return null
            return (
              <div key={bucket}>
                <p className="font-semibold text-foreground">{t(`loop.papersBucket.${bucket}`)}</p>
                <ul className="mt-0.5 space-y-0.5 text-muted-foreground">
                  {rows.map((row) => (
                    <li key={row.candidate.path} className="truncate">
                      <span className="font-mono">{row.candidate.name}</span>
                      {row.bibKeys.length > 0 ? <span> → {row.bibKeys.join(', ')}</span> : null}
                    </li>
                  ))}
                </ul>
              </div>
            )
          })}
          <div className="flex items-center gap-2 pt-1">
            {papersReview.matches.some((m) => m.kind === 'matched') ? (
              <button
                type="button"
                className="rounded-lg bg-primary px-3 py-1 font-medium text-primary-foreground hover:bg-primary/90"
                onClick={() => void confirmAttachPapers()}
              >
                {t('loop.papersConfirm', {
                  count: papersReview.matches.filter((m) => m.kind === 'matched').length
                })}
              </button>
            ) : (
              <span className="text-muted-foreground">{t('loop.papersNoneFound')}</span>
            )}
            <button
              type="button"
              className="rounded-lg border border-border bg-surface-elevated px-3 py-1 text-foreground hover:bg-accent"
              onClick={() => {
                setPapersPhase('idle')
                setPapersReview(null)
              }}
            >
              {t('loop.papersCancel')}
            </button>
          </div>
        </div>
      ) : null}

      {/* Running state banner */}
      {running ? (
        <div className="flex shrink-0 items-center gap-2 border-b border-border bg-surface px-5 py-2 text-xs text-muted-foreground">
          <Icon icon={LuFileUp} size={14} />
          <span>{t(`manuscriptAudit.phase.${step}`)}</span>
          {auditProgress && auditProgress.total > 0 ? (
            <span className="font-mono tabular-nums">
              {t('manuscriptAudit.progress', {
                processed: auditProgress.processed,
                total: auditProgress.total
              })}
            </span>
          ) : null}
        </div>
      ) : null}

      {/* Optional Unpaywall whisper (only once a report exists) */}
      {report && !running && !unpaywallEmail.trim() ? (
        <div className="shrink-0 border-b border-border bg-surface/60 px-5 py-1.5 text-xs text-muted-foreground">
          {t('loop.unpaywallHint')}{' '}
          <button
            type="button"
            className="font-medium text-primary hover:underline"
            onClick={() => openSettingsModal()}
          >
            {t('loop.unpaywallConfigure')}
          </button>
        </div>
      ) : null}

      {/* Optional Collapsible Sharh Summary */}
      {showSharh && report ? (
        <div className="max-h-[42%] shrink-0 overflow-auto border-b border-border">
          <SharhLitePanel report={report} />
        </div>
      ) : null}

      {/* Full-Width Interactive Data Grid */}
      <div className="min-h-0 flex-1 overflow-auto bg-surface-elevated">
        <table className="w-full text-xs">
          <thead className="sticky top-0 z-10 border-b border-border bg-surface text-start text-muted-foreground">
            <tr>
              <th className="px-5 py-2.5 text-start font-medium">{t('shell.tableColStatus')}</th>
              <th className="px-3 py-2.5 text-start font-medium">{t('shell.tableColReference')}</th>
              <th className="hidden px-3 py-2.5 text-start font-medium md:table-cell">
                {t('shell.tableColCoverage')}
              </th>
              <th className="px-5 py-2.5 text-end font-medium">{t('shell.tableColClaims')}</th>
            </tr>
          </thead>
          <tbody
            onKeyDown={(e) => {
              if (filtered.length === 0) return
              const idx = filtered.findIndex((f) => f.bibKey === selectedBibKey)
              if (e.key === 'ArrowDown') {
                e.preventDefault()
                const next = filtered[Math.min(filtered.length - 1, Math.max(0, idx) + 1)]
                if (next) setSelectedBibKey(next.bibKey)
              } else if (e.key === 'ArrowUp') {
                e.preventDefault()
                const prev = filtered[Math.max(0, (idx < 0 ? 0 : idx) - 1)]
                if (prev) setSelectedBibKey(prev.bibKey)
              }
            }}
          >
            {filtered.map((f, index) => {
              const label =
                f.resolvedItem?.title?.trim() ||
                f.evidence[0]?.text?.slice(0, 120) ||
                f.bibKey
              const doi = f.resolvedItem?.DOI
              const active = f.bibKey === selectedBibKey
              const status = f.layers.passage.status
              const claimRows = f.citeSites?.flatMap((s) => s.claimGrounding ?? []) ?? []
              const supported = claimRows.filter((c) => c.verdict === 'supported').length
              const statusText =
                status === 'pass'
                  ? t('shell.tableFilterPass')
                  : status === 'warn'
                    ? t('shell.tableFilterWarn')
                    : status === 'fail'
                      ? t('shell.tableFilterFail')
                      : status

              return (
                <tr
                  key={f.bibKey}
                  tabIndex={active || (!selectedBibKey && index === 0) ? 0 : -1}
                  role="row"
                  aria-selected={active}
                  onClick={() => setSelectedBibKey(active ? null : f.bibKey)}
                  className={[
                    'cursor-pointer border-b border-border transition-colors outline-none focus-visible:ring-2 focus-visible:ring-ring',
                    active ? 'bg-accent-warm-soft/70' : 'hover:bg-surface/70'
                  ].join(' ')}
                >
                  <td className="whitespace-nowrap px-5 py-3 align-middle">
                    <span
                      className={`inline-flex items-center gap-1.5 rounded-full px-2.5 py-0.5 text-xs font-medium ${statusPillClass(status)}`}
                    >
                      <span
                        className={`h-1.5 w-1.5 rounded-full ${statusDotClass(status)}`}
                        aria-hidden="true"
                      />
                      <span>{statusText}</span>
                    </span>
                  </td>
                  <td className="px-3 py-3 align-middle">
                    <div className="line-clamp-2 text-xs font-semibold leading-snug text-foreground">
                      {label}
                    </div>
                    <div className="mt-0.5 flex flex-wrap items-center gap-2 text-xs text-muted-foreground">
                      <span className="font-mono text-xs">{f.bibKey}</span>
                      {doi ? (
                        <span className="truncate font-mono text-xs text-verdict-info">{doi}</span>
                      ) : null}
                    </div>
                  </td>
                  <td className="hidden px-3 py-3 align-middle md:table-cell">
                    <span className="inline-flex rounded-md bg-surface px-2 py-0.5 text-xs text-muted-foreground">
                      {t(coverageLabelKey(f.l3Coverage))}
                    </span>
                  </td>
                  <td className="whitespace-nowrap px-5 py-3 text-end align-middle font-mono text-xs font-semibold tabular-nums">
                    {claimRows.length > 0 ? `${supported} / ${claimRows.length}` : '—'}
                  </td>
                </tr>
              )
            })}
          </tbody>
        </table>
      </div>
    </section>
  )
}
