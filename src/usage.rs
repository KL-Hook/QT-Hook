use crate::ipc::*;
use leptos::{prelude::*, task::spawn_local};
use serde::Deserialize;
use serde_json::json;
use std::{collections::BTreeMap, time::Duration};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(inline_js = r#"
export async function copyName(text) {
    try {
        await navigator.clipboard.writeText(text);
        return true;
    } catch {
        const field = document.createElement('textarea');
        const focus = document.activeElement;
        field.style.cssText = 'position:fixed;opacity:0';
        field.value = text;
        document.body.appendChild(field);
        try {
            field.select();
            return document.execCommand('copy');
        } finally {
            field.remove();
            focus?.focus({preventScroll: true});
        }
    }
}
"#)]
extern "C" {
    #[wasm_bindgen(catch, js_name = copyName)]
    async fn copy_name(text: &str) -> Result<bool, JsValue>;
}

#[derive(Deserialize)]
struct Snapshot {
    supported: bool,
    failed: bool,
    report: Option<Report>,
}
#[derive(Deserialize)]
struct Report {
    excluded: Vec<String>,
    apps: Vec<App>,
    daily: Vec<(String, u64)>,
}
#[derive(Deserialize)]
struct App {
    id: String,
    name: String,
    active: bool,
    seconds: u64,
}

fn duration(seconds: u64, p: Prefs) -> String {
    match seconds {
        0..60 => format!("{seconds} {}", p.text("秒", "s")),
        60..3600 => format!("{} {}", seconds / 60, p.text("分钟", "min")),
        _ => format!(
            "{} {} {} {}",
            seconds / 3600,
            p.text("小时", "h"),
            seconds / 60 % 60,
            p.text("分钟", "min")
        ),
    }
}

fn edit(p: Prefs, edit: serde_json::Value, done: impl FnOnce() + 'static) {
    if p.disabled() {
        return;
    }
    p.busy.set(true);
    p.error.set(false);
    spawn_local(async move {
        let result = call("edit_usage", json!({"edit":edit})).await;
        p.busy.set(false);
        match result {
            Ok(saved) => {
                if !saved.is_null() {
                    p.info.update(|v| v["settings"] = saved);
                }
                done();
            }
            Err(_) => p.error.set(true),
        }
    });
}

type Icons = RwSignal<BTreeMap<(String, bool), Option<String>>>;

#[component]
fn AppIcon(id: String, name: String, active: bool, icons: Icons) -> impl IntoView {
    let key = (id.clone(), active);
    // 缓存本次页面访问的查询结果，避免每次采样通知都重复读图标。
    if !icons.with_untracked(|cache| cache.contains_key(&key)) {
        icons.write_untracked().insert(key.clone(), None);
        let request = key.clone();
        spawn_local(async move {
            let url = call("usage_icon", json!({"id":request.0}))
                .await
                .ok()
                .and_then(|v| v.as_str().map(str::to_owned));
            icons.try_update(|cache| {
                cache.insert(request, url);
            });
        });
    }
    let mark = name.chars().next().unwrap_or('?');
    view! {<span class="app-icon" aria-hidden="true">{move || {
        if let Some(url)=icons.with(|cache|cache.get(&key).cloned().flatten()) {
            return view!{<img src=url alt=""/>}.into_any();
        }
        if matches!(id.to_lowercase().as_str(), "qt-hook"|"qt-hook.exe"|"qt-hook-desktop") {
            view!{<img src="/public/assets/icon.png" alt=""/>}.into_any()
        } else if matches!(name.to_lowercase().as_str(), "google chrome"|"chrome"|"chromium") {
            view!{<svg viewBox="0 0 32 32"><circle cx="16" cy="16" r="16" fill="#db4437"/><path d="M30.4 9A16 16 0 0 1 15 32L23 17 16 9Z" fill="#f4b400"/><path d="M15 32A16 16 0 0 1 2 8L10 21H21Z" fill="#0f9d58"/><circle cx="16" cy="16" r="7" stroke="white" stroke-width="2" fill="#4285f4"/></svg>}.into_any()
        } else if name.eq_ignore_ascii_case("telegram") {
            view!{<svg viewBox="0 0 32 32"><circle cx="16" cy="16" r="16" fill="#229ed9"/><path d="M5 16L26 8 22 25 13 19 22 12 11 18Z" fill="white"/></svg>}.into_any()
        } else { mark.into_any() }
    }}</span>}
}

#[component]
pub fn UsagePage() -> impl IntoView {
    let p = expect_context::<Prefs>();
    if !desktop() {
        return view! {<section class="empty">{move ||p.text("不可用", "Unavailable")}</section>}
            .into_any();
    }
    let days = RwSignal::new(1u8);
    let icons = RwSignal::new(BTreeMap::new());
    let copy_result = RwSignal::new(None::<(String, bool)>);
    let copy_seq = RwSignal::new(0u64);
    let input = RwSignal::new(String::new());
    let query = Memo::new(move |_| input.with(|s| s.trim().to_lowercase()));
    let snapshot = RwSignal::new(None::<Snapshot>);
    let failed = RwSignal::new(false);
    let retrying = RwSignal::new(false);
    let sequence = RwSignal::new(0u64);
    let refresh = move || {
        let range = days.get_untracked();
        let id = sequence.get_untracked().wrapping_add(1);
        sequence.set(id);
        spawn_local(async move {
            let result = call("usage_report", json!({"days":range}))
                .await
                .ok()
                .and_then(|v| serde_json::from_value::<Snapshot>(v).ok());
            // 路由卸载或统计范围已切换时，旧请求不能再更新页面。
            if sequence.try_get_untracked() != Some(id) {
                return;
            }
            failed.set(result.is_none());
            if let Some(result) = result {
                snapshot.set(Some(result));
            }
        });
    };
    watch_tauri_event("usage-changed", move |ok| {
        if ok { refresh() } else { failed.set(true) }
    });
    let supported = move || {
        snapshot.with(|s| {
            s.as_ref()
                .is_some_and(|s| s.supported && s.report.is_some())
        })
    };
    let search = move || p.text("搜索应用…", "Search apps…");
    view! {<article class="usage">
        <h2>{move ||p.text("应用使用时长", "App usage")}</h2>
        <div class="filters">
        <div class="periods" role="group" aria-label=move||p.text("统计范围","Reporting period")>
        {[(1,"今天","Today"),(7,"七天","7 days"),(30,"月","Month")].into_iter().map(|(n,zh,en)|view!{
            <button aria-pressed=move ||(days.get()==n).to_string() on:click=move |_| {
                if days.get_untracked()!=n {days.set(n);snapshot.set(None);refresh();}
            }>{move ||p.text(zh,en)}</button>
        }).collect_view()}
        </div>
        <label class="app-search"><svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="10" cy="10" r="8"/><path d="M16 16l6 6"/></svg>
        <input type="search" placeholder=search aria-label=search prop:value=move ||input.get() on:input=move |e|input.set(event_target_value(&e))/></label>
        <Options supported=Signal::derive(supported) snapshot/>
        </div>
        {move || (failed.get() || snapshot.with(|s|s.as_ref().is_some_and(|s|s.failed))).then(||view!{
            <p role="alert">{p.text("无法读取应用统计或保存采样，请检查数据目录。","Could not read usage or save a sample. Check the data directory.")}</p>
            <button type="button" disabled=move||retrying.get() on:click=move |_|{
                if retrying.get_untracked(){return;}
                retrying.set(true);
                spawn_local(async move {
                    let result=call("edit_usage",json!({"edit":{"kind":"reload"}})).await;
                    if retrying.try_set(false).is_some(){return;}
                    if result.is_ok(){refresh();}else{failed.set(true);}
                });
            }>{move ||if retrying.get(){p.text("正在重试…","Retrying…")}else{p.text("重试","Retry")}}</button>
        })}
        <div class="app-list">{move||p.error.get().then(||view!{<p role="alert">{p.text("无法保存应用统计设置。","Could not save app usage settings.")}</p>})}{move ||snapshot.with(|s|{
            let Some(s) = s else {return (!failed.get()).then(||view!{<p role="status">{p.text("正在读取统计…","Loading usage…")}</p>}).into_any();};
            if !s.supported {return view!{<p>{p.text("当前平台不支持应用统计。","App usage is not supported on this platform.")}</p>}.into_any();}
            let Some(report) = &s.report else {return (!s.failed).then(||view!{<p role="status">{p.text("正在读取统计…","Loading usage…")}</p>}).into_any();};
            let filter=query.get();
            let mut apps=report.apps.iter().filter(|app|filter.is_empty()||app.name.to_lowercase().contains(&filter)||app.id.to_lowercase().contains(&filter)).peekable();
            if apps.peek().is_none(){
                let message=if filter.is_empty(){p.text("所选日期暂无记录。","No data for this period.")}else{p.text("没有匹配的应用。","No matching apps.")};
                if filter.is_empty() && p.value("usage_enabled")==false {
                    return view!{<p><button disabled=move ||p.disabled() on:click=move |_|p.change("usage_enabled",json!(true))>{p.text("启用应用使用统计","Track app usage")}</button></p>}.into_any();
                }
                return view!{<p>{message}</p>}.into_any();
            }
            apps.map(|app| {
                let id=app.id.clone();
                let name=app.name.clone();
                let copied_id=id.clone();
                view!{<div class="rank" role="group" aria-label=app.name.clone()>
                <button type="button" title=move ||p.text("复制名称","Copy name") on:click=move |_|{
                    let name=name.clone();
                    let id=id.clone();
                    let seq=copy_seq.get_untracked().wrapping_add(1);
                    copy_seq.set(seq);
                    copy_result.set(None);
                    spawn_local(async move {
                        let ok=copy_name(&name).await.unwrap_or(false);
                        // 切页或再次点击后，较早的结果不得覆盖最新提示。
                        if copy_seq.try_get_untracked()!=Some(seq){return;}
                        copy_result.set(Some((id,ok)));
                        set_timeout(move ||{if copy_seq.try_get_untracked()==Some(seq){copy_result.set(None);}},Duration::from_millis(1500));
                    });
                }><AppIcon id=app.id.clone() name=app.name.clone() active=app.active icons/><span>{app.name.clone()}</span></button>
                {move ||copy_result.with(|result|result.as_ref().filter(|(id,_)|id==&copied_id).map(|(_,ok)|view!{<span class="copied" role="status">{if *ok {p.text("已复制","Copied")} else {p.text("复制失败","Copy failed")}}</span>}))}
                {app.active.then(||view!{<span class="running">{p.text("运行中","Running")}</span>})}
                <span class="runtime">{duration(app.seconds,p)}</span>
                {let id=app.id.clone(); view!{<button disabled=move||p.disabled() on:click=move |_|edit(p,json!({"kind":"tracking","before":[],"after":[id]}),||{})>{p.text("排除","Exclude")}</button>}}
            </div>}}).collect_view().into_any()
        })}</div>
        {move ||snapshot.with(|s| {
            let report=s.as_ref().and_then(|s|s.report.as_ref()).filter(|r|r.daily.len()>1)?;
            let max=report.daily.iter().map(|(_,n)|*n).max().unwrap_or(0).max(1);
            Some(view!{<div class="usage-tools"><div class="bars" role="group" aria-label=p.text("每日应用使用时长","Daily app usage")>
                {report.daily.iter().map(|(day,n)|{
                    let label=format!("{day} · {}",duration(*n,p));
                    view!{<div title=label.clone() role="img" aria-label=label><span style:height=format!("{}%",100.0 * *n as f64 / max as f64)></span></div>}
                }).collect_view()}
            </div></div>})
        })}
    </article>}.into_any()
}

#[component]
fn Options(supported: Signal<bool>, snapshot: RwSignal<Option<Snapshot>>) -> impl IntoView {
    let before = RwSignal::new(Vec::<String>::new());
    let items = RwSignal::new(Vec::<String>::new());
    let entry = RwSignal::new(String::new());
    let confirm = NodeRef::<leptos::html::Dialog>::new();
    let can_add = move || {
        let value = entry.with(|s| s.trim().to_lowercase());
        !value.is_empty() && !items.with(|list| list.iter().any(|s| s.to_lowercase() == value))
    };
    let add = move || {
        if can_add() {
            items.update(|list| list.push(entry.get_untracked().trim().to_owned()));
            entry.set(String::new());
        }
    };
    let p = expect_context::<Prefs>();
    let dialog = NodeRef::<leptos::html::Dialog>::new();
    let enabled = RwSignal::new(false);
    let minutes = RwSignal::new(String::new());
    let title = move || p.text("应用设置", "App settings");
    let tracking = move || p.text("启用应用使用统计", "Track app usage");
    let interval = move || p.text("采样间隔", "Sample interval");
    let close = move || {
        if let Some(el) = dialog.get_untracked() {
            el.close()
        }
    };
    view! {<button class="gear" title=title aria-label=title disabled=move || !supported.get() || p.disabled() on:click=move |_|{
        // 每次打开重新取快照，取消或采样刷新都不会提交草稿。
        let excluded=snapshot.with_untracked(|s|s.as_ref().and_then(|s|s.report.as_ref()).map(|r|r.excluded.clone()).unwrap_or_default());
        before.set(excluded.clone());items.set(excluded);entry.set(String::new());p.error.set(false);
        enabled.set(p.value("usage_enabled")==true);
        minutes.set(p.value("usage_minutes").to_string());
        if let Some(el)=dialog.get_untracked(){let _=el.show_modal();}
    }><svg viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="3"/><path d="M10 2h4l1 3 2 1 3-.5 2 3.5-2 2v2l2 2-2 3.5-3-.5-2 1-1 3h-4l-1-3-2-1-3 .5L2 15l2-2v-2L2 9l2-3.5L7 6l2-1z"/></svg></button>
    <dialog class="download-dialog settings-sheet usage-settings" node_ref=dialog aria-label=title on:cancel=move|e:leptos::ev::Event|{if p.busy.get_untracked(){e.prevent_default();}}>
    <form on:submit=move |e:leptos::ev::SubmitEvent|{
        e.prevent_default();
        if p.disabled(){return;}
        let Ok(minutes)=minutes.get_untracked().parse::<u8>() else{return;};
        edit(p,json!({"kind":"tracking","options":[enabled.get_untracked(),minutes],"before":before.get_untracked(),"after":items.get_untracked()}),move||{if !dialog.is_disposed(){close();}});
    }>
    <h2>{title}</h2><div class="monitor-settings"><section class="setting-section">
    <div class="setting-row"><span>{tracking}</span><button type="button" class="toggle" role="switch" aria-label=tracking aria-checked=move ||enabled.get().to_string() on:click=move |_|enabled.update(|on|*on = !*on)></button></div>
    <div class="setting-row"><span>{interval}</span><span class="select-wrap"><select aria-label=interval prop:value=move ||minutes.get() on:change=move |e|minutes.set(event_target_value(&e))>
    {[1,5,10,30].into_iter().map(|n|view!{<option value=n.to_string()>{n}" "{move||p.text("分钟","min")}</option>}).collect_view()}
    </select></span></div></section>
    <section class="setting-section"><h3>{move ||p.text("排除列表","Excluded apps")}</h3>
    <div class="setting-row exclusion-entry"><input maxlength=128 placeholder=move||p.text("应用名称或 ID","App name or ID") aria-label=move||p.text("应用名称或 ID","App name or ID") prop:value=move||entry.get() on:input=move|e|entry.set(event_target_value(&e)) on:keydown=move|e|{if e.key()=="Enter" && !e.is_composing(){e.prevent_default();add();}}/>
    <button type="button" disabled=move||!can_add() on:click=move |_|add()>{move ||p.text("添加","Add")}</button></div>
    <div class="excluded-items">{move ||items.get().into_iter().enumerate().map(|(i,item)|view!{<div class="setting-row"><span>{item}</span><button type="button" on:click=move |_|items.update(|v|{v.remove(i);})>{p.text("移除","Remove")}</button></div>}).collect_view()}</div>
    <div class="setting-row"><button type="button" disabled=move||items.with(Vec::is_empty) on:click=move |_|items.set(vec![])>{move||p.text("清空列表","Clear list")}</button>
    <button type="button" disabled=move||p.disabled() on:click=move |_|{p.error.set(false);if let Some(el)=confirm.get_untracked(){let _=el.show_modal();}}>{move||p.text("清空历史","Clear history")}</button></div></section></div>
    {move||p.error.get().then(||view!{<p role="alert">{p.text("保存失败，请检查配置和历史文件。","Could not save. Check settings and history files.")}</p>})}
    <div class="actions"><crate::settings::DashboardLink dirty=Signal::derive(move ||enabled.get()!=(p.value("usage_enabled")==true)||minutes.get().parse::<u64>().ok()!=p.value("usage_minutes").as_u64()||items.get()!=before.get()||!entry.get().is_empty())/><button type="button" disabled=move||p.busy.get() on:click=move |_|close()>{move ||p.text("取消","Cancel")}</button><button class="primary" type="submit" disabled=move ||p.disabled()>{move ||p.text("保存","Save")}</button></div>
    </form></dialog>
    <dialog class="download-dialog" node_ref=confirm aria-label=move||p.text("确认清空历史","Confirm clearing history")>
    <p>{move||p.text("永久删除全部应用使用历史？此操作不可撤销，排除列表将保留。","Permanently delete all app usage history? This cannot be undone. Exclusions will be kept.")}</p>
    {move||p.error.get().then(||view!{<p role="alert">{p.text("清空失败，请检查历史文件。","Could not clear history. Check the history file.")}</p>})}
    <div class="actions"><button disabled=move||p.busy.get() on:click=move |_|{if let Some(el)=confirm.get_untracked(){el.close();}}>{move||p.text("取消","Cancel")}</button>
    <button disabled=move||p.disabled() on:click=move |_|edit(p,json!({"kind":"clear_history"}),move||{if !confirm.is_disposed() && let Some(el)=confirm.get_untracked(){el.close();}})>{move||p.text("永久删除","Delete permanently")}</button></div></dialog>}
}
