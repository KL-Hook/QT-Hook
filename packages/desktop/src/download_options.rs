use super::{Downloads, icon};
use crate::shell::Preferences;
use dioxus::prelude::*;
use qt_hook_core::Language;
use qt_hook_download::auth::{
    Browser, CookieMode, DetectedBrowser, DownloadAuthSettings, detect_browsers,
};
use std::path::{Path, PathBuf};
use ui::Toggle;

fn auth_error_text(lang: Language, code: &str) -> &'static str {
    match code {
        "download_auth_browser_required" => lang.text("请选择浏览器。", "Choose a browser."),
        "download_auth_browser_unavailable" => lang.text(
            "未检测到所选浏览器。",
            "The selected browser was not found.",
        ),
        "download_auth_invalid_profile" => {
            lang.text("浏览器配置文件无效。", "The browser profile is invalid.")
        }
        "download_auth_invalid_file" => lang.text(
            "请选择有效的 Netscape cookies.txt 文件。",
            "Choose a valid Netscape cookies.txt file.",
        ),
        "download_auth_file_required" => lang.text("请选择 Cookie 文件。", "Choose a cookie file."),
        _ => lang.text(
            "下载设置保存失败，请检查配置文件。",
            "Cannot save download settings. Check the configuration file.",
        ),
    }
}

fn ttl_label(lang: Language, minutes: u32) -> String {
    if minutes.is_multiple_of(1440) {
        let days = minutes / 1440;
        if lang == Language::En {
            format!("{days} {}", if days == 1 { "day" } else { "days" })
        } else {
            format!("{days} {}", lang.text("天", "day"))
        }
    } else if minutes.is_multiple_of(60) {
        let hours = minutes / 60;
        if lang == Language::En {
            format!("{hours} {}", if hours == 1 { "hour" } else { "hours" })
        } else {
            format!("{hours} {}", lang.text("小时", "hour"))
        }
    } else {
        format!("{minutes} {}", lang.text("分钟", "min"))
    }
}

