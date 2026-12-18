use super::Preferences;
use dioxus::prelude::*;
use futures_util::StreamExt;
use qt_hook_core::{
    Language, Settings,
    updates::{self, CURRENT, Release, UpdateError},
};
use ui::{Row, Toggle};

#[derive(Default)]
struct State {
    busy: bool,
    result: Option<Result<Option<Release>, UpdateError>>,
    checked: String,
}

#[derive(Clone, Copy)]
struct Updates {
    state: Signal<State>,
    check: Callback<()>,
}

pub(super) fn use_updates() {
    let current = use_context::<Preferences>().current;
    let mut state = use_signal(State::default);
    let worker = use_coroutine(move |mut requests: UnboundedReceiver<()>| async move {
        while requests.next().await.is_some() {
            let proxy = crate::runtime::effective_proxy(current.peek().proxy);
            let result = updates::check(proxy).await;
            state.set(State {
                busy: false,
                result: Some(result),
                checked: chrono::Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
            });
        }
    });
    let check = use_callback(move |()| {
        if !state.peek().busy {
            state.write().busy = true;
            worker.send(());
        }
    });
    use_context_provider(|| Updates { state, check });
    use_effect(move || {
        if current.peek().check_updates_on_start {
            check.call(());
        }
    });
}

fn open_release(url: String, mut failed: Signal<bool>) {
    spawn(async move {
        let opened = tokio::task::spawn_blocking(move || webbrowser::open(&url)).await;
        failed.set(!matches!(opened, Ok(Ok(()))));
    });
}

#[component]
pub(super) fn VersionFooter(language: Language) -> Element {
    let Updates { state, .. } = use_context();
    let data = state.read();
    let failed = use_signal(|| false);
    rsx! {
        "v{CURRENT}"
        if let Some(Ok(Some(release))) = &data.result && release.comparison.is_gt() {
            button { onclick: {
                let url = release.page();
                move |_| open_release(url.clone(), failed)
            }, {language.text("发现新版本", "Update available")} }
            if failed() { code { {release.page()} } }
        }
    }
}

#[component]
pub(super) fn UpdateSection() -> Element {
    let Preferences {
        current,
        saving,
        save,
        ..
    } = use_context();
    let settings = current();
    let lang = settings.language;
    let label = lang.text("启动时检查更新", "Check for updates on startup");
    let Updates { state, check } = use_context();
    let data = state.read();
    let mut open_failed = use_signal(|| false);
    rsx! {
        h2 { {lang.text("应用更新", "App updates")} }
        Row { title: lang.text("当前版本", "Current version"),
            "v{CURRENT}"
            button { disabled: data.busy, onclick: move |_| {open_failed.set(false);check.call(());},
                if data.busy { {lang.text("检查中…", "Checking…")} } else { {lang.text("检查更新", "Check for updates")} }
            }
        }
        Row { title: label, hint: lang.text("仅检查 GitHub 上的 QT-Hook 稳定版，不会自动安装。", "Check GitHub for stable QT-Hook releases only. No automatic installation."),
            Toggle { label, checked: settings.check_updates_on_start, disabled: saving(),
                change: move |value| save.call(Settings { check_updates_on_start: value, ..settings }) }
        }
        if let Some(result) = &data.result {
            div { role: "status",
                small { {lang.text("上次检查", "Last check")} " · {data.checked}" }
                match result {
                    Err(UpdateError::Network(_)) => rsx! { p { {lang.text("检查失败，请检查网络或代理后重试。", "Check failed. Check your network or proxy and retry.")} } },
                    Err(UpdateError::Invalid) => rsx! { p { {lang.text("发布信息无效", "Invalid release data")} } },
                    Ok(None) => rsx! { p { {lang.text("未找到 QT-Hook 稳定版", "No stable QT-Hook release found")} } },
                    Ok(Some(release)) => {
                        let status = match release.comparison {
                            std::cmp::Ordering::Greater => lang.text("发现新版本", "Update available"),
                            std::cmp::Ordering::Equal => lang.text("已是最新", "Up to date"),
                            std::cmp::Ordering::Less => lang.text("当前版本高于稳定版", "Current build is newer than stable"),
                        };
                        let page = release.page();
                        rsx! {
                            p { "{status} · v{release.version}" }
                            if release.comparison.is_gt() {
                                p { style: "white-space: pre-wrap; overflow-wrap: anywhere", "{release.notes}" }
                                button { onclick: move |_| open_release(page.clone(), open_failed), {lang.text("前往发布页下载", "Download from release page")} }
                                if open_failed() { code { {release.page()} } }
                            }
                        }
                    }
                }
            }
        }
    }
}
