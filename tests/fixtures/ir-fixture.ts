import type { DocumentIr } from '../../src/engine/manuscript/ir-adapter'

export function buildSimpleIr(options: {
  bodyParagraphs?: string[]
  citations?: DocumentIr['citations']
  citationMappings?: DocumentIr['citation_mappings']
  references?: Array<{ key: string; raw: string; title?: string; doi?: string; year?: string; authors?: Array<{ family?: string; given?: string }> }>
}): DocumentIr {
  const blocks: DocumentIr['blocks'] = []
  let id = 0
  for (const text of options.bodyParagraphs ?? []) {
    blocks.push({ id: id++, page: 1, kind: 'paragraph', role: 'body', text })
  }
  const refs = (options.references ?? []).map((r) => {
    const blockId = id++
    blocks.push({ id: blockId, page: 1, kind: 'paragraph', role: 'reference_entry', text: r.raw })
    return {
      key: r.key,
      raw: r.raw,
      block_id: blockId,
      csl: {
        entry_type: 'article-journal',
        title: r.title,
        doi: r.doi,
        year: r.year,
        authors: r.authors
      }
    }
  })

  return {
    schema_version: 'maktab-ir-v1',
    source_format: 'plain_text',
    blocks,
    reference_sections: refs.length > 0 ? [{ header_text: 'References', entries: refs }] : [],
    citations: options.citations ?? [],
    citation_mappings: options.citationMappings ?? []
  }
}
