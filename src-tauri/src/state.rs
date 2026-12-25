use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::AtomicBool;
use std::time::Duration;

use reqwest::redirect::Policy;

pub const CONFIG_DIR_NAME: &str = ".nassila";
pub const LEGACY_CONFIG_DIR_NAME: &str = ".citations-style";

pub struct AppState {
    pub readable_paths: Mutex<HashSet<String>>,
    pub writable_paths: Mutex<HashSet<String>>,
    pub allow_close: AtomicBool,
    pub http_client: reqwest::Client,
    pub llm_client: reqwest::Client,
}

impl AppState {
    pub fn new() -> Result<Self, String> {
        let http_client = reqwest::Client::builder()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(15))
            .connect_timeout(Duration::from_secs(8))
            .build()
            .map_err(|e| format!("Failed to initialize HTTP client: {e}"))?;

        let llm_client = reqwest::Client::builder()
            .redirect(Policy::none())
            .timeout(Duration::from_secs(180))
            .connect_timeout(Duration::from_secs(10))
            .build()
            .map_err(|e| format!("Failed to initialize LLM client: {e}"))?;

        Ok(Self {
            readable_paths: Mutex::new(HashSet::new()),
            writable_paths: Mutex::new(HashSet::new()),
            allow_close: AtomicBool::new(false),
            http_client,
            llm_client,
        })
    }

    pub fn allow_readable(&self, paths: &[String]) {
        if let Ok(mut guard) = self.readable_paths.lock() {
            for p in paths {
                guard.insert(canonicalize_path(p));
            }
        }
    }

    pub fn allow_writable(&self, path: &str) {
        if let Ok(mut guard) = self.writable_paths.lock() {
            guard.insert(canonicalize_path(path));
        }
    }

    pub fn assert_readable(&self, path: &str) -> Result<PathBuf, String> {
        assert_allowed(&self.readable_paths, path, "read")
    }

    pub fn assert_writable(&self, path: &str) -> Result<PathBuf, String> {
        assert_allowed(&self.writable_paths, path, "write")
    }
}

fn assert_allowed(
    set: &Mutex<HashSet<String>>,
    raw_path: &str,
    action: &str,
) -> Result<PathBuf, String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err(format!("Invalid file path for {action}"));
    }
    let key = canonicalize_path(trimmed);
    let guard = set
        .lock()
        .map_err(|_| "Internal lock error checking path permissions".to_owned())?;
    if !guard.contains(&key) {
        return Err(format!("File {action} is not allowed for this path"));
    }
    Ok(PathBuf::from(trimmed))
}

/// Normalizes a filesystem path for canonical allowlist comparison.
/// Strips Windows extended-length prefix (`\\?\`) and lowercases on Windows.
pub fn canonicalize_path(raw: &str) -> String {
    let path = Path::new(raw);
    let resolved = fs::canonicalize(path).unwrap_or_else(|_| lexical_normalize(path));
    let mut s = resolved.to_string_lossy().into_owned();
    if cfg!(windows) {
        if let Some(stripped) = s.strip_prefix(r"\\?\") {
            s = stripped.to_owned();
        }
        s = s.replace('/', "\\").to_lowercase();
    }
    s
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let abs = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .unwrap_or_else(|_| PathBuf::from("."))
            .join(path)
    };
    let mut out = PathBuf::new();
    for comp in abs.components() {
        match comp {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Resolves `~/.nassila` (falling back to legacy `~/.citations-style` if it already exists).
pub fn resolve_config_dir() -> Result<PathBuf, String> {
    let home = dirs::home_dir().ok_or_else(|| "Unable to resolve user home directory".to_owned())?;
    let nassila = home.join(CONFIG_DIR_NAME);
    if nassila.exists() {
        return Ok(nassila);
    }
    let legacy = home.join(LEGACY_CONFIG_DIR_NAME);
    if legacy.exists() {
        return Ok(legacy);
    }
    fs::create_dir_all(&nassila)
        .map_err(|e| format!("Failed to create config directory {}: {e}", nassila.display()))?;
    Ok(nassila)
}

pub fn ensure_subdir(name: &str) -> Result<PathBuf, String> {
    let dir = resolve_config_dir()?.join(name);
    fs::create_dir_all(&dir)
        .map_err(|e| format!("Failed to create directory {}: {e}", dir.display()))?;
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowlist_blocks_unapproved_and_traversal_paths() {
        let state = AppState::new().expect("state");
        assert!(state.assert_readable("C:\\secret\\notes.txt").is_err());

        let tmp = tempfile::tempdir().expect("tempdir");
        let file = tmp.path().join("paper.pdf");
        fs::write(&file, b"%PDF-1.4").expect("write");
        let file_str = file.to_string_lossy().into_owned();

        state.allow_readable(std::slice::from_ref(&file_str));
        assert!(state.assert_readable(&file_str).is_ok());

        let sibling = tmp.path().join("other.pdf");
        fs::write(&sibling, b"%PDF-1.4").expect("write");
        let traversal = format!(
            "{}{}{}",
            file.parent().unwrap().display(),
            std::path::MAIN_SEPARATOR,
            "sub\\..\\other.pdf"
        );
        assert!(state.assert_readable(&traversal).is_err());
    }
}
