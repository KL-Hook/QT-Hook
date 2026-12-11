//! 系统托盘构建，以及主窗口的显示/隐藏切换。
use std::sync::Mutex;
use tauri::menu::{MenuBuilder, MenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager, WebviewWindow};

use crate::tray_language::TrayLabels;

pub(crate) const TRAY_ID: &str = "qt-hook-tray";

pub(crate) struct TrayMenu(pub(crate) Mutex<Option<(MenuItem<tauri::Wry>, MenuItem<tauri::Wry>)>>);

fn show_main_window(window: &WebviewWindow) {
    let _ = window.unminimize();
    let _ = window.show();
    let _ = window.set_focus();
}

fn toggle_main_window(app: &AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        if window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(false) {
            let _ = window.hide();
        } else {
            show_main_window(&window);
        }
    }
}

pub(crate) fn build_tray(app: &AppHandle, visible: bool, labels: TrayLabels) -> tauri::Result<()> {
    let toggle = MenuItem::with_id(app, "toggle", labels.toggle, true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", labels.quit, true, None::<&str>)?;
    let menu = MenuBuilder::new(app).items(&[&toggle, &quit]).build()?;
    let mut builder = TrayIconBuilder::with_id(TRAY_ID)
        .tooltip("QT-Hook")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "quit" => app.exit(0),
            "toggle" => toggle_main_window(app),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if matches!(
                event,
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
            ) {
                toggle_main_window(tray.app_handle());
            }
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    let tray = builder.build(app)?;
    if let Err(error) = tray.set_visible(visible) {
        app.remove_tray_by_id(TRAY_ID);
        return Err(error);
    }
    *app.state::<TrayMenu>()
        .0
        .lock()
        .unwrap_or_else(|error| error.into_inner()) = Some((toggle, quit));
    Ok(())
}
