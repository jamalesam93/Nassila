import { useEffect } from 'react'
import { useTranslation } from 'react-i18next'
import { useCitationStore } from '../../stores/citation-store'

export default function PredatoryListSettings() {
  const { t } = useTranslation()
  const predatoryListMeta = useCitationStore((s) => s.predatoryListMeta)
  const setPredatoryListMeta = useCitationStore((s) => s.setPredatoryListMeta)

  useEffect(() => {
    if (!window.api?.predatory || predatoryListMeta) return
    void window.api.predatory.getStatus().then(setPredatoryListMeta).catch(() => {})
  }, [predatoryListMeta, setPredatoryListMeta])

  return (
    <div className="mt-4 rounded-md border border-border bg-muted/20 p-3 text-start">
      <h3 className="text-xs font-semibold text-foreground">{t('predatoryUpdates.sectionTitle')}</h3>
      <dl className="mt-2 space-y-0.5 text-[11px] text-muted-foreground">
        <div>
          <span className="font-medium text-foreground/90">{t('predatoryUpdates.versionLabel')}: </span>
          {predatoryListMeta?.version ?? '—'}
        </div>
        <div>
          <span className="font-medium text-foreground/90">{t('predatoryUpdates.originLabel')}: </span>
          {t('predatoryUpdates.originBundled')}
        </div>
        <div className="pt-1 text-muted-foreground/90">
          {t('predatoryUpdates.bundledNote', {
            defaultValue: 'Using the bundled offline predatory journal baseline. Remote list sync arrives in 3.2.0.'
          })}
        </div>
      </dl>
    </div>
  )
}
