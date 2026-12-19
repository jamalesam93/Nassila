import { ipcMain, safeStorage, app } from 'electron'
import { buildLlmChatCompletionsUrl } from '../engine/network/llm-url'
import { readFile, writeFile } from 'fs/promises'
import { join } from 'path'
import { NASSILA_MODEL_ARTIFACTS } from '../shared/nassila-agent-tasks'

type LlmConfig = {
  baseUrl: string
  model: string
}

type ChatMessage = { role: 'system' | 'user' | 'assistant'; content: string }

type SecretsFile = { llmKeyBase64?: string }

function secretsPath(): string {
  return join(app.getPath('userData'), 'secrets.json')
}

async function readSecrets(): Promise<SecretsFile> {
  try {
    const raw = await readFile(secretsPath(), 'utf-8')
    const parsed = JSON.parse(raw) as SecretsFile
    return parsed && typeof parsed === 'object' ? parsed : {}
  } catch {
    return {}
  }
}

async function writeSecrets(secrets: SecretsFile): Promise<void> {
  await writeFile(secretsPath(), JSON.stringify(secrets, null, 2), 'utf-8')
}

function requireEncryption(): void {
  if (!safeStorage.isEncryptionAvailable()) {
    throw new Error('safeStorage encryption is not available on this platform')
  }
}

async function getLlmKey(): Promise<string> {
  requireEncryption()
  const secrets = await readSecrets()
  if (!secrets.llmKeyBase64) throw new Error('No LLM API key set')
  const encrypted = Buffer.from(secrets.llmKeyBase64, 'base64')
  return safeStorage.decryptString(encrypted)
}

async function getOrCreateAuditLlmKey(baseUrl: string): Promise<string> {
  try {
    return await getLlmKey()
  } catch (error) {
    let local = false
    try {
      const url = new URL(baseUrl.trim().startsWith('http') ? baseUrl.trim() : `http://${baseUrl.trim()}`)
      local = url.hostname === 'localhost' || url.hostname === '127.0.0.1'
    } catch {
      local = false
    }
    if (!local) throw error
    requireEncryption()
    const encrypted = safeStorage.encryptString('local')
    const secrets = await readSecrets()
    secrets.llmKeyBase64 = Buffer.from(encrypted).toString('base64')
    await writeSecrets(secrets)
    return 'local'
  }
}

export function isLlmEncryptionAvailable(): boolean {
  return safeStorage.isEncryptionAvailable()
}

export async function executeLlmChat(
  config: LlmConfig,
  messages: ChatMessage[],
  signal?: AbortSignal
): Promise<string> {
  if (!config || typeof config !== 'object') throw new Error('Invalid LLM config')
  if (typeof config.baseUrl !== 'string' || typeof config.model !== 'string') throw new Error('Invalid LLM config')
  if (!Array.isArray(messages) || messages.length === 0) throw new Error('Invalid messages')

  const apiKey = await getOrCreateAuditLlmKey(config.baseUrl)
  let url: string
  try {
    url = buildLlmChatCompletionsUrl(config.baseUrl)
  } catch (error) {
    throw new Error(error instanceof Error ? error.message : 'llm_url_not_allowed')
  }

  const isSanadModel =
    config.model === NASSILA_MODEL_ARTIFACTS.sanad7b ||
    config.model === NASSILA_MODEL_ARTIFACTS.sanad9b
  const response = await fetch(url, {
    method: 'POST',
    headers: {
      'content-type': 'application/json',
      'authorization': `Bearer ${apiKey}`
    },
    body: JSON.stringify({
      model: config.model,
      messages,
      temperature: 0.2,
      // Keep max_tokens bounded for Sanad 7B (Jais-3) and legacy 9B (Qwen3.5 thinking budget).
      ...(isSanadModel ? { max_tokens: 2048 } : {})
    }),
    signal
  })

  if (!response.ok) {
    const text = await response.text().catch(() => '')
    throw new Error(`LLM request failed: ${response.status} ${text}`.slice(0, 500))
  }

  const data = await response.json() as {
    choices?: { message?: { content?: string } }[]
  }
  const content = data.choices?.[0]?.message?.content
  if (!content) throw new Error('LLM returned no content')
  return content
}

export function registerLlmIpcHandlers(): void {
  ipcMain.handle('secrets:isEncryptionAvailable', () => safeStorage.isEncryptionAvailable())

  ipcMain.handle('secrets:hasLlmKey', async (): Promise<boolean> => {
    if (!safeStorage.isEncryptionAvailable()) return false
    try {
      const secrets = await readSecrets()
      return Boolean(secrets.llmKeyBase64 && secrets.llmKeyBase64.length > 10)
    } catch {
      return false
    }
  })

  ipcMain.handle('secrets:setLlmKey', async (_event, apiKey: unknown, opts?: unknown) => {
    if (typeof apiKey !== 'string') throw new Error('Invalid API key')
    const allowShort = !!(opts && typeof opts === 'object' && (opts as { allowShortPlaceholder?: unknown }).allowShortPlaceholder === true)
    const trimmed = apiKey.trim()
    if ((!allowShort && trimmed.length < 10) || trimmed.length < 1) throw new Error('Invalid API key')
    requireEncryption()
    const encrypted = safeStorage.encryptString(trimmed)
    const secrets = await readSecrets()
    secrets.llmKeyBase64 = Buffer.from(encrypted).toString('base64')
    await writeSecrets(secrets)
  })

  ipcMain.handle('secrets:clearLlmKey', async () => {
    const secrets = await readSecrets()
    delete secrets.llmKeyBase64
    await writeSecrets(secrets)
  })

  ipcMain.handle('llm:chat', async (_event, config: LlmConfig, messages: ChatMessage[]) => {
    return executeLlmChat(config, messages)
  })
}

