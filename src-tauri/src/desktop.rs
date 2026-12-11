//! 桌面设置持久化、托盘可见性事务提交与系统集成命令。
use serde::{Deserialize, Serialize};
use std::{fs, sync::Mutex};
use tauri::{AppHandle, Manager, State, WebviewWindow};
use tauri_plugin_autostart::ManagerExt;

use crate::network::{ConnectionError, ProxySettings};
use crate::tray::{TRAY_ID, TrayMenu, build_tray};

pub(crate) const DESKTOP_SETTINGS_FILE: &str = "desktop-settings.json";

#[derive(Clone, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct DesktopSettings {
    pub(crate) remember_window_size: bool,
    pub(crate) show_tray_icon: bool,
    pub(crate) minimize_to_tray_on_startup: bool,
    pub(crate) minimize_to_tray_on_close: bool,
    pub(crate) disable_hardware_acceleration: bool,
    pub(crate) proxy: ProxySettings,
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self {
            remember_window_size: false,
            show_tray_icon: true,
            minimize_to_tray_on_startup: false,
            minimize_to_tray_on_close: true,
            disable_hardware_acceleration: false,
            proxy: ProxySettings::default(),
        }
    }
}

pub(crate) struct DesktopState {
    pub(crate) settings: Mutex<DesktopSettings>,
    pub(crate) tray_available: bool,
    pub(crate) graphics_recovery: bool,
    pub(crate) disable_hardware_acceleration_at_startup: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DesktopSnapshot {
    settings: DesktopSettings,
    tray_available: bool,
    hardware_acceleration_supported: bool,
    launch_at_startup: Option<bool>,
    graphics_recovery: bool,
    disable_hardware_acceleration_at_startup: bool,
}

pub(crate) fn settings_path(app: &AppHandle) -> Result<std::path::PathBuf, String> {
    app.path()
        .app_config_dir()
        .map(|dir| dir.join(DESKTOP_SETTINGS_FILE))
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) fn desktop_settings(
    window: WebviewWindow,
    app: AppHandle,
    state: State<'_, DesktopState>,
) -> Result<DesktopSnapshot, String> {
    crate::require_main(&window)?;
    Ok(DesktopSnapshot {
        settings: state.settings.lock().map_err(|e| e.to_string())?.clone(),
        tray_available: state.tray_available,
        hardware_acceleration_supported: cfg!(target_os = "linux"),
        launch_at_startup: app.autolaunch().is_enabled().ok(),
        graphics_recovery: state.graphics_recovery,
        disable_hardware_acceleration_at_startup: state.disable_hardware_acceleration_at_startup,
    })
}

#[tauri::command]
pub(crate) fn save_desktop_settings(
    window: WebviewWindow,
    app: AppHandle,
    state: State<'_, DesktopState>,
    mut settings: DesktopSettings,
) -> Result<DesktopSettings, ConnectionError> {
    crate::require_main(&window).map_err(|_| ConnectionError::Unavailable)?;
    settings.proxy.validate()?;
    commit_desktop_settings(&app, &state, &settings).map_err(|_| ConnectionError::Unavailable)?;
    if settings.remember_window_size {
        crate::save_window_size(&app);
    }

    Ok(settings)
}

fn commit_desktop_settings(
    app: &AppHandle,
    state: &DesktopState,
    settings: &DesktopSettings,
) -> Result<(), String> {
    let mut current = state.settings.lock().map_err(|e| e.to_string())?;
    let path = settings_path(app)?;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(
        &tmp,
        serde_json::to_vec(settings).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    let tray = app.tray_by_id(TRAY_ID);
    let visibility_changed = current.show_tray_icon != settings.show_tray_icon;
    let result = apply_and_commit(
        || {
            if visibility_changed {
                match &tray {
                    Some(tray) => tray.set_visible(settings.show_tray_icon),
                    None if settings.show_tray_icon => {
                        build_tray(app, true, crate::tray_language::load(app))
                    }
                    None => Ok(()),
                }
                .map_err(|e| e.to_string())?;
            }
            Ok(())
        },
        || fs::rename(&tmp, &path).map_err(|e| e.to_string()),
        || {
            if visibility_changed {
                if let Some(tray) = &tray {
                    tray.set_visible(current.show_tray_icon)
                        .map_err(|e| e.to_string())?;
                } else {
                    app.remove_tray_by_id(TRAY_ID);
                    *app.state::<TrayMenu>()
                        .0
                        .lock()
                        .map_err(|e| e.to_string())? = None;
                }
            }
            Ok(())
        },
    );
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result?;
    *current = settings.clone();
    Ok(())
}

fn apply_and_commit(
    apply: impl FnOnce() -> Result<(), String>,
    commit: impl FnOnce() -> Result<(), String>,
    restore: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    if let Err(error) = apply().and_then(|()| commit()) {
        return match restore() {
            Ok(()) => Err(error),
            Err(restore_error) => {
                eprintln!("QT-Hook could not restore tray visibility: {restore_error}");
                Err(format!(
                    "{error}. Could not restore tray visibility: {restore_error}"
                ))
            }
        };
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn set_launch_at_startup(
    window: WebviewWindow,
    app: AppHandle,
    enabled: bool,
) -> Result<bool, String> {
    crate::require_main(&window)?;
    let manager = app.autolaunch();
    if enabled {
        manager.enable()
    } else {
        manager.disable()
    }
    .map_err(|e| e.to_string())?;
    manager.is_enabled().map_err(|e| e.to_string())
}

#[tauri::command]
pub(crate) async fn test_connection(
    window: WebviewWindow,
    state: State<'_, DesktopState>,
    allow_local_network: bool,
    keep_awake: bool,
) -> Result<u64, ConnectionError> {
    crate::require_main(&window).map_err(|_| ConnectionError::Unavailable)?;
    let proxy = state
        .settings
        .lock()
        .map_err(|_| ConnectionError::Unavailable)?
        .proxy
        .clone();
    crate::network::test_connection(proxy, allow_local_network, keep_awake).await
}

#[cfg(test)]
mod tests {
    use super::{DesktopSettings, ProxySettings, apply_and_commit};
    use std::cell::Cell;

    #[test]
    fn existing_desktop_settings_default_to_automatic_proxy() {
        let settings: DesktopSettings =
            serde_json::from_str(r#"{"showTrayIcon":false,"disableHardwareAcceleration":true}"#)
                .unwrap();
        assert!(!settings.show_tray_icon);
        assert!(settings.disable_hardware_acceleration);
        assert!(matches!(settings.proxy, ProxySettings::Auto));
    }

    #[test]
    fn failed_config_commit_restores_tray_visibility() {
        let visible = Cell::new(true);
        let result = apply_and_commit(
            || {
                visible.set(false);
                Ok(())
            },
            || Err("config replacement failed".into()),
            || {
                visible.set(true);
                Ok(())
            },
        );
        assert_eq!(
            (result, visible.get()),
            (Err("config replacement failed".into()), true)
        );
    }

    #[test]
    fn failed_tray_update_leaves_config_uncommitted() {
        let committed = Cell::new(false);
        let result = apply_and_commit(
            || Err("tray update failed".into()),
            || {
                committed.set(true);
                Ok(())
            },
            || Ok(()),
        );
        assert_eq!(
            (result, committed.get()),
            (Err("tray update failed".into()), false)
        );
    }
}
