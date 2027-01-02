use crate::ipc::{Prefs, call, desktop, watch_tauri_event};
use leptos::{prelude::*, task::spawn_local};
use serde::Deserialize;
use serde_json::{Value, json};

#[derive(Clone, Deserialize)]
struct Status {
    url: String,
    interval: u64,
    enabled: bool,
    busy: bool,
    phase: String,
    error: Option<String>,
    save_failed: bool,
}

fn phase(p: Prefs, status: &Status) -> &'static str {
    match status.phase.as_str() {
        "waiting" => p.text("正在连接", "Connecting"),
        "connected" => p.text("同步正常", "Connected"),
        "paused" => p.text("采集暂停，仍在共享", "Monitoring paused, still sharing"),
        "retry" => p.text(
            "同步失败，将自动重试",
            "Sync failed, retrying automatically",
        ),
        _ if status.url.is_empty() => p.text("未配对", "Not paired"),
        _ => p.text("已停止共享", "Sharing off"),
    }
}

fn error(p: Prefs, status: &Status) -> Option<&'static str> {
    if status.save_failed {
        return Some(p.text(
            "看板配置保存失败，重启后可能恢复旧设置。",
            "Dashboard settings not saved. Previous settings may return on restart.",
        ));
    }
    Some(match status.error.as_deref()? {
        "expired" => p.text("配对已失效，请重新配对。", "Pairing expired. Pair again."),
        "origin" => p.text(
            "请输入 HTTPS 站点根地址，本机可用 HTTP。",
            "Use an HTTPS origin. HTTP is allowed on loopback only.",
        ),
        "input" => p.text(
            "请检查设备名称、配对码和同步间隔。",
            "Check the name, pairing code and interval.",
        ),
        "network" => p.text(
            "无法连接看板，请稍后重试。",
            "Cannot reach the dashboard. Try again later.",
        ),
        _ => p.text(
            "请求被拒绝，请检查站点或配对码。",
            "Request rejected. Check the site or pairing code.",
        ),
    })
}

