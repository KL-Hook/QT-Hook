mod dependencies;
mod desktop;
mod download;
mod download_auth;
mod download_desktop;
mod ffmpeg;
mod network;
mod release;
mod tools;
mod tray;
mod tray_language;
mod window_size;

use desktop::{DesktopSettings, DesktopState};
use std::{fs, sync::Mutex};
use tauri::{AppHandle, Manager, RunEvent, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tray::{TrayMenu, build_tray};
use window_size::SavedWindowSize;

fn require_main(window: &WebviewWindow) -> Result<(), String> {
    if window.label() == "main" {
        Ok(())
    } else {
        Err("Main window required".into())
    }
}

/// Opens an allowlisted GitHub page in the system browser.
#[tauri::command]
fn open_external(url: String) -> Result<(), String> {
    if !url.starts_with("https://github.com/") {
        return Err("Unsupported link".into());
    }
    tauri_plugin_opener::open_url(&url, None::<&str>).map_err(|error| error.to_string())
}

/// Returns how the app is installed, so the UI offers in-app updates only where they
/// work (NSIS on Windows, AppImage on Linux). deb / Flatpak must update through their
/// own package manager instead of the AppImage updater.
#[tauri::command]
fn updater_install_kind() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "nsis"
    }
    #[cfg(target_os = "macos")]
    {
        "dmg"
    }
    #[cfg(target_os = "linux")]
    {
        if std::env::var_os("APPIMAGE").is_some() {
            "appimage"
        } else if std::env::var_os("FLATPAK_ID").is_some() {
            "flatpak"
        } else {
            "deb"
        }
    }
}

fn save_window_size(app: &AppHandle) {
    if let Some(size) = app.try_state::<SavedWindowSize>()
        && let Err(error) = size.save(app)
    {
        eprintln!("QT-Hook could not save the window size: {error}");
    }
}

