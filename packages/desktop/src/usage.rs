use super::{Preferences, Runtime};
use chrono::Local;
use dioxus::prelude::*;
use futures_util::StreamExt;
use qt_hook_core::{Language, Settings};
use qt_hook_usage::{Action, Usage};
use std::time::Duration;
use tokio::time::{Instant, timeout_at};
use ui::Confirm;

use tokio::sync::oneshot;
type Items = std::collections::BTreeSet<String>;
fn commit(
    worker: Coroutine<Command>,
    before: Items,
    after: Items,
    done: oneshot::Sender<bool>,
) -> super::Commit {
    Box::new(move |settings| {
        Box::pin(async move {
            let (tx, rx) = oneshot::channel();
            worker.send(Command::Exclusions(Box::new(settings), before, after, tx));
            let ok = rx.await.unwrap_or(false);
            let _ = done.send(ok);
            ok
        })
    })
}

fn save_tracking(
    config: &std::path::Path,
    history: &std::path::Path,
    settings: Settings,
    before: Items,
    after: Items,
) -> anyhow::Result<Items> {
    // 只读取旧统计，不用内存快照回写用户历史。
    let legacy = qt_hook_usage::Store::load(history)?;
    let mut items = Settings::exclusions(config)?.unwrap_or(legacy.excluded);
    items.retain(|item| !before.contains(item) || after.contains(item));
    for item in after.difference(&before) {
        if !items
            .iter()
            .any(|old| old.to_lowercase() == item.to_lowercase())
        {
            items.insert(item.clone());
        }
    }
    settings.save_with_exclusions(config, Some(&items))?;
    Ok(items)
}

#[test]
fn atomic_options_preserve_history_and_empty_override() -> anyhow::Result<()> {
    use std::fs;
    let dir = tempfile::tempdir()?;
    let config = dir.path().join("settings.json");
    let history = dir.path().join("app-usage.json");
    let raw = r#"{"excluded":["old"],"days":{"2024-01-01":{"app":42}},"names":{"app":"App"}}"#;
    fs::write(&history, raw)?;
    let old = Settings::load(&config)?;
    let next = Settings {
        usage_enabled: true,
        usage_minutes: 5,
        ..old
    };
    let items = save_tracking(
        &config,
        &history,
        next,
        Items::new(),
        Items::from(["new".into()]),
    )?;
    assert_eq!(items, Items::from(["old".into(), "new".into()]));
    assert_eq!(Settings::load(&config)?, next);
    save_tracking(&config, &history, next, items, Items::new())?;
    next.save(&config)?;
    assert_eq!(Settings::exclusions(&config)?, Some(Items::new()));
    assert_eq!(fs::read_to_string(&history)?, raw);
    let prior = fs::read(&config)?;
    fs::write(&history, "{")?;
    assert!(save_tracking(&config, &history, old, Items::new(), Items::new()).is_err());
    assert_eq!(fs::read(&config)?, prior);
    assert_eq!(fs::read_to_string(&history)?, "{");
    fs::write(&history, raw)?;
    let bad = r#"{"usage_excluded":null}"#;
    fs::write(&config, bad)?;
    assert!(save_tracking(&config, &history, old, Items::new(), Items::new()).is_err());
    assert_eq!(fs::read_to_string(&config)?, bad);
    assert_eq!(fs::read_to_string(&history)?, raw);
    Ok(())
}

enum Command {
    Exclusions(Box<Settings>, Items, Items, oneshot::Sender<bool>),
    Configure(bool, u8),
    Edit(Action),
}
#[derive(Default)]
pub(super) struct View {
    pub(super) data: Usage,
    pub(super) failed: bool,
}

