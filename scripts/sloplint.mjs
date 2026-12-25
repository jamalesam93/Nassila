#!/usr/bin/env node
/**
 * Nassila 3.0.0 sloplint — anti-AI-slop & design-contract checker for the React/TSX + Tailwind v4 renderer.
 *
 * Adapted from Nutlope/hallmark (`skills/hallmark/scripts/sloplint.mjs` & `references/gates.md`)
 * under its 3-tier severity architecture:
 *   - Floor  (non-waivable; exits 1 with --strict)
 *   - Reflex (waivable on record with `/* sloplint-waive: <rule> - <reason> *\/`)
 *   - Finish (craft suggestions; never blocks)
 *
 * Usage:
 *   node scripts/sloplint.mjs [dir-or-file ...] [--strict] [--json] [--tier floor|reflex|finish]
 * Defaults to scanning `src/renderer`.
 */
import { readFileSync, readdirSync, statSync } from 'node:fs'
import { join, extname, relative, resolve } from 'node:path'

const args = process.argv.slice(2)
const opts = {
  strict: false,
  json: false,
  tier: null,
  paths: []
}

for (let i = 0; i < args.length; i++) {
  const a = args[i]
  if (a === '--strict') opts.strict = true
  else if (a === '--json') opts.json = true
  else if (a === '--tier') opts.tier = (args[++i] || '').toLowerCase()
  else if (a === '--help' || a === '-h') {
    console.log('Usage: node scripts/sloplint.mjs [dir ...] [--strict] [--json] [--tier floor|reflex|finish]')
    process.exit(0)
  } else if (a.startsWith('--')) {
    console.error(`Unknown flag: ${a}`)
    process.exit(2)
  } else {
    opts.paths.push(a)
  }
}

const ROOT = process.cwd()
const TARGETS = opts.paths.length > 0 ? opts.paths : ['src/renderer']
const SKIP_DIRS = new Set(['node_modules', 'dist', 'build', 'out', 'assets', 'locales'])
const EXTENSIONS = new Set(['.ts', '.tsx', '.css'])

function collectFiles(targets) {
  const out = []
  const visit = (p) => {
    const abs = resolve(ROOT, p)
    let st
    try {
      st = statSync(abs)
    } catch {
      return
    }
    if (st.isDirectory()) {
      for (const entry of readdirSync(abs)) {
        if (entry.startsWith('.') || SKIP_DIRS.has(entry)) continue
        visit(join(abs, entry))
      }
    } else if (EXTENSIONS.has(extname(abs).toLowerCase())) {
      out.push(abs)
    }
  }
  for (const t of targets) visit(t)
  return out.sort()
}