#[component]
pub(super) fn DownloadOptions(lang: Language, close: EventHandler<()>) -> Element {
    let Downloads {
        mut folder,
        mut rate,
        mut auth,
        auth_path,
        tasks,
        preview_slots,
        ..
    } = use_context();
    let tools = use_context::<super::dependencies::Tools>().root;
    let Preferences {
        current, saving, ..
    } = use_context::<Preferences>();
    let enqueue = use_context::<crate::shell::Enqueue>();
    let mut prevent_sleep = use_signal(|| current.peek().prevent_sleep);
    let mut notify_download = use_signal(|| current.peek().notify_download);
    let sleep = lang.text("下载时防止系统休眠", "Prevent sleep while downloading");
    let notification = lang.text("下载完成后通知", "Notify when a download completes");
    let mut path = use_signal(|| folder.peek().clone());
    let mut limit = use_signal(|| rate.peek().clone());
    let presets = ["0", "1", "2", "5", "10", "20", "50"];
    let ttl_presets = [10u32, 30, 60, 180, 1440, 10080];
    let mut custom = use_signal(|| !presets.contains(&limit().as_str()));
    let mut picking = use_signal(|| false);
    let mut mode = use_signal(|| auth.peek().mode);
    let mut browser = use_signal(|| auth.peek().browser);
    let mut profile = use_signal(|| auth.peek().profile.clone().unwrap_or_default());
    let mut cookie_ttl = use_signal(|| auth.peek().cookie_ttl_minutes);
    let mut cookie_file = use_signal(|| {
        auth.peek()
            .cookie_file
            .as_ref()
            .map(|path| path.display().to_string())
            .unwrap_or_default()
    });
    let mut browsers = use_signal(Vec::<DetectedBrowser>::new);
    let mut browsers_ready = use_signal(|| false);
    let mut save_error = use_signal(|| None::<&'static str>);
    let _ = use_future(move || async move {
        if let Ok(list) = tokio::task::spawn_blocking(detect_browsers).await {
            browsers.set(list);
        }
        browsers_ready.set(true);
    });
    let profiles = browsers
        .read()
        .iter()
        .find(|entry| Some(entry.browser) == browser())
        .map(|entry| entry.profiles.clone())
        .unwrap_or_default();
    let auth_valid = match mode() {
        CookieMode::Off => true,
        CookieMode::Browser => {
            browsers_ready() && browser().is_some() && !browsers.read().is_empty()
        }
        CookieMode::File => Path::new(&cookie_file()).is_absolute(),
    };
    let valid = Path::new(&path()).is_absolute() && auth_valid;
    let title = lang.text("下载设置", "Options");
    let id = ui::modal_id();
    rsx! {
        dialog { id: "{id}", class: "download-dialog", aria_label: title,
            onmounted: move |_| ui::show_modal(&id),
            oncancel: move |_| close.call(()),
            form { onsubmit: move |_| {
                let Ok(speed) = limit().parse::<u32>() else { return };
                if !valid || picking() || *saving.peek() {return;}
                let settings = DownloadAuthSettings {
                    mode: mode(),
                    browser: if mode() == CookieMode::Browser { browser() } else { None },
                    profile: if mode() == CookieMode::Browser && !profile().trim().is_empty() {
                        Some(profile().trim().to_owned())
                    } else {
                        None
                    },
                    cookie_file: if mode() == CookieMode::File {
                        Some(PathBuf::from(cookie_file()))
                    } else {
                        None
                    },
                    cookie_ttl_minutes: cookie_ttl(),
                };
                let mut prefs = current();
                prefs.prevent_sleep = prevent_sleep();
                prefs.notify_download = notify_download();
                let location = path();
                let file = auth_path.clone();
                let (tx, rx) = tokio::sync::oneshot::channel();
                save_error.set(None);
                // 提交由 Shell 持有，关闭弹窗不会中断运行态更新。
                enqueue.call((prefs, Some(Box::new(move |next| Box::pin(async move {
                    let destination = qt_hook_download::auth::Destination {
                        folder: location.clone(), rate: speed,
                        prevent_sleep: next.prevent_sleep, notify_download: next.notify_download,
                    };
                    let result = tokio::task::spawn_blocking(move || {
                        qt_hook_download::auth::save_options(&file, settings, Some(destination))
                    }).await.unwrap_or(Err("download_auth_storage"));
                    match result {
                        Ok(saved) => {
                            folder.set(location);
                            rate.set(speed.to_string());
                            if *auth.peek() != saved {
                                auth.set(saved.clone());
                                super::download_tasks::refresh_previews(tasks, saved, tools(), preview_slots());
                            }
                            let _ = tx.send(Ok(()));
                            true
                        }
                        Err(error) => {
                            let _ = tx.send(Err(error));
                            false
                        }
                    }
                })))));
                spawn(async move {
                    match rx.await.unwrap_or(Err("download_auth_storage")) {
                        Ok(()) => close.call(()),
                        Err(error) => save_error.set(Some(error)),
                    }
                });
            },
                div { class: "dialog-fields",
                    div { class: "wide",
                        label { r#for: "target-folder", {lang.text("设置下载位置", "Download location")} }
                        div { class: "folder-field",
                            input { id: "target-folder", value: path(), title: path(), oninput: move |e| path.set(e.value()) }
                            button { r#type: "button", aria_label: lang.text("选择", "Select"), disabled: picking(), onclick: move |_| async move {
                                picking.set(true);
                                let picker = rfd::AsyncFileDialog::new().set_directory(path());
                                if let Some(dir) = picker.pick_folder().await { path.set(dir.path().display().to_string()); }
                                picking.set(false);
                            }, {icon("M2 19V5h7l3 3h8v4M2 19l4-7h16l-4 7z")} }
                        }
                        if !Path::new(&path()).is_absolute() { small {role: "alert", {lang.text("请使用可写的绝对路径。", "Use a writable absolute path.")} } }
                    }
                    label { {lang.text("Cookie 来源", "Cookie source")}
                        select { aria_label: lang.text("Cookie 来源", "Cookie source"), onchange: move |e| {
                            let next = match e.value().as_str() {
                                "browser" => CookieMode::Browser,
                                "file" => CookieMode::File,
                                _ => CookieMode::Off,
                            };
                            mode.set(next);
                            save_error.set(None);
                            if next == CookieMode::Browser && browser().is_none() && let Some(first) = browsers.read().first() {
                                browser.set(Some(first.browser));
                            }
                        },
                            option { value: "off", selected: mode() == CookieMode::Off, {lang.text("关闭", "Off")} }
                            option { value: "browser", selected: mode() == CookieMode::Browser, {lang.text("从浏览器读取", "From browser")} }
                            option { value: "file", selected: mode() == CookieMode::File, {lang.text("Cookie 文件", "Cookie file")} }
                        }
                    }
                    label { {lang.text("Cookie 保存时间", "Cookie lifetime")}
                        select { aria_label: lang.text("Cookie 保存时间", "Cookie lifetime"), disabled: mode() == CookieMode::Off,
                            onchange: move |e| cookie_ttl.set(e.value().parse().unwrap_or(180)),
                            for minutes in ttl_presets {
                                option { value: "{minutes}", selected: cookie_ttl() == minutes,
                                    "{ttl_label(lang, minutes)}"
                                }
                            }
                            if !ttl_presets.contains(&cookie_ttl()) {
                                option { value: "{cookie_ttl()}", selected: true, "{ttl_label(lang, cookie_ttl())}" }
                            }
                        }
                    }
                    if mode() == CookieMode::Browser {
                        label { {lang.text("浏览器", "Browser")}
                            select { aria_label: lang.text("浏览器", "Browser"), onchange: move |e| {
                                browser.set(e.value().parse::<Browser>().ok());
                                profile.set(String::new());
                                save_error.set(None);
                            },
                                option { value: "", selected: browser().is_none(), {lang.text("请选择", "Select")} }
                                for entry in browsers.read().iter() {
                                    option { value: "{entry.browser.as_str()}", selected: browser() == Some(entry.browser), "{entry.browser.label()}" }
                                }
                            }
                        }
                        if browser().is_some_and(|browser| browser != Browser::Safari) {
                            label { {lang.text("配置文件", "Profile")}
                                select { aria_label: lang.text("配置文件", "Profile"), onchange: move |e| profile.set(e.value()),
                                    option { value: "", selected: profile().is_empty(), {lang.text("默认（最近使用）", "Default (most recent)")} }
                                    for item in profiles.iter() {
                                        option { value: "{item.value}", selected: profile() == item.value, "{item.label}" }
                                    }
                                }
                            }
                        }
                        if browsers_ready() && browsers.read().is_empty() {
                            small { class: "wide", role: "alert", {lang.text("未检测到已安装的浏览器。", "No installed browser detected.")} }
                        }
                    }
                    if mode() == CookieMode::File {
                        label { class: "wide", {lang.text("Cookie 文件", "Cookie file")}
                            div { class: "folder-field",
                                input { value: cookie_file(), title: cookie_file(), placeholder: "cookies.txt", oninput: move |e| { cookie_file.set(e.value()); save_error.set(None); } }
                                button { r#type: "button", aria_label: lang.text("选择", "Select"), disabled: picking(), onclick: move |_| async move {
                                    picking.set(true);
                                    let picker = rfd::AsyncFileDialog::new().add_filter("cookies.txt", &["txt"]);
                                    if let Some(file) = picker.pick_file().await { cookie_file.set(file.path().display().to_string()); }
                                    picking.set(false);
                                }, {icon("M5 2h9l5 5v15H5zM14 2v6h5")} }
                            }
                        }
                    }
                    if let Some(error) = save_error() {
                        small { class: "wide", role: "alert", {auth_error_text(lang, error)} }
                    }
                    label { {lang.text("下载限速", "Download speed limit")}
                        select { onchange: move |e| {
                            let other = e.value()=="custom";
                            custom.set(other);
                            if !other {limit.set(e.value());}
                        },
                            for preset in presets {
                                option { value: preset, selected: !custom() && limit()==preset,
                                    if preset=="0" { {lang.text("不限", "Unlimited")} } else { "{preset} MiB/s" }
                                }
                            }
                            option { value: "custom", selected: custom(), {lang.text("自定义", "Custom")} }
                        }
                    }
                    if custom() {
                        label { {lang.text("限速 (MiB/s)", "Limit (MiB/s)")}
                            input { r#type: "number", min: "0", max: "4294967295", required: true, value: limit(), oninput: move |e| limit.set(e.value()) }
                        }
                    }
                    div { class: "dialog-toggles",
                        div { class: "dialog-toggle",
                            span { "{sleep}" }
                            Toggle { label: sleep, checked: prevent_sleep(), disabled: saving(),
                                change: move |value| prevent_sleep.set(value) }
                        }
                        div { class: "dialog-toggle",
                            span { "{notification}" }
                            Toggle { label: notification, checked: notify_download(), disabled: saving(),
                                change: move |value| notify_download.set(value) }
                        }
                    }
                }
                div { class: "actions",
                    button { r#type: "button", onclick: move |_| close.call(()), {lang.text("取消", "Cancel")} }
                    button { class: "primary", r#type: "submit", disabled: !valid || picking() || saving() || limit().parse::<u32>().is_err(), {lang.text("保存", "Save")} }
                }
            }
        }
    }
}
