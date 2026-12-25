use tauri::menu::{Menu, MenuBuilder, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder};
use tauri::{AppHandle, Runtime, Wry};

pub fn build_app_menu<R: Runtime>(app: &AppHandle<R>, locale: &str) -> tauri::Result<Menu<R>> {
    let ar = locale == "ar";

    let file = SubmenuBuilder::new(app, if ar { "ملف" } else { "File" })
        .item(
            &MenuItemBuilder::with_id("new-session", if ar { "جلسة جديدة" } else { "New Session" })
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("open-project", if ar { "فتح مشروع…" } else { "Open Project…" })
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("save-project", if ar { "حفظ مشروع…" } else { "Save Project…" })
                .build(app)?,
        )
        .separator()
        .item(
            &MenuItemBuilder::with_id(
                "import-references",
                if ar { "استيراد المراجع…" } else { "Import References…" },
            )
            .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id(
                "export-bibliography",
                if ar { "تصدير قائمة المراجع…" } else { "Export Bibliography…" },
            )
            .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id(
                "export-csl-json",
                if ar { "تصدير CSL-JSON…" } else { "Export CSL-JSON…" },
            )
            .build(app)?,
        )
        .separator()
        .item(&PredefinedMenuItem::quit(app, None)?)
        .build()?;

    let edit = SubmenuBuilder::new(app, if ar { "تحرير" } else { "Edit" })
        .item(&MenuItemBuilder::with_id("undo", if ar { "تراجع" } else { "Undo" }).build(app)?)
        .item(&MenuItemBuilder::with_id("redo", if ar { "إعادة" } else { "Redo" }).build(app)?)
        .separator()
        .item(&PredefinedMenuItem::cut(app, None)?)
        .item(&PredefinedMenuItem::copy(app, None)?)
        .item(&PredefinedMenuItem::paste(app, None)?)
        .item(&PredefinedMenuItem::select_all(app, None)?)
        .separator()
        .item(
            &MenuItemBuilder::with_id(
                "clear-citations",
                if ar { "مسح الاستشهادات" } else { "Clear Citations" },
            )
            .build(app)?,
        )
        .build()?;

    let references = SubmenuBuilder::new(app, if ar { "المراجع" } else { "References" })
        .item(
            &MenuItemBuilder::with_id(
                "run-autocorrect",
                if ar { "تشغيل التصحيح التلقائي" } else { "Run Autocorrect" },
            )
            .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id(
                "find-missing-dois",
                if ar { "البحث عن DOIs المفقودة" } else { "Find Missing DOIs" },
            )
            .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id(
                "verify-online",
                if ar { "التحقق عبر الإنترنت" } else { "Verify Online" },
            )
            .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id(
                "detect-duplicates",
                if ar { "كشف التكرارات" } else { "Detect Duplicates" },
            )
            .build(app)?,
        )
        .separator()
        .item(
            &MenuItemBuilder::with_id(
                "select-style",
                if ar { "اختيار نمط التوثيق" } else { "Select Style" },
            )
            .build(app)?,
        )
        .build()?;

    let view = SubmenuBuilder::new(app, if ar { "عرض" } else { "View" })
        .item(
            &MenuItemBuilder::with_id("set-theme-light", if ar { "فاتح" } else { "Light Theme" })
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("set-theme-dark", if ar { "داكن" } else { "Dark Theme" })
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id(
                "set-theme-system",
                if ar { "سمة النظام" } else { "System Theme" },
            )
            .build(app)?,
        )
        .separator()
        .item(&MenuItemBuilder::with_id("set-locale-en", "English").build(app)?)
        .item(&MenuItemBuilder::with_id("set-locale-ar", "العربية").build(app)?)
        .build()?;

    let help = SubmenuBuilder::new(app, if ar { "مساعدة" } else { "Help" })
        .item(
            &MenuItemBuilder::with_id("show-settings", if ar { "الإعدادات…" } else { "Settings…" })
                .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id(
                "check-for-updates",
                if ar { "التحقق من التحديثات…" } else { "Check for Updates…" },
            )
            .build(app)?,
        )
        .item(
            &MenuItemBuilder::with_id("show-about", if ar { "حول ناسيلا" } else { "About Nassila" })
                .build(app)?,
        )
        .build()?;

    MenuBuilder::new(app)
        .items(&[&file, &edit, &references, &view, &help])
        .build()
}

#[tauri::command]
pub fn app_set_menu_locale(app: AppHandle<Wry>, locale: String) -> Result<(), String> {
    let normalized = if locale == "ar" { "ar" } else { "en" };
    let menu = build_app_menu(&app, normalized).map_err(|e| format!("Menu build failed: {e}"))?;
    app.set_menu(menu)
        .map_err(|e| format!("Failed to update menu: {e}"))?;
    Ok(())
}
