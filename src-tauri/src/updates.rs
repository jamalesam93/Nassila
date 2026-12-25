use serde::Serialize;
use tauri::State;
use url::Url;

use crate::state::AppState;

const GITHUB_RELEASES_API: &str = "https://api.github.com/repos/gsakkaf93/Nassila/releases/latest";
const ALLOWED_LINK_PREFIXES: &[&str] = &[
    "https://github.com/gsakkaf93/Nassila",
    "https://huggingface.co/ieasybooks-org/waraqa",
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateCheckInfo {
    pub current_version: String,
    pub latest_version: Option<String>,
    pub update_available: bool,
    pub release_url: Option<String>,
    pub release_notes: Option<String>,
    pub published_at: Option<String>,
    pub status: String,
    pub error: Option<String>,
}

fn parse_semver_tuple(raw: &str) -> Option<(u64, u64, u64, bool)> {
    let trimmed = raw.trim().trim_start_matches(['v', 'V']);
    let (core, is_prerelease) = match trimmed.split_once('-') {
        Some((c, _)) => (c, true),
        None => (trimmed, false),
    };
    let core = core.split('+').next().unwrap_or(core);
    let mut parts = core.split('.');
    let major = parts.next()?.parse::<u64>().ok()?;
    let minor = parts.next()?.parse::<u64>().ok()?;
    let patch = parts.next()?.parse::<u64>().ok()?;
    Some((major, minor, patch, is_prerelease))
}

pub fn is_newer_semver(current: &str, candidate: &str) -> bool {
    let (Some(cur), Some(cand)) = (parse_semver_tuple(current), parse_semver_tuple(candidate))
    else {
        return false;
    };
    let cur_ver = (cur.0, cur.1, cur.2);
    let cand_ver = (cand.0, cand.1, cand.2);
    if cand_ver != cur_ver {
        return cand_ver > cur_ver;
    }
    // Matching numeric versions: final release beats prerelease.
    cur.3 && !cand.3
}

pub fn validate_allowed_external_link(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("Empty URL".to_owned());
    }
    let parsed = Url::parse(trimmed).map_err(|_| "Invalid URL".to_owned())?;
    if parsed.scheme() != "https" {
        return Err("Only HTTPS URLs are allowed".to_owned());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Authenticated URLs are not allowed".to_owned());
    }
    let normalized = parsed.as_str();
    let allowed = ALLOWED_LINK_PREFIXES.iter().any(|prefix| {
        normalized == *prefix
            || normalized
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('/'))
    });
    if !allowed {
        return Err("URL host/path is not in the allowlist".to_owned());
    }
    Ok(normalized.to_owned())
}

#[tauri::command]
pub async fn app_check_for_updates(state: State<'_, AppState>) -> Result<UpdateCheckInfo, String> {
    let current = env!("CARGO_PKG_VERSION").to_owned();
    let resp = match state
        .http_client
        .get(GITHUB_RELEASES_API)
        .header("user-agent", format!("Nassila/{current}"))
        .header("accept", "application/vnd.github+json")
        .send()
        .await
    {
        Ok(r) => r,
        Err(e) => {
            return Ok(UpdateCheckInfo {
                current_version: current,
                latest_version: None,
                update_available: false,
                release_url: None,
                release_notes: None,
                published_at: None,
                status: "error".to_owned(),
                error: Some(format!("Unable to reach GitHub: {e}")),
            });
        }
    };

    if resp.status().as_u16() == 404 {
        return Ok(UpdateCheckInfo {
            current_version: current.clone(),
            latest_version: Some(current),
            update_available: false,
            release_url: None,
            release_notes: None,
            published_at: None,
            status: "up_to_date".to_owned(),
            error: None,
        });
    }

    if !resp.status().is_success() {
        return Ok(UpdateCheckInfo {
            current_version: current,
            latest_version: None,
            update_available: false,
            release_url: None,
            release_notes: None,
            published_at: None,
            status: "error".to_owned(),
            error: Some(format!("GitHub returned HTTP {}", resp.status())),
        });
    }

    let data: serde_json::Value = match resp.json().await {
        Ok(v) => v,
        Err(e) => {
            return Ok(UpdateCheckInfo {
                current_version: current,
                latest_version: None,
                update_available: false,
                release_url: None,
                release_notes: None,
                published_at: None,
                status: "error".to_owned(),
                error: Some(format!("Invalid release payload: {e}")),
            });
        }
    };

    let tag = data
        .get("tag_name")
        .and_then(|v| v.as_str())
        .map(str::to_owned);
    let release_url = data
        .get("html_url")
        .and_then(|v| v.as_str())
        .map(str::to_owned);
    let release_notes = data
        .get("body")
        .and_then(|v| v.as_str())
        .map(|s| s.chars().take(600).collect::<String>());
    let published_at = data
        .get("published_at")
        .and_then(|v| v.as_str())
        .map(str::to_owned);

    let update_available = tag
        .as_deref()
        .is_some_and(|latest| is_newer_semver(&current, latest));
    let status = if update_available {
        "update_available"
    } else {
        "up_to_date"
    }
    .to_owned();

    Ok(UpdateCheckInfo {
        current_version: current,
        latest_version: tag,
        update_available,
        release_url,
        release_notes,
        published_at,
        status,
        error: None,
    })
}

#[tauri::command]
pub fn app_open_external_url(url: String) -> Result<(), String> {
    let safe_url = validate_allowed_external_link(&url)?;

    #[cfg(target_os = "windows")]
    let status = std::process::Command::new("rundll32")
        .arg("url.dll,FileProtocolHandler")
        .arg(&safe_url)
        .spawn()
        .map_err(|e| format!("Failed to open browser: {e}"));

    #[cfg(target_os = "macos")]
    let status = std::process::Command::new("open")
        .arg(&safe_url)
        .spawn()
        .map_err(|e| format!("Failed to open browser: {e}"));

    #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
    let status = std::process::Command::new("xdg-open")
        .arg(&safe_url)
        .spawn()
        .map_err(|e| format!("Failed to open browser: {e}"));

    status.map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn semver_comparison_handles_v_prefix_and_prerelease() {
        assert!(is_newer_semver("3.0.0", "v3.0.1"));
        assert!(is_newer_semver("3.0.0", "3.1.0"));
        assert!(is_newer_semver("2.2.0", "v3.0.0"));
        assert!(!is_newer_semver("3.0.0", "v3.0.0"));
        assert!(!is_newer_semver("3.0.0", "v2.9.9"));
        assert!(!is_newer_semver("3.0.0", "v3.0.0-beta.1"));
        assert!(is_newer_semver("3.0.0-beta.1", "3.0.0"));
    }

    #[test]
    fn external_link_validator_allows_only_expected_https_prefixes() {
        assert!(validate_allowed_external_link("https://github.com/gsakkaf93/Nassila/releases/tag/v3.0.0").is_ok());
        assert!(validate_allowed_external_link("https://huggingface.co/ieasybooks-org/waraqa").is_ok());
        assert!(validate_allowed_external_link("https://github.com/gsakkaf93/NassilaEvil").is_err());
        assert!(validate_allowed_external_link("http://github.com/gsakkaf93/Nassila").is_err());
        assert!(validate_allowed_external_link("https://evil.example/foo").is_err());
        assert!(validate_allowed_external_link("file:///C:/Windows/System32/calc.exe").is_err());
    }
}