pub(super) fn use_usage(enabled: bool, minutes: u8) {
    let mut view = use_context_provider(|| Signal::new(View::default()));
    let config = use_context::<Runtime>().config;
    let path = use_context::<Runtime>()
        .webview
        .with_file_name("app-usage.json");
    // 同一队列处理采样和用户操作，避免并发写入覆盖排除列表。
    let worker = use_coroutine(move |mut rx: UnboundedReceiver<Command>| {
        let config = config.clone();
        let path = path.clone();
        async move {
            let mut interval = 0;
            let mut deadline = Instant::now();
            let mut loaded = false;
            let mut next = Some(Action::Load);
            loop {
                let action = if let Some(action) = next.take() {
                    action
                } else {
                    let command = if interval == 0 {
                        rx.next().await
                    } else {
                        match timeout_at(deadline, rx.next()).await {
                            Ok(c) => c,
                            Err(_) => Some(Command::Edit(Action::Tick)),
                        }
                    };
                    match command {
                        None => break,
                        Some(Command::Configure(active, n)) => {
                            view.write().data.pause();
                            interval = if active { n } else { 0 };
                            deadline = Instant::now();
                            continue;
                        }
                        Some(Command::Exclusions(settings, before, after, tx)) => {
                            if !loaded {
                                let _ = tx.send(false);
                                continue;
                            }
                            let file = path.clone();
                            let cfg = config.clone();
                            let result = tokio::task::spawn_blocking(move || {
                                save_tracking(&cfg, &file, *settings, before, after)
                            })
                            .await;
                            if let Ok(Ok(items)) = result {
                                let data = &mut view.write().data;
                                data.store.excluded = items;
                                data.running
                                    .retain(|id, name| !data.store.is_excluded(id, name));
                                let _ = tx.send(true);
                            } else {
                                let _ = tx.send(false);
                            }
                            continue;
                        }
                        Some(Command::Edit(a)) => a,
                    }
                };
                if matches!(action, Action::Tick) {
                    deadline = Instant::now() + Duration::from_secs(u64::from(interval) * 60);
                }
                if !loaded && !matches!(action, Action::Load) {
                    continue;
                }
                let pause_on_error = matches!(action, Action::Tick | Action::Load);
                let data = view.peek().data.clone();
                let file = path.clone();
                let cfg = config.clone();
                let result = tokio::task::spawn_blocking(move || {
                    let load = matches!(action, Action::Load);
                    let mut data = data.applied(&file, action, interval)?;
                    if load && let Some(items) = Settings::exclusions(&cfg)? {
                        data.store.excluded = items;
                    }
                    Ok::<_, anyhow::Error>(data)
                })
                .await;
                match result {
                    Ok(Ok(data)) => {
                        loaded = true;
                        view.set(View {
                            data,
                            failed: false,
                        });
                    }
                    _ => {
                        view.write().failed = true;
                        // 编辑失败不打断正在进行的采样。
                        if pause_on_error {
                            view.write().data.pause();
                        }
                    }
                }
            }
        }
    });
    use_effect(use_reactive((&enabled, &minutes), move |(on, n)| {
        worker.send(Command::Configure(on, n))
    }));
}

fn duration(seconds: u64, l: Language) -> String {
    if seconds < 60 {
        format!("{seconds} {}", l.text("秒", "s"))
    } else if seconds < 3600 {
        format!("{} {}", seconds / 60, l.text("分钟", "min"))
    } else {
        format!(
            "{} {} {} {}",
            seconds / 3600,
            l.text("小时", "h"),
            seconds / 60 % 60,
            l.text("分钟", "min")
        )
    }
}

