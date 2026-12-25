mod fs_config;
mod maktab_bridge;
mod menu;
mod net_proxy;
mod ocr_runtime;
mod state;
mod updates;

use std::sync::atomic::Ordering;

use tauri::{Emitter, Manager, WindowEvent};

use crate::state::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let app_state = AppState::new().expect("failed to initialize AppState");

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .manage(app_state)
        .setup(|app| {
            let menu = menu::build_app_menu(app.handle(), "en")?;
            app.set_menu(menu)?;
            Ok(())
        })
        .on_menu_event(|app, event| {
            let id = event.id().as_ref();
            let _ = app.emit("menu:command", id);
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<AppState>();
                if !state.allow_close.load(Ordering::SeqCst) {
                    api.prevent_close();
                    let _ = window.emit("app:close-requested", ());
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            // Dialogs & filesystem
            fs_config::dialog_open_file,
            fs_config::dialog_save_file,
            fs_config::papers_scan_folder,
            fs_config::fs_read_file,
            fs_config::fs_read_file_binary,
            fs_config::fs_write_file,
            // Config, prefs, templates, audit trail, provenance
            fs_config::presets_load,
            fs_config::presets_save,
            fs_config::settings_load,
            fs_config::settings_save,
            fs_config::manuscript_audit_load_prefs,
            fs_config::manuscript_audit_save_prefs,
            fs_config::templates_list,
            fs_config::templates_save,
            fs_config::templates_delete,
            fs_config::audit_trail_read,
            fs_config::audit_trail_write,
            fs_config::provenance_read_recent,
            fs_config::provenance_persist,
            // App & notifications
            fs_config::app_get_about,
            fs_config::app_confirm_close,
            fs_config::notify_show,
            menu::app_set_menu_locale,
            updates::app_check_for_updates,
            updates::app_open_external_url,
            // Network proxy, secrets & LLM
            net_proxy::http_proxy_fetch,
            net_proxy::network_check,
            net_proxy::secrets_is_encryption_available,
            net_proxy::secrets_has_llm_key,
            net_proxy::secrets_set_llm_key,
            net_proxy::secrets_clear_llm_key,
            net_proxy::llm_chat,
            // Native in-process Maktab Core
            maktab_bridge::maktab_extract_docx_path,
            maktab_bridge::maktab_extract_docx_bytes,
            maktab_bridge::maktab_extract_pdf_path,
            maktab_bridge::maktab_extract_pdf_bytes,
            maktab_bridge::maktab_chunk_ir,
            maktab_bridge::maktab_attach_source_pdf,
            maktab_bridge::maktab_identify_paper_pdf,
            maktab_bridge::maktab_cache_info,
            maktab_bridge::maktab_clear_cache,
            maktab_bridge::maktab_load_source_artifact,
            maktab_bridge::maktab_classify_headings,
            maktab_bridge::maktab_resolve_cross_script,
            maktab_bridge::maktab_retrieve_excerpts,
            ocr_runtime::maktab_ocr_status,
            ocr_runtime::maktab_ocr_download_pack,
            ocr_runtime::maktab_ocr_remove_layout_pack,
        ])
        .run(tauri::generate_context!())
        .expect("error while running Nassila Tauri application");
}
