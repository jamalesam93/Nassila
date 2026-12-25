use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::str::FromStr;

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use keyring::Entry;
use reqwest::Method;
use reqwest::header::{HeaderMap, HeaderName, HeaderValue};
use serde::{Deserialize, Serialize};
use url::Url;

use crate::state::AppState;

const MAX_VALIDATED_REDIRECTS: usize = 5;
const DEFAULT_MAX_PROXY_BYTES: usize = 10 * 1024 * 1024;
const HARD_MAX_PROXY_BYTES: usize = 50 * 1024 * 1024;
const KEYRING_SERVICE: &str = "org.nassila.desktop";
const KEYRING_USER: &str = "llm-api-key";

fn is_sanad_model_name(model: &str) -> bool {
    model.trim().to_ascii_lowercase().contains("sanad")
}

fn build_chat_completions_endpoint(base_url: &Url) -> String {
    let trimmed = base_url.as_str().trim_end_matches('/');
    let without_v1 = trimmed
        .strip_suffix("/v1")
        .or_else(|| trimmed.strip_suffix("/V1"))
        .unwrap_or(trimmed);
    format!("{without_v1}/v1/chat/completions")
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyFetchRequest {
    pub url: String,
    pub method: Option<String>,
    pub headers: Option<Vec<(String, String)>>,
    pub body_base64: Option<String>,
    pub allow_http: Option<bool>,
    pub max_bytes: Option<usize>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyFetchResponse {
    pub ok: bool,
    pub status: u16,
    pub status_text: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body_base64: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LlmConfig {
    pub base_url: String,
    pub model: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LlmChatMessage {
    pub role: String,
    pub content: String,
}

fn is_localhost_host(host: &str) -> bool {
    let h = host.trim_matches(|c| c == '[' || c == ']').to_ascii_lowercase();
    h == "localhost" || h == "127.0.0.1" || h == "::1"
}

fn is_blocked_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_private()
        || ip.is_link_local()
        || ip.is_broadcast()
        || ip.is_multicast()
        || (o[0] == 100 && (o[1] & 0xC0) == 64) // CGNAT 100.64.0.0/10
}

fn is_blocked_ipv6(ip: Ipv6Addr) -> bool {
    if let Some(mapped) = ip.to_ipv4_mapped() {
        return is_blocked_ipv4(mapped);
    }
    let seg0 = ip.segments()[0];
    ip.is_unspecified()
        || ip.is_loopback()
        || ip.is_multicast()
        || (seg0 & 0xFE00) == 0xFC00 // unique local fc00::/7
        || (seg0 & 0xFFC0) == 0xFE80 // link-local fe80::/10
}

pub fn is_blocked_ip(ip: IpAddr, allow_localhost: bool) -> bool {
    if allow_localhost && ip.is_loopback() {
        return false;
    }
    match ip {
        IpAddr::V4(v4) => is_blocked_ipv4(v4),
        IpAddr::V6(v6) => is_blocked_ipv6(v6),
    }
}

pub fn validate_external_url(
    raw_url: &str,
    allow_http: bool,
    allow_localhost: bool,
) -> Result<Url, String> {
    let parsed = Url::parse(raw_url.trim()).map_err(|_| "Invalid URL".to_owned())?;
    let scheme = parsed.scheme();
    if scheme != "https" && !(allow_http && scheme == "http") {
        return Err("Only HTTP(S) URLs are allowed".to_owned());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Authenticated URLs are not allowed".to_owned());
    }

    let host_raw = parsed
        .host_str()
        .ok_or_else(|| "URL is missing hostname".to_owned())?;
    let host = host_raw
        .trim_matches(|c| c == '[' || c == ']')
        .to_ascii_lowercase();

    let is_local = is_localhost_host(&host);
    if is_local && !allow_localhost {
        return Err("Localhost URLs are not allowed".to_owned());
    }

    if !is_local {
        if host == "metadata.google.internal" || host.ends_with(".local") {
            return Err("Private network URLs are not allowed".to_owned());
        }
        if let Ok(ip) = host.parse::<IpAddr>() {
            if is_blocked_ip(ip, false) {
                return Err("Private network URLs are not allowed".to_owned());
            }
        } else if !host.contains('.') {
            return Err("Single-label hostnames are not allowed".to_owned());
        }
    }

    Ok(parsed)
}

async fn validate_resolved_ips(url: &Url, allow_localhost: bool) -> Result<(), String> {
    let host = url
        .host_str()
        .ok_or_else(|| "URL is missing hostname".to_owned())?
        .trim_matches(|c| c == '[' || c == ']');
    let port = url.port_or_known_default().unwrap_or(443);

    if let Ok(ip) = host.parse::<IpAddr>() {
        if is_blocked_ip(ip, allow_localhost) {
            return Err("Private network IP address is not allowed".to_owned());
        }
        return Ok(());
    }

    let addrs = tokio::net::lookup_host((host, port))
        .await
        .map_err(|e| format!("DNS resolution failed for {host}: {e}"))?;
    let mut saw_any = false;
    for addr in addrs {
        saw_any = true;
        if is_blocked_ip(addr.ip(), allow_localhost) {
            return Err("Resolved IP address is blocked by SSRF policy".to_owned());
        }
    }
    if !saw_any {
        return Err("Host did not resolve to any IP address".to_owned());
    }
    Ok(())
}

#[tauri::command]
pub async fn http_proxy_fetch(
    state: tauri::State<'_, AppState>,
    request: ProxyFetchRequest,
) -> Result<ProxyFetchResponse, String> {
    let allow_http = request.allow_http.unwrap_or(false);
    let max_bytes = request
        .max_bytes
        .unwrap_or(DEFAULT_MAX_PROXY_BYTES)
        .min(HARD_MAX_PROXY_BYTES);

    let method = match request.method.as_deref() {
        Some(m) => Method::from_str(&m.to_ascii_uppercase())
            .map_err(|_| format!("Invalid HTTP method: {m}"))?,
        None => Method::GET,
    };

    let mut header_map = HeaderMap::new();
    if let Some(pairs) = request.headers {
        for (k, v) in pairs {
            if let (Ok(name), Ok(val)) = (HeaderName::from_str(&k), HeaderValue::from_str(&v)) {
                // Skip hop-by-hop / forbidden override headers.
                if name == "host" || name == "content-length" {
                    continue;
                }
                header_map.insert(name, val);
            }
        }
    }

    let body_bytes = match request.body_base64 {
        Some(ref b64) if !b64.is_empty() => {
            Some(BASE64.decode(b64).map_err(|e| format!("Invalid base64 body: {e}"))?)
        }
        _ => None,
    };

    let mut current_url = validate_external_url(&request.url, allow_http, false)?;
    let mut current_method = method;
    let mut current_body = body_bytes;

    for hop in 0..=MAX_VALIDATED_REDIRECTS {
        validate_resolved_ips(&current_url, false).await?;

        let mut req_builder = state
            .http_client
            .request(current_method.clone(), current_url.clone())
            .headers(header_map.clone());
        if let Some(ref b) = current_body {
            req_builder = req_builder.body(b.clone());
        }

        let response = req_builder
            .send()
            .await
            .map_err(|e| format!("Network request failed: {e}"))?;

        let status = response.status();
        if status.is_redirection() {
            if hop >= MAX_VALIDATED_REDIRECTS {
                return Err("Too many redirects".to_owned());
            }
            let location = response
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|v| v.to_str().ok())
                .ok_or_else(|| "Redirect missing location".to_owned())?;
            let next_url = current_url
                .join(location)
                .map_err(|_| "Invalid redirect location".to_owned())?;
            current_url = validate_external_url(next_url.as_str(), allow_http, false)?;
            if status.as_u16() == 303 || (current_method == Method::POST && (status.as_u16() == 301 || status.as_u16() == 302)) {
                current_method = Method::GET;
                current_body = None;
            }
            continue;
        }

        if let Some(cl) = response.content_length()
            && cl as usize > max_bytes
        {
            return Err(format!("Response exceeded {max_bytes} bytes"));
        }

        let final_url = response.url().to_string();
        let status_text = status.canonical_reason().unwrap_or("").to_owned();
        let resp_headers: Vec<(String, String)> = response
            .headers()
            .iter()
            .filter_map(|(k, v)| v.to_str().ok().map(|s| (k.as_str().to_owned(), s.to_owned())))
            .collect();

        let bytes = response
            .bytes()
            .await
            .map_err(|e| format!("Failed to read response body: {e}"))?;
        if bytes.len() > max_bytes {
            return Err(format!("Response exceeded {max_bytes} bytes"));
        }

        return Ok(ProxyFetchResponse {
            ok: status.is_success(),
            status: status.as_u16(),
            status_text,
            url: final_url,
            headers: resp_headers,
            body_base64: BASE64.encode(&bytes),
        });
    }

    Err("Too many redirects".to_owned())
}

#[tauri::command]
pub async fn network_check(state: tauri::State<'_, AppState>) -> Result<String, String> {
    let ok = state
        .http_client
        .get("https://api.crossref.org/works?rows=0")
        .header("user-agent", "Nassila/3.0 (mailto:support@nassila.org)")
        .send()
        .await
        .map(|r| r.status().is_success() || r.status().is_client_error())
        .unwrap_or(false);
    Ok(if ok { "online" } else { "offline" }.to_owned())
}

fn keyring_entry() -> Result<Entry, String> {
    Entry::new(KEYRING_SERVICE, KEYRING_USER)
        .map_err(|e| format!("OS keyring error: {e}"))
}

#[tauri::command]
pub fn secrets_is_encryption_available() -> bool {
    keyring_entry().is_ok()
}

#[tauri::command]
pub fn secrets_has_llm_key() -> bool {
    keyring_entry()
        .and_then(|e| e.get_password().map_err(|err| err.to_string()))
        .is_ok_and(|s| !s.trim().is_empty())
}

#[tauri::command]
pub fn secrets_set_llm_key(
    api_key: String,
    allow_short_placeholder: Option<bool>,
) -> Result<(), String> {
    let trimmed = api_key.trim();
    let allow_short = allow_short_placeholder.unwrap_or(false);
    if (!allow_short && trimmed.len() < 10) || trimmed.is_empty() {
        return Err("Invalid API key".to_owned());
    }
    keyring_entry()?
        .set_password(trimmed)
        .map_err(|e| format!("Failed to store API key: {e}"))
}

#[tauri::command]
pub fn secrets_clear_llm_key() -> Result<(), String> {
    let entry = keyring_entry()?;
    let _ = entry.delete_credential();
    Ok(())
}

fn validate_llm_base_url(raw: &str) -> Result<(Url, bool), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("llm_url_not_allowed: empty URL".to_owned());
    }
    let with_scheme = if trimmed.starts_with("http://") || trimmed.starts_with("https://") {
        trimmed.to_owned()
    } else {
        format!("http://{trimmed}")
    };
    let parsed = Url::parse(&with_scheme).map_err(|_| "llm_url_not_allowed: invalid URL".to_owned())?;
    let host = parsed
        .host_str()
        .ok_or_else(|| "llm_url_not_allowed: missing host".to_owned())?;
    let is_local = is_localhost_host(host);
    if is_local {
        if parsed.scheme() != "http" {
            return Err("llm_url_not_allowed: local LLM runners must use HTTP".to_owned());
        }
        let validated = validate_external_url(parsed.as_str(), true, true)
            .map_err(|e| format!("llm_url_not_allowed: {e}"))?;
        Ok((validated, true))
    } else {
        if parsed.scheme() != "https" {
            return Err("llm_url_not_allowed: remote LLM endpoints must use HTTPS".to_owned());
        }
        let validated = validate_external_url(parsed.as_str(), false, false)
            .map_err(|e| format!("llm_url_not_allowed: {e}"))?;
        Ok((validated, false))
    }
}

