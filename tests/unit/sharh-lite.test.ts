import { describe, expect, it } from 'vitest'
import {
  buildQualityLedgerEntry,
  buildSharhLiteSummary,
  buildSubmissionIntegrityBundle,
  evaluateSubmissionPreflight
} from '../../src/engine/manuscript/sharh-lite'
import type { AuditReport, CitationFinding } from '../../src/engine/manuscript/types'

function emptyFinding(overrides: Partial<CitationFinding> = {}): CitationFinding {
  return {
    bibKey: 'b1',
    inTextSpans: [],
    referenceIntegrityRisk: 'locator_ok',
    layers: {
      registry: { status: 'pass' },
      metadata: { status: 'pass' },
      passage: { status: 'pass' }
    },
    l3Coverage: 'full_text_oa_unpaywall',
    evidence: [],
    greyTags: [],
    userAction: { kind: 'none' },
    ...overrides
  }
}

function baseReport(findings: CitationFinding[]): AuditReport {
  return {
    manuscript: { wordCount: 10, sourceFormat: 'paste' },
    template: { id: 'imrad', name: 'IMRAD', strict: false },
    grounding: { enabled: true, modelId: 'x', checkpoint: 'FT-7L', runner: 'llamacpp' },
    citationMapping: { matched: 1, ambiguous: 0, unmatched: 0 },
    findings,
    checklist: [],
    sources: [],
    generatedAt: new Date().toISOString(),
    appVersion: '1.3.0',
    promptContractVersion: 'sanad-grounding-v1',
    networkStatus: 'online'
  }
}

