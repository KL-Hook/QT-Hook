use crate::ipc::*;
use leptos::{prelude::*, task::spawn_local};
use leptos_router::{NavigateOptions, hooks::use_navigate};
use serde_json::{Value, json};

const LANGS: [(&str, &str); 10] = [
    ("zh", "简体中文"),
    ("zh-Hant", "繁體中文"),
    ("en", "English"),
    ("ja", "日本語"),
    ("de", "Deutsch"),
    ("hi", "हिन्दी"),
    ("fr", "Français"),
    ("it", "Italiano"),
    ("ru", "Русский"),
    ("pt-BR", "Português (Brasil)"),
];
fn theme(p: Prefs, id: &str) -> &'static str {
    match id {
        "light" => p.text("浅色", "Light"),
        "dark" => p.text("暗色", "Dark"),
        _ => p.text("跟随系统", "System"),
    }
}
fn toggle(p: Prefs, key: &'static str, zh: &'static str, en: &'static str) -> impl IntoView {
    let label = move || p.text(zh, en);
    let checked = move || p.value(key) == true;
    view! {<div class="row"><span>{label}</span><div class="value"><button role="switch" class="toggle" aria-label=label aria-checked=move ||checked().to_string() disabled=move ||p.disabled() on:click=move |_|p.change(key,json!(!checked()))></button></div></div>}
}
#[component]
fn LoginAutostart() -> impl IntoView {
    let p = expect_context::<Prefs>();
    let enabled = RwSignal::new(None::<bool>);
    let legacy = RwSignal::new(false);
    let busy = RwSignal::new(true);
    let failed = RwSignal::new(false);
    let request = move |enable: Option<bool>| {
        busy.set(true);
        failed.set(false);
        spawn_local(async move {
            let result = call("login_autostart", json!({"enable": enable})).await;
            let status = match result {
                Ok(status) => {
                    failed.set(
                        enable.is_some_and(|value| status["enabled"].as_bool() != Some(value)),
                    );
                    Some(status)
                }
                Err(_) if enable.is_some() => {
                    failed.set(true);
                    call("login_autostart", json!({})).await.ok()
                }
                Err(_) => None,
            };
            enabled.set(
                status
                    .as_ref()
                    .and_then(|status| status["enabled"].as_bool()),
            );
            legacy.set(status.is_some_and(|status| status["legacy_entry"] == true));
            busy.set(false);
        });
    };
    request(None);
    let label = move || p.text("登录自启", "Launch at login");
    view! {
        <div class="row"><span>{label}</span><div class="value">
            <button type="button" role="switch" class="toggle" aria-label=label
                aria-checked=move ||enabled.get().unwrap_or(false).to_string()
                disabled=move ||busy.get() || enabled.get().is_none_or(|on| !on && legacy.get())
                on:click=move |_| { if let Some(on) = enabled.get_untracked() { request(Some(!on)); } }></button>
        </div></div>
        <div role="status">
            {move ||if busy.get() { "" } else if failed.get() {
                p.text("未能更改登录自启，请检查系统权限。", "Could not change login startup. Check system permissions.")
            } else if enabled.get().is_none() {
                p.text("系统登录自启不可用。", "Login startup is unavailable.")
            } else { "" }}
            {move ||legacy.get().then(||view!{<p>{move ||p.text("检测到旧版登录自启项。请先在旧版中关闭自启，再重新打开设置。", "A legacy startup entry exists. Disable it in the previous version, then reopen Settings.")}</p>})}
        </div>
    }
}

#[component]
pub fn DashboardLink(dirty: Signal<bool>) -> impl IntoView {
    let p = expect_context::<Prefs>();
    let navigate = use_navigate();
    view! {<button type="button" disabled=move ||dirty.get()||p.busy.get() title=move ||if dirty.get(){p.text("请先保存当前修改","Save your changes first")}else{""} on:click=move |_|navigate("/settings/dashboard",Default::default())>{move ||p.text("看板连接","Dashboard connection")}" ›"</button>}
}