const WAIVE_RE = /sloplint-waive:\s*([a-z0-9-]+)\s*-\s*([^\n*]{8,})/i
const RAW_COLOR_RE = /(#[0-9a-fA-F]{3,8}\b|\b(?:rgb|rgba|hsl|hsla|oklch|oklab)\s*\()/g
const TW_PALETTE_RE =
  /\b(?:bg|text|border|ring|from|via|to|fill|stroke|outline|decoration|divide)-(?:red|green|blue|amber|yellow|purple|violet|indigo|pink|rose|cyan|sky|teal|emerald|lime|orange|slate|gray|zinc|neutral|stone)-\d{2,3}(?:\/\d{1,3})?\b/g
const AI_GRADIENT_RE =
  /\b(?:from|via|to)-(?:purple|violet|indigo|fuchsia|pink)-\d+[^"'`]*\b(?:from|via|to)-(?:blue|cyan|sky|indigo|teal|pink)-\d+/g
const TRANSITION_ALL_RE = /\btransition-all\b|transition\s*:\s*all\b/g
const VIEWPORT_VW_RE = /\b(?:w-\[?100vw\]?|min-w-\[?100vw\]?|max-w-\[?100vw\]?)\b|:\s*100vw\b/g
const PHYSICAL_DIR_RE =
  /(?<![a-zA-Z0-9_-])(?:ml|mr|pl|pr|left|right|border-l|border-r|rounded-l|rounded-r|text-left|text-right)-(?:\[[^\]]+\]|[a-zA-Z0-9./]+)|\btext-left\b|\btext-right\b|\bborder-l\b|\bborder-r\b/g
const HEAVY_SHADOW_RE = /\bshadow-(?:lg|xl|2xl)\b/g
const EMOJI_UI_RE = /[\u{1F300}-\u{1FAFF}\u{2600}-\u{27BF}]/gu
const COUNTER_LINE_RE = /(?:Count|total|processed|length|percent|findings|issues|duplicates)\b/
const TABULAR_RE = /\btabular-nums\b/

/** True for globals.css token declarations inside `:root`, `.dark`, `@theme`, or `[data-theme` blocks. */
function isGlobalsTokenLine(relPath, line, inTokenBlock) {
  if (!relPath.endsWith('globals.css')) return false
  return inTokenBlock || /^\s*--[a-z0-9-]+\s*:/.test(line)
}

/** True for modal/popover/toast/dialog files where elevation shadows are expected. */
function isOverlayFile(relPath) {
  return /(?:Modal|Dialog|Toast|Dropdown|Tooltip|Popover|Menu|Palette|confirm-dialog)/i.test(relPath)
}

/** Detect nested `bg-card` inside an already-open `bg-card` JSX block (heuristic). */
function checkNestedCard(lines, addFinding) {
  const stack = []
  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]
    const opens = (line.match(/<(?:div|section|article|aside|main|header|form)\b/g) || []).length
    const closes = (line.match(/<\/(?:div|section|article|aside|main|header|form)>/g) || []).length
    const hasBgCard = /\bbg-card\b/.test(line)
    if (opens > 0 && hasBgCard) {
      if (stack.some((entry) => entry.isCard)) {
        addFinding('floor', 'nested-card', i + 1, 'Card container (`bg-card`) nested inside another `bg-card` (use tonal surface shift or hairline border instead)')
      }
    }
    for (let o = 0; o < opens; o++) {
      stack.push({ isCard: o === opens - 1 && hasBgCard })
    }
    for (let c = 0; c < closes; c++) {
      stack.pop()
    }
  }
}

const files = collectFiles(TARGETS)
const findings = []
const waivers = []

let sawReducedMotion = false
let sawOverflowControl = false

