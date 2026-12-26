import { describe, expect, it } from 'vitest'
import {
  applyDedupeAliases,
  dedupeBibEntries,
  selectMappedBibliographyEntries,
  type BibEntry,
  type CitationMapping
} from '../../src/engine/manuscript/mapping'

describe('bibliography dedupe (#19)', () => {
  function item(partial: Record<string, unknown>): BibEntry['item'] {
    return { id: String(partial.id ?? 'x'), type: 'article-journal', ...partial } as BibEntry['item']
  }

  it('merges same-DOI entries and preserves cite sites via aliases', () => {
    const entries: BibEntry[] = [
      { key: '3', raw: 'Vaswani A. Attention. 2017.', item: item({ id: 'a', DOI: '10.5555/attn' }) },
      {
        key: '18',
        raw: 'Vaswani A. Attention. NeurIPS. 2017.',
        item: item({ id: 'b', DOI: 'https://doi.org/10.5555/attn' })
      }
    ]

    const result = dedupeBibEntries(entries)
    expect(result.entries.map((entry) => entry.key)).toEqual(['3'])
    expect(result.aliases).toEqual({ '18': '3' })
    expect(result.ambiguousGroups).toEqual([])
  })

  it('merges by normalized title + year when DOIs are absent', () => {
    const entries: BibEntry[] = [
      {
        key: '2',
        raw: 'Smith J. Deep Residual Learning. CVPR 2015.',
        item: item({ id: 'a', title: 'Deep Residual Learning for Image Recognition', issued: { 'date-parts': [[2015]] } })
      },
      {
        key: '9',
        raw: 'Smith, John. Deep residual learning for image recognition. 2015.',
        item: item({ id: 'b', title: 'Deep  residual learning for IMAGE recognition!', issued: { 'date-parts': [[2015]] } })
      }
    ]

    expect(dedupeBibEntries(entries).aliases).toEqual({ '9': '2' })
  })

  it('keeps conflicting-DOI same-title entries separate', () => {
    const entries: BibEntry[] = [
      {
        key: '4',
        raw: 'A retracted paper. 2019.',
        item: item({ id: 'a', title: 'Retracted findings', DOI: '10.1/one', issued: { 'date-parts': [[2019]] } })
      },
      {
        key: '5',
        raw: 'The corrected paper. 2019.',
        item: item({ id: 'b', title: 'Retracted findings', DOI: '10.2/two', issued: { 'date-parts': [[2019]] } })
      }
    ]

    expect(dedupeBibEntries(entries).aliases).toEqual({})
  })

  it('reports title-only look-alikes as ambiguous instead of merging', () => {
    const entries: BibEntry[] = [
      { key: '6', raw: 'An untitled-year study.', item: item({ id: 'a', title: 'Ambiguous Study' }) },
      { key: '7', raw: 'Another ambiguous study.', item: item({ id: 'b', title: 'Ambiguous Study' }) }
    ]

    const result = dedupeBibEntries(entries)
    expect(result.entries.map((entry) => entry.key)).toEqual(['6', '7'])
    expect(result.aliases).toEqual({})
    expect(result.ambiguousGroups).toEqual([['6', '7']])
  })

  it('rewrites citation matches onto canonical keys so both cite sites survive', () => {
    const entries: BibEntry[] = [
      { key: '3', raw: 'Same paper one.', item: item({ id: 'a', DOI: '10.5555/same' }) },
      { key: '18', raw: 'Same paper two.', item: item({ id: 'b', DOI: '10.5555/same' }) }
    ]
    const dedupe = dedupeBibEntries(entries)
    const mapped: CitationMapping[] = [
      {
        citation: { kind: 'numeric', raw: '[3]', start: 0, end: 3, numbers: [3], confidence: 'high' },
        matchedBibKeys: ['3'],
        warnings: []
      },
      {
        citation: { kind: 'numeric', raw: '[18]', start: 10, end: 14, numbers: [18], confidence: 'high' },
        matchedBibKeys: ['18'],
        warnings: []
      }
    ]
    applyDedupeAliases(mapped, dedupe.aliases)

    expect(mapped.every((m) => m.matchedBibKeys.join(',') === '3')).toBe(true)
    expect(selectMappedBibliographyEntries(dedupe.entries, mapped).map((e) => e.key)).toEqual(['3'])
  })

  it('returns no-op results for duplicate-free bibliographies', () => {
    const entries: BibEntry[] = [
      { key: '1', raw: 'One.', item: item({ id: 'a', DOI: '10.1/a' }) },
      { key: '2', raw: 'Two.', item: item({ id: 'b', DOI: '10.1/b' }) }
    ]
    const result = dedupeBibEntries(entries)
    expect(result.entries).toHaveLength(2)
    expect(result.aliases).toEqual({})
    expect(result.ambiguousGroups).toEqual([])
  })
})
