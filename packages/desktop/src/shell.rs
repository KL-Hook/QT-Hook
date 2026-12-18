use crate::{NAME, runtime::Runtime};
use dioxus::desktop::tao::window::ResizeDirection;
use dioxus::html::PointerInteraction as _;
use dioxus::prelude::*;
use qt_hook_core::{CoreError, Language, Settings, Theme};
#[path = "download.rs"]
mod download;

type Commit = Box<dyn FnOnce(Settings) -> futures_util::future::LocalBoxFuture<'static, bool>>;
type Enqueue = Callback<(Settings, Option<Commit>)>;
#[path = "monitor.rs"]
mod monitor;
#[path = "system_settings.rs"]
mod system_settings;
use download::{DependenciesPage, DownloadPage};
#[path = "dashboard.rs"]
mod dashboard;
use monitor::MonitorPage;
#[path = "updates.rs"]
mod updates;
#[path = "usage.rs"]
mod usage;
use ui::{Confirm, Row, Toast, Toggle};
use usage::UsagePage;

// 排队时记录编辑基线，执行时仅把改动字段合入最近成功保存的配置。
fn merge(mut latest: Settings, base: Settings, edit: Settings) -> Settings {
    macro_rules! fields { ($($key:ident),*) => { $(if edit.$key != base.$key { latest.$key = edit.$key; })* }; }
    fields!(
        theme,
        language,
        close_to_tray,
        show_tray,
        remember_window_size,
        always_on_top,
        check_updates_on_start,
        start_minimized,
        hardware_acceleration,
        prevent_sleep,
        notify_download,
        proxy,
        monitor_enabled,
        monitor_background,
        monitor_seconds,
        usage_enabled,
        usage_minutes
    );
    latest
}

#[cfg(test)]
#[test]
fn queued_edits_keep_other_changes() {
    let base = Settings::default();
    let latest = Settings {
        prevent_sleep: !base.prevent_sleep,
        ..base
    };
    let edit = Settings {
        usage_enabled: !base.usage_enabled,
        ..base
    };
    let result = merge(latest, base, edit);
    assert_eq!(result.prevent_sleep, latest.prevent_sleep);
    assert_eq!(result.usage_enabled, edit.usage_enabled);
}

#[derive(Clone, Copy)]
struct Preferences {
    current: Signal<Settings>,
    saving: Signal<bool>,
    save: Callback<Settings>,
    tray: Signal<bool>,
}

fn drag_window(event: MouseEvent) {
    if event.trigger_button() == Some(dioxus::html::input_data::MouseButton::Primary) {
        dioxus::desktop::window().drag();
    }
}

fn resize_window(event: MouseEvent, direction: ResizeDirection) {
    if event.trigger_button() == Some(dioxus::html::input_data::MouseButton::Primary) {
        let _ = dioxus::desktop::window()
            .window
            .drag_resize_window(direction);
    }
}

fn theme_label(theme: Theme, language: Language) -> &'static str {
    match theme {
        Theme::System => language.text("跟随系统", "System"),
        Theme::Light => language.text("浅色", "Light"),
        Theme::Dark => language.text("暗色", "Dark"),
    }
}

#[component]
pub fn Workspace() -> Element {
    rsx! { Router::<Route> {} }
}

