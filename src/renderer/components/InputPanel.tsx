import { useState, useCallback, useEffect, useRef } from 'react'
import { useTranslation } from 'react-i18next'
import { useCitationStore } from '../stores/citation-store'
import { useShellStore } from '../stores/shell-store'
import { useCitationEngine } from '../hooks/use-citation-engine'
import type { InputFormat } from '../../engine/types'
import { Button } from './ui/button'

type ParseStatusState =
  | { key: string; params?: Record<string, string | number> }
  | { raw: string }
  | null

function inputFormatFromFileExtension(ext: string | undefined): InputFormat | undefined {
  if (!ext) return undefined
  if (ext === 'bib') return 'bibtex'
  if (ext === 'ris') return 'ris'
  if (ext === 'json') return 'csl-json'
  return undefined
}

export default function InputPanel() {
  const { t } = useTranslation()
  const rawInput = useShellStore((s) => s.rawInput)
  const setRawInput = useShellStore((s) => s.setRawInput)
  const identifierInput = useShellStore((s) => s.identifierInput)
  const setIdentifierInput = useShellStore((s) => s.setIdentifierInput)
  const bibliographyImportStatus = useShellStore((s) => s.bibliographyImportStatus)
  const setBibliographyImportStatus = useShellStore((s) => s.setBibliographyImportStatus)
  const [isDragOver, setIsDragOver] = useState(false)
  const [parsing, setParsing] = useState(false)
  const [resolving, setResolving] = useState(false)
  const [parseStatus, setParseStatus] = useState<ParseStatusState>(null)
  const networkStatus = useCitationStore((s) => s.networkStatus)
  const citationCount = useCitationStore((s) => s.citations.length)
  const prevCitationCountRef = useRef(citationCount)
  const { processRawInput, resolveId, batchResolveIds, ingestItems } = useCitationEngine()

  // Clear stale parse/import feedback whenever citations are cleared or undone.
  useEffect(() => {
    const prev = prevCitationCountRef.current
    prevCitationCountRef.current = citationCount
    if (citationCount === 0 || citationCount < prev) {
      setParseStatus(null)
    }
  }, [citationCount])

  const handleParse = async () => {
    if (!rawInput.trim()) return
    setParsing(true)
    setParseStatus(null)
    setBibliographyImportStatus('')
    try {
      const result = await processRawInput(rawInput)
      if (result.items.length > 0) {
        setParseStatus({ key: 'inputPanel.parseStatusParsed', params: { count: result.items.length } })
        setRawInput('')
      } else if (result.errors.length > 0) {
        setParseStatus({ key: 'inputPanel.parseStatusErrors', params: { errors: result.errors.join('; ') } })
      } else {
        setParseStatus({ key: 'inputPanel.parseStatusNone' })
      }
    } catch (e) {
      setParseStatus({ key: 'inputPanel.parseStatusError', params: { message: (e as Error).message } })
    } finally {
      setParsing(false)
    }
  }

  const handleResolveIdentifier = async () => {
    if (!identifierInput.trim()) return
    setResolving(true)
    setParseStatus(null)
    try {
      const identifiers = identifierInput
        .split(/\r?\n/)
        .map((value) => value.trim())
        .filter(Boolean)

      if (identifiers.length > 1) {
        const items = await batchResolveIds(identifiers)
        if (items.length > 0) {
          setParseStatus({
            key: 'inputPanel.resolveStatusBatch',
            params: { resolved: items.length, total: identifiers.length }
          })
          setIdentifierInput('')
        } else {
          setParseStatus({ key: 'inputPanel.resolveStatusNone' })
        }
        return
      }

      const item = await resolveId(identifiers[0])
      if (item) {
        setParseStatus({
          key: 'inputPanel.resolveStatusOne',
          params: { title: item.title ?? item.id }
        })
        setIdentifierInput('')
      } else {
        setParseStatus({ key: 'inputPanel.resolveStatusOneFail' })
      }
    } catch (e) {
      setParseStatus({ key: 'inputPanel.resolveStatusError', params: { message: (e as Error).message } })
    } finally {
      setResolving(false)
    }
  }

  const handleFileImport = useCallback(
    async (files: File[]) => {
      for (const file of files) {
        try {
          const ext = file.name.split('.').pop()?.toLowerCase()
          if (ext === 'docx' || ext === 'pdf') {
            const buffer = await file.arrayBuffer()
            const { parseDocx, parsePdf } = await import('../../engine/parser/document')
            const result = ext === 'docx' ? await parseDocx(buffer) : await parsePdf(buffer)
            if (result.items.length > 0) {
              ingestItems(result.items)
            }
            setParseStatus(
              result.items.length > 0
                ? { key: 'inputPanel.importStatus', params: { count: result.items.length, file: file.name } }
                : result.errors[0]
                  ? { raw: result.errors[0] }
                  : { key: 'inputPanel.importDocxFail', params: { file: file.name } }
            )
            continue
          }

          const text = await file.text()
          const formatHint = inputFormatFromFileExtension(ext)
          const result = await processRawInput(text, formatHint)
          setParseStatus({
            key: 'inputPanel.importStatus',
            params: { count: result.items.length, file: file.name }
          })
        } catch (e) {
          setParseStatus({
            key: 'inputPanel.importReadError',
            params: { file: file.name, message: (e as Error).message }
          })
        }
      }
    },
    [ingestItems, processRawInput]
  )

  const handleDragOver = useCallback((e: React.DragEvent) => {
    e.preventDefault()
    setIsDragOver(true)
  }, [])

  const handleDragLeave = useCallback(() => setIsDragOver(false), [])

  const handleDrop = useCallback(
    (e: React.DragEvent) => {
      e.preventDefault()
      setIsDragOver(false)
      const files = Array.from(e.dataTransfer.files)
      if (files.length > 0) handleFileImport(files)
    },
    [handleFileImport]
  )

  const nonemptyLines = rawInput.split('\n').filter((l) => l.trim()).length
  const statusText = parseStatus
    ? 'raw' in parseStatus
      ? parseStatus.raw
      : t(parseStatus.key, parseStatus.params)
    : bibliographyImportStatus

  return (
    <div className="flex h-full flex-col">
      <div className="border-b border-border bg-surface-elevated px-5 py-3">
        <h2 className="text-sm font-semibold text-foreground">{t('panels.input')}</h2>
      </div>

      <div className="flex items-center gap-2 border-b border-border bg-surface-elevated px-5 py-2.5">
        <input
          type="text"
          value={identifierInput}
          onChange={(e) => setIdentifierInput(e.target.value)}
          placeholder={t('inputPanel.identifierPlaceholder')}
          className="flex-1 rounded-lg border border-input bg-surface px-3 py-1.5 font-mono text-xs placeholder:font-sans placeholder:text-muted-foreground focus:outline-none focus:ring-2 focus:ring-ring"
          onKeyDown={(e) => e.key === 'Enter' && handleResolveIdentifier()}
        />
        <Button
          onClick={handleResolveIdentifier}
          disabled={!identifierInput.trim() || networkStatus === 'offline' || resolving}
          size="sm"
        >
          {resolving ? t('inputPanel.resolving') : t('inputPanel.resolve')}
        </Button>
        {networkStatus === 'offline' && (
          <span className="text-xs text-muted-foreground">{t('inputPanel.offline')}</span>
        )}
      </div>

      <div
        className={`relative flex-1 ${isDragOver ? 'ring-2 ring-primary ring-inset bg-primary/5' : ''}`}
        onDragOver={handleDragOver}
        onDragLeave={handleDragLeave}
        onDrop={handleDrop}
      >
        <textarea
          value={rawInput}
          onChange={(e) => setRawInput(e.target.value)}
          placeholder={t('inputPanel.citationsPlaceholder')}
          className="h-full w-full resize-none bg-surface-elevated px-5 py-4 font-mono text-sm leading-relaxed text-foreground placeholder:text-muted-foreground/60 focus:outline-none"
          spellCheck={false}
        />
        {isDragOver && (
          <div className="absolute inset-0 flex items-center justify-center bg-primary/10 pointer-events-none">
            <div className="rounded-lg border-2 border-dashed border-primary bg-background/80 px-8 py-6 text-center">
              <p className="text-lg font-medium text-primary">{t('inputPanel.dropTitle')}</p>
              <p className="text-sm text-muted-foreground">{t('inputPanel.dropFormats')}</p>
            </div>
          </div>
        )}
      </div>

      <div className="flex items-center justify-between border-t border-border bg-surface-elevated px-5 py-2.5">
        <div className="me-2 flex min-w-0 flex-1 items-center gap-2">
          <span className="shrink-0 font-mono text-xs text-muted-foreground tabular-nums">
            {rawInput.trim()
              ? t('inputPanel.lineCount', { count: nonemptyLines })
              : t('inputPanel.noInput')}
          </span>
          {statusText ? (
            <span className="truncate text-xs text-primary" title={statusText}>
              {statusText}
            </span>
          ) : null}
        </div>
        <Button onClick={handleParse} disabled={!rawInput.trim() || parsing} size="sm" className="shrink-0">
          {parsing ? t('inputPanel.parsing') : t('inputPanel.parseProcess')}
        </Button>
      </div>
    </div>
  )
}
