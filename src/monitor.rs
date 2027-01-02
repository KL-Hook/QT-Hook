use crate::ipc::*;
use leptos::{prelude::*, task::spawn_local};
use serde::Deserialize;
use serde_json::json;

#[path = "monitor_chart.rs"]
mod chart;

#[derive(Default, Clone, Copy, Deserialize)]
struct Metrics {
    cpu: f64,
    memory: (u64, u64),
    disk: (u64, u64),
    io: Option<(f64, f64)>,
    network: Option<(f64, f64)>,
}
#[derive(Deserialize)]
struct Point {
    age_ms: u64,
    metrics: Option<Metrics>,
}
#[derive(Deserialize)]
struct Snapshot {
    active: bool,
    waiting: bool,
    failed: bool,
    latest_ms: Option<i64>,
    history: Vec<Point>,
}

#[component]
pub fn MonitorPage() -> impl IntoView {
    let p = expect_context::<Prefs>();
    if !desktop() {
        return view! {<section class="empty">{move||p.text("不可用","Unavailable")}</section>}
            .into_any();
    }
    let minutes = RwSignal::new(1u8);
    let snapshot = RwSignal::new(None::<(u8, Snapshot)>);
    let failed = RwSignal::new(false);
    let generation = RwSignal::new(0u64);
    let refresh = move || {
        let range = minutes.get_untracked();
        let id = generation.get_untracked() + 1;
        generation.set(id);
        spawn_local(async move {
            let data = call("monitor_snapshot", json!({"minutes":range}))
                .await
                .ok()
                .and_then(|v| serde_json::from_value::<Snapshot>(v).ok());
            // 时间范围切换或页面卸载后丢弃迟到的旧快照。
            if generation.try_get_untracked() != Some(id) {
                return;
            }
            failed.set(data.is_none());
            if let Some(data) = data {
                snapshot.set(Some((range, data)))
            }
        });
    };
    let ready = RwSignal::new(false);
    watch_tauri_event("monitor-changed", move |ok| {
        ready.set(ok);
        if ok { refresh() } else { failed.set(true) }
    });
    let enabled = move || p.value("monitor_enabled") == true;
    let status = Memo::new(move |_| {
        snapshot.with(|v| match v {
            _ if failed.get() => p.text("不可用", "Unavailable"),
            _ if p.value("monitor_enabled") == false => p.text("已关闭", "Off"),
            Some((_, s)) if s.failed => p.text(
                "采样失败，将自动重试",
                "Sampling failed. Retrying automatically.",
            ),
            Some((_, s)) if s.active && !s.waiting && s.latest_ms.is_some() => {
                p.text("实时", "Live")
            }
            _ => p.text("正在采样…", "Sampling…"),
        })
    });
    view!{<article class="monitor" aria-label=move||p.text("资源","Resource Monitor")>
        <div class="monitor-bar">
        <div class="monitor-status" class:live=move||enabled()&&!failed.get() class:off=move||!enabled()||failed.get() role="status"><i></i><span>{move||status.get()}</span></div>
        <div class="monitor-bar-actions"><div class="choices" role="group" aria-label=move||p.text("时间范围","Time range")>
        {[1u8,5,15,30].into_iter().map(|n|view!{<button aria-pressed=move||(minutes.get()==n).to_string() on:click=move|_|{minutes.set(n);if ready.get_untracked(){refresh()}}>{n}{move||p.text(" 分"," min")}</button>}).collect_view()}
        </div><Options/></div></div>
        {move||snapshot.with(|data|{
            if !enabled() && data.as_ref().is_none_or(|(_,s)|s.latest_ms.is_none()) && p.value("monitor_enabled")==false {
                return view!{<div class="monitor-empty"><svg viewBox="0 0 24 24"><path d="M2 12h5l3-9 4 18 3-9h5"/></svg>
                <p><strong>{p.text("已关闭","Off")}</strong></p><p>{p.text("开启监控后开始采集本机的 CPU、内存、磁盘和网络指标。","Turn on monitoring to collect CPU, memory, disk and network metrics from this device.")}</p>
                <button class="primary" disabled=p.disabled() on:click=move|_|p.change("monitor_enabled",json!(true))>{p.text("启用监控","Enable monitoring")}</button></div>}.into_any();
            }
            data.as_ref().map(|(range,s)|chart::charts(s,*range,p)).into_any()
        })}
    </article>}.into_any()
}