for (const file of files) {
  const rel = relative(ROOT, file).replace(/\\/g, '/')
  const content = readFileSync(file, 'utf-8')
  const lines = content.split(/\r?\n/)
  const isCss = rel.endsWith('.css')
  const isTsx = rel.endsWith('.tsx')
  const isGlobals = rel.endsWith('globals.css')

  if (isGlobals) {
    if (/prefers-reduced-motion\s*:\s*reduce/.test(content)) sawReducedMotion = true
    if (/overflow-x\s*:\s*(?:clip|hidden)/.test(content) || /overflow\s*:\s*hidden/.test(content)) {
      sawOverflowControl = true
    }
  }

  // Collect inline waivers for this file (valid for same line or next line)
  const fileWaivers = new Map()
  for (let i = 0; i < lines.length; i++) {
    const m = lines[i].match(WAIVE_RE)
    if (m) {
      const rule = m[1].toLowerCase()
      const reason = m[2].trim()
      fileWaivers.set(`${i + 1}:${rule}`, reason)
      fileWaivers.set(`${i + 2}:${rule}`, reason)
    }
  }

  const add = (tier, rule, lineNo, message) => {
    // Floor rules are strictly non-waivable (Hallmark § 1)
    if (tier !== 'floor') {
      const w = fileWaivers.get(`${lineNo}:${rule}`)
      if (w) {
        waivers.push({ file: rel, line: lineNo, rule, reason: w })
        return
      }
    }
    if (opts.tier && opts.tier !== tier) return
    findings.push({ tier, rule, file: rel, line: lineNo, message })
  }

  let braceDepth = 0
  let inTokenBlock = false

  for (let i = 0; i < lines.length; i++) {
    const line = lines[i]
    const trimmed = line.trim()
    const lineNo = i + 1

    // Skip single-line comments
    if (trimmed.startsWith('//') || (trimmed.startsWith('/*') && trimmed.endsWith('*/'))) {
      continue
    }

    if (isGlobals) {
      if (/(?:@theme|:root|\.dark|\[data-theme)/.test(line) && line.includes('{')) {
        inTokenBlock = true
      }
      braceDepth += (line.match(/\{/g) || []).length
      braceDepth -= (line.match(/\}/g) || []).length
      if (braceDepth <= 0) {
        braceDepth = 0
        inTokenBlock = false
      }
    }

    // --- FLOOR CHECKS ---
    // 1. Token purity: raw color literals outside globals.css token declarations
    if (!isGlobalsTokenLine(rel, line, inTokenBlock)) {
      // Allow CSS variable wrapper like hsl(var(--border))
      const scrubbed = line.replace(/(?:hsl|rgb|oklch)\(\s*var\(--[^)]+\)(?:\s*\/\s*[\d.]+%?)?\s*\)/g, '')
      // Skip non-UI data/test-only comment or SVG xmlns strings
      const matches = scrubbed.match(RAW_COLOR_RE)
      if (matches && !/\.svg["']|data:image|http:\/\//.test(line)) {
        // Ignore pure `#id` URL fragments or hex inside non-color regex/code constants in .ts utility files
        const realColors = matches.filter((m) => {
          if (m.startsWith('#')) return /^#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{4}|[0-9a-fA-F]{6}|[0-9a-fA-F]{8})$/.test(m)
          return true
        })
        if (realColors.length > 0 && (isCss || isTsx || /class|color|bg|border|fill|stroke/i.test(line))) {
          add('floor', 'raw-color', lineNo, `Raw color literal (${realColors.join(', ')}) outside token block`)
        }
      }
    }

    // 2. Hardcoded Tailwind palette utilities in TSX/TS
    if (!isCss) {
      const twMatches = line.match(TW_PALETTE_RE)
      if (twMatches) {
        add('floor', 'tailwind-palette', lineNo, `Hardcoded Tailwind palette utility (${[...new Set(twMatches)].join(', ')}) — use semantic design tokens`)
      }
    }

    // 3. AI purple/cyan gradients
    if (AI_GRADIENT_RE.test(line)) {
      add('floor', 'ai-gradient', lineNo, 'Generic purple/violet/indigo-to-blue/cyan gradient detected')
    }

    // 4. transition-all / transition: all
    if (TRANSITION_ALL_RE.test(line)) {
      add('floor', 'transition-all', lineNo, '`transition-all` / `transition: all` — list explicit properties (`transition-colors`, `transform`, `opacity`)')
    }

    // 5. 100vw viewport width overflow trap
    if (VIEWPORT_VW_RE.test(line)) {
      add('floor', 'viewport-100vw', lineNo, '`100vw` can trigger horizontal overflow — use `w-full`')
    }

    // 6. Emoji used as UI icon in TSX
    if (isTsx && !trimmed.startsWith('import ') && EMOJI_UI_RE.test(line)) {
      // Allow plain typography check/cross/symbols only inside i18n? No, flag decorative emoji in TSX
      const found = [...new Set(line.match(EMOJI_UI_RE) || [])]
      add('floor', 'emoji-icon', lineNo, `Raw emoji/symbol glyph in TSX (${found.join(' ')}) — use crisp lucide/react-icons or text`)
    }

    // --- REFLEX CHECKS (waivable on record) ---
    if (isTsx) {
      // 7. Physical directional utilities (break RTL mirroring)
      const phys = line.match(PHYSICAL_DIR_RE)
      if (phys) {
        add('reflex', 'physical-dir', lineNo, `Physical directional utility (${[...new Set(phys)].join(', ')}) — prefer logical \`ms-/me-/ps-/pe-/start-/end-/border-s-/border-e-/text-start/text-end\``)
      }

      // 8. Middle-dot template concatenation in JSX
      if (/·/.test(line) && !trimmed.includes('Hallmark')) {
        add('reflex', 'middle-dot', lineNo, 'Middle-dot (`·`) template concatenation — prefer hairline separator, gap spacing, or separate column')
      }

      // 9. Heavy drop shadows outside overlays
      if (!isOverlayFile(rel) && HEAVY_SHADOW_RE.test(line)) {
        const sh = line.match(HEAVY_SHADOW_RE)
        add('reflex', 'heavy-shadow', lineNo, `Heavy shadow (${[...new Set(sh)].join(', ')}) outside modal/popover — use tonal surface elevation + 1px hairline border`)
      }

      // --- FINISH CHECKS (craft suggestions, non-blocking) ---
      if (
        /<span\b[^>]*>/.test(line) &&
        COUNTER_LINE_RE.test(line) &&
        !TABULAR_RE.test(line) &&
        /(?:className=)/.test(line)
      ) {
        add('finish', 'tabular-nums', lineNo, 'Numeric counter/readout span without `tabular-nums`')
      }
    }
  }

  if (isTsx) {
    checkNestedCard(lines, add)
  }
}

// Global CSS floor checks
if (files.some((f) => f.endsWith('globals.css'))) {
  if (!sawReducedMotion && (!opts.tier || opts.tier === 'floor')) {
    findings.push({
      tier: 'floor',
      rule: 'reduced-motion',
      file: 'src/renderer/styles/globals.css',
      line: 1,
      message: 'Missing `@media (prefers-reduced-motion: reduce)` fallback block'
    })
  }
  if (!sawOverflowControl && (!opts.tier || opts.tier === 'finish')) {
    findings.push({
      tier: 'finish',
      rule: 'overflow-x-clip',
      file: 'src/renderer/styles/globals.css',
      line: 1,
      message: 'Consider explicit `overflow-x: clip` on `html, body` (Hallmark gate 34)'
    })
  }
}

const counts = { floor: 0, reflex: 0, finish: 0 }
const byRule = new Map()
const byFile = new Map()
for (const f of findings) {
  counts[f.tier]++
  const rk = `${f.tier}:${f.rule}`
  byRule.set(rk, (byRule.get(rk) || 0) + 1)
  byFile.set(f.file, (byFile.get(f.file) || 0) + 1)
}

if (opts.json) {
  console.log(JSON.stringify({ filesScanned: files.length, counts, waivers: waivers.length, findings }, null, 2))
} else {
  console.log(`\nNassila sloplint — scanned ${files.length} files in ${TARGETS.join(', ')}\n`)
  console.log(`  FLOOR  (non-waivable): ${counts.floor}`)
  console.log(`  REFLEX (waivable)    : ${counts.reflex}`)
  console.log(`  FINISH (craft notes) : ${counts.finish}`)
  console.log(`  WAIVED               : ${waivers.length}\n`)

  if (byRule.size > 0) {
    console.log('By rule:')
    const sortedRules = [...byRule.entries()].sort((a, b) => b[1] - a[1])
    for (const [rk, n] of sortedRules) {
      const [tier, rule] = rk.split(':')
      console.log(`  ${tier.toUpperCase().padEnd(6)} ${rule.padEnd(18)} ${String(n).padStart(4)}`)
    }
    console.log('')
  }

  if (byFile.size > 0) {
    console.log('Top files:')
    const sortedFiles = [...byFile.entries()].sort((a, b) => b[1] - a[1]).slice(0, 15)
    for (const [file, n] of sortedFiles) {
      console.log(`  ${String(n).padStart(4)}  ${file}`)
    }
    console.log('')
  }
}

if (opts.strict && counts.floor > 0) {
  console.error(`sloplint --strict: FAILED with ${counts.floor} Floor violation(s).`)
  process.exit(1)
}