#[cfg(target_os = "linux")]
fn configure_linux_graphics(config: &tauri::utils::config::Config, graphics_recovery: bool) {
    let disable_acceleration = dirs::config_dir()
        .map(|directory| {
            directory
                .join(&config.identifier)
                .join(desktop::DESKTOP_SETTINGS_FILE)
        })
        .and_then(|path| fs::read(path).ok())
        .and_then(|bytes| serde_json::from_slice::<DesktopSettings>(&bytes).ok())
        .is_some_and(|settings| settings.disable_hardware_acceleration);

    if disable_acceleration || graphics_recovery {
        // These variables must be set before GTK/WebKit creates the first WebView.
        // Disabling compositing avoids a GPU process being selected before the
        // WebKit settings object receives HardwareAccelerationPolicy::Never.
        // DMABUF remains disabled because it is a common source of blank pages
        // on Linux drivers while software rendering is active.
        // SAFETY: run() calls this before Tauri initializes its runtime.
        unsafe {
            std::env::set_var("WEBKIT_DISABLE_COMPOSITING_MODE", "1");
            std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
        }
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let graphics_recovery = cfg!(target_os = "linux")
        && std::env::args_os().any(|arg| arg == "--disable-hardware-acceleration");
    let context = tauri::generate_context!();
    #[cfg(target_os = "linux")]
    configure_linux_graphics(context.config(), graphics_recovery);
    let result = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_clipboard_manager::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(
            tauri_plugin_autostart::Builder::new()
                .app_name("QT-Hook")
                .build(),
        )
        .setup(move |app| {
            let settings: DesktopSettings = desktop::settings_path(app.handle())
                .ok()
                .and_then(|path| fs::read(path).ok())
                .and_then(|bytes| serde_json::from_slice(&bytes).ok())
                .unwrap_or_default();
            let disable_hardware_acceleration_at_startup = settings.disable_hardware_acceleration;
            let start_in_tray = settings.show_tray_icon && settings.minimize_to_tray_on_startup;
            app.manage(TrayMenu(Mutex::new(None)));
            let tray_labels = tray_language::load(app.handle());
            let tray_available =
                match build_tray(app.handle(), settings.show_tray_icon, tray_labels) {
                    Ok(()) => true,
                    Err(error) => {
                        eprintln!("QT-Hook tray unavailable: {error}");
                        false
                    }
                };
            let remember_window_size = settings.remember_window_size;
            let window_size = SavedWindowSize::load(app.handle());
            app.manage(DesktopState {
                settings: Mutex::new(settings),
                tray_available,
                graphics_recovery,
                disable_hardware_acceleration_at_startup,
            });
            let mut window_config = app
                .config()
                .app
                .windows
                .iter()
                .find(|config| config.label == "main")
                .cloned()
                .ok_or("Configured `main` webview is missing")?;
            if remember_window_size {
                window_size.restore(&mut window_config);
            }
            app.manage(window_size);
            let initial_proxy = crate::network::ProxySettings::default();
            let playlist_client = download::build_playlist_client(initial_proxy.clone())
                .map_err(|error| error.to_owned())?;
            app.manage(download::PlaylistClient(std::sync::Mutex::new((
                initial_proxy,
                playlist_client,
            ))));
            let window = WebviewWindowBuilder::from_config(app, &window_config)?.build()?;
            #[cfg(target_os = "linux")]
            window.with_webview(|view| {
                use webkit2gtk::WebViewExt;
                view.inner().connect_load_failed(|_, _, uri, error| {
                    eprintln!("QT-Hook load failed {uri}: {error}");
                    false
                });
                view.inner().connect_web_process_terminated(|_, reason| {
                    eprintln!("QT-Hook WebKit terminated: {reason:?}")
                });
            })?;
            #[cfg(target_os = "linux")]
            if disable_hardware_acceleration_at_startup || graphics_recovery {
                use webkit2gtk::{HardwareAccelerationPolicy, SettingsExt, WebViewExt};
                window.with_webview(|view| {
                    if let Some(settings) = view.inner().settings() {
                        settings
                            .set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
                        if settings.hardware_acceleration_policy()
                            != HardwareAccelerationPolicy::Never
                        {
                            eprintln!(
                                "QT-Hook: WebKitGTK did not apply the hardware acceleration policy"
                            );
                        }
                    }
                })?;
            }
            if graphics_recovery || !tray_available || !start_in_tray {
                window.show()?;
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if window.label() != "main" {
                return;
            }
            if matches!(
                event,
                WindowEvent::Resized(_)
                    | WindowEvent::ScaleFactorChanged { .. }
                    | WindowEvent::CloseRequested { .. }
            ) && let Some(size) = window.try_state::<SavedWindowSize>()
                && let Err(error) = size.capture(window)
            {
                eprintln!("QT-Hook could not read the window size: {error}");
            }
            if let WindowEvent::CloseRequested { api, .. } = event {
                let Some(state) = window.try_state::<DesktopState>() else {
                    return;
                };
                if state
                    .settings
                    .lock()
                    .is_ok_and(|settings| settings.remember_window_size)
                {
                    save_window_size(window.app_handle());
                }
                let hide = !state.graphics_recovery
                    && state.tray_available
                    && state.settings.lock().is_ok_and(|settings| {
                        settings.show_tray_icon && settings.minimize_to_tray_on_close
                    });
                if hide && window.hide().is_ok() {
                    api.prevent_close();
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            open_external,
            updater_install_kind,
            download::get_download_preview,
            download::get_playlist_preview,
            download_auth::get_download_auth_settings,
            download_auth::reset_download_auth_settings,
            download_auth::detect_download_browsers,
            download_auth::pick_download_cookie_file,
            download_auth::pick_download_directory,
            download_auth::save_download_auth_settings,
            download_desktop::paste_download_link,
            download_desktop::get_youtube_cover,
            download_desktop::open_download_folder,
            download_desktop::open_download_directory,
            download::run_download_queue,
            download::cancel_download,
            download::pause_downloads,
            tools::list_tools,
            tools::get_tool_settings,
            tools::save_tool_settings,
            tools::install_tool,
            tools::install_tool_from_file,
            tools::uninstall_tool,
            tools::launch_tool,
            tools::stop_tool,
            dependencies::get_ytdlp_status,
            dependencies::check_ytdlp_stable_update,
            dependencies::get_dependency_source,
            dependencies::set_dependency_source,
            dependencies::install_ytdlp_stable,
            ffmpeg::install_ffmpeg,
            ffmpeg::check_ffmpeg_update,
            dependencies::set_ytdlp_channel,
            desktop::desktop_settings,
            desktop::save_desktop_settings,
            desktop::set_launch_at_startup,
            desktop::test_connection,
            tray_language::save_tray_language,
        ])
        .build(context);
    match result {
        Ok(app) => app.run(|app, event| {
            if let RunEvent::Exit = event {
                download::shutdown_downloads();
                tools::shutdown_tools();
            }
            if let RunEvent::Exit = event
                && let Some(state) = app.try_state::<DesktopState>()
                && state
                    .settings
                    .lock()
                    .is_ok_and(|settings| settings.remember_window_size)
            {
                save_window_size(app);
            }
        }),
        Err(error) => eprintln!("QT-Hook failed to start: {error}"),
    }
}
