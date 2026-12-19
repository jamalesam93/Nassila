import { describe, expect, it } from 'vitest'
import { findPresetByBaseUrl } from '../../src/renderer/settings/llm-presets'
import {
  applyLlmPreset,
  allowsShortLlmKey,
  inferCloudEndpointFromKey,
  isLocalRunnerPreset,
  isNassilaSanadModel,
  migrateLegacyLlmBaseUrl,
  migrateLlmPresetId,
  modelForSanadTier,
  sanadTierFromModel
} from '../../src/renderer/utils/llm-config-utils'

describe('migrateLlmPresetId', () => {
  it('maps legacy cloud presets to cloud', () => {
    expect(migrateLlmPresetId('openai')).toBe('cloud')
    expect(migrateLlmPresetId('openrouter')).toBe('cloud')
    expect(migrateLlmPresetId('together')).toBe('cloud')
    expect(migrateLlmPresetId('dashscope-intl')).toBe('cloud')
  })

  it('migrates legacy local presets to llamacpp and keeps active local presets', () => {
    expect(migrateLlmPresetId('lmstudio')).toBe('llamacpp')
    expect(migrateLlmPresetId('ollama')).toBe('llamacpp')
    expect(migrateLlmPresetId('llamacpp')).toBe('llamacpp')
    expect(migrateLlmPresetId('vllm')).toBe('vllm')
  })

  it('falls back unknown ids to llamacpp', () => {
    expect(migrateLlmPresetId('does-not-exist')).toBe('llamacpp')
  })
})

describe('migrateLegacyLlmBaseUrl', () => {
  it('upgrades stock legacy runner URLs to llama.cpp :8080', () => {
    expect(migrateLegacyLlmBaseUrl('lmstudio', 'http://localhost:1234')).toBe('http://localhost:8080')
    expect(migrateLegacyLlmBaseUrl('lmstudio', 'http://localhost:1234/')).toBe('http://localhost:8080')
    expect(migrateLegacyLlmBaseUrl('ollama', 'http://localhost:11434')).toBe('http://localhost:8080')
  })

  it('preserves custom ports and custom presets', () => {
    expect(migrateLegacyLlmBaseUrl('custom', 'http://localhost:1234')).toBe('http://localhost:1234')
    expect(migrateLegacyLlmBaseUrl('lmstudio', 'http://localhost:9999')).toBe('http://localhost:9999')
    expect(migrateLegacyLlmBaseUrl('llamacpp', 'http://localhost:8080')).toBe('http://localhost:8080')
  })
})

describe('Sanad 7B tier helpers', () => {
  it('defaults to 7b and nassila-sanad-7b', () => {
    expect(sanadTierFromModel()).toBe('7b')
    expect(modelForSanadTier()).toBe('nassila-sanad-7b')
    expect(isNassilaSanadModel('nassila-sanad-7b')).toBe(true)
    expect(isNassilaSanadModel('nassila-sanad-9b')).toBe(false)
  })
})

describe('inferCloudEndpointFromKey', () => {
  it('detects OpenRouter keys', () => {
    expect(inferCloudEndpointFromKey('sk-or-v1-abc')).toEqual({
      baseUrl: 'https://openrouter.ai/api',
      providerKind: 'openrouter'
    })
  })

  it('detects OpenAI keys', () => {
    expect(inferCloudEndpointFromKey('sk-proj-abc')).toEqual({
      baseUrl: 'https://api.openai.com',
      providerKind: 'openai'
    })
  })

  it('returns unknown for opaque keys', () => {
    expect(inferCloudEndpointFromKey('my-custom-key')).toEqual({
      baseUrl: '',
      providerKind: 'unknown'
    })
  })
})

describe('applyLlmPreset', () => {
  it('returns base URL only for local runners', () => {
    expect(applyLlmPreset('llamacpp')).toEqual({
      baseUrl: 'http://localhost:8080',
      model: ''
    })
    expect(applyLlmPreset('vllm')).toEqual({
      baseUrl: 'http://localhost:8000',
      model: ''
    })
  })

  it('returns empty fields for cloud', () => {
    expect(applyLlmPreset('cloud')).toEqual({ baseUrl: '', model: '' })
  })
})

describe('allowsShortLlmKey', () => {
  it('disallows cloud preset', () => {
    expect(allowsShortLlmKey('cloud', '')).toBe(false)
  })

  it('allows local runners', () => {
    expect(allowsShortLlmKey('llamacpp', 'http://localhost:8080')).toBe(true)
  })
})

describe('isLocalRunnerPreset', () => {
  it('includes local runners and custom', () => {
    expect(isLocalRunnerPreset('llamacpp')).toBe(true)
    expect(isLocalRunnerPreset('vllm')).toBe(true)
    expect(isLocalRunnerPreset('custom')).toBe(true)
  })

  it('excludes cloud', () => {
    expect(isLocalRunnerPreset('cloud')).toBe(false)
  })
})

describe('findPresetByBaseUrl', () => {
  it('maps known cloud URLs to cloud preset', () => {
    expect(findPresetByBaseUrl('https://openrouter.ai/api')?.id).toBe('cloud')
    expect(findPresetByBaseUrl('https://api.openai.com/')?.id).toBe('cloud')
  })

  it('maps llama.cpp default port to llamacpp preset', () => {
    expect(findPresetByBaseUrl('http://localhost:8080')?.id).toBe('llamacpp')
  })
})
