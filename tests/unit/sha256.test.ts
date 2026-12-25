import { createHash } from 'node:crypto'
import { describe, expect, it } from 'vitest'
import { sha256Hex } from '../../src/engine/crypto/sha256'

function nodeSha256(text: string): string {
  return createHash('sha256').update(text).digest('hex')
}

describe('browser-safe sha256Hex', () => {
  it('matches node:crypto across empty, ASCII, Arabic UTF-8, and multi-block inputs', () => {
    const cases = [
      '',
      'hello world',
      'ناسيلا ٢٠٢٦ — سند',
      'a'.repeat(500),
      'العربية والإنكليزية 123 ٤٥٦ — '.repeat(25)
    ]

    for (const input of cases) {
      expect(sha256Hex(input)).toBe(nodeSha256(input))
    }
  })
})
