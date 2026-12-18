use super::Preferences;
use dioxus::prelude::*;
use qt_hook_core::Language;
use qt_hook_download::{
    managed::{self, Installed, Progress, Source},
    release::{self, Issue, Package, Release},
    versions,
};
use std::path::PathBuf;

const PACKAGES: [Package; 2] = [Package::YtDlp, Package::Ffmpeg];
#[derive(Clone, Copy, PartialEq)]
enum Action {
    Check(usize),
    Install(usize),
    Select(usize, Source),
}
#[derive(Clone, Copy)]
pub(super) struct Tools {
    pub root: Signal<PathBuf>,
    progress: Signal<Progress>,
    busy: Signal<Option<Action>>,
    releases: Signal<[Option<Result<Release, Issue>>; 2]>,
    outcome: Signal<Option<(usize, Result<(), Issue>)>>,
    select_error: Signal<Option<(usize, Issue)>>,
    sources: Signal<[Source; 2]>,
    changed: [Signal<()>; 2],
    run: Callback<Action>,
}

pub(super) fn use_tools(path: PathBuf) {
    let root = use_signal(|| path);
    let mut busy = use_signal(|| None::<Action>);
    let mut releases = use_signal(|| [None::<Result<Release, Issue>>, None]);
    let mut progress = use_signal(|| Progress::Download(None));
    let mut outcome = use_signal(|| None);
    let mut select_error = use_signal(|| None::<(usize, Issue)>);
    let sources = use_signal(|| PACKAGES.map(|p| managed::selected_source(&root.peek(), p)));
    let mut changed = use_hook(|| PACKAGES.map(|_| Signal::new(())));
    let run = use_callback(move |action: Action| {
        if busy.peek().is_some() {
            return;
        }
        progress.set(Progress::Download(None));
        busy.set(Some(action));
        outcome.set(None);
        select_error.set(None);
        let path = root.peek().clone();
        spawn(async move {
            // 安装后切换和手动切换都只在持久化成功后更新界面。
            let select = async |i: usize, source: Source| {
                managed::select_source(&path, PACKAGES[i], source).await?;
                let mut selected = sources;
                selected.write()[i] = source;
                Ok::<(), Issue>(())
            };
            let latest = move |i: usize| async move {
                let result = release::latest(PACKAGES[i]).await;
                releases.write()[i] = Some(result.clone());
                result
            };
            match action {
                Action::Check(i) => {
                    let _ = latest(i).await;
                }
                Action::Install(i) => {
                    let existing = releases.peek()[i].clone();
                    let result = async {
                        let release = match existing {
                            Some(Ok(release)) => release,
                            _ => latest(i).await?,
                        };
                        managed::install(&path, &release, |phase| progress.set(phase)).await?;
                        // 文件已更新，即使切换来源失败也要重新校验。
                        changed[i].set(());
                        select(i, Source::Managed).await
                    }
                    .await;
                    outcome.set(Some((i, result)));
                }
                Action::Select(i, source) => {
                    if let Err(error) = select(i, source).await {
                        select_error.set(Some((i, error)));
                    }
                }
            }
            busy.set(None);
        });
    });
    use_context_provider(|| Tools {
        root,
        busy,
        progress,
        releases,
        outcome,
        select_error,
        sources,
        changed,
        run,
    });
}
fn message(lang: Language, issue: Issue) -> &'static str {
    match issue {
        Issue::Unsupported => lang.text(
            "此平台请使用系统版本。",
            "Use a system installation on this platform.",
        ),
        Issue::Network => lang.text(
            "请求失败，请检查网络和代理设置。",
            "Request failed. Check your network and proxy settings.",
        ),
        Issue::Restricted => lang.text(
            "GitHub 拒绝访问或已限流，请稍后重试。",
            "GitHub denied or rate-limited the request. Try again later.",
        ),
        Issue::InvalidMetadata => lang.text(
            "GitHub 返回的版本信息无效。",
            "Invalid release metadata from GitHub.",
        ),
        Issue::Proxy => lang.text(
            "代理连接失败，请检查代理设置。",
            "Proxy connection failed. Check proxy settings.",
        ),
        Issue::Timeout => lang.text(
            "请求超时，请稍后重试。",
            "Request timed out. Try again later.",
        ),
        Issue::Curl => lang.text(
            "无法启动 curl，请检查安装和权限。",
            "Cannot start curl. Check installation and permissions.",
        ),
        Issue::Integrity => lang.text("完整性校验失败。", "Integrity check failed."),
        Issue::Archive => lang.text("解压失败，请检查 tar。", "Extraction failed. Check tar."),
        Issue::Version => lang.text("工具版本验证失败。", "Tool version verification failed."),
        Issue::Storage => lang.text(
            "请检查存储空间和目录权限。",
            "Check disk space and folder permissions.",
        ),
    }
}
fn action_label(
    lang: Language,
    local: &Result<Option<Installed>, Issue>,
    remote: Option<&Release>,
) -> Option<&'static str> {
    match local {
        Err(_) => Some(lang.text("修复", "Repair")),
        Ok(None) => Some(lang.text("下载并切换", "Download and switch")),
        Ok(Some(tool)) => {
            let remote = remote?;
            (tool.digest != remote.digest).then(|| lang.text("更新", "Update"))
        }
    }
}