describe('sharh-lite + preflight', () => {
  it('summarizes claim verdicts and next actions', () => {
    const report = baseReport([
      emptyFinding({
        citeSites: [
          {
            inTextSpan: { start: 0, end: 1, raw: '1' },
            passageWindow: 'x',
            deterministicScore: 0.5,
            deterministicBucket: 'medium',
            matchedTermsSample: [],
            passageVerdict: { status: 'pass' },
            claimGrounding: [
              {
                claim: 'a',
                verdict: 'supported',
                quoteValidation: { status: 'found', checkedQuotes: 1, matchedQuotes: 1 }
              },
              {
                claim: 'b',
                verdict: 'contradicted',
                quoteValidation: { status: 'not_found', checkedQuotes: 1, matchedQuotes: 0 }
              }
            ]
          }
        ]
      })
    ])
    const summary = buildSharhLiteSummary(report)
    expect(summary.supported).toBe(1)
    expect(summary.contradicted).toBe(1)
    expect(summary.invalidQuotes).toBe(1)
    expect(summary.nextActions.some((a) => /contradicted/i.test(a))).toBe(true)
  })

  it('blocks preflight on unresolved identity', () => {
    const report = baseReport([
      emptyFinding({
        layers: {
          registry: { status: 'fail', reasons: ['bad'] },
          metadata: { status: 'pass' },
          passage: { status: 'skipped', reason: 'offline' }
        }
      })
    ])
    const gate = evaluateSubmissionPreflight(report)
    expect(gate.ok).toBe(false)
    expect(gate.blockers.length).toBeGreaterThan(0)
  })

  it('blocks preflight on low mapping coverage', () => {
    const report = baseReport([emptyFinding()])
    report.citationMapping = { matched: 1, ambiguous: 0, unmatched: 4 }
    const gate = evaluateSubmissionPreflight(report)
    expect(gate.ok).toBe(false)
    expect(gate.mappingCoverage).toBe(0.2)
    expect(gate.blockers.some((b) => /mapping coverage/i.test(b))).toBe(true)
  })

  it('warns on abstract-only source coverage', () => {
    const report = baseReport([emptyFinding({ l3Coverage: 'abstract_only_closed' })])
    const gate = evaluateSubmissionPreflight(report)
    expect(gate.ok).toBe(true)
    expect(gate.warnings.some((w) => /abstract-only/i.test(w))).toBe(true)
  })

  it('builds quality ledger without manuscript text', () => {
    const report = baseReport([emptyFinding()])
    const entry = buildQualityLedgerEntry(report, '1.3.0', 1200)
    expect(entry.appVersion).toBe('1.3.0')
    expect(entry.findingCount).toBe(1)
    expect(entry.preflightOk).toBe(true)
    expect(JSON.stringify(entry)).not.toMatch(/Hello|manuscript body/i)
  })

  it('builds submission integrity bundle without manuscript body', () => {
    const report = baseReport([emptyFinding()])
    const bundle = buildSubmissionIntegrityBundle(report, '1.4.0')
    expect(bundle.preflight.ok).toBe(true)
    expect(bundle.provenance.findingIndex).toHaveLength(1)
    expect(JSON.stringify(bundle)).not.toMatch(/manuscript_passage|passageWindow/i)
  })

  it('aggregates coverage, passage buckets, and per-finding claim breakdown', () => {
    const report = baseReport([
      emptyFinding({
        bibKey: 'b1',
        l3Coverage: 'full_text_oa_unpaywall',
        citeSites: [
          {
            inTextSpan: { start: 0, end: 1, raw: '1' },
            passageWindow: 'x',
            deterministicScore: 0.9,
            deterministicBucket: 'high',
            matchedTermsSample: [],
            passageVerdict: { status: 'pass' },
            claimGrounding: [
              {
                claim: 'a',
                verdict: 'supported',
                rationale: ['Source table confirms the dose.'],
                quoteValidation: { status: 'found', checkedQuotes: 1, matchedQuotes: 1 }
              },
              {
                claim: 'b',
                verdict: 'contradicted',
                quoteValidation: { status: 'not_found', checkedQuotes: 1, matchedQuotes: 0 }
              }
            ]
          },
          {
            inTextSpan: { start: 2, end: 3, raw: '2' },
            passageWindow: 'y',
            deterministicScore: 0.3,
            deterministicBucket: 'low',
            matchedTermsSample: [],
            passageVerdict: { status: 'warn', reasons: ['low overlap'] },
            claimGrounding: [{ claim: 'c', verdict: 'weak' }]
          }
        ]
      }),
      emptyFinding({
        bibKey: 'b2',
        l3Coverage: 'abstract_only_closed'
      })
    ])
    const summary = buildSharhLiteSummary(report)

    expect(summary.findingsReviewed).toBe(2)
    expect(summary.coverageBreakdown.full_text_oa_unpaywall).toBe(1)
    expect(summary.coverageBreakdown.abstract_only_closed).toBe(1)
    expect(summary.passageBuckets).toEqual({ low: 1, medium: 0, high: 1 })

    const b1 = summary.claimBreakdownByFinding.find((row) => row.bibKey === 'b1')
    expect(b1).toBeDefined()
    expect(b1!.supported).toBe(1)
    expect(b1!.contradicted).toBe(1)
    expect(b1!.weak).toBe(1)
    expect(b1!.auditedClaims).toBe(3)
    expect(b1!.invalidQuotes).toBe(1)
    expect(b1!.topRationale).toContain('Source table confirms the dose.')
    expect(b1!.l3Coverage).toBe('full_text_oa_unpaywall')

    expect(summary.claimBreakdownByFinding.find((row) => row.bibKey === 'b2')).toBeUndefined()
  })

  it('flags unresolved identity per finding and skips early-exit findings without coverage', () => {
    const report = baseReport([
      emptyFinding({
        bibKey: 'b1',
        layers: {
          registry: { status: 'fail', reasons: ['not found'] },
          metadata: { status: 'fail', reasons: ['title mismatch'] },
          passage: { status: 'pass' }
        },
        citeSites: [
          {
            inTextSpan: { start: 0, end: 1, raw: '1' },
            passageWindow: 'x',
            deterministicScore: 0.5,
            deterministicBucket: 'medium',
            matchedTermsSample: [],
            passageVerdict: { status: 'pass' },
            claimGrounding: [{ claim: 'a', verdict: 'supported' }]
          }
        ]
      }),
      emptyFinding({ bibKey: 'b2' })
    ])
    const summary = buildSharhLiteSummary(report)

    const b1 = summary.claimBreakdownByFinding.find((row) => row.bibKey === 'b1')
    expect(b1!.unresolvedIdentity).toBe(true)
    expect(b1!.topRationale).toEqual([])
    expect(summary.unresolvedIdentities).toBe(1)
    expect(summary.claimBreakdownByFinding).toHaveLength(1)
    expect(summary.findingsReviewed).toBe(2)
    expect(summary.coverageBreakdown.unavailable).toBe(0)
  })
})
