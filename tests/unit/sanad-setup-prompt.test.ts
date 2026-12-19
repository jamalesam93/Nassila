import { describe, expect, it } from 'vitest'
import {
  LLAMA_CPP_DEFAULT_BASE,
  LLAMA_CPP_URL,
  SANAD_DEFAULT_MODEL_ID,
  SANAD_HF_7B_URL
} from '../../src/shared/sanad-setup-links'
import { shouldAutoOpenSanadSetup } from '../../src/renderer/utils/sanad-setup-prompt'

describe('shouldAutoOpenSanadSetup', () => {
  it('opens when not dismissed and not tested', () => {
    expect(shouldAutoOpenSanadSetup({})).toBe(true)
  })

  it('does not open when dismissed', () => {
    expect(shouldAutoOpenSanadSetup({ sanadSetupDismissed: true })).toBe(false)
  })

  it('does not open when connection already tested', () => {
    expect(shouldAutoOpenSanadSetup({ sanadConnectionTested: true })).toBe(false)
  })
})

describe('sanad-setup-links', () => {
  it('exports the canonical 7B HF URL and default model id', () => {
    expect(SANAD_HF_7B_URL).toContain('nassila-sanad-7b')
    expect(SANAD_DEFAULT_MODEL_ID).toBe('nassila-sanad-7b')
  })

  it('exports the llama.cpp release URL and default localhost:8080 base', () => {
    expect(LLAMA_CPP_URL).toContain('ggml-org/llama.cpp')
    expect(LLAMA_CPP_DEFAULT_BASE).toBe('http://localhost:8080')
  })
})