#[tauri::command]
pub async fn llm_chat(
    state: tauri::State<'_, AppState>,
    config: LlmConfig,
    messages: Vec<LlmChatMessage>,
) -> Result<String, String> {
    if messages.is_empty() {
        return Err("Invalid messages".to_owned());
    }
    let (base_url, is_local) = validate_llm_base_url(&config.base_url)?;
    if !is_local {
        validate_resolved_ips(&base_url, false).await?;
    }

    let api_key = match keyring_entry().and_then(|e| e.get_password().map_err(|err| err.to_string())) {
        Ok(k) if !k.trim().is_empty() => k,
        _ if is_local => {
            if let Ok(e) = keyring_entry() {
                let _ = e.set_password("local");
            }
            "local".to_owned()
        }
        _ => return Err("No LLM API key set".to_owned()),
    };

    let endpoint = build_chat_completions_endpoint(&base_url);
    let is_sanad = is_sanad_model_name(&config.model);

    let mut payload = serde_json::json!({
        "model": config.model,
        "messages": messages,
        "temperature": if is_sanad { 0.0 } else { 0.2 }
    });
    if is_sanad {
        payload["max_tokens"] = serde_json::json!(2048);
    }

    let response = state
        .llm_client
        .post(&endpoint)
        .header("content-type", "application/json")
        .bearer_auth(api_key)
        .json(&payload)
        .send()
        .await
        .map_err(|e| format!("LLM request failed: {e}"))?;

    if !response.status().is_success() {
        let status = response.status();
        let text = response.text().await.unwrap_or_default();
        let msg = format!("LLM request failed: {status} {text}");
        return Err(msg.chars().take(500).collect());
    }

    let data: serde_json::Value = response
        .json()
        .await
        .map_err(|e| format!("Failed to parse LLM response: {e}"))?;
    data.get("choices")
        .and_then(|c| c.get(0))
        .and_then(|c0| c0.get("message"))
        .and_then(|m| m.get("content"))
        .and_then(|v| v.as_str())
        .map(str::to_owned)
        .ok_or_else(|| "LLM returned no content".to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ssrf_validator_blocks_private_loopback_metadata_and_single_label() {
        assert!(validate_external_url("https://api.crossref.org/works", false, false).is_ok());
        assert!(validate_external_url("http://api.crossref.org/works", false, false).is_err());
        assert!(validate_external_url("http://localhost:8080/v1/models", true, false).is_err());
        assert!(validate_external_url("http://127.0.0.1:8080/v1/models", true, false).is_err());
        assert!(validate_external_url("http://[::1]:8080/", true, false).is_err());
        assert!(validate_external_url("https://10.0.0.1/secret", false, false).is_err());
        assert!(validate_external_url("https://172.16.5.1/secret", false, false).is_err());
        assert!(validate_external_url("https://192.168.1.1/admin", false, false).is_err());
        assert!(validate_external_url("https://169.254.169.254/latest/meta-data", false, false).is_err());
        assert!(validate_external_url("https://metadata.google.internal/", false, false).is_err());
        assert!(validate_external_url("https://intranet/", false, false).is_err());
        assert!(validate_external_url("https://user:pass@example.com/", false, false).is_err());

        // IPv4-mapped IPv6 loopback/private must be blocked.
        let mapped: IpAddr = "::ffff:127.0.0.1".parse().unwrap();
        assert!(is_blocked_ip(mapped, false));
        let mapped_priv: IpAddr = "::ffff:10.0.0.5".parse().unwrap();
        assert!(is_blocked_ip(mapped_priv, false));
    }

    #[test]
    fn llm_url_allows_local_http_and_remote_https_only() {
        assert!(validate_llm_base_url("http://127.0.0.1:8080").is_ok());
        assert!(validate_llm_base_url("localhost:8080").is_ok());
        assert!(validate_llm_base_url("https://api.openai.com").is_ok());
        assert!(validate_llm_base_url("http://api.openai.com").is_err());
        assert!(validate_llm_base_url("https://192.168.0.10").is_err());
        assert!(validate_llm_base_url("https://localhost:8080").is_err());

        let (u_plain, _) = validate_llm_base_url("http://127.0.0.1:8080").unwrap();
        assert_eq!(
            build_chat_completions_endpoint(&u_plain),
            "http://127.0.0.1:8080/v1/chat/completions"
        );
        let (u_v1, _) = validate_llm_base_url("http://127.0.0.1:8080/v1/").unwrap();
        assert_eq!(
            build_chat_completions_endpoint(&u_v1),
            "http://127.0.0.1:8080/v1/chat/completions"
        );
        assert!(is_sanad_model_name("nassila-sanad-7b"));
        assert!(is_sanad_model_name("nassila-sanad-7b-dkl-5.6g.gguf"));
        assert!(is_sanad_model_name("QinEmPeRoR93/nassila-sanad-7b"));
        assert!(!is_sanad_model_name("gpt-4o-mini"));
    }
}
