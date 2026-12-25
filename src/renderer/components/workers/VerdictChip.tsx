import { useTranslation } from 'react-i18next'
import type { LayerVerdict } from '../../../engine/manuscript/types'
import { layerVerdictI18nKey, layerVerdictReasons } from '../../utils/sanad-grounding'

const VERDICT_STYLES: Record<LayerVerdict['status'], string> = {
  pass: 'border-s-2 border-verdict-pass bg-verdict-pass-soft text-verdict-pass',
  fail: 'border-s-2 border-verdict-fail bg-verdict-fail-soft text-verdict-fail',
  warn: 'border-s-2 border-verdict-warn bg-verdict-warn-soft text-verdict-warn',
  insufficient_evidence: 'border-s-2 border-verdict-muted bg-muted text-verdict-muted',
  skipped: 'border-s-2 border-border bg-muted text-muted-foreground'
}

interface VerdictChipProps {
  verdict: LayerVerdict
}

export default function VerdictChip({ verdict }: VerdictChipProps) {
  const { t } = useTranslation()
  const style = VERDICT_STYLES[verdict.status]
  const reasons = layerVerdictReasons(verdict)

  return (
    <div className={`rounded-md px-3 py-2 ${style}`}>
      <span className="text-sm font-semibold">{t(layerVerdictI18nKey(verdict))}</span>
      {reasons.length > 0 ? (
        <ul className="mt-2 list-inside list-disc space-y-1 text-xs opacity-90">
          {reasons.map((r, i) => (
            <li key={i}>{r}</li>
          ))}
        </ul>
      ) : null}
    </div>
  )
}