#[component]
fn Options() -> impl IntoView {
    let p = expect_context::<Prefs>();
    let dialog = NodeRef::<leptos::html::Dialog>::new();
    let title = move || p.text("监控设置", "Monitor settings");
    let enabled = RwSignal::new(false);
    let background = RwSignal::new(false);
    let seconds = RwSignal::new(String::new());
    let open = move |_| {
        enabled.set(p.value("monitor_enabled") == true);
        background.set(p.value("monitor_background") == true);
        seconds.set(p.value("monitor_seconds").to_string());
        if let Some(el) = dialog.get_untracked() {
            let _ = el.show_modal();
        }
    };
    let close = move || {
        if let Some(el) = dialog.get_untracked() {
            el.close()
        }
    };
    let save = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if p.disabled() {
            return;
        }
        let mut next = p.info.with_untracked(|v| v["settings"].clone());
        next["monitor_enabled"] = json!(enabled.get_untracked());
        next["monitor_background"] = json!(background.get_untracked());
        next["monitor_seconds"] = json!(seconds.get_untracked().parse::<u8>().unwrap_or(2));
        p.save(next, false);
        close();
    };
    let interval = move || p.text("采样间隔", "Sample interval");
    view! {<button class="gear" title=title aria-label=title on:click=open disabled=move||p.disabled()>
    <svg viewBox="0 0 24 24"><circle cx="12" cy="12" r="3"/><path d="M10 3h4l1 2 2 1 2-.3 2 3-1 2v2.6l1 2-2 3-2-.3-2 1-1 2h-4l-1-2-2-1-2 .3-2-3 1-2v-2.6l-1-2 2-3 2 .3 2-1z"/></svg></button>
    <dialog class="download-dialog settings-sheet monitor-dialog" node_ref=dialog aria-labelledby="monitor-settings-title"><form on:submit=save>
    <header class="playlist-head">
        <div class="playlist-title"><strong id="monitor-settings-title">{move||p.text("资源监控","Resource monitoring")}</strong></div>
        <button type="button" class="icon-button" title=move||p.text("关闭","Close") aria-label=move||p.text("关闭","Close") on:click=move|_|close()>
            <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M6 18 18 6"/></svg>
        </button>
    </header>
    <div class="monitor-settings"><section class="setting-section">
    {[(enabled,"启用监控","Enable monitoring",false),(background,"后台采集","Keep in background",true)].into_iter().map(|(flag,zh,en,bg)|{
        let label=move||p.text(zh,en);
        view!{<div class="setting-row"><span>{label}</span><button type="button" role="switch" class="toggle" aria-label=label aria-checked=move||flag.get().to_string() disabled=move||p.disabled()||(bg&&!enabled.get()) on:click=move|_|flag.update(|v|*v = !*v)></button></div>}
    }).collect_view()}
    <div class="setting-row"><span>{interval}</span><span class="select-wrap"><select aria-label=interval prop:value=move||seconds.get() on:change=move|e|seconds.set(event_target_value(&e))>
    {[1,2,3,5,10].into_iter().map(|n|view!{<option value=n.to_string()>{n}" "{move||p.text("秒","s")}</option>}).collect_view()}
    </select></span></div></section></div>
    <div class="actions monitor-actions"><crate::settings::DashboardLink dirty=Signal::derive(move || enabled.get()!=(p.value("monitor_enabled")==true)||background.get()!=(p.value("monitor_background")==true)||seconds.get().parse::<u64>().ok()!=p.value("monitor_seconds").as_u64())/>
    <button type="button" on:click=move|_|close()>{move||p.text("取消","Cancel")}</button>
    <button class="primary" type="submit" disabled=move||p.disabled()>{move||p.text("保存","Save")}</button></div>
    </form></dialog>}
}
