use std::{sync::Mutex, time::Duration};
use tauri::{Manager, WebviewWindow, window::Color};

mod autostart;
mod dependencies;
#[path = "../../src/dependency_api.rs"]
mod dependency_api;
mod downloads;
mod sampling;
mod settings;
#[cfg(desktop)]
mod tray;

// Some 表示正在启动，布尔值记录期间是否收到用户主动唤醒窗口的请求。
struct Startup(Mutex<Option<bool>>);

#[cfg(desktop)]
fn defer_startup_focus(app: &tauri::AppHandle) -> bool {
    let startup = app.state::<Startup>();
    if let Ok(mut pending) = startup.0.lock()
        && let Some(focus) = pending.as_mut()
    {
        *focus = true;
        return true;
    }
    false
}

fn reveal_startup(window: &WebviewWindow, timed_out: bool) -> tauri::Result<()> {
    let startup = window.state::<Startup>();
    let Some(focus) = startup.0.lock().ok().and_then(|mut pending| pending.take()) else {
        return Ok(());
    };
    if timed_out {
        eprintln!("QT-Hook 首屏就绪超时，显示启动提示");
        let _ = window.eval("document.documentElement.dataset.startupTimeout = 'true'");
    }
    window.show()?;
    if !focus
        && window
            .state::<settings::Preferences>()
            .current()
            .is_some_and(|s| s.start_minimized)
    {
        window.minimize()?;
    } else {
        let _ = window.set_focus();
    }
    Ok(())
}

#[tauri::command]
fn frontend_ready(window: WebviewWindow, background: Option<[u8; 3]>) -> Result<(), String> {
    if window.label() != "main" {
        return Ok(());
    }
    if let Some([r, g, b]) = background
        && let Err(error) = window.set_background_color(Some(Color(r, g, b, 255)))
    {
        eprintln!("无法同步窗口背景：{error}");
    }
    reveal_startup(&window, false).map_err(|error| error.to_string())
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default().manage(Startup(Mutex::new(Some(false))));
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
        tray::show_window(app);
    }));
    #[cfg(desktop)]
    let builder = builder.plugin(
        tauri_plugin_autostart::Builder::new()
            .app_name("QT-Hook")
            .build(),
    );
    if let Err(error) = builder
        .plugin(tauri_plugin_opener::init())
        .setup(|app| {
            settings::setup(app)?;
            let handle = app.handle().clone();
            tauri::async_runtime::spawn(async move {
                tokio::time::sleep(Duration::from_secs(6)).await;
                let app = handle.clone();
                let _ = handle.run_on_main_thread(move || {
                    if let Some(window) = app.get_webview_window("main")
                        && let Err(error) = reveal_startup(&window, true)
                    {
                        eprintln!("无法显示主窗口：{error}");
                    }
                });
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            frontend_ready,
            autostart::login_autostart,
            settings::load_settings,
            settings::save_settings,
            settings::test_proxy,
            settings::tray_active,
            dependencies::dependency_action,
            downloads::download_action,
            downloads::download_playlist,
            downloads::download_cover,
            sampling::monitor_visibility,
            sampling::dashboard::local_dashboard,
            sampling::dashboard::remote::remote_dashboard,
            sampling::monitor_snapshot,
            sampling::usage_sampling_status,
            sampling::usage_report,
            sampling::usage_icon,
            sampling::edit_usage
        ])
        .build(tauri::generate_context!())
        .map(|app| {
            app.run(|handle, event| {
                if let tauri::RunEvent::WindowEvent {
                    label,
                    event: tauri::WindowEvent::CloseRequested { api, .. },
                    ..
                } = &event
                    && label == "main"
                    && let Some(window) = tauri::Manager::get_webview_window(handle, label)
                {
                    api.prevent_close();
                    settings::remember_window(&window);
                    #[cfg(desktop)]
                    if tray::hide_on_close(&window) {
                        return;
                    }
                    downloads::request_exit(handle);
                }
                if matches!(event, tauri::RunEvent::Exit) {
                    sampling::dashboard::shutdown(handle);
                }
            });
        })
    {
        eprintln!("QT-Hook 启动失败：{error}");
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use qt_hook_core::WindowSize;

    #[test]
    fn window_config_matches_core_defaults() -> Result<(), serde_json::Error> {
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json"))?;
        let window = &config["app"]["windows"][0];
        let size = WindowSize::default();
        assert_eq!(window["width"], size.width);
        assert_eq!(window["height"], size.height);
        assert_eq!(window["minWidth"], WindowSize::MIN.width);
        assert_eq!(window["minHeight"], WindowSize::MIN.height);
        assert_eq!(window["title"], "QT-Hook");
        assert_eq!(window["visible"], false);
        Ok(())
    }
}
