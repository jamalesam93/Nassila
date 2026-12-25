import { afterEach, describe, expect, it, vi } from 'vitest'
import {
  extractPaperIdentity,
  guessTitleFromFirstPage,
  matchPaperIdentity,
  targetsFromItems
} from '../../src/engine/papers/match'

describe('matchPaperIdentity (#19)', () => {
  const targets = targetsFromItems([
    { bibKey: '3', item: { id: 'a', type: 'article-journal', title: 'Attention Is All You Need', DOI: '10.5555/attn' } },
    { bibKey: '7', item: { id: 'b', type: 'article-journal', title: 'Deep Residual Learning' } }
  ])

  it('matches by normalized DOI first', () => {
    const match = matchPaperIdentity(
      { doi: 'https://doi.org/10.5555/ATTN', title: undefined },
      targets
    )
    expect(match).toEqual({ bibKeys: ['3'], kind: 'matched', matchedBy: 'doi' })
  })

  it('falls back to exact normalized title when DOIs miss', () => {
    const match = matchPaperIdentity(
      { doi: '10.9999/unknown', title: 'deep residual learning' },
      targets
    )
    expect(match).toEqual({ bibKeys: ['7'], kind: 'matched', matchedBy: 'title' })
  })

  it('reports multi-target title hits as ambiguous', () => {
    const twins = targetsFromItems([
      { bibKey: '1', item: { id: 'a', type: 'article-journal', title: 'Twin Study' } },
      { bibKey: '2', item: { id: 'b', type: 'article-journal', title: 'Twin Study' } }
    ])
    const match = matchPaperIdentity({ title: 'twin study' }, twins)
    expect(match.kind).toBe('ambiguous')
    expect(match.bibKeys).toEqual(['1', '2'])
  })

  it('returns unmatched without identity signals', () => {
    expect(matchPaperIdentity({}, targets)).toEqual({
      bibKeys: [],
      kind: 'unmatched',
      matchedBy: null
    })
  })

  it('derives a DOI from the file name when the body has none', () => {
    const match = matchPaperIdentity(
      { fileName: '10.5555/attn.pdf' },
      targets
    )
    expect(match.kind).toBe('matched')
    expect(match.matchedBy).toBe('doi')
  })

  it('matches bare filename stem to bibliography key when DOI/title miss', () => {
    const match = matchPaperIdentity({ fileName: '7.pdf' }, targets)
    expect(match).toEqual({ bibKeys: ['7'], kind: 'matched', matchedBy: 'bibKey' })
  })

  it('does not treat DOI-shaped filenames as bib-key stems', () => {
    const match = matchPaperIdentity({ fileName: '10.9999/unknown.pdf' }, targets)
    expect(match.kind).toBe('unmatched')
  })

  it('leaves stems with no matching bibliography key unmatched', () => {
    expect(matchPaperIdentity({ fileName: '56.pdf' }, targets)).toEqual({
      bibKeys: [],
      kind: 'unmatched',
      matchedBy: null
    })
  })

  it('prefers DOI over filename stem when both are present', () => {
    const match = matchPaperIdentity(
      { doi: '10.5555/attn', fileName: '7.pdf' },
      targets
    )
    expect(match).toEqual({ bibKeys: ['3'], kind: 'matched', matchedBy: 'doi' })
  })
})

describe('guessTitleFromFirstPage heuristics', () => {
  it('skips DOI, URL, and short noise lines', () => {
    const pageText = [
      '10.5555/some.doi',
      'https://publisher.example/landing',
      '12',
      'A Proper Research Paper Title Goes Here'
    ].join('\n')

    expect(guessTitleFromFirstPage(pageText)).toBe('A Proper Research Paper Title Goes Here')
  })
})

describe('extractPaperIdentity via native maktab-core (#19)', () => {
  afterEach(() => {
    delete (globalThis as { window?: unknown }).window
  })

  it('reads DOI and title signals from extracted text', async () => {
    ;(globalThis as { window?: unknown }).window = {
      api: {
        maktabExtractPdfBytes: vi.fn().mockResolvedValue({
          legacy: {
            text: '10.5555/body.doi\nAttention Is All You Need\n\npage two filler'
          }
        })
      }
    }

    const signals = await extractPaperIdentity(new ArrayBuffer(8), 'paper.pdf')

    expect(signals.doi).toBe('10.5555/body.doi')
    expect(signals.title).toBe('Attention Is All You Need')
  })

  it('survives a broken PDF by returning empty signals', async () => {
    ;(globalThis as { window?: unknown }).window = {
      api: {
        maktabExtractPdfBytes: vi.fn().mockRejectedValue(new Error('invalid pdf'))
      }
    }

    const signals = await extractPaperIdentity(new ArrayBuffer(8), 'broken.pdf')
    expect(signals).toEqual({})
  })
})