#[component]
pub(super) fn Connection(dialog: NodeRef<leptos::html::Dialog>) -> impl IntoView {
    let p = expect_context::<Prefs>();
    let local = RwSignal::new(None::<bool>);
    let direct = RwSignal::new(false);
    let status = RwSignal::new(None::<Status>);
    let sharing = RwSignal::new(false);
    let url = RwSignal::new(String::new());
    let code = RwSignal::new(String::new());
    let interval = RwSignal::new(5_u64);
    let busy = RwSignal::new(false);
    let failed = RwSignal::new(false);
    let paired = move || status.with(|s| s.as_ref().is_some_and(|s| !s.url.is_empty()));
    let locked = move || busy.get() || status.with(|s| s.as_ref().is_none_or(|s| s.busy));
    let adopt = move |next: &Status| {
        sharing.set(next.enabled);
        url.set(next.url.clone());
        interval.set(next.interval);
        code.set(String::new());
    };
    if desktop() {
        spawn_local(async move {
            let result = call("local_dashboard", json!({})).await;
            if local.is_disposed() {
                return;
            }
            if let Some(value) = result.ok().and_then(|v| v.as_bool()) {
                direct.set(value);
                local.set(Some(value));
            } else {
                failed.set(true);
            }
        });
        watch_tauri_event("dashboard-changed", move |_| {
            spawn_local(async move {
                let result = call("remote_dashboard", json!({})).await;
                if status.is_disposed() || busy.get_untracked() {
                    return;
                }
                if let Some(next) = result
                    .ok()
                    .and_then(|v| serde_json::from_value::<Status>(v).ok())
                {
                    // 后台同步状态不能覆盖正在编辑的草稿，除非配对已失效。
                    if status.with_untracked(|s| s.as_ref().is_none_or(|s| s.url != next.url)) {
                        adopt(&next);
                    } else if status.with_untracked(|s| {
                        s.as_ref()
                            .is_some_and(|s| s.enabled == sharing.get_untracked())
                    }) {
                        sharing.set(next.enabled);
                    }
                    status.set(Some(next));
                } else {
                    failed.set(true);
                }
            })
        });
    }
    let request = move |unpair: bool| {
        let enable = sharing.get_untracked();
        let direct_on = direct.get_untracked();
        let change_local = !unpair && local.get_untracked().is_some_and(|on| on != direct_on);
        let change_remote = unpair
            || status.with_untracked(|s| {
                s.as_ref().is_some_and(|s| {
                    s.save_failed
                        || s.enabled != enable
                        || (!s.url.is_empty() && s.interval != interval.get_untracked())
                })
            });
        let edit = if unpair {
            json!({"kind":"unpair"})
        } else if change_remote {
            // 一次性码只用于配对请求，不写入配置文件。
            json!({"kind":"save","enabled":enable,"url":url.get_untracked(),"code":code.get_untracked(),"interval":interval.get_untracked()})
        } else {
            Value::Null
        };
        busy.set(true);
        failed.set(false);
        spawn_local(async move {
            let local_ok = !change_local
                || call("local_dashboard", json!({"enabled":direct_on}))
                    .await
                    .is_ok();
            if busy.is_disposed() {
                return;
            }
            if change_local && local_ok {
                local.set(Some(direct_on));
            }
            let result = call("remote_dashboard", json!({"edit":edit})).await;
            if busy.is_disposed() {
                return;
            }
            busy.set(false);
            if let Some(next) = result
                .ok()
                .and_then(|v| serde_json::from_value::<Status>(v).ok())
            {
                let remote_ok = !change_remote || (next.error.is_none() && !next.save_failed);
                if change_remote && (remote_ok || next.enabled || unpair) {
                    adopt(&next);
                }
                if remote_ok
                    && local_ok
                    && let Some(el) = dialog.get_untracked()
                {
                    el.close();
                }
                status.set(Some(next));
                failed.set(!local_ok);
            } else {
                failed.set(true);
            }
        });
    };
    let local_label = move || p.text("本地直连", "Local direct");
    let remote_label = move || p.text("上传共享", "Upload sharing");
    let sync = move || p.text("同步间隔", "Sync interval");
    view! {<h2 id="connection">{move ||p.text("看板连接","Dashboard connection")}</h2>
    <form on:submit=move |e:leptos::ev::SubmitEvent|{e.prevent_default();if !locked(){request(false);}}>
    <div class="monitor-settings"><section class="setting-section">
    <div class="setting-row"><span>{local_label}</span><button type="button" class="toggle" role="switch" aria-label=local_label aria-checked=move||direct.get().to_string() disabled=move||busy.get()||local.get().is_none() on:click=move |_|direct.update(|on|*on = !*on)></button></div>
    <small>{move||p.text("需在本机启动 Next-web 开发服务","Requires the Next-web development server on this device")}</small>
    {move||direct.get().then(||view!{<input class="local-url" readonly dir="ltr" aria-label=local_label value="http://localhost:3000/dashboard"/>})}
    </section><section class="setting-section">
    <div class="setting-row"><div class="setting-label"><span>{remote_label}</span><small role="status" class="setting-status">{move||status.with(|s|s.as_ref().map(|s|phase(p,s)).unwrap_or_else(||if desktop(){p.text("正在读取…","Loading…")}else{p.text("不可用","Unavailable")}))}</small></div><button type="button" class="toggle" role="switch" aria-label=remote_label aria-checked=move||sharing.get().to_string() disabled=locked on:click=move |_|sharing.update(|on|*on = !*on)></button></div>
    {move||sharing.get().then(||view!{<small>{p.text("启用应用统计后，会同步未排除的应用使用时长和图标缩略图。","With usage tracking on, usage times and icon thumbnails are shared for non-excluded apps.")}</small>})}
    {move||(sharing.get()||paired()).then(||view!{<div class="share-fields">
        <label>{move||p.text("站点地址","Site URL")}<input type="url" dir="ltr" placeholder="https://" disabled=move||locked()||paired() prop:value=move||url.get() on:input=move|e|url.set(event_target_value(&e))/></label>
        {move||(!paired()).then(||view!{<label>{move||p.text("一次性配对码","One-time pairing code")}<input type="text" inputmode="numeric" autocomplete="one-time-code" disabled=locked prop:value=move||code.get() on:input=move|e|code.set(event_target_value(&e))/><small>{move||p.text("在 Next-web 看板「添加设备 → 远程设备」生成一次性配对码，可直接点「在 QT-Hook 中打开并配对」；也可手动填入，5 分钟内有效。","In the Next-web dashboard choose Add device → Remote device to generate a one-time code. Use the open-in-QT-Hook button for one-click pairing, or enter it manually. Valid for 5 minutes.")}</small></label>})}
        {move||sharing.get().then(||view!{<div class="setting-row"><span>{sync}</span><span class="select-wrap"><select aria-label=sync disabled=locked on:change=move|e|{if let Ok(value)=event_target_value(&e).parse(){interval.set(value)}}>{[5,10,30].into_iter().map(|n|view!{<option value=n.to_string() prop:selected=move||interval.get()==n>{n}" "{move||p.text("秒","s")}</option>}).collect_view()}</select></span></div>})}
    </div>})}
    </section></div>
    {move||status.with(|s|s.as_ref().and_then(|s|error(p,s))).map(|text|view!{<p role="alert">{text}</p>})}
    {move||failed.get().then(||view!{<p role="alert">{p.text("无法保存或读取看板设置，请检查数据目录和服务占用。","Cannot read or save dashboard settings. Check the data directory and whether another instance is running.")}</p>})}
    <div class="actions">
    {move||paired().then(||view!{<button type="button" class="unpair" disabled=locked on:click=move |_|request(true)>{move||p.text("解除配对","Unpair")}</button>})}
    <button type="button" disabled=move||busy.get() on:click=move |_|{if let Some(el)=dialog.get_untracked(){el.close();}}>{move||p.text("取消","Cancel")}</button>
    <button class="primary" type="submit" disabled=move||locked()||(!paired()&&sharing.get()&&(url.with(|s|s.trim().is_empty())||code.with(|s|s.trim().is_empty())))>{move||if busy.get(){p.text("保存中…","Saving…")}else if !paired()&&sharing.get(){p.text("配对","Pair")}else{p.text("保存","Save")}}</button>
    </div></form>}
}
