import { NASSILA_MODEL_ARTIFACTS } from './nassila-agent-tasks'

export const NASSILA_WEB_BASE = 'https://nassila-web.vercel.app'

export function sanadSetupDocsUrl(locale: string): string {
  const lang = locale === 'ar' ? 'ar' : 'en'
  return `${NASSILA_WEB_BASE}/${lang}/docs/sanad-setup`
}

/** Hugging Face GGUF repo (public) — sole active bilingual Sanad tier, 7B FT-7L (Jais-3-7B, DKL-5.6G recommended default). */
export const SANAD_HF_7B_URL = 'https://huggingface.co/QinEmPeRoR93/nassila-sanad-7b'
/** @deprecated Superseded English-only tier — 9B FT-6 (v119). Kept for legacy constants. */
export const SANAD_HF_9B_URL = 'https://huggingface.co/QinEmPeRoR93/nassila-sanad-9b'
/** @deprecated Retired (abstract-era). Kept for legacy constants. */
export const SANAD_HF_E4B_URL = 'https://huggingface.co/QinEmPeRoR93/nassila-sanad-e4b'

/** Local runner home pages / docs. */
export const LLAMA_CPP_URL = 'https://github.com/ggml-org/llama.cpp/releases'
export const VLLM_DOCS_URL = 'https://docs.vllm.ai/en/latest/'

/** Default OpenAI-compatible base URLs (Passage grounding settings). */
export const LLAMA_CPP_DEFAULT_BASE = 'http://localhost:8080'

export const SANAD_DEFAULT_MODEL_ID = NASSILA_MODEL_ARTIFACTS.sanad7b