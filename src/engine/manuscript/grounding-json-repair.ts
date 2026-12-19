/**
 * Lightweight JSON repair for L3 grounding model outputs.
 * Mirrors NassilaT training/scripts/json_repair.py (Phase 0.5). See docs/TRAINING.md.
 */

const FENCE_RE = /```(?:json)?\s*/gi
const OPTIONAL_KEY_RE = /("[\w-]+")\s*\?\s*:/g
const TRAILING_COMMA_RE = /,\s*([\]}])/g
const PREMATURE_ROOT_CLOSE_RE = /"\]\}\}\],\s*"overallVerdict"/g
const UNCLOSED_RATIONALE_ARRAY_RE = /"\}\],\s*"overallVerdict"/g
const MISSING_CLAIM_CLOSE_RE = /("\])\s*,\s*(\{\s*"claim")/g
/** Qwen3.5 thinking template family: `thinking\n<reasoning>\n response\n\n<json>`. */
const QWEN_THINKING_PREFIX_RE = /^\s*thinking\s*\n[\s\S]*?\n\s*response\s*\n\s*\n/
/** Defense form for runners that emit the raw thinking tokens. */
const QWEN_THINKING_TOKEN_RE = /<\|start_thinking\|>[\s\S]*?<\|end_thinking\|>\s*/g
/** Jais-3 / k2-horizon thinking tags (mirrors NassilaT training/scripts/json_repair.py). */
const JAIS_THINK_BLOCK_RE = /<ifm\|think(?:_fast(?:er)?)?>[\s\S]*?<\/ifm\|think(?:_fast(?:er)?)?>/g
const JAIS_LEADING_CLOSE_RE = /^<\/ifm\|think(?:_fast(?:er)?)?>\s*/

export function stripCodeFences(text: string): string {
  return text.replace(FENCE_RE, '').replace(/```/g, '')
}

export function sliceOuterObject(text: string): string {
  const start = text.indexOf('{')
  const end = text.lastIndexOf('}')
  if (start === -1 || end <= start) return text
  return text.slice(start, end + 1)
}

export function removeOptionalKeyMarkers(text: string): string {
  return text.replace(OPTIONAL_KEY_RE, '$1:')
}

export function removeTrailingCommas(text: string): string {
  let prev = ''
  let out = text
  while (prev !== out) {
    prev = out
    out = out.replace(TRAILING_COMMA_RE, '$1')
  }
  return out
}

export function fixOverallVerdictBraceErrors(text: string): string {
  return text
    .replace(PREMATURE_ROOT_CLOSE_RE, '"]}], "overallVerdict"')
    .replace(UNCLOSED_RATIONALE_ARRAY_RE, '"]}], "overallVerdict"')
}

/**
 * Model closed a claim's rationale array but dropped the claim object's `}` before
 * starting the next claim: `..."]  , {"claim"` → `..."]}, {"claim"`.
 */
export function fixMissingClaimObjectClose(text: string): string {
  return text.replace(MISSING_CLAIM_CLOSE_RE, '$1}, $2')
}

/**
 * Strip a leading Qwen3.5 thinking trace before the JSON payload.
 * Qwen3.5 Sanad GGUFs embed a thinking chat template; with default templates the
 * model emits `thinking\n<reasoning>\n response\n\n<json>`. Fires only when the
 * markers are present, so clean output passes through untouched. One code path
 * covers both 4B-class and 9B (same template family).
 */
export function stripQwenThinkingTraces(text: string): string {
  if (!text) return text
  let out = text
  const prefix = out.match(QWEN_THINKING_PREFIX_RE)
  if (prefix) {
    out = out.slice(prefix[0].length)
  }
  out = out.replace(QWEN_THINKING_TOKEN_RE, '')
  return out.trim()
}

/**
 * Strip Jais-3 (`k2-horizon`) `<ifm|think*>` blocks or a leading `</ifm|think*>` closing tag
 * before the JSON payload (defense-in-depth alongside fine-tuned immediate close).
 */
export function stripJaisThinkingTraces(text: string): string {
  if (!text) return text
  let out = text.trimStart()
  out = out.replace(JAIS_THINK_BLOCK_RE, '').trimStart()
  out = out.replace(JAIS_LEADING_CLOSE_RE, '').trimStart()
  return out.trim()
}

/** Apply the full repair pipeline. Always returns a string. */
export function repairGroundingJsonText(raw: string): string {
  if (!raw) return raw
  let out = raw.trim()
  out = stripJaisThinkingTraces(out)
  out = stripQwenThinkingTraces(out)
  out = stripCodeFences(out)
  out = sliceOuterObject(out)
  out = removeOptionalKeyMarkers(out)
  out = fixOverallVerdictBraceErrors(out)
  out = fixMissingClaimObjectClose(out)
  out = removeTrailingCommas(out)
  return out.trim()
}

function hasClaimsArray(parsed: unknown): parsed is Record<string, unknown> {
  return !!parsed && typeof parsed === 'object' && Array.isArray((parsed as Record<string, unknown>).claims)
}

/** Parse first complete top-level `{...}` when trailing junk breaks strict slice parse. */
export function tryParseFirstGroundingObject(
  text: string
): { ok: true; parsed: Record<string, unknown> } | { ok: false } {
  const prepared = repairGroundingJsonText(text)
  const start = prepared.indexOf('{')
  if (start === -1) return { ok: false }

  let depth = 0
  let inString = false
  let escape = false

  for (let i = start; i < prepared.length; i++) {
    const c = prepared[i]
    if (inString) {
      if (escape) {
        escape = false
        continue
      }
      if (c === '\\') {
        escape = true
        continue
      }
      if (c === '"') inString = false
      continue
    }
    if (c === '"') {
      inString = true
      continue
    }
    if (c === '{') depth++
    else if (c === '}') {
      depth--
      if (depth === 0) {
        try {
          const parsed = JSON.parse(prepared.slice(start, i + 1)) as unknown
          if (hasClaimsArray(parsed)) return { ok: true, parsed }
        } catch {
          /* try next closing brace */
        }
      }
    }
  }
  return { ok: false }
}

export function parseStrictGroundingJsonSlice(raw: string): { ok: true; parsed: Record<string, unknown> } | { ok: false; error: string } {
  const sliced = sliceOuterObject(stripCodeFences(raw.trim()))
  if (!sliced) return { ok: false, error: 'No JSON object in model output' }
  try {
    const parsed = JSON.parse(sliced) as unknown
    if (!hasClaimsArray(parsed)) return { ok: false, error: 'Missing claims array' }
    return { ok: true, parsed }
  } catch {
    return { ok: false, error: 'Invalid JSON from model' }
  }
}

export function parseGroundingJsonWithRepair(
  raw: string
): { ok: true; parsed: Record<string, unknown>; repaired: boolean } | { ok: false; error: string } {
  const strict = parseStrictGroundingJsonSlice(raw)
  if (strict.ok) return { ok: true, parsed: strict.parsed, repaired: false }

  const repairedText = repairGroundingJsonText(raw)
  if (repairedText) {
    try {
      const parsed = JSON.parse(repairedText) as unknown
      if (hasClaimsArray(parsed)) return { ok: true, parsed, repaired: true }
    } catch (e) {
      const msg = e instanceof Error ? e.message : String(e)
      if (!msg.includes('Unexpected') && !msg.toLowerCase().includes('extra')) {
        /* fall through to first-object */
      }
    }
  }

  const first = tryParseFirstGroundingObject(raw)
  if (first.ok) return { ok: true, parsed: first.parsed, repaired: true }

  return { ok: false, error: strict.error }
}
