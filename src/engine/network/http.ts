const DEFAULT_TIMEOUT_MS = 8000
const DEFAULT_MAX_RESPONSE_BYTES = 1024 * 1024

export interface FetchPolicy {
  timeoutMs?: number
}

export interface ResponseReadPolicy {
  maxBytes?: number
}

export interface UrlPolicy {
  allowHttp?: boolean
  allowLocalhost?: boolean
  allowPrivateHosts?: boolean
}

export type FetchTransport = (input: string | URL, init: RequestInit) => Promise<Response>

let customFetchTransport: FetchTransport | null = null

/** Installs the native Tauri Rust reqwest SSRF-safe proxy transport for policy fetches. */
export function setFetchTransport(transport: FetchTransport | null): void {
  customFetchTransport = transport
}

/** Lightweight client-side URL policy check (authoritative SSRF/DNS-rebinding/redirect enforcement lives in Rust `net_proxy.rs`). */
export function validateExternalUrl(rawUrl: string, policy: UrlPolicy = {}): URL {
  const parsed = new URL(rawUrl.trim())
  const allowHttp = policy.allowHttp === true
  if (parsed.protocol !== 'https:' && !(allowHttp && parsed.protocol === 'http:')) {
    throw new Error('Only HTTP(S) URLs are allowed')
  }
  if (parsed.username || parsed.password) {
    throw new Error('Authenticated URLs are not allowed')
  }
  const host = parsed.hostname.toLowerCase().replace(/^\[|\]$/g, '')
  const isLocal = host === 'localhost' || host === '127.0.0.1' || host === '::1'
  if (isLocal && !policy.allowLocalhost) throw new Error('Localhost URLs are not allowed')
  const isPriv =
    host === '0.0.0.0' ||
    host === '169.254.169.254' ||
    host === 'metadata.google.internal' ||
    host.endsWith('.local') ||
    /^(?:10|127|192\.168|169\.254|172\.(?:1[6-9]|2\d|3[01]))\./.test(host) ||
    /^(?:fc|fd|fe80:)/.test(host)
  if (!isLocal && !policy.allowPrivateHosts && (isPriv || (!host.includes('.') && !host.includes(':')))) {
    throw new Error('Private network URLs are not allowed')
  }
  return parsed
}

export function tryValidateExternalUrl(rawUrl: string, policy: UrlPolicy = {}): URL | null {
  try {
    return validateExternalUrl(rawUrl, policy)
  } catch {
    return null
  }
}

export async function fetchWithPolicy(
  input: string | URL,
  init: RequestInit = {},
  policy: FetchPolicy = {}
): Promise<Response> {
  const controller = new AbortController()
  const timeoutId = setTimeout(() => controller.abort(new Error('Request timed out')), policy.timeoutMs ?? DEFAULT_TIMEOUT_MS)
  const abortExternal = () => controller.abort(init.signal?.reason)
  init.signal?.addEventListener('abort', abortExternal, { once: true })
  try {
    return await (customFetchTransport ?? fetch)(input, { ...init, signal: controller.signal })
  } finally {
    clearTimeout(timeoutId)
    init.signal?.removeEventListener('abort', abortExternal)
  }
}

export async function readTextResponse(response: Response, policy: ResponseReadPolicy = {}): Promise<string> {
  const maxBytes = policy.maxBytes ?? DEFAULT_MAX_RESPONSE_BYTES
  const declared = Number.parseInt(response.headers.get('content-length') ?? '', 10)
  if (Number.isFinite(declared) && declared > maxBytes) throw new Error(`Response exceeded ${maxBytes} bytes`)
  const buf = new Uint8Array(await response.arrayBuffer())
  if (buf.byteLength > maxBytes) throw new Error(`Response exceeded ${maxBytes} bytes`)
  return new TextDecoder().decode(buf)
}

export async function readJsonResponse<T>(response: Response, policy: ResponseReadPolicy = {}): Promise<T> {
  return JSON.parse(await readTextResponse(response, policy)) as T
}

export async function fetchJsonOrNull<T>(
  input: string | URL,
  init: RequestInit = {},
  policy: FetchPolicy = {}
): Promise<T | null> {
  try {
    const response = await fetchWithPolicy(input, init, policy)
    if (!response.ok) return null
    return await readJsonResponse<T>(response)
  } catch {
    return null
  }
}