#[component]
fn AppIcon(id: String, name: String, active: bool) -> Element {
    let url = use_resource(use_reactive((&id, &active), move |(key, _)| async move {
        tokio::task::spawn_blocking(move || qt_hook_usage::icon_url(&key))
            .await
            .ok()
            .flatten()
    }));
    let mark = name.chars().next().unwrap_or('?');
    rsx! {span {class:"app-icon",aria_hidden:"true",
        if let Some(Some(src))=&*url.read(){img {src:src.clone(),alt:""}}
        else if matches!(id.to_lowercase().as_str(),"qt-hook"|"qt-hook.exe"|"qt-hook-desktop") {img {src:crate::ICON,alt:""}}
        else if matches!(name.to_lowercase().as_str(),"google chrome"|"chrome"|"chromium") {
            svg {view_box:"0 0 32 32",circle {cx:16,cy:16,r:16,fill:"#db4437"} path {d:"M30.4 9A16 16 0 0 1 15 32L23 17 16 9Z",fill:"#f4b400"} path {d:"M15 32A16 16 0 0 1 2 8L10 21H21Z",fill:"#0f9d58"} circle {cx:16,cy:16,r:7,stroke:"white",stroke_width:2,fill:"#4285f4"}}
        } else if name.eq_ignore_ascii_case("telegram") {
            svg {view_box:"0 0 32 32",circle {cx:16,cy:16,r:16,fill:"#229ed9"} path {d:"M5 16L26 8 22 25 13 19 22 12 11 18Z",fill:"white"}}
        } else {"{mark}"}
    }}
}

#[path = "usage_options.rs"]
mod usage_options;

async fn copy_name(name: String) -> bool {
    let js = document::eval(
        r#"
        const text = await dioxus.recv();
        try {
            await navigator.clipboard.writeText(text);
            return true;
        } catch {
            const area = document.createElement('textarea');
            try {
                area.value = text;
                area.style.cssText = 'position:fixed;opacity:0';
                document.body.appendChild(area);
                area.select();
                return document.execCommand('copy') === true;
            } catch { return false; }
            finally { area.remove(); }
        }
    "#,
    );
    js.send(name).is_ok() && matches!(js.join::<bool>().await, Ok(true))
}

