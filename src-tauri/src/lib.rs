use tauri::Manager;

mod autostart;
mod dependencies;
#[path = "../../src/dependency_api.rs"]
mod dependency_api;
mod downloads;
mod sampling;
mod settings;
#[cfg(desktop)]
mod tray;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let builder = tauri::Builder::default();
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, _argv, _cwd| {
        if let Some(window) = app.get_webview_window("main") {
            let _ = window.unminimize();
            let _ = window.show();
            let _ = window.set_focus();
        }
    }));
    #[cfg(desktop)]
    let builder = builder.plugin(
        tauri_plugin_autostart::Builder::new()
            .app_name("QT-Hook")
            .build(),
    );
    if let Err(error) = builder
        .plugin(tauri_plugin_opener::init())
        .setup(settings::setup)
        .invoke_handler(tauri::generate_handler![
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

    // Tauri 使用静态窗口配置，需与原 Dioxus 窗口契约保持一致。
    #[test]
    fn window_matches_legacy_defaults() -> Result<(), serde_json::Error> {
        let config: serde_json::Value = serde_json::from_str(include_str!("../tauri.conf.json"))?;
        let window = &config["app"]["windows"][0];
        let size = WindowSize::default();
        assert_eq!(window["width"], size.width);
        assert_eq!(window["height"], size.height);
        assert_eq!(window["minWidth"], WindowSize::MIN.width);
        assert_eq!(window["minHeight"], WindowSize::MIN.height);
        assert_eq!(window["title"], "QT-Hook");
        Ok(())
    }
}