const STYLE: &str = r#"
.dependencies .dep-progress { width:100%; min-width:140px; color:var(--muted); font-size:12px; font-variant-numeric:tabular-nums; }
.dep-progress div { display:flex; justify-content:space-between; }
.dep-progress progress { display:block; width:100%; height:8px; margin-top:4px; }
.dependencies { display:grid; gap:16px; margin:-4px -8px 0; }
.dependencies section { min-width:0; padding:16px; background:var(--rail); border:1px solid var(--border); border-radius:18px; font-size:14px; }
.dependencies .dep-head { display:flex; align-items:center; gap:12px; padding-bottom:12px; border-bottom:1px solid var(--border); }
.dependencies .dep-logo { flex:none; width:44px; height:44px; padding:12px; color:white; background:#f45100; border-radius:14px; }
.dependencies .dep-logo.media { background:#007c59; }
.dependencies h2 { margin:0; font-size:16px; font-weight:600; color:var(--text); }
.dependencies .dep-line { display:flex; align-items:center; flex-wrap:wrap; gap:4px 8px; min-width:0; }
.dependencies .dep-info { color:var(--muted); font-size:12px; font-variant-numeric:tabular-nums; }
.dependencies .dep-chip { padding:0 8px; border-radius:20px; background:var(--hover); font-size:12px; }
.dependencies .dep-active { background:var(--selected); white-space:nowrap; }
.dependencies .dep-managed { padding:12px 8px; min-height:53px; border-bottom:1px solid var(--line); }
.dependencies .dep-system { padding:16px 8px 10px; }
.dependencies .dep-controls { margin-left:auto; justify-content:flex-end; }
.dependencies button { padding:2px 12px; min-height:26px; border-radius:20px; font-weight:400; }
.dependencies button:not(.primary) { border:none; background:transparent; }
.dependencies button:not(.primary):enabled:hover { background:var(--hover); }
.dependencies .dep-refresh { display:grid; place-items:center; margin-left:auto; align-self:flex-start; padding:6px; color:var(--muted); }
.dependencies .dep-note { width:100%; font-size:12px; }
.dependencies .dep-source { display:block; margin-top:9px; user-select:all; }
.dependencies .dep-use { margin-left:auto; }
"#;

#[component]
pub fn DependenciesPage() -> Element {
    let mut system = use_resource(versions);
    let scanning = matches!(system.state()(), UseResourceState::Pending);
    let rows = system.read();
    let version = |i: usize| rows.as_ref().and_then(|v| v[i].clone());
    rsx! {
        article { class: "dependencies",
            style { {STYLE} }
            for i in 0..PACKAGES.len() {
                DependencyCard {
                    key: "{i}", i, scanning,
                    system: version(i),
                    probe: version(2),
                    refresh: move |_| system.restart(),
                }
            }
        }
    }
}

#[component]
fn DependencyCard(
    i: usize,
    scanning: bool,
    system: Option<String>,
    probe: Option<String>,
    refresh: EventHandler<()>,
) -> Element {
    let lang = (use_context::<Preferences>().current)().language;
    let Tools {
        root,
        busy,
        progress,
        releases,
        outcome,
        select_error,
        sources,
        changed,
        run,
    } = use_context();
    let package = PACKAGES[i];
    let media = package == Package::Ffmpeg;
    let (name, description, channel, repo) = match package {
        Package::YtDlp => (
            "yt-dlp",
            lang.text("视频下载引擎", "Video download engine"),
            lang.text("稳定版", "Stable"),
            "https://github.com/yt-dlp/yt-dlp",
        ),
        Package::Ffmpeg => (
            "FFmpeg",
            lang.text("用于处理和合并媒体文件", "Processes and merges media files"),
            lang.text("应用管理版", "Managed"),
            "https://github.com/FFmpeg-Builds/FFmpeg-Builds",
        ),
    };
    let mut local = use_resource(move || {
        // 只订阅本工具的安装通知，清空提示不触发查询。
        changed[i]();
        let path = root();
        async move { managed::current(&path, package).await }
    });
    let pending = matches!(local.state()(), UseResourceState::Pending);
    let current = local.read();
    let local_result = current.as_ref().filter(|_| !pending);
    let managed_version = local_result
        .and_then(|r| r.as_ref().ok()?.as_ref())
        .map(|t| t.version.as_str());
    let system_version = system.as_deref().filter(|_| !scanning);
    let chosen = sources()[i];
    let use_managed = managed_version.is_some() && chosen == Source::Managed;
    let use_system = !use_managed && system_version.is_some();
    let active = if use_managed {
        managed_version
    } else if use_system && !pending {
        system_version
    } else {
        None
    };
    let action = busy();
    let locked = action.is_some() || pending;
    let checking = lang.text("检测中…", "Checking…");
    let unavailable = if scanning {
        checking
    } else {
        lang.text("未检测到", "Unavailable")
    };
    let in_use = lang.text("使用中", "In use");
    let refresh_label = lang.text("重新检测", "Check again");
    let remote = releases.read();
    let latest = remote[i]
        .as_ref()
        .filter(|_| action != Some(Action::Check(i)));
    let label = local_result
        .and_then(|r| action_label(lang, r, latest.and_then(|result| result.as_ref().ok())));
    let preference = lang.text(
        "可手动选择托管版或系统版；下载和预览会使用当前选中的来源。安装不会修改系统 PATH。",
        "Choose managed or system tools. Downloads and previews use the selected source. Installation leaves PATH unchanged.",
    );
    let source = lang.text(
        "从 GitHub 的 yt-dlp 和 FFmpeg-Builds 获取发布包，校验 SHA-256 后启用。需要 curl，解压需要 tar。",
        "Releases from yt-dlp and FFmpeg-Builds on GitHub are verified with SHA-256. Requires curl and tar for archives.",
    );
    rsx! {
        section { aria_label: name,
            div { class: "dep-head",
                svg { class: if media { "dep-logo media" } else { "dep-logo" }, view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round", "aria-hidden": "true",
                    if media {
                        path { d: "M3 11h18v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zM3 11 2 7a2 2 0 0 1 1.5-2.4l14-3a2 2 0 0 1 2.4 1.5L21 7 3 11zM7 4l4 5m2-6 4 5" }
                    } else {
                        path { d: "M12 3v12m-5-5 5 5 5-5M3 15v4a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-4" }
                    }
                }
                div {
                    div { class: "dep-line",
                        h2 { "{name}" }
                        if let Some(v) = active {
                            span { class: "dep-chip dep-info", title: preference, "{v}" }
                        }
                    }
                    div { class: "dep-info", "{description}" }
                }
                button { class: "dep-refresh", title: refresh_label, aria_label: "{refresh_label} · {name}", disabled: locked || scanning,
                    onclick: move |_| { local.restart(); refresh.call(()); },
                    svg { width: "16", height: "16", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round", stroke_linejoin: "round", "aria-hidden": "true",
                        path { d: "M3 12a9 9 0 0 1 15-6l3 3m0-6v6h-6m6 3a9 9 0 0 1-15 6l-3-3m0 6v-6h6" }
                    }
                }
            }
            div { class: "dep-line dep-managed",
                span { "{channel}" }
                if let Some(v) = managed_version {
                    span { class: "dep-info", title: lang.text("已校验", "Verified"), "{v}" }
                    if use_managed {
                        span { class: "dep-chip dep-active", title: preference, "{in_use}" }
                    }
                } else if let Some(Err(e)) = local_result {
                    span { role: "alert", {message(lang, *e)} }
                } else {
                    span { class: "dep-info", {if pending { checking } else { lang.text("未安装", "Not installed") }} }
                }
                div { class: "dep-line dep-controls",
                    if action == Some(Action::Install(i)) {
                        if let Progress::Download(percent) = progress() {
                            div { class: "dep-progress",
                                div { {lang.text("下载中", "Downloading")} if let Some(n) = percent { span { "{n}%" } } }
                                progress { aria_label: "{name}", max: "100", value: percent.map(|n| n.to_string()) }
                            }
                        } else {
                            span { role: "status", {match progress() {
                                Progress::Verify => lang.text("正在校验…", "Verifying…"),
                                Progress::Extract => lang.text("正在解压…", "Extracting…"),
                                _ => lang.text("正在安装…", "Installing…"),
                            }} }
                        }
                    } else {
                        if managed_version.is_some() && chosen == Source::System {
                            button { disabled: locked, onclick: move |_| run.call(Action::Select(i, Source::Managed)),
                                {lang.text("使用", "Use")}
                            }
                        }
                        button { disabled: locked, onclick: move |_| run.call(Action::Check(i)),
                            {if action == Some(Action::Check(i)) { checking } else { lang.text("检查更新", "Check for updates") }}
                        }
                        if latest.is_some_and(Result::is_ok) && label.is_none() && !pending {
                            span { class: "dep-info", role: "status", {lang.text("已是最新", "Up to date")} }
                        } else {
                            button { class: "primary", disabled: locked || label.is_none(), onclick: move |_| run.call(Action::Install(i)),
                                {label.unwrap_or_else(|| match local_result {
                                    Some(Ok(None)) => lang.text("安装", "Install"),
                                    Some(Err(_)) => lang.text("修复", "Repair"),
                                    _ => lang.text("更新", "Update"),
                                })}
                            }
                        }
                    }
                }
                if let Some(Err(e)) = latest {
                    span { class: "dep-note", role: "alert", {message(lang, *e)} }
                } else if let Some(Ok(r)) = latest && label.is_some() {
                    span { class: "dep-note dep-info", role: "status", "{name} → {r.version}" }
                }
                if let Some((idx, result)) = outcome() && idx == i {
                    if let Err(e) = result {
                        span { class: "dep-note", role: "alert", {message(lang, e)} }
                    } else {
                        span { class: "dep-note dep-info", role: "status", {lang.text("安装成功，新任务将使用此版本。", "Installed for new jobs.")} }
                    }
                }
                if let Some((idx, error)) = select_error() && idx == i {
                    span { class: "dep-note", role: "alert", {message(lang, error)} }
                }
            }
            div { class: "dep-system",
                div { class: "dep-line",
                    span { {lang.text("系统版", "System")} }
                    span { class: "dep-info", {system_version.unwrap_or(unavailable)} }
                    if use_system && !pending {
                        span { class: "dep-chip dep-active", title: preference, "{in_use}" }
                    }
                    if media {
                        span { class: "dep-info", "· ffprobe " {if scanning { checking } else { probe.as_deref().unwrap_or(unavailable) }} }
                    }
                    if system_version.is_some() && chosen != Source::System && !pending {
                        button { class: "dep-use", disabled: locked, onclick: move |_| run.call(Action::Select(i, Source::System)),
                            {lang.text("使用", "Use")}
                        }
                    }
                }
                span { class: "dep-info dep-source", title: source, "{repo}" }
            }
        }
    }
}
