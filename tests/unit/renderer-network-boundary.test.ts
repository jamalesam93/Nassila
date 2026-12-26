import { readdirSync, readFileSync, statSync } from 'node:fs'
import { dirname, join, relative } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'

const testDir = dirname(fileURLToPath(import.meta.url))
const rendererDir = join(testDir, '..', '..', 'src', 'renderer')

const NATIVE_OCR_IMPORT =
  /from\s+['"][^'"]*(?:maktab\/native-pdf-inspector|@firecrawl\/pdf-inspector(?:-wasm)?['"]|main\/maktab\/)/

function tsFiles(dir: string): string[] {
  const files: string[] = []
  for (const entry of readdirSync(dir)) {
    const path = join(dir, entry)
    if (statSync(path).isDirectory()) files.push(...tsFiles(path))
    else if (/\.(ts|tsx)$/.test(entry)) files.push(path)
  }
  return files
}

describe('renderer network boundary (Tauri v2 single-process proxy)', () => {
  it('routes engine fetches through the SSRF-hardened Rust http_proxy_fetch transport', () => {
    const tauriBridge = readFileSync(join(rendererDir, 'bridge', 'tauri-api.ts'), 'utf-8')
    expect(tauriBridge).toContain('setFetchTransport')
    expect(tauriBridge).toContain("'http_proxy_fetch'")
    expect(tauriBridge).not.toContain('verifyUnifiedRegistry')
    expect(tauriBridge).not.toContain('lookupRaqimCandidates')
  })

  it('keeps legacy Electron/Node OCR backends out of the renderer', () => {
    const violations = tsFiles(rendererDir)
      .filter((file) => NATIVE_OCR_IMPORT.test(readFileSync(file, 'utf-8')))
      .map((file) => relative(rendererDir, file).replace(/\\/g, '/'))
    expect(violations).toEqual([])
  })
})
