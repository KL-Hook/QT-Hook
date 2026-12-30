use crate::{sampling::Sampling, settings::Preferences};
use qt_hook_core::Settings;
use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering},
};
use tauri::{
    AppHandle, Emitter, Manager, WebviewWindow,
    menu::{Menu, MenuItem},
    tray::TrayIconBuilder,
};

const TRAY: &str = "qt-hook";
const SHOW: &str = "qt-hook.show";
const QUIT: &str = "qt-hook.quit";

#[derive(Default)]
struct Tray {
    hidden: AtomicBool,
    host: AtomicBool,
    items: Mutex<Option<(MenuItem<tauri::Wry>, MenuItem<tauri::Wry>)>>,
}

pub(crate) fn setup(app: &tauri::App) {
    app.manage(Tray::default());
    app.on_menu_event(|app, event| match event.id().as_ref() {
        SHOW => show_window(app),
        QUIT => {
            if let Some(window) = app.get_webview_window("main") {
                crate::settings::remember_window(&window);
            }
            crate::downloads::request_exit(app);
        }
        _ => {}
    });
    let initial = host_available();
    sync(app.handle(), initial);
    // Linux 可以创建图标但没有可显示它的面板。检测主机消失后恢复隐藏窗口。
    #[cfg(target_os = "linux")]
    {
        let app = app.handle().clone();
        tauri::async_runtime::spawn(async move {
            let mut last = initial;
            loop {
                tokio::time::sleep(std::time::Duration::from_secs(2)).await;
                let available = tauri::async_runtime::spawn_blocking(host_available)
                    .await
                    .unwrap_or(false);
                if last != available {
                    last = available;
                    let handle = app.clone();
                    let _ = app.run_on_main_thread(move || sync(&handle, available));
                }
            }
        });
    }
}

pub(crate) fn refresh(app: &AppHandle) {
    let handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let host = handle.state::<Tray>().host.load(Ordering::Relaxed);
        sync(&handle, host);
    });
}

pub(crate) fn active(app: &AppHandle) -> bool {
    app.tray_by_id(TRAY).is_some()
}

fn sync(app: &AppHandle, host: bool) {
    let Some(settings) = app.state::<Preferences>().current() else {
        return;
    };
    let state = app.state::<Tray>();
    state.host.store(host, Ordering::Relaxed);
    let Ok(mut items) = state.items.lock() else {
        return;
    };
    let was_active = items.is_some();
    if settings.show_tray && host {
        let show = settings.language.text("显示主窗口", "Show window");
        let quit = settings.language.text("退出", "Quit");
        if let Some((show_item, quit_item)) = items.as_ref() {
            let _ = show_item.set_text(show);
            let _ = quit_item.set_text(quit);
        } else {
            let build = || -> tauri::Result<_> {
                let show_item = MenuItem::with_id(app, SHOW, show, true, None::<&str>)?;
                let quit_item = MenuItem::with_id(app, QUIT, quit, true, None::<&str>)?;
                let menu = Menu::with_items(app, &[&show_item, &quit_item])?;
                let mut tray = TrayIconBuilder::with_id(TRAY)
                    .menu(&menu)
                    .tooltip("QT-Hook");
                if let Some(icon) = app.default_window_icon() {
                    tray = tray.icon(icon.clone());
                }
                tray.build(app)?;
                Ok((show_item, quit_item))
            };
            match build() {
                Ok(menu_items) => *items = Some(menu_items),
                Err(error) => eprintln!("无法创建托盘图标：{error}"),
            }
        }
    } else if was_active {
        drop(app.remove_tray_by_id(TRAY));
        *items = None;
    }
    let active = items.is_some();
    drop(items);
    if !active && state.hidden.load(Ordering::Relaxed) {
        show_window(app);
    }
    if active != was_active {
        let _ = app.emit("tray-changed", ());
    }
}

pub(crate) fn hide_on_close(window: &WebviewWindow) -> bool {
    let app = window.app_handle();
    if !app
        .state::<Preferences>()
        .current()
        .is_some_and(|s| can_hide(s, active(app)))
        || window.hide().is_err()
    {
        return false;
    }
    app.state::<Tray>().hidden.store(true, Ordering::Relaxed);
    app.state::<Sampling>().set_tray_hidden(true);
    true
}

fn can_hide(settings: Settings, active: bool) -> bool {
    active && settings.show_tray && settings.close_to_tray
}

pub(crate) fn show_window(app: &AppHandle) {
    if crate::defer_startup_focus(app) {
        return;
    }
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.unminimize();
        if window.show().is_ok() {
            app.state::<Tray>().hidden.store(false, Ordering::Relaxed);
            app.state::<Sampling>().set_tray_hidden(false);
            let _ = window.set_focus();
        }
    }
}

#[cfg(not(target_os = "linux"))]
fn host_available() -> bool {
    true
}

#[cfg(target_os = "linux")]
fn host_available() -> bool {
    use gio::glib::variant::ToVariant;
    gio::bus_get_sync(gio::BusType::Session, gio::Cancellable::NONE)
        .and_then(|bus| {
            bus.call_sync(
                Some("org.kde.StatusNotifierWatcher"),
                "/StatusNotifierWatcher",
                "org.freedesktop.DBus.Properties",
                "Get",
                Some(
                    &(
                        "org.kde.StatusNotifierWatcher",
                        "IsStatusNotifierHostRegistered",
                    )
                        .to_variant(),
                ),
                None,
                gio::DBusCallFlags::NO_AUTO_START,
                300,
                gio::Cancellable::NONE,
            )
        })
        .ok()
        .and_then(|reply| reply.get::<(gio::glib::Variant,)>())
        .and_then(|(value,)| value.get::<bool>())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_hides_when_the_tray_is_reachable_and_both_preferences_are_on() {
        for active in [false, true] {
            for show_tray in [false, true] {
                for close_to_tray in [false, true] {
                    let settings = Settings {
                        show_tray,
                        close_to_tray,
                        ..Settings::default()
                    };
                    assert_eq!(
                        can_hide(settings, active),
                        active && show_tray && close_to_tray
                    );
                }
            }
        }
    }
}
