import { NASSILA_MODEL_ARTIFACTS } from '../../shared/nassila-agent-tasks'

export interface LlmPreset {
  id: string
  label: string
  baseUrl: string
  defaultModel: string
  modelHints: string[]
}

/** Suggested Sanad GGUF id for local runners (datalist only) — sole active 7B tier. */
export const NASSILA_SANAD_MODEL_HINTS = [NASSILA_MODEL_ARTIFACTS.sanad7b] as const

export const LLM_PRESETS: LlmPreset[] = [
  {
    id: 'llamacpp',
    label: 'llama.cpp (local)',
    baseUrl: 'http://localhost:8080',
    defaultModel: '',
    modelHints: [...NASSILA_SANAD_MODEL_HINTS]
  },
  {
    id: 'vllm',
    label: 'vLLM (local)',
    baseUrl: 'http://localhost:8000',
    defaultModel: '',
    modelHints: [...NASSILA_SANAD_MODEL_HINTS]
  },
  {
    id: 'custom',
    label: 'Custom (OpenAI-compatible)',
    baseUrl: '',
    defaultModel: '',
    modelHints: [...NASSILA_SANAD_MODEL_HINTS]
  },
  {
    id: 'cloud',
    label: 'Cloud API',
    baseUrl: '',
    defaultModel: '',
    modelHints: []
  }
]

const KNOWN_CLOUD_BASE_URLS = new Set([
  'https://api.openai.com',
  'https://openrouter.ai/api'
])

export function findPresetByBaseUrl(baseUrl: string): LlmPreset | undefined {
  const norm = (s: string) => s.replace(/\/+$/, '').toLowerCase()
  const target = norm(baseUrl)
  if (KNOWN_CLOUD_BASE_URLS.has(target)) {
    return LLM_PRESETS.find((p) => p.id === 'cloud')
  }
  return LLM_PRESETS.find((p) => p.id !== 'custom' && p.id !== 'cloud' && norm(p.baseUrl) === target)
}

export function resolveLlmPreset(presetId: string): LlmPreset {
  return LLM_PRESETS.find((p) => p.id === presetId) ?? LLM_PRESETS.find((p) => p.id === 'llamacpp')!
}
