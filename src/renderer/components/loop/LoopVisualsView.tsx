import { useMemo } from 'react'
import { useTranslation } from 'react-i18next'
import { LuImage, LuTable2 } from 'react-icons/lu'
import type { AuditReport } from '../../../engine/manuscript/types'
import { useOuroborosLoopStore } from '../../stores/ouroboros-loop-store'
import { Icon } from '../ui/icon'

interface LoopVisualsViewProps {
  report: AuditReport | null
}

/**
 * Dedicated Editorial Studio gallery for extracted manuscript tables and figures (Shahid).
 * Clicking any card selects the linked finding and opens the Slide-Over Evidence Inspector.
 */
export default function LoopVisualsView({ report }: LoopVisualsViewProps) {
  const { t } = useTranslation()
  const selectedBibKey = useOuroborosLoopStore((s) => s.selectedBibKey)
  const setSelectedBibKey = useOuroborosLoopStore((s) => s.setSelectedBibKey)

  const items = useMemo(() => {
    const out: {
      bibKey: string
      title: string
      row: NonNullable<AuditReport['findings'][number]['shahidEvidence']>[number]
    }[] = []
    for (const f of report?.findings ?? []) {
      const title =
        f.resolvedItem?.title?.trim() || f.evidence[0]?.text?.slice(0, 80) || f.bibKey
      for (const row of f.shahidEvidence ?? []) {
        out.push({ bibKey: f.bibKey, title, row })
      }
    }
    return out
  }, [report])

  if (items.length === 0) {
    return (
      <section className="flex min-h-0 flex-1 flex-col items-center justify-center bg-background p-8 text-center">
        <p className="text-sm font-medium text-foreground">{t('shell.visualsEmptyTitle')}</p>
        <p className="mt-1 max-w-sm text-xs leading-relaxed text-muted-foreground">
          {t('shell.visualsEmptyHint')}
        </p>
      </section>
    )
  }

  return (
    <section className="flex min-h-0 flex-1 flex-col overflow-auto bg-background p-6">
      <div className="mx-auto w-full max-w-5xl space-y-4">
        <div className="flex items-baseline justify-between gap-2">
          <h2 className="text-sm font-semibold text-foreground">{t('shell.visualsTitle')}</h2>
          <span className="font-mono text-xs text-muted-foreground tabular-nums">
            {items.length}
          </span>
        </div>

        <div className="grid grid-cols-1 gap-4 md:grid-cols-2">
          {items.map(({ bibKey, title, row }) => {
            const active = selectedBibKey === bibKey
            const isTable = row.regionKind === 'table'
            const summary =
              row.caption?.trim() ||
              row.cellEvidence?.trim() ||
              row.text?.trim().slice(0, 220) ||
              row.id

            return (
              <button
                key={`${bibKey}-${row.id}`}
                type="button"
                onClick={() => setSelectedBibKey(active ? null : bibKey)}
                className={[
                  'flex flex-col rounded-xl border p-4 text-start transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring',
                  active
                    ? 'border-accent-warm bg-accent-warm-soft/50'
                    : 'border-border bg-surface-elevated hover:bg-surface/70'
                ].join(' ')}
              >
                <div className="flex items-center justify-between gap-2">
                  <span className="inline-flex items-center gap-1.5 text-xs font-semibold text-foreground">
                    <Icon icon={isTable ? LuTable2 : LuImage} size={14} className="text-accent-warm" />
                    <span>{t(`loop.shahid.region.${row.regionKind}`)}</span>
                  </span>
                  <div className="flex items-center gap-2 text-xs text-muted-foreground">
                    {row.page != null ? (
                      <span className="font-mono tabular-nums">
                        {t('loop.shahid.page', { page: row.page })}
                      </span>
                    ) : null}
                    <span className="rounded-full bg-surface px-2 py-0.5 text-xs">
                      {t(`loop.shahid.review.${row.reviewState}`)}
                    </span>
                  </div>
                </div>

                <p className="mt-2.5 line-clamp-3 text-xs leading-relaxed text-foreground">
                  {summary}
                </p>

                <div className="mt-3 flex items-center justify-between gap-2 border-t border-border pt-2.5 text-xs text-muted-foreground">
                  <span className="truncate">{title}</span>
                  <span className="shrink-0 font-mono text-xs text-verdict-info">{bibKey}</span>
                </div>
              </button>
            )
          })}
        </div>
      </div>
    </section>
  )
}
