use crate::{NAME, runtime::Runtime};
use dioxus::{
    desktop::{
        self, WindowCloseBehaviour,
        trayicon::{
            Icon, TrayIcon, TrayIconBuilder,
            menu::{Menu, MenuItem},
        },
    },
    prelude::*,
};
use qt_hook_core::{Language, Settings, WindowSize};
use std::time::Duration;

#[cfg(target_os = "linux")]
fn tray_available() -> bool {
    use gio::prelude::*;
    let Ok(proxy) = gio::DBusProxy::for_bus_sync(
        gio::BusType::Session,
        gio::DBusProxyFlags::DO_NOT_AUTO_START,
        None,
        "org.kde.StatusNotifierWatcher",
        "/StatusNotifierWatcher",
        "org.kde.StatusNotifierWatcher",
        gio::Cancellable::NONE,
    ) else {
        return false;
    };
    proxy
        .cached_property("IsStatusNotifierHostRegistered")
        .and_then(|v| v.get::<bool>())
        .unwrap_or(false)
}

struct Tray {
    _icon: TrayIcon,
    show: MenuItem,
    exit: MenuItem,
}

fn build_tray(language: Language) -> anyhow::Result<Tray> {
    #[cfg(target_os = "linux")]
    anyhow::ensure!(tray_available(), "托盘服务不可用");
    let show = MenuItem::with_id(
        "qt-hook.show",
        language.text("显示主窗口", "Show window"),
        true,
        None,
    );
    let exit = MenuItem::with_id("qt-hook.exit", language.text("退出", "Quit"), true, None);
    let menu = Menu::with_items(&[&show, &exit])?;
    let (pixels, w, h) = crate::icon_pixels()?;
    let icon = TrayIconBuilder::new()
        .with_tooltip(NAME)
        .with_menu(Box::new(menu))
        .with_icon(Icon::from_rgba(pixels, w, h)?)
        .build()?;
    Ok(Tray {
        _icon: icon,
        show,
        exit,
    })
}

fn show_window(window: &desktop::tao::window::Window) {
    // XWayland 下已最小化的窗口需要重新映射才能回到前台。
    #[cfg(target_os = "linux")]
    if window.is_minimized() {
        window.set_visible(false);
    }
    window.set_minimized(false);
    window.set_visible(true);
    window.set_focus();
    tracing::info!("显示主窗口");
}