#[component]
pub fn SettingsPage(dashboard: bool) -> impl IntoView {
    let p = expect_context::<Prefs>();
    let close = use_navigate();
    let back = move || {
        close(
            "/settings",
            NavigateOptions {
                replace: true,
                ..Default::default()
            },
        )
    };
    let confirm = move |_| {
        if window()
            .confirm_with_message(p.text(
                "应用设置将恢复默认值。系统登录自启、历史记录和排除列表不变。",
                "Reset app preferences. Login startup, history and exclusions are kept.",
            ))
            .unwrap_or(false)
        {
            p.save(p.info.with_untracked(|v| v["defaults"].clone()), true)
        }
    };
    let dialog = NodeRef::<leptos::html::Dialog>::new();
    if dashboard {
        Effect::new(move |_| {
            if let Some(el) = dialog.get() {
                if p.dirty() || p.busy.get() {
                    back()
                } else {
                    let _ = el.show_modal();
                }
            }
        });
    }
    let close = use_navigate();
    view! {<article class="preferences">
    <section class="appearance"><h2>{move ||p.text("外观","Appearance")}</h2>
    <label class="row"><span>{move ||p.text("语言","Language")}</span><span class="value"><select disabled=move ||p.disabled() on:change=move |ev|p.change("language",json!(event_target_value(&ev)))>{LANGS.into_iter().map(|(code,label)|view!{<option value=code prop:selected=move ||p.value("language")==code>{label}</option>}).collect_view()}</select></span></label>
    <label class="row"><span>{move ||p.text("配色","Theme")}</span><span class="value"><select disabled=move ||p.disabled() on:change=move |ev|p.change("theme",json!(event_target_value(&ev)))>{["system","light","dark"].into_iter().map(|id|view!{<option value=id prop:selected=move ||p.value("theme")==id>{move ||theme(p,id)}</option>}).collect_view()}</select></span></label></section>
    {desktop().then(||view!{<section><h2>{move ||p.text("启动与托盘","Startup and tray")}</h2>
    <LoginAutostart/>
    {toggle(p,"remember_window_size","记住窗口大小","Remember window size")}
    {toggle(p,"always_on_top","窗口置顶","Always on top")}
    {toggle(p,"show_tray","显示托盘图标","Show tray icon")}
    {toggle(p,"start_minimized","启动时最小化","Start minimized")}
    <div class="row"><span>{move ||p.text("关闭时隐藏到托盘","Hide to tray on close")}</span><div class="value"><button role="switch" class="toggle" aria-label=move ||p.text("关闭时隐藏到托盘","Hide to tray on close") aria-checked=move ||(p.tray_active.get() && p.value("close_to_tray")==true).to_string() disabled=move ||p.disabled() || !p.tray_active.get() on:click=move |_|p.change("close_to_tray",json!(p.value("close_to_tray")!=true))></button></div></div>
    {move ||(!p.tray_active.get()).then(||view!{<p>{if p.value("show_tray")==false{p.text("托盘图标已关闭，关闭窗口将退出应用。","The tray icon is off. Closing the window quits the app.")}else{p.text("系统托盘不可用，关闭窗口将退出应用。","The system tray is unavailable. Closing the window quits the app.")}}</p>})}</section>
    })}
    {desktop().then(||view!{<section class="network-settings"><Network/></section>})}
    <section class="network-settings"><div class="row sharing-row"><span>{move ||p.text("本地直连与上传共享","Local access and upload sharing")}</span><DashboardLink dirty=Signal::derive(move ||p.dirty())/></div></section>
    <div class="actions"><button disabled=move ||p.disabled()||p.info.with(|v|v["settings"]==v["defaults"]) on:click=confirm>{move ||p.text("恢复默认设置","Restore defaults")}</button></div></article>
    {dashboard.then(||view!{<dialog class="download-dialog settings-sheet dashboard-settings" node_ref=dialog aria-labelledby="connection" on:close=move |_|close("/settings",NavigateOptions{replace:true,..Default::default()})><Connection dialog=dialog/></dialog>})}}
}

#[path = "dashboard_settings.rs"]
mod dashboard_settings;
use dashboard_settings::Connection;

#[component]
fn Network() -> impl IntoView {
    let p = expect_context::<Prefs>();
    let testing = RwSignal::new(false);
    let mode = move || {
        p.proxy.with(|v| {
            if v.is_object() {
                "manual"
            } else if v == "direct" {
                "direct"
            } else {
                "auto"
            }
        })
    };
    let address = move || {
        p.proxy
            .with(|v| v["manual"].as_str().unwrap_or_default().to_owned())
    };
    let invalid = move || mode() == "manual" && !valid(&address());
    let set = move |v: Value| {
        p.proxy.set(v);
        p.status.set(None)
    };
    let test = move |_| {
        testing.set(true);
        p.busy.set(true);
        p.status.set(None);
        let args = json!({"proxy":p.proxy.get_untracked()});
        spawn_local(async move {
            let result = call("test_proxy", args)
                .await
                .ok()
                .and_then(|v| v.as_u64())
                .ok_or(());
            p.status.set(Some(result));
            p.busy.set(false);
            testing.try_set(false);
        })
    };
    view! {<div class="row proxy-row"><span>{move ||p.text("代理模式","Proxy mode")}</span><div class="proxy-actions">
    <span class="proxy-select"><select aria-label=move ||p.text("代理模式","Proxy mode") disabled=move ||p.disabled() on:change=move |ev|{let m=event_target_value(&ev);set(if m=="manual"{json!({"manual":""})}else{json!(m)})}>{[("auto","自动","Auto"),("direct","关闭","Off"),("manual","手动","Manual")].into_iter().map(|(id,zh,en)|view!{<option value=id prop:selected=move ||mode()==id>{move ||p.text(zh,en)}</option>}).collect_view()}</select></span>
    <button disabled=move ||p.disabled()||invalid() on:click=test>{move ||if testing.get(){p.text("正在测试连接…","Testing…")}else{p.text("测试连接","Test connection")}}</button>
    <button class:primary=move ||p.dirty()&&!invalid() disabled=move ||p.disabled()||invalid()||!p.dirty() on:click=move |_|p.change("proxy",p.proxy.get_untracked())>{move ||p.text("保存","Save")}</button></div></div>
    <Show when=move ||mode()=="manual"><div class="proxy-manual"><input aria-label=move ||p.text("代理地址","Proxy address") autocomplete="off" placeholder="http://127.0.0.1:7890" prop:value=address disabled=move ||p.disabled() on:input=move |ev|set(json!({"manual":event_target_value(&ev)}))/><Show when=invalid><small role="alert">{move ||p.text("请输入有效的代理地址，不含用户名或密码。","Enter a valid proxy URL without credentials.")}</small></Show></div></Show>
    {move ||p.status.get().map(|result|view!{<div class="proxy-status" role="status">{match result{Ok(ms)=>format!("{} · {ms} ms",p.text("连接成功","Connected")),Err(_)=>p.text("连接失败，请检查网络和代理设置。","Connection failed. Check the network and proxy settings.").to_owned()}}</div>})}}
}
fn valid(input: &str) -> bool {
    input.len() <= 192
        && !input.contains(['@', '%', '?', '#', '\\'])
        && !input.chars().any(char::is_whitespace)
        && input.split_once("://").is_some_and(|(scheme, host)| {
            matches!(scheme, "http" | "https")
                && !host.is_empty()
                && !host.ends_with(':')
                && !host.trim_end_matches('/').contains('/')
        })
}
