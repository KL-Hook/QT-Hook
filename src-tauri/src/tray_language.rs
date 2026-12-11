use std::fs;
use tauri::{AppHandle, Manager, WebviewWindow};

#[derive(Clone, Copy)]
pub(crate) struct TrayLabels {
    pub(crate) toggle: &'static str,
    pub(crate) quit: &'static str,
}

fn labels(language: &str) -> Option<TrayLabels> {
    let (toggle, quit) = match language {
        "en" => ("Show / Hide", "Quit"),
        "zh-Hans" => ("显示 / 隐藏", "退出"),
        "zh-Hant" => ("顯示 / 隱藏", "結束"),
        "ja" => ("表示 / 非表示", "終了"),
        "ko" => ("표시 / 숨기기", "종료"),
        "fr" => ("Afficher / Masquer", "Quitter"),
        "de" => ("Anzeigen / Ausblenden", "Beenden"),
        "es" => ("Mostrar / Ocultar", "Salir"),
        "pt" => ("Mostrar / Ocultar", "Sair"),
        "ru" => ("Показать / Скрыть", "Выход"),
        "ar" => ("إظهار / إخفاء", "خروج"),
        "hi" => ("दिखाएँ / छिपाएँ", "बंद करें"),
        _ => return None,
    };
    Some(TrayLabels { toggle, quit })
}

fn path(app: &AppHandle) -> tauri::Result<std::path::PathBuf> {
    app.path()
        .app_config_dir()
        .map(|dir| dir.join("tray-language"))
}

pub(crate) fn load(app: &AppHandle) -> TrayLabels {
    path(app)
        .ok()
        .and_then(|path| fs::read_to_string(path).ok())
        .and_then(|language| labels(language.trim()))
        .unwrap_or(TrayLabels {
            toggle: "Show / Hide",
            quit: "Quit",
        })
}

#[tauri::command]
pub(crate) fn save_tray_language(
    window: WebviewWindow,
    app: AppHandle,
    language: String,
) -> Result<(), String> {
    super::require_main(&window)?;
    let labels = labels(&language).ok_or("Unsupported tray language")?;
    let path = path(&app).map_err(|error| error.to_string())?;
    if !fs::read_to_string(&path).is_ok_and(|saved| saved == language) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        }
        let temporary = path.with_extension("tmp");
        fs::write(&temporary, language).map_err(|error| error.to_string())?;
        fs::rename(&temporary, path).map_err(|error| error.to_string())?;
    }
    let menu = app.state::<crate::tray::TrayMenu>();
    let items = menu.0.lock().map_err(|error| error.to_string())?.clone();
    if let Some((toggle, quit)) = items {
        toggle
            .set_text(labels.toggle)
            .map_err(|error| error.to_string())?;
        quit.set_text(labels.quit)
            .map_err(|error| error.to_string())?;
    }
    Ok(())
}
