use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use regex::Regex;
use serde::{Deserialize, Serialize};
use tauri::AppHandle;
use tauri::ipc::Response as IpcResponse;
use tauri_plugin_dialog::{DialogExt, FilePath};
use tauri_plugin_notification::NotificationExt;
use tokio::sync::oneshot;
use walkdir::WalkDir;

use crate::state::{AppState, ensure_subdir, resolve_config_dir};

const MAX_CONFIG_BYTES: usize = 1024 * 1024;
const MAX_PREFS_BYTES: usize = 32_000;
const MAX_PAPERS_SCAN_FILES: usize = 200;
const MAX_PAPERS_FILE_BYTES: u64 = 50 * 1024 * 1024;
const MAX_PAPERS_SCAN_DEPTH: usize = 6;
const MAX_PERSISTED_PROVENANCE: usize = 50;

#[derive(Debug, Clone, Deserialize)]
pub struct FileDialogFilter {
    pub name: String,
    pub extensions: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenDialogOptions {
    pub filters: Option<Vec<FileDialogFilter>>,
    pub multi_selections: Option<bool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveDialogOptions {
    pub default_path: Option<String>,
    pub filters: Option<Vec<FileDialogFilter>>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PaperFileEntry {
    pub path: String,
    pub name: String,
    pub size_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct PapersScanResult {
    pub root: Option<String>,
    pub files: Vec<PaperFileEntry>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StructureTemplate {
    pub id: String,
    pub name: String,
    pub headings: HashMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Serialize)]
pub struct AppAbout {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, Deserialize)]
pub struct NotifyPayload {
    pub title: String,
    pub body: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct NotifyResult {
    pub shown: bool,
}

fn sanitize_filters(raw: Option<Vec<FileDialogFilter>>) -> Vec<(String, Vec<String>)> {
    raw.unwrap_or_default()
        .into_iter()
        .filter_map(|f| {
            let exts: Vec<String> = f
                .extensions
                .into_iter()
                .filter(|e| !e.is_empty() && e.chars().all(|c| c.is_ascii_alphanumeric()))
                .collect();
            if exts.is_empty() {
                None
            } else {
                Some((f.name, exts))
            }
        })
        .collect()
}

fn file_path_to_string(fp: FilePath) -> Option<String> {
    fp.into_path().ok().map(|p| p.to_string_lossy().into_owned())
}

#[tauri::command]
pub async fn dialog_open_file(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    options: Option<OpenDialogOptions>,
) -> Result<Option<Vec<String>>, String> {
    let opts = options.unwrap_or_default();
    let multi = opts.multi_selections.unwrap_or(false);
    let mut filters = sanitize_filters(opts.filters);
    if filters.is_empty() {
        filters = vec![
            (
                "All Supported".to_owned(),
                vec![
                    "bib".into(),
                    "ris".into(),
                    "json".into(),
                    "docx".into(),
                    "pdf".into(),
                    "txt".into(),
                ],
            ),
            ("BibTeX".to_owned(), vec!["bib".into()]),
            ("RIS".to_owned(), vec!["ris".into()]),
            ("CSL-JSON".to_owned(), vec!["json".into()]),
            ("Word Document".to_owned(), vec!["docx".into()]),
            ("PDF".to_owned(), vec!["pdf".into()]),
            ("Plain Text".to_owned(), vec!["txt".into()]),
        ];
    }

    let mut builder = app.dialog().file();
    for (name, exts) in &filters {
        let refs: Vec<&str> = exts.iter().map(String::as_str).collect();
        builder = builder.add_filter(name, &refs);
    }

    let (tx, rx) = oneshot::channel();
    if multi {
        builder.pick_files(move |selected| {
            let paths = selected.map(|v| {
                v.into_iter()
                    .filter_map(file_path_to_string)
                    .collect::<Vec<_>>()
            });
            let _ = tx.send(paths);
        });
    } else {
        builder.pick_file(move |selected| {
            let paths = selected.and_then(file_path_to_string).map(|p| vec![p]);
            let _ = tx.send(paths);
        });
    }

    let result = rx.await.map_err(|_| "File dialog cancelled unexpectedly".to_owned())?;
    if let Some(ref paths) = result {
        state.allow_readable(paths);
    }
    Ok(result)
}

#[tauri::command]
pub async fn dialog_save_file(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
    options: Option<SaveDialogOptions>,
) -> Result<Option<String>, String> {
    let opts = options.unwrap_or_default();
    let mut filters = sanitize_filters(opts.filters);
    if filters.is_empty() {
        filters = vec![
            ("BibTeX".to_owned(), vec!["bib".into()]),
            ("RIS".to_owned(), vec!["ris".into()]),
            ("CSL-JSON".to_owned(), vec!["json".into()]),
            ("Plain Text".to_owned(), vec!["txt".into()]),
            ("Word Document".to_owned(), vec!["docx".into()]),
        ];
    }

    let mut builder = app.dialog().file();
    if let Some(ref default_name) = opts.default_path {
        builder = builder.set_file_name(default_name);
    }
    for (name, exts) in &filters {
        let refs: Vec<&str> = exts.iter().map(String::as_str).collect();
        builder = builder.add_filter(name, &refs);
    }

    let (tx, rx) = oneshot::channel();
    builder.save_file(move |selected| {
        let _ = tx.send(selected.and_then(file_path_to_string));
    });

    let result = rx.await.map_err(|_| "Save dialog cancelled unexpectedly".to_owned())?;
    if let Some(ref path) = result {
        state.allow_writable(path);
    }
    Ok(result)
}

#[tauri::command]
pub async fn papers_scan_folder(
    app: AppHandle,
    state: tauri::State<'_, AppState>,
) -> Result<PapersScanResult, String> {
    let (tx, rx) = oneshot::channel();
    app.dialog()
        .file()
        .set_title("Attach papers folder")
        .pick_folder(move |selected| {
            let _ = tx.send(selected.and_then(file_path_to_string));
        });

    let root = match rx.await.map_err(|_| "Folder dialog failed".to_owned())? {
        Some(r) => r,
        None => {
            return Ok(PapersScanResult {
                root: None,
                files: Vec::new(),
            });
        }
    };

    state.allow_readable(std::slice::from_ref(&root));

    let mut files = Vec::new();
    let mut readable = Vec::new();
    for entry in WalkDir::new(&root)
        .max_depth(MAX_PAPERS_SCAN_DEPTH)
        .follow_links(false)
        .into_iter()
        .filter_map(Result::ok)
    {
        if files.len() >= MAX_PAPERS_SCAN_FILES {
            break;
        }
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let is_pdf = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"));
        if !is_pdf {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if meta.len() > MAX_PAPERS_FILE_BYTES {
            continue;
        }
        let path_str = path.to_string_lossy().into_owned();
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path_str.clone());
        readable.push(path_str.clone());
        files.push(PaperFileEntry {
            path: path_str,
            name,
            size_bytes: meta.len(),
        });
    }
    state.allow_readable(&readable);

    Ok(PapersScanResult {
        root: Some(root),
        files,
    })
}

#[tauri::command]
pub fn fs_read_file(state: tauri::State<'_, AppState>, file_path: String) -> Result<String, String> {
    let allowed = state.assert_readable(&file_path)?;
    fs::read_to_string(&allowed).map_err(|e| format!("Failed to read file: {e}"))
}

#[tauri::command]
pub fn fs_read_file_binary(
    state: tauri::State<'_, AppState>,
    file_path: String,
) -> Result<IpcResponse, String> {
    let allowed = state.assert_readable(&file_path)?;
    let bytes = fs::read(&allowed).map_err(|e| format!("Failed to read binary file: {e}"))?;
    Ok(IpcResponse::new(bytes))
}

#[tauri::command]
pub fn fs_write_file(
    state: tauri::State<'_, AppState>,
    file_path: String,
    content: String,
) -> Result<(), String> {
    let allowed = state.assert_writable(&file_path)?;
    fs::write(&allowed, content.as_bytes()).map_err(|e| format!("Failed to write file: {e}"))
}

fn read_json_file(path: &Path, fallback: serde_json::Value) -> Result<serde_json::Value, String> {
    if !path.exists() {
        return Ok(fallback);
    }
    let raw = fs::read_to_string(path).map_err(|e| format!("Failed to read {}: {e}", path.display()))?;
    serde_json::from_str(&raw).map_err(|e| format!("Failed to parse {}: {e}", path.display()))
}

fn write_json_file(path: &Path, value: &serde_json::Value, max_bytes: usize, label: &str) -> Result<(), String> {
    let serialized = serde_json::to_string_pretty(value)
        .map_err(|e| format!("Invalid {label} payload: {e}"))?;
    if serialized.len() > max_bytes {
        return Err(format!("{label} payload is too large"));
    }
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("Failed to create config dir: {e}"))?;
    }
    fs::write(path, serialized).map_err(|e| format!("Failed to write {label}: {e}"))
}

#[tauri::command]
pub fn presets_load() -> Result<serde_json::Value, String> {
    let path = resolve_config_dir()?.join("presets.json");
    read_json_file(&path, serde_json::json!([]))
}

#[tauri::command]
pub fn presets_save(presets: serde_json::Value) -> Result<(), String> {
    if !presets.is_array() {
        return Err("Invalid presets payload".to_owned());
    }
    let path = resolve_config_dir()?.join("presets.json");
    write_json_file(&path, &presets, MAX_CONFIG_BYTES, "Presets")
}

#[tauri::command]
pub fn settings_load() -> Result<serde_json::Value, String> {
    let path = resolve_config_dir()?.join("settings.json");
    read_json_file(&path, serde_json::json!({}))
}

#[tauri::command]
pub fn settings_save(settings: serde_json::Value) -> Result<(), String> {
    if !settings.is_object() {
        return Err("Invalid settings payload".to_owned());
    }
    let path = resolve_config_dir()?.join("settings.json");
    write_json_file(&path, &settings, MAX_CONFIG_BYTES, "Settings")
}

#[tauri::command]
pub fn manuscript_audit_load_prefs() -> Result<serde_json::Value, String> {
    let path = resolve_config_dir()?.join("manuscript-audit-preferences.json");
    match read_json_file(&path, serde_json::json!({ "version": 1 })) {
        Ok(val) if val.is_object() => Ok(val),
        _ => Ok(serde_json::json!({ "version": 1 })),
    }
}

#[tauri::command]
pub fn manuscript_audit_save_prefs(prefs: serde_json::Value) -> Result<(), String> {
    if !prefs.is_object() {
        return Err("Invalid preferences".to_owned());
    }
    let path = resolve_config_dir()?.join("manuscript-audit-preferences.json");
    write_json_file(&path, &prefs, MAX_PREFS_BYTES, "Preferences")
}

fn validate_template_id(id: &str) -> Result<String, String> {
    let trimmed = id.trim();
    let re = Regex::new(r"^[a-zA-Z0-9_-]{2,64}$").unwrap();
    if !re.is_match(trimmed) {
        return Err("Invalid template id format".to_owned());
    }
    Ok(trimmed.to_owned())
}

#[tauri::command]
pub fn templates_list() -> Result<Vec<StructureTemplate>, String> {
    let dir = ensure_subdir("manuscript-templates")?;
    let mut templates = Vec::new();
    let Ok(entries) = fs::read_dir(&dir) else {
        return Ok(templates);
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        if let Ok(raw) = fs::read_to_string(&path)
            && let Ok(tpl) = serde_json::from_str::<StructureTemplate>(&raw)
            && validate_template_id(&tpl.id).is_ok()
            && tpl.name.trim().len() >= 2
        {
            templates.push(tpl);
        }
    }
    Ok(templates)
}

#[tauri::command]
pub fn templates_save(template: StructureTemplate) -> Result<(), String> {
    let id = validate_template_id(&template.id)?;
    let name = template.name.trim().to_owned();
    if name.len() < 2 {
        return Err("Invalid template name".to_owned());
    }
    let dir = ensure_subdir("manuscript-templates")?;
    let clean = StructureTemplate {
        id: id.clone(),
        name,
        headings: template.headings,
    };
    let path = dir.join(format!("{id}.json"));
    let val = serde_json::to_value(clean).map_err(|e| format!("Invalid template: {e}"))?;
    write_json_file(&path, &val, MAX_CONFIG_BYTES, "Template")
}

#[tauri::command]
pub fn templates_delete(id: String) -> Result<(), String> {
    let safe = validate_template_id(&id)?;
    let path = ensure_subdir("manuscript-templates")?.join(format!("{safe}.json"));
    if path.exists() {
        let _ = fs::remove_file(path);
    }
    Ok(())
}

fn validate_run_id(run_id: &str) -> Result<String, String> {
    let trimmed = run_id.trim();
    let re = Regex::new(r"^[a-zA-Z0-9_-]{4,120}$").unwrap();
    if !re.is_match(trimmed) {
        return Err("Invalid audit run id".to_owned());
    }
    Ok(trimmed.to_owned())
}

#[tauri::command]
pub fn audit_trail_read(run_id: String) -> Result<Option<String>, String> {
    let safe = validate_run_id(&run_id)?;
    let path = ensure_subdir("audit-trails")?.join(format!("{safe}.jsonl"));
    if !path.exists() {
        return Ok(None);
    }
    fs::read_to_string(&path)
        .map(Some)
        .map_err(|e| format!("Failed to read audit trail: {e}"))
}

#[tauri::command]
pub fn audit_trail_write(run_id: String, content: String) -> Result<(), String> {
    let safe = validate_run_id(&run_id)?;
    let path = ensure_subdir("audit-trails")?.join(format!("{safe}.jsonl"));
    fs::write(&path, content.as_bytes()).map_err(|e| format!("Failed to write audit trail: {e}"))
}

#[tauri::command]
pub fn provenance_read_recent() -> Result<Vec<serde_json::Value>, String> {
    let dir = ensure_subdir("manuscript-audit-provenance")?;
    let mut items: Vec<(std::time::SystemTime, serde_json::Value)> = Vec::new();
    let Ok(entries) = fs::read_dir(&dir) else {
        return Ok(Vec::new());
    };
    for entry in entries.flatten() {
        let path: PathBuf = entry.path();
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if !name.starts_with("provenance-") || !name.ends_with(".json") {
            continue;
        }
        let mtime = entry
            .metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::UNIX_EPOCH);
        if let Ok(raw) = fs::read_to_string(&path)
            && let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw)
        {
            items.push((mtime, val));
        }
    }
    items.sort_by_key(|a| std::cmp::Reverse(a.0));
    Ok(items
        .into_iter()
        .take(MAX_PERSISTED_PROVENANCE)
        .map(|(_, v)| v)
        .collect())
}

#[tauri::command]
pub fn provenance_persist(run_id: String, provenance: serde_json::Value) -> Result<(), String> {
    let safe = validate_run_id(&run_id)?;
    let path = ensure_subdir("manuscript-audit-provenance")?.join(format!("provenance-{safe}.json"));
    write_json_file(&path, &provenance, MAX_CONFIG_BYTES, "Provenance")
}

#[tauri::command]
pub fn app_get_about() -> AppAbout {
    AppAbout {
        name: "Nassila".to_owned(),
        version: env!("CARGO_PKG_VERSION").to_owned(),
    }
}

#[tauri::command]
pub fn app_confirm_close(window: tauri::Window, state: tauri::State<'_, AppState>) -> bool {
    state.allow_close.store(true, Ordering::SeqCst);
    window.close().is_ok()
}

#[tauri::command]
pub fn notify_show(app: AppHandle, payload: NotifyPayload) -> NotifyResult {
    let shown = app
        .notification()
        .builder()
        .title(&payload.title)
        .body(&payload.body)
        .show()
        .is_ok();
    NotifyResult { shown }
}
