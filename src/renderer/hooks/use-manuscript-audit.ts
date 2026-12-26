import { useCallback, useRef } from 'react'
import { useTranslation } from 'react-i18next'
import type { ManuscriptAuditStartRequest } from '../../shared/manuscript-audit-contract'
import type { DocumentIr } from '../../engine/manuscript/ir-adapter'
import type { AuditRunProvenance } from '../../engine/manuscript/types'
import { ManuscriptAuditInputError, runManuscriptAudit } from '../../engine/manuscript/audit-runner'
import { AuditTrailRecorder, withAuditTrail } from '../../engine/manuscript/audit-trail'
import { mergePriorRuns } from '../../engine/manuscript/prior-runs'
import { alignMetadata, resolveRegistry } from '../../engine/manuscript/verify'
import { useCitationStore } from '../stores/citation-store'
import { useManuscriptAuditStore } from '../stores/manuscript-audit-store'
import { useOuroborosLoopStore } from '../stores/ouroboros-loop-store'

function translateAuditError(message: string, t: (key: string) => string): string {
  if (message.includes('no_references')) return t('loop.error.noReferencesSection')
  if (message.includes('bibliography_empty')) return t('loop.error.bibliographyEmpty')
  if (message.includes('no_in_text_cites')) return t('loop.error.noInTextCites')
  return message
}