fn hide_on_close(settings: Settings, available: bool) -> bool {
    settings.show_tray && available && settings.close_to_tray
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct WindowMode {
    pub maximized: bool,
    pub fullscreen: bool,
}

fn use_window_state(current: Signal<Settings>, runtime: &Runtime) {
    let mode = || {
        let window = desktop::window();
        WindowMode {
            maximized: window.is_maximized(),
            fullscreen: window.fullscreen().is_some(),
        }
    };
    let mut state = use_context_provider(|| Signal::new(mode()));
    let pinned = use_memo(move || current().always_on_top);
    use_effect(move || desktop::window().window.set_always_on_top(pinned()));
    let minimized = runtime.settings.start_minimized;
    use_future(move || async move {
        if minimized {
            // 等待 Dioxus 显示首帧，避免窗口映射覆盖最小化请求。
            let window = desktop::window();
            while !window.is_visible() {
                tokio::time::sleep(Duration::from_millis(30)).await;
            }
            window.set_minimized(true);
        }
    });
    let path = runtime.window_path.clone();
    let mut size = use_signal(|| None::<WindowSize>);
    desktop::use_wry_event_handler(move |event, _| {
        use desktop::tao::event::{Event, WindowEvent};
        if let Event::WindowEvent {
            event: WindowEvent::Resized(physical),
            ..
        } = event
        {
            // 共用尺寸监听，拖动时只在窗口模式变化后刷新控件。
            let next = mode();
            if *state.peek() != next {
                state.set(next);
            }
            let window = desktop::window();
            if !next.maximized && !next.fullscreen && !window.is_minimized() {
                let logical = physical.to_logical::<u32>(window.scale_factor());
                if logical.width >= WindowSize::MIN.width
                    && logical.height >= WindowSize::MIN.height
                {
                    size.set(Some(WindowSize {
                        width: logical.width,
                        height: logical.height,
                    }));
                }
            }
        }
    });
    // 连续拖动时只保存稳定后的逻辑尺寸，写入串行执行。
    use_future(move || {
        let path = path.clone();
        async move {
            let mut saved = None;
            loop {
                tokio::time::sleep(Duration::from_millis(300)).await;
                let next = *size.peek();
                if let Some(value) = next
                    && next != saved
                    && current.peek().remember_window_size
                {
                    tokio::time::sleep(Duration::from_millis(200)).await;
                    if next != *size.peek() || !current.peek().remember_window_size {
                        continue;
                    }
                    let target = path.clone();
                    if !matches!(
                        tokio::task::spawn_blocking(move || value.save(&target)).await,
                        Ok(Ok(()))
                    ) {
                        tracing::warn!("保存窗口尺寸失败");
                        tokio::time::sleep(Duration::from_secs(5)).await;
                    } else {
                        saved = next;
                    }
                }
            }
        }
    });
}

pub fn use_desktop_lifecycle(current: Signal<Settings>) -> Signal<bool> {
    let runtime = use_context::<Runtime>();
    use_window_state(current, &runtime);
    let mut active = use_signal(|| false);
    let mut tray = use_signal(|| None::<Tray>);
    let options = use_memo(move || {
        let s = current();
        (s.show_tray, s.language, s.close_to_tray)
    });
    use_effect(move || {
        let (enabled, language, _) = options();
        let mut slot = tray.write();
        if !enabled {
            *slot = None;
        } else if let Some(t) = slot.as_ref() {
            t.show.set_text(language.text("显示主窗口", "Show window"));
            t.exit.set_text(language.text("退出", "Quit"));
        } else {
            match build_tray(language) {
                Ok(t) => *slot = Some(t),
                Err(error) => tracing::warn!(%error,"创建托盘失败，关闭窗口将退出"),
            }
        }
        let available = slot.is_some();
        if !available && *active.peek() && !desktop::window().is_visible() {
            show_window(&desktop::window().window);
        }
        active.set(available);
        desktop::window().set_close_behavior(if hide_on_close(*current.peek(), available) {
            WindowCloseBehaviour::WindowHides
        } else {
            WindowCloseBehaviour::WindowCloses
        });
    });
    // Dioxus 与 tray-icon 共用 muda 的全局菜单事件处理器。
    desktop::use_muda_event_handler(|event| match event.id.as_ref() {
        "qt-hook.show" => show_window(&desktop::window().window),
        "qt-hook.exit" => {
            let window = desktop::window();
            window.set_close_behavior(WindowCloseBehaviour::WindowCloses);
            window.close();
        }
        _ => (),
    });
    // WebView 最小化后可能暂停页面任务，单实例唤醒必须独立运行。
    let watcher = use_hook(move || {
        let marker = runtime.activation;
        let window = std::sync::Arc::downgrade(&desktop::window().window);
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(500)).await;
                match tokio::fs::remove_file(&marker).await {
                    Ok(()) => {
                        let Some(window) = window.upgrade() else {
                            break;
                        };
                        show_window(&window);
                    }
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => (),
                    Err(error) => {
                        tracing::warn!(%error, "无法读取唤醒请求");
                        tokio::time::sleep(Duration::from_secs(10)).await;
                    }
                }
            }
        })
        .abort_handle()
    });
    use_drop(move || {
        watcher.abort();
        tracing::info!("主窗口退出");
    });
    active
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_hide_with_a_visible_tray_and_explicit_preference() {
        let mut settings = Settings::default();
        assert!(hide_on_close(settings, true));
        assert!(!hide_on_close(settings, false));
        settings.show_tray = false;
        assert!(!hide_on_close(settings, true));
        settings.show_tray = true;
        settings.close_to_tray = false;
        assert!(!hide_on_close(settings, true));
    }
}