#[component]
fn Shell() -> Element {
    let runtime = use_context::<Runtime>();
    let mut config_error = use_signal(|| runtime.config_error);
    let mut current = use_signal(|| runtime.settings);
    let tray = crate::lifecycle::use_desktop_lifecycle(current);
    let language = current().language;
    let mut saving = use_signal(|| false);
    let mut message = use_signal(|| None::<&'static str>);
    let mut expiry = use_action(move || async move {
        tokio::time::sleep(std::time::Duration::from_secs(3)).await;
        message.set(None);
        Ok::<(), std::convert::Infallible>(())
    });
    type Request = (Settings, Settings, Option<Commit>);
    let queue = use_coroutine(move |mut requests: UnboundedReceiver<Request>| {
        use futures_util::StreamExt;
        let config = runtime.config.clone();
        async move {
            loop {
                // 仅在队列排空后解除忙碌状态，避免连续保存时开关闪动。
                let (base, edit, batch) = match requests.try_recv() {
                    Ok(request) => request,
                    Err(_) => {
                        saving.set(false);
                        let Some(request) = requests.next().await else {
                            break;
                        };
                        request
                    }
                };
                let previous = *current.peek();
                let language = previous.language;
                let next = merge(previous, base, edit);
                expiry.cancel();
                message.set(None);
                let ordinary = batch.is_none();
                let result = if let Some(commit) = batch {
                    if !commit(next).await {
                        message.set(Some(
                            language.text("保存失败，设置未更改。", "Settings not saved."),
                        ));
                        continue;
                    }
                    Ok(Ok(()))
                } else {
                    let path = config.clone();
                    tokio::task::spawn_blocking(move || next.save(&path)).await
                };
                match result {
                    Ok(Ok(())) => {
                        qt_hook_download::set_proxy(crate::runtime::effective_proxy(next.proxy));
                        if ordinary && *config_error.peek() {
                            config_error.set(false);
                        }
                        current.set(next);
                        message.set(Some(next.language.text("设置已保存", "Settings saved")));
                        expiry.call();
                    }
                    Ok(Err(CoreError::UnsupportedVersion(_))) => {
                        message.set(Some(language.text(
                            "配置版本不受支持，原配置未更改。",
                            "Unsupported configuration version. The original file was not changed.",
                        )));
                    }
                    Ok(Err(CoreError::Json(_))) => {
                        message.set(Some(language.text(
                            "配置格式错误，请修复原文件后重试。",
                            "Invalid settings. Repair the original file and try again.",
                        )));
                    }
                    _ => {
                        tracing::error!("保存设置失败");
                        message.set(Some(language.text(
                            "保存失败，设置未更改。请检查配置目录权限。",
                            "Settings not saved. Check the configuration folder permissions.",
                        )));
                    }
                }
            }
        }
    });
    let enqueue = use_callback(move |(next, batch): (Settings, Option<Commit>)| {
        saving.set(true);
        queue.send((*current.peek(), next, batch));
    });
    use_context_provider(|| enqueue);
    let save = use_callback(move |next: Settings| enqueue.call((next, None)));
    use_context_provider(|| Preferences {
        current,
        saving,
        save,
        tray,
    });
    let mode = match current().theme {
        Theme::System => "system",
        Theme::Light => "light",
        Theme::Dark => "dark",
    };
    let locale = match language {
        Language::Zh => "zh-CN",
        Language::Traditional => "zh-Hant",
        Language::Ja => "ja",
        Language::En => "en",
    };
    rsx! {
        div { class: "workspace {mode}", lang: locale,
            Navigation { language, config_error: config_error() }
            WindowResizeHandles {}
            if let Some(text) = message() {
                Toast { text, dismiss_label: language.text("关闭通知", "Dismiss notification"), dismiss: move |_| message.set(None) }
            }
        }
    }
}

#[derive(Clone, PartialEq, Routable)]
enum Route {
    #[layout(Shell)]
    #[route("/overview")]
    Overview {},
    #[route("/monitor")]
    MonitorPage {},
    #[route("/usage")]
    UsagePage {},
    #[route("/")]
    DownloadPage {},
    #[route("/dependencies")]
    DependenciesPage {},
    #[route("/settings")]
    PreferencesPage {},
}

#[component]
fn Navigation(language: Language, config_error: bool) -> Element {
    let route = use_route::<Route>();
    let mut main = use_signal(|| None::<std::rc::Rc<MountedData>>);
    use_effect(use_reactive((&route,), move |_| {
        if let Some(node) = main.peek().clone() {
            spawn(async move {
                let _ = node
                    .scroll(Default::default(), ScrollBehavior::Instant)
                    .await;
            });
        }
    }));
    let settings = (use_context::<Preferences>().current)();
    let running =
        settings.monitor_enabled && (settings.monitor_background || route == Route::MonitorPage {});
    updates::use_updates();
    download::use_downloads();
    usage::use_usage(settings.usage_enabled, settings.usage_minutes);
    let interval = running.then_some(settings.monitor_seconds);
    monitor::use_monitor(interval);
    dashboard::use_dashboard(interval, settings.usage_enabled);
    let mut collapsed = use_signal(|| false);
    let toggle = language.text("切换侧栏", "Toggle sidebar");
    let active = match route {
        Route::Overview {} => Route::PreferencesPage {},
        _ => route.clone(),
    };
    let pages = [
        (
            Route::DownloadPage {},
            language.text("下载", "Downloads"),
            "M12 3v12m-5-5 5 5 5-5M4 15v5h16v-5",
        ),
        (
            Route::DependenciesPage {},
            language.text("依赖", "Dependencies"),
            "M3 7l9-5 9 5v10l-9 5-9-5z M3 7l9 5 9-5M12 12v10",
        ),
        (
            Route::MonitorPage {},
            language.text("资源", "Resources"),
            "M2 12h5l3-9 4 18 3-9h5",
        ),
        (
            Route::UsagePage {},
            language.text("应用", "Apps"),
            "M3 4h18v16H3zM3 9h18M7 6.5h.1M10 6.5h.1",
        ),
        (
            Route::PreferencesPage {},
            language.text("设置", "Settings"),
            "M12.22 2h-.44a2 2 0 0 0-2 2v.18a2 2 0 0 1-1 1.73l-.43.25a2 2 0 0 1-2 0l-.15-.08a2 2 0 0 0-2.73.73l-.22.38a2 2 0 0 0 .73 2.73l.15.1a2 2 0 0 1 1 1.72v.51a2 2 0 0 1-1 1.74l-.15.09a2 2 0 0 0-.73 2.73l.22.38a2 2 0 0 0 2.73.73l.15-.08a2 2 0 0 1 2 0l.43.25a2 2 0 0 1 1 1.73V20a2 2 0 0 0 2 2h.44a2 2 0 0 0 2-2v-.18a2 2 0 0 1 1-1.73l.43-.25a2 2 0 0 1 2 0l.15.08a2 2 0 0 0 2.73-.73l.22-.39a2 2 0 0 0-.73-2.73l-.15-.08a2 2 0 0 1-1-1.74v-.5a2 2 0 0 1 1-1.74l.15-.09a2 2 0 0 0 .73-2.73l-.22-.38a2 2 0 0 0-2.73-.73l-.15.08a2 2 0 0 1-2 0l-.43-.25a2 2 0 0 1-1-1.73V4a2 2 0 0 0-2-2zM12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6z",
        ),
    ];
    let title = match route {
        Route::Overview {} => language.text("概览", "Overview"),
        _ => pages.iter().find(|p| p.0 == route).map_or(NAME, |p| p.1),
    };
    rsx! {
        aside { hidden: collapsed(),
            header { class: "titlebar-drag", onmousedown: drag_window,
                svg { class: "brand-logo", view_box: "0 0 322 221", fill: "currentColor", "aria-hidden": "true",
                    path { d: "M181 45L248 23L312 71L248 92V31L181 45ZM153 55L221 103V186L312 163L221 198L169 161L210 156H10L153 139V130L192 125H40L153 108V99L177 95H39L153 84V55Z" }
                }
                "{NAME}"
            }
            nav { aria_label: language.text("主导航", "Main navigation"),
                for (to, label, path) in pages {
                    Link { key: "{to}", to: to.clone(), class: if active == to { "active" } else { "" },
                        svg { width: 18, height: 18, view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.7", stroke_linejoin: "round", "aria-hidden": "true", path { d: path } }
                        "{label}"
                    }
                }
            }
        }
        div { class: "titlebar",
            button { aria_label: toggle, title: toggle, aria_expanded: !collapsed(), onclick: move |_| collapsed.toggle(),
                svg { width: 17, height: 17, view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "1.8",
                    rect { x: 3, y: 4, width: 18, height: 16, rx: 2 }
                    path { d: "M9 4v16" }
                }
            }
            h1 { class: "titlebar-drag", onmousedown: drag_window,
                ondoubleclick: move |_| dioxus::desktop::window().toggle_maximized(),
                "{title}"
            }
            match route {
                Route::PreferencesPage {} => rsx! { Link { to: Route::Overview {}, {language.text("概览", "Overview")} } },
                _ => rsx! {},
            }
            if route == (Route::PreferencesPage {}) { updates::VersionFooter { language } }
            WindowControls { language }
        }
        main {
            onmounted: move |event| main.set(Some(event.data())),
            if config_error {
                p { role: "alert", {language.text("配置加载失败，已使用默认设置。原配置文件受保护。", "Could not load settings. Defaults were used. The original file is protected.")} }
            }
            Outlet::<Route> {}
        }
    }
}

#[component]
fn WindowResizeHandles() -> Element {
    let mode = use_context::<Signal<crate::lifecycle::WindowMode>>()();
    if mode.maximized || mode.fullscreen {
        return rsx! {};
    }
    rsx! {
        for (class, direction) in [
            ("resize-n", ResizeDirection::North),
            ("resize-s", ResizeDirection::South),
            ("resize-w", ResizeDirection::West),
            ("resize-e", ResizeDirection::East),
            ("resize-nw", ResizeDirection::NorthWest),
            ("resize-ne", ResizeDirection::NorthEast),
            ("resize-sw", ResizeDirection::SouthWest),
            ("resize-se", ResizeDirection::SouthEast),
        ] {
            div { key: "{class}", class: "resize-handle {class}",
                onmousedown: move |event| resize_window(event, direction),
            }
        }
    }
}

#[component]
fn WindowControls(language: Language) -> Element {
    let maximized = use_context::<Signal<crate::lifecycle::WindowMode>>()().maximized;
    let minimize = language.text("最小化", "Minimize");
    let maximize = language.text("最大化", "Maximize");
    let restore = language.text("还原", "Restore");
    let close = language.text("关闭", "Close");
    let maximize_label = if maximized { restore } else { maximize };
    rsx! {
        div { class: "window-controls",
            button { class: "window-control", aria_label: minimize, title: minimize,
                onclick: move |_| dioxus::desktop::window().window.set_minimized(true),
                svg { view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_linecap: "round", "aria-hidden": "true",
                    path { d: "M5 12h14" }
                }
            }
            button { class: "window-control", aria_label: maximize_label, title: maximize_label,
                onclick: move |_| dioxus::desktop::window().toggle_maximized(),
                if maximized {
                    span { class: "window-restore-icon", "aria-hidden": "true" }
                } else {
                    svg { view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_linecap: "round", stroke_linejoin: "round", "aria-hidden": "true",
                        path { d: "M15 3h6v6M9 21H3v-6M21 3l-7 7M3 21l7-7" }
                    }
                }
            }
            button { class: "window-control window-control-close", aria_label: close, title: close,
                onclick: move |_| dioxus::desktop::window().close(),
                svg { view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_linecap: "round", "aria-hidden": "true",
                    path { d: "M18 6 6 18M6 6l12 12" }
                }
            }
        }
    }
}

#[component]
fn Overview() -> Element {
    let prefs = use_context::<Preferences>();
    let settings = (prefs.current)();
    let lang = settings.language;
    let tray = (prefs.tray)();
    let status = if tray {
        lang.text("已显示", "Visible")
    } else if settings.show_tray {
        lang.text("不可用", "Unavailable")
    } else {
        lang.text("已关闭", "Off")
    };
    let close_action = if tray && settings.close_to_tray {
        lang.text("隐藏到托盘", "Hide to tray")
    } else {
        lang.text("退出应用", "Quit app")
    };
    let runtime = use_context::<Runtime>();
    let config = runtime.config.display().to_string();
    let data = runtime
        .webview
        .parent()
        .unwrap_or(&runtime.webview)
        .display()
        .to_string();
    rsx! {
        article {
            h1 { {lang.text("概览", "Overview")} }
            h2 { {lang.text("桌面环境", "Desktop environment")} }
            Row { title: lang.text("运行平台", "Platform"), {format!("{} · {}", std::env::consts::OS, std::env::consts::ARCH)} }
            Row { title: lang.text("系统托盘", "System tray"), "{status}" }
            Row { title: lang.text("关闭窗口时", "On window close"), "{close_action}" }
            Row { title: lang.text("界面主题", "Theme"), {theme_label(settings.theme, lang)} }
            h2 { {lang.text("本地存储", "Local storage")} }
            Row { title: lang.text("配置文件", "Configuration file"), code { "{config}" } }
            Row { title: lang.text("数据目录", "Data folder"), code { "{data}" } }
        }
    }
}

#[component]
fn PreferencesPage() -> Element {
    let Preferences {
        current,
        saving,
        save,
        tray,
    } = use_context();
    let settings = current();
    let lang = settings.language;
    let visible = tray();
    let language_label = lang.text("语言", "Language");
    let theme = lang.text("配色", "Theme");
    let remember = lang.text("记住窗口大小", "Remember window size");
    let always_on_top = lang.text("窗口置顶", "Always on top");
    let minimized = lang.text("启动时最小化", "Start minimized");
    let show = lang.text("显示托盘图标", "Show tray icon");
    let close = lang.text("关闭时隐藏到托盘", "Hide to tray on close");
    let reset = lang.text("恢复默认设置", "Restore defaults");
    let hint = if !visible && settings.show_tray {
        lang.text(
            "系统托盘不可用，关闭窗口将退出应用。",
            "The system tray is unavailable. Closing the window quits the app.",
        )
    } else if !visible {
        lang.text(
            "托盘图标已关闭，关闭窗口将退出应用。",
            "The tray icon is off. Closing the window quits the app.",
        )
    } else {
        ""
    };
    let mut confirm = use_signal(|| false);
    // 原生下拉框先于保存改变选项，保存结束时按已提交值重建，失败也能回显原值。
    let pending = saving();
    rsx! {
        article { class: "preferences",
            section { class: "appearance",
                h2 { {lang.text("外观", "Appearance")} }
                Row { title: language_label,
                    select { aria_label: language_label, disabled: saving(),
                        onchange: move |e| {
                            let language = match e.value().as_str() {
                                "zh" => Language::Zh, "tw" => Language::Traditional,
                                "ja" => Language::Ja, _ => Language::En,
                            };
                            save.call(Settings { language, ..settings });
                        },
                        for (language, id, label) in [(Language::Zh,"zh","简体中文"), (Language::Traditional,"tw","繁體中文"), (Language::Ja,"ja","日本語"), (Language::En,"en","English")] {
                            option { key: "{id}-{pending}", value: id, selected: language==lang, "{label}" }
                        }
                    }
                }
                Row { title: theme,
                    select { aria_label: theme, disabled: saving(),
                        onchange: move |e| {
                            let theme = match e.value().as_str() { "light" => Theme::Light, "dark" => Theme::Dark, _ => Theme::System };
                            save.call(Settings { theme, ..settings });
                        },
                        for (mode,id) in [(Theme::System,"system"),(Theme::Light,"light"),(Theme::Dark,"dark")] {
                            option { key: "{id}-{pending}", value: id, selected: settings.theme==mode, {theme_label(mode,lang)} }
                        }
                    }
                }
            }
            section {
            h2 { {lang.text("启动与托盘", "Startup and tray")} }
            Row { title: remember,
                Toggle { label: remember, checked: settings.remember_window_size, disabled: saving(),
                    change: move |value| save.call(Settings { remember_window_size: value, ..settings }) }
            }
            Row { title: always_on_top,
                Toggle { label: always_on_top, checked: settings.always_on_top, disabled: saving(),
                    change: move |value| save.call(Settings { always_on_top: value, ..settings }) }
            }
            system_settings::Autostart {}
            Row { title: show,
                Toggle { label: show, checked: settings.show_tray, disabled: saving(),
                    change: move |value| save.call(Settings { show_tray: value, ..settings }) }
            }
            Row { title: minimized,
                Toggle { label: minimized, checked: settings.start_minimized, disabled: saving(),
                    change: move |value| save.call(Settings { start_minimized: value, ..settings }) }
            }
            Row { title: close, hint,
                Toggle { label: close, checked: visible && settings.close_to_tray, disabled: !visible || saving(),
                    change: move |value| save.call(Settings { close_to_tray: value, ..settings }) }
            }
            }
            system_settings::DesktopOptions {}
            section { updates::UpdateSection {} }
            div { class: "actions",
                button { disabled: saving() || settings == Settings::default(), onclick: move |_| confirm.set(true), "{reset}" }
            }
            if confirm() {
                Confirm { title: lang.text("恢复默认设置？", "Restore defaults?"),
                    detail: lang.text("应用设置将恢复默认值。系统登录自启、历史记录和排除列表不变。", "Reset app preferences. Login startup, history and exclusions are kept."),
                    action: reset, cancel: lang.text("取消", "Cancel"),
                    decide: move |ok| { confirm.set(false); if ok { save.call(Settings::default()); } } }
            }
        }
    }
}