export function useManuscriptAudit() {
  const { t } = useTranslation()
  const activeRef = useRef<{ runId: string; controller: AbortController } | null>(null)
  const consumeAuditProgress = useManuscriptAuditStore((state) => state.consumeAuditProgress)
  const clearAuditProgress = useManuscriptAuditStore((state) => state.clearAuditProgress)
  const setError = useManuscriptAuditStore((state) => state.setError)
  const setReport = useManuscriptAuditStore((state) => state.setReport)
  const setStep = useManuscriptAuditStore((state) => state.setStep)

  const cancel = useCallback(() => {
    const active = activeRef.current
    activeRef.current = null
    if (active) {
      active.controller.abort()
      consumeAuditProgress({ runId: active.runId, kind: 'cancelled' })
    }
    clearAuditProgress()
    setStep('idle')
  }, [clearAuditProgress, consumeAuditProgress, setStep])

  const runAudit = useCallback(
    async (rawText: string, options: { bibKeyFilter?: string[] } = {}) => {
      if (activeRef.current) {
        const prev = activeRef.current
        activeRef.current = null
        prev.controller.abort()
        consumeAuditProgress({ runId: prev.runId, kind: 'cancelled' })
      }

      const runId = crypto.randomUUID()
      const controller = new AbortController()
      activeRef.current = { runId, controller }
      setError(null)
      if (!options.bibKeyFilter) setReport(null)
      clearAuditProgress()
      setStep('parsing')

      const auditState = useManuscriptAuditStore.getState()
      const previousReport = auditState.report
      let documentIr = auditState.irTextSignature === rawText ? auditState.documentIr : null
      let irBodyText = auditState.irTextSignature === rawText ? auditState.irBodyText : null
      let irCitationSpans = auditState.irTextSignature === rawText ? auditState.irCitationSpans : []

      if (!documentIr && window.api?.maktabAnalyzeText) {
        const bundle = await window.api.maktabAnalyzeText(rawText)
        auditState.setDocumentBundle(rawText, bundle)
        documentIr = bundle.ir
        irBodyText = bundle.bodyText ?? null
        irCitationSpans = bundle.citationUtf16Spans ?? []
      }

      const request: ManuscriptAuditStartRequest = {
        runId,
        rawText,
        manuscriptSourceFormat:
          auditState.manuscriptSourceFormat === 'docx' || auditState.manuscriptSourceFormat === 'pdf'
            ? auditState.manuscriptSourceFormat
            : 'paste',
        referenceSource: auditState.auditReferenceSource,
        libraryCitations: useCitationStore.getState().citations,
        userActionsByBibKey: auditState.userActionsByBibKey,
        networkStatus: useCitationStore.getState().networkStatus,
        template: {
          selectedId: auditState.selectedTemplateId,
          strict: auditState.templateStrict,
          templates: auditState.templates
        },
        llm: {
          enabled: auditState.llmEnabled,
          presetId: auditState.llmPresetId,
          baseUrl: auditState.llmBaseUrl,
          model: auditState.llmModel
        },
        embed: { enabled: auditState.embedEnabled, baseUrl: auditState.embedBaseUrl },
        unpaywallEmail: auditState.unpaywallEmail,
        sourceArtifactsByBibKey: useOuroborosLoopStore.getState().sourceArtifactsByBibKey,
        bibKeyFilter: options.bibKeyFilter,
        ...(documentIr ? { documentIr } : {}),
        ...(irBodyText !== null ? { irBodyText } : {}),
        ...(irCitationSpans.length > 0 ? { irCitationSpans } : {}),
        priorRuns: previousReport
          ? [
              ...(previousReport.priorRuns ?? []),
              {
                generatedAt: previousReport.generatedAt,
                appVersion: previousReport.appVersion,
                promptContractVersion: previousReport.promptContractVersion,
                bibKeyFilter: options.bibKeyFilter
              }
            ].slice(-100)
          : undefined
      }

      try {
        const recorder = new AuditTrailRecorder(runId)
        const api = window.api
        const about = await api?.getAppAbout().catch(() => ({ name: 'Nassila', version: '3.0.2' }))
        const encryptionAvailable = await api?.isEncryptionAvailable().catch(() => false)
        const persisted: AuditRunProvenance[] = await api?.provenanceReadRecent?.().catch(() => []) ?? []
        const mergedPriorRuns = mergePriorRuns(request.priorRuns, persisted)
        const runRequest = mergedPriorRuns.length > 0 ? { ...request, priorRuns: mergedPriorRuns } : request

        const services = withAuditTrail(
          {
            appVersion: about?.version ?? '3.0.2',
            resolveRegistry,
            alignMetadata,
            europePmcJats: (pmcid) => api.europePmcJatsByPmcid(pmcid),
            unpaywall: (doi, email) => api.unpaywall(doi, email),
            fetchOaUrl: (url) => api.fetchOaUrl(url),
            encryptionAvailable: () => Boolean(encryptionAvailable),
            llmChat: (config, messages) => api.llmChat(config, messages),
            analyzeText: api?.maktabAnalyzeText ? (text: string) => api.maktabAnalyzeText!(text) : undefined,
            resolveCrossScript: api?.maktabResolveCrossScript
              ? async (embedUrl: string, ir: DocumentIr) => (await api.maktabResolveCrossScript!(embedUrl, ir)).ir
              : undefined,
            retrieveExcerpts: api?.maktabRetrieveForSource
              ? (p) => api.maktabRetrieveForSource!(p.embedUrl, p.sourceHash, p.sourceText, p.pageBoundaries, p.query, p.maxExcerptChars)
              : undefined,
            loadSourceArtifact: (artifact) =>
              api?.loadSourceArtifact
                ? api.loadSourceArtifact(artifact)
                : Promise.resolve({ status: 'missing' as const, artifact })
          },
          recorder,
          runId
        )

        const report = await runManuscriptAudit(runRequest, services, {
          signal: controller.signal,
          recorder,
          onProgress: (event) => {
            if (activeRef.current?.controller === controller && !controller.signal.aborted) {
              consumeAuditProgress(
                event.kind === 'failed' ? { ...event, message: translateAuditError(event.message, t) } : event
              )
            }
          }
        })

        await api?.provenancePersist?.(runId, {
          generatedAt: report.generatedAt,
          appVersion: report.appVersion,
          promptContractVersion: report.promptContractVersion,
          ...(runRequest.bibKeyFilter !== undefined ? { bibKeyFilter: runRequest.bibKeyFilter } : {})
        }).catch(() => {})
        await api?.auditTrailWrite?.(runId, recorder.toNdjson()).catch(() => {})

        if (activeRef.current?.runId === runId && !controller.signal.aborted) {
          consumeAuditProgress({ runId, kind: 'completed', report, bibKeyFilter: options.bibKeyFilter })
        }
      } catch (error) {
        if (controller.signal.aborted || (error instanceof Error && error.name === 'AbortError')) return
        if (activeRef.current?.runId !== runId) return
        const rawMsg = error instanceof ManuscriptAuditInputError ? error.code : error instanceof Error ? error.message : String(error)
        setError(translateAuditError(rawMsg, t))
        setStep('error')
      } finally {
        if (activeRef.current?.runId === runId) activeRef.current = null
      }
    },
    [clearAuditProgress, consumeAuditProgress, setError, setReport, setStep, t]
  )

  return { runAudit, cancel }
}
