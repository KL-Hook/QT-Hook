#[derive(serde::Serialize)]
pub struct Status {
    enabled: bool,
    legacy_entry: bool,
}

#[tauri::command]
pub async fn login_autostart(
    app: tauri::AppHandle,
    enable: Option<bool>,
) -> Result<Status, String> {
    #[cfg(desktop)]
    {
        use tauri_plugin_autostart::ManagerExt;

        // 旧版使用独立注册项，保留原文件并阻止重复注册。
        let legacy_entry = match legacy_path() {
            Some(path) => path.try_exists().map_err(|e| e.to_string())?,
            None => false,
        };
        let manager = app.autolaunch();
        if let Some(enable) = enable {
            let current = manager.is_enabled().map_err(|e| e.to_string())?;
            if enable && legacy_entry {
                return Err("仍存在旧版登录自启项，请先关闭旧版自启".into());
            }
            if enable != current {
                if enable {
                    manager.enable()
                } else {
                    manager.disable()
                }
                .map_err(|e| e.to_string())?;
            }
        }
        Ok(Status {
            enabled: manager.is_enabled().map_err(|e| e.to_string())?,
            legacy_entry,
        })
    }
    #[cfg(not(desktop))]
    {
        let _ = (app, enable);
        Err("当前平台不支持登录自启".into())
    }
}

#[cfg(desktop)]
fn legacy_path() -> Option<std::path::PathBuf> {
    #[cfg(target_os = "linux")]
    let path = dirs::config_dir()?.join("autostart/qt-hook-desktop.desktop");
    #[cfg(target_os = "windows")]
    let path =
        dirs::config_dir()?.join("Microsoft/Windows/Start Menu/Programs/Startup/QT-Hook.cmd");
    #[cfg(target_os = "macos")]
    let path = dirs::home_dir()?.join("Library/LaunchAgents/com.qt-hook.desktop.plist");
    Some(path)
}
