use crate::{ipc::*, settings::SettingsPage};
use leptos::prelude::*;
use leptos_router::{
    components::{Route, Router, Routes},
    hooks::{use_location, use_navigate},
    path,
};
use std::cell::Cell;

const PAGES: [(&str, &str, &str, &str); 5] = [
    (
        "/",
        "下载",
        "Downloads",
        "M12 3v12m-5-5 5 5 5-5M4 15v5h16v-5",
    ),
    (
        "/dependencies",
        "依赖",
        "Dependencies",
        "M3 7l9-5 9 5v10l-9 5-9-5z M3 7l9 5 9-5M12 12v10",
    ),
    ("/monitor", "资源", "Resources", "M2 12h5l3-9 4 18 3-9h5"),
    (
        "/usage",
        "应用",
        "Apps",
        "M3 4h18v16H3zM3 9h18M7 6.5h.1M10 6.5h.1",
    ),
    (
        "/settings",
        "设置",
        "Settings",
        "M10 3h4l1 2 2 1 2-.3 2 3-1 2v2.6l1 2-2 3-2-.3-2 1-1 2h-4l-1-2-2-1-2 .3-2-3 1-2v-2.6l-1-2 2-3 2 .3 2-1z M12 15a3 3 0 1 0 0-6 3 3 0 0 0 0 6",
    ),
];
fn icon(d: &'static str) -> impl IntoView {
    view! {<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linejoin="round" aria-hidden="true"><path d=d/></svg>}
}
#[component]
pub fn App() -> impl IntoView {
    provide_context(Prefs::new());
    provide_context(crate::download::Downloads::new());
    // 与原版 use_tools 一样，切换页面不销毁正在执行的安装任务。
    provide_context(crate::dependencies::Tools::new());
    view! {<Router><Shell/></Router>}
}
#[component]
fn Shell() -> impl IntoView {
    let p = expect_context::<Prefs>();
    let collapsed = RwSignal::new(false);
    let path = use_location().pathname;
    let active = move || {
        PAGES
            .iter()
            .position(|page| page.0 == path.get())
            .unwrap_or(4)
    };
    let toggle = move || p.text("切换侧栏", "Toggle sidebar");
    let controls = desktop();
    let navigate = use_navigate();
    let main = NodeRef::<leptos::html::Main>::new();
    if controls {
        // Web 端 qt-hook:// 深链到达（应用运行中）：打开看板连接页查看配对进度。
        let navigate_event = navigate.clone();
        watch_tauri_event("dashboard-pair", move |_| {
            navigate_event("/settings/dashboard", Default::default());
        });
        // 冷启动由深链拉起时事件早于监听注册，启动后从原生侧取走待处理标记。
        let navigate_start = navigate.clone();
        leptos::task::spawn_local(async move {
            if call("take_dashboard_pair_open", serde_json::json!({}))
                .await
                .ok()
                .and_then(|value| value.as_bool())
                .unwrap_or(false)
            {
                navigate_start("/settings/dashboard", Default::default());
            }
        });
        let startup_sent = Cell::new(false);
        Effect::new(move |_| {
            if (p.info.with(|v| !v.is_null()) || p.error.get()) && !startup_sent.replace(true) {
                notify_frontend_ready();
            }
        });
        // 只有前台模式需要路由信息；切页不启动或销毁原生采样服务。
        let monitor_visible = Memo::new(move |_| path.get() == "/monitor");
        Effect::new(move |_| {
            let visible = monitor_visible.get();
            leptos::task::spawn_local(async move {
                if call(
                    "monitor_visibility",
                    serde_json::json!({"visible": visible}),
                )
                .await
                .is_err()
                {
                    leptos::logging::error!("无法更新资源页可见状态");
                }
            });
        });
    }
    Effect::new(move |_| {
        path.track();
        if let Some(el) = main.get() {
            el.set_scroll_top(0)
        }
    });
    view! {
    <div class="workspace" class:light=move ||p.value("theme")=="light" class:dark=move ||p.value("theme")=="dark" lang=move ||p.value("language").as_str().unwrap_or("zh").to_owned()>
    <aside hidden=move ||collapsed.get()>
    <header data-tauri-drag-region=""><svg class="brand-logo" viewBox="0 0 322 221" fill="currentColor" aria-hidden="true"><path d="M181 45L248 23L312 71L248 92V31L181 45ZM153 55L221 103V186L312 163L221 198L169 161L210 156H10L153 139V130L192 125H40L153 108V99L177 95H39L153 84V55Z"/></svg>"QT-Hook"</header>
    <nav aria-label=move ||p.text("主导航","Main navigation")>{PAGES.into_iter().enumerate().map(|(i,(url,zh,en,d))|view!{<a href=url class:active=move ||active()==i aria-current=move ||(active()==i).then_some("page")>{icon(d)}{move ||p.text(zh,en)}</a>}).collect_view()}</nav></aside>
    <div class="titlebar"><button title=toggle aria-label=toggle aria-expanded=move ||(!collapsed.get()).to_string() on:click=move |_|collapsed.update(|x|*x = !*x)>{icon("M3 4h18v16H3z M9 4v16")}</button>
    <h1 data-tauri-drag-region="">{move ||{let item=PAGES[active()];p.text(item.1,item.2)}}</h1>
    {controls.then(||view!{<div class="window-controls">{[("minimize","最小化","Minimize","M5 12h14"),("toggleMaximize","最大化","Maximize","M15 3h6v6M9 21H3v-6M21 3l-7 7M3 21l7-7"),("close","关闭","Close","M18 6 6 18M6 6l12 12")].into_iter().map(|(action,zh,en,d)|view!{<button class="window-control" class:window-control-close=action=="close" aria-label=move ||p.text(zh,en) title=move ||p.text(zh,en) on:click=move |_|window_action(action)>{icon(d)}</button>}).collect_view()}</div>})}</div>
    <main node_ref=main>
    {move ||if p.info.with(|v|v["protected"]==true){Some(p.text("配置加载失败，已使用默认设置。原配置文件受保护。","Could not load settings. Defaults were used. The original file is protected."))}else if p.error.get(){Some(p.text("保存失败，设置未更改。请检查配置目录权限。","Could not save preferences. Check permissions."))}else{None}.map(|msg|view!{<p role="alert">{msg}</p>})}
    <Routes fallback=||view!{<a href="/">"QT-Hook"</a>}>
    <Route path=path!("/") view=crate::download::DownloadPage/>
    <Route path=path!("/dependencies") view=crate::dependencies::DependenciesPage/>
    <Route path=path!("/monitor") view=crate::monitor::MonitorPage/>
    <Route path=path!("/usage") view=crate::usage::UsagePage/>
    <Route path=path!("/settings") view=||view!{<SettingsPage dashboard=false/>}/>
    <Route path=path!("/settings/dashboard") view=||view!{<SettingsPage dashboard=true/>}/>
    </Routes></main></div>}
}