#[component]
pub(super) fn UsagePage() -> Element {
    let Preferences {
        current,
        saving,
        save,
        ..
    } = use_context();
    let enqueue = use_context::<super::Enqueue>();
    let settings = current();
    let l = settings.language;
    let worker = use_coroutine_handle::<Command>();
    let feed = use_context::<Signal<View>>();
    let state = feed.read();
    let mut days = use_signal(|| 1u8);
    let mut options = use_signal(|| false);
    let mut input = use_signal(String::new);
    let query = use_memo(move || input.read().trim().to_lowercase());
    let mut confirm = use_signal(|| false);
    let mut copy_result = use_signal(|| None::<(String, bool)>);
    let mut copy_seq = use_signal(|| 0u64);
    // 搜索只筛选行号，不重新汇总和排序，也不影响柱状图。
    let today = Local::now().date_naive();
    let report = use_memo(use_reactive((&today,), move |(today,)| {
        let report = feed.read().data.report(today, days());
        let apps = report
            .apps
            .into_iter()
            .map(|a| (a.id, a.name, a.active, a.seconds))
            .collect::<Vec<_>>();
        let max = report.daily.iter().map(|p| p.1).max().unwrap_or(0).max(1);
        (apps, report.daily, max)
    }));
    let visible = use_memo(move || {
        let query = query.read();
        report
            .read()
            .0
            .iter()
            .enumerate()
            .filter_map(|(i, (id, name, ..))| {
                (query.is_empty()
                    || name.to_lowercase().contains(query.as_str())
                    || id.to_lowercase().contains(query.as_str()))
                .then_some(i)
            })
            .collect::<Vec<_>>()
    });
    let report = report.read();
    let visible = visible.read();
    let apps = visible.iter().map(|&i| &report.0[i]);
    let max = report.2;
    let search = l.text("搜索应用...", "Search apps...");
    let gear = l.text("应用设置", "App settings");
    let clear = l.text("清除历史记录", "Clear history");
    rsx! {
        article { class:"usage",
            h1 {{l.text("应用使用时长","App usage")}}
            if options() { usage_options::UsageOptions { close: move |_| options.set(false) } }
            if state.failed {
                p {role:"alert",{l.text("统计读取或保存失败，请检查数据目录后重试。","Could not read or save usage. Check the data directory.")}}
                button {onclick:move |_| worker.send(Command::Edit(Action::Load)),{l.text("重试","Retry")}}
            }
            div {class:"filters",
                div {class:"periods",
                    for (n,title) in [(1,l.text("今天","Today")),(7,l.text("七天","7 days")),(30,l.text("月","Month"))] {
                        button {aria_pressed:days()==n,onclick:move |_|days.set(n),"{title}"}
                    }
                }
                label {class:"app-search",
                    svg {view_box:"0 0 24 24", circle {cx:10,cy:10,r:8} path {d:"M16 16l6 6"} }
                    input {r#type:"search", placeholder:search, aria_label:search, value:input(), oninput:move |e| input.set(e.value())}
                }
                button {class:"gear", title:gear, aria_label:gear, onclick: move |_| options.set(true),
                    svg {view_box:"0 0 24 24",circle {cx:12,cy:12,r:3} path {d:"M10 2h4l1 3 2 1 3-.5 2 3.5-2 2v2l2 2-2 3.5-3-.5-2 1-1 3h-4l-1-3-2-1-3 .5L2 15l2-2v-2L2 9l2-3.5L7 6l2-1z"} }
                }
            }
            div { class:"app-list",
                if visible.is_empty() {
                    p { if !query.read().is_empty() { {l.text("没有匹配的应用。","No matching apps.")} }
                        else if !settings.usage_enabled {button {disabled:saving() || !qt_hook_usage::SUPPORTED,onclick:move |_| save.call(Settings {usage_enabled:true,..settings}),{l.text("启用应用使用统计","Track app usage")}}}
                        else {{l.text("所选日期暂无记录。","No data for this period.")}} }
                }
                for (id, name, active, seconds) in apps {
                    div {class:"rank",key:"{id}",
                        button {title:l.text("复制名称","Copy name"),onclick:{
                            let id = id.clone();
                            let name = name.clone();
                            move |_| {
                                let name = name.clone();
                                let id = id.clone();
                                // 仅最近一次点击可更新或清除提示。
                                let seq = copy_seq.peek().wrapping_add(1);
                                copy_seq.set(seq);
                                copy_result.set(None);
                                spawn(async move {
                                    let ok = copy_name(name).await;
                                    if *copy_seq.peek() != seq { return; }
                                    copy_result.set(Some((id, ok)));
                                    tokio::time::sleep(Duration::from_millis(1500)).await;
                                    if *copy_seq.peek() == seq { copy_result.set(None); }
                                });
                            }
                        },AppIcon {id:id.clone(),name:name.clone(),active:*active} span {"{name}"}}
                        if let Some((_, ok)) = copy_result.read().as_ref().filter(|(copied, _)| copied == id) {
                            span {class:"copied",role:"status",{if *ok {l.text("已复制","Copied")} else {l.text("复制失败","Copy failed")}}}
                        }
                        if *active {span {class:"running",{l.text("运行中","Running")}}}
                        span {class:"runtime",{duration(*seconds,l)}}
                        button {class:"exclude-app", disabled:saving(), onclick:{
                            let id = id.clone();
                            move |_| {
                                let (done, _) = oneshot::channel();
                                enqueue.call((current(), Some(commit(worker, Items::new(), Items::from([id.clone()]), done))));
                            }
                        },{l.text("排除","Exclude")}}
                    }
                }
            }
            div { class: "usage-tools",
            if days()>1 {
                div {class:"bars",
                    for (day,n) in &report.1 {
                        div {title:format!("{day} · {}",duration(*n,l)),
                            span {height:format!("{}%",100. * *n as f64/max as f64)}
                        }
                    }
                }
            }
                div {class:"actions",button {onclick:move |_|confirm.set(true),"{clear}"}}
            }
            if confirm(){Confirm {title:clear,detail:l.text("删除本机所有应用时长记录，保留排除列表。此操作无法撤销。","Delete all local usage history and keep exclusions. This cannot be undone."),action:clear,cancel:l.text("取消","Cancel"),decide:move |ok|{confirm.set(false);if ok {worker.send(Command::Edit(Action::ClearHistory));}}}}
        }
    }
}
