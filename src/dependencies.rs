use crate::{
    dependency_api::{Action, Inventory, Phase, Tool},
    ipc::{self, Prefs},
};
use leptos::{prelude::*, task::spawn_local};
use wasm_bindgen::prelude::*;

#[derive(Clone, Copy)]
pub struct Tools {
    inventory: RwSignal<Inventory>,
    busy: RwSignal<Option<(Tool, Action)>>,
    phase: RwSignal<Phase>,
    note: RwSignal<Option<(Tool, String)>>,
}
impl Tools {
    pub fn new() -> Self {
        Self {
            inventory: RwSignal::new(Inventory::default()),
            busy: RwSignal::new(None),
            phase: RwSignal::new(Phase::Download(None)),
            note: RwSignal::new(None),
        }
    }
    fn run(self, tool: Tool, action: Action) {
        if !ipc::desktop() || self.busy.get_untracked().is_some() {
            return;
        }
        self.busy.set(Some((tool, action)));
        self.note.set(None);
        self.phase.set(Phase::Download(None));
        spawn_local(async move {
            // 每次调用独立的通道，回调随请求结束释放，不在路由挂载时重复注册监听器。
            let notify = Closure::<dyn FnMut(JsValue)>::new(move |value| {
                if let Ok(phase) = serde_wasm_bindgen::from_value(value) {
                    self.phase.set(phase)
                }
            });
            let result: Result<(Inventory, Option<String>), JsValue> = async {
                let reply = ipc::dependency(
                    serde_wasm_bindgen::to_value(&tool)?,
                    serde_wasm_bindgen::to_value(&action)?,
                    notify.as_ref().unchecked_ref(),
                )
                .await?;
                Ok(serde_wasm_bindgen::from_value(reply)?)
            }
            .await;
            let note = match result {
                Ok((inventory, error)) => {
                    self.inventory.set(inventory);
                    error.or_else(|| (action == Action::Install).then(|| "Installed".into()))
                }
                Err(_) => Some("Unavailable".into()),
            };
            self.note.set(note.map(|msg| (tool, msg)));
            self.busy.set(None);
        });
    }
}
fn message(p: Prefs, key: &str) -> &'static str {
    let (zh, en) = match key {
        "Installed" => ("安装成功，新任务将使用此版本。", "Installed for new jobs."),
        "Unsupported" => (
            "此平台请使用系统版本。",
            "Use a system installation on this platform.",
        ),
        "Network" => (
            "请求失败，请检查网络和代理设置。",
            "Request failed. Check your network and proxy settings.",
        ),
        "Restricted" => (
            "GitHub Release 访问受限，请检查网络或代理设置。",
            "GitHub Release access is restricted. Check your network or proxy settings.",
        ),
        "InvalidMetadata" => (
            "GitHub 返回的版本信息无效。",
            "Invalid release metadata from GitHub.",
        ),
        "Proxy" => (
            "代理连接失败，请检查代理设置。",
            "Proxy connection failed. Check proxy settings.",
        ),
        "Timeout" => (
            "请求超时，请稍后重试。",
            "Request timed out. Try again later.",
        ),
        "Curl" => (
            "无法启动 curl，请检查安装和权限。",
            "Cannot start curl. Check installation and permissions.",
        ),
        "Integrity" => ("完整性校验失败。", "Integrity check failed."),
        "Archive" => ("解压失败，请检查 tar。", "Extraction failed. Check tar."),
        "Version" => ("工具版本验证失败。", "Tool version verification failed."),
        "Storage" => (
            "请检查存储空间和目录权限。",
            "Check disk space and folder permissions.",
        ),
        _ => ("不可用", "Unavailable"),
    };
    p.text(zh, en)
}
#[component]
pub fn DependenciesPage() -> impl IntoView {
    let tools = expect_context::<Tools>();
    tools.run(Tool::YtDlp, Action::Scan);
    view! {<article class="dependencies"><Card tool=Tool::YtDlp/><Card tool=Tool::Ffmpeg/></article>}
}
#[component]
fn Card(tool: Tool) -> impl IntoView {
    let p = expect_context::<Prefs>();
    let t = expect_context::<Tools>();
    let media = tool == Tool::Ffmpeg;
    let (name, repo, path) = if media {
        (
            "FFmpeg",
            "https://github.com/FFmpeg-Builds/FFmpeg-Builds",
            "M3 11h18v9a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2zM3 11 2 7a2 2 0 0 1 1.5-2.4l14-3a2 2 0 0 1 2.4 1.5L21 7 3 11zM7 4l4 5m2-6 4 5",
        )
    } else {
        (
            "yt-dlp",
            "https://github.com/yt-dlp/yt-dlp",
            "M12 3v12m-5-5 5 5 5-5M3 15v4a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-4",
        )
    };
    let run = move |action| t.run(tool, action);
    let locked = move || !ipc::desktop() || t.busy.get().is_some();
    let refresh = move || format!("{} · {name}", p.text("重新检测", "Check again"));
    view! {<section aria-label=name>
    {move ||{
    let data=t.inventory.read();let row=if media{&data.media}else{&data.yt};
    let busy=t.busy.get();let scan=busy.is_some_and(|(_,a)|a==Action::Scan);let checking=busy==Some((tool,Action::Check));let installing=busy==Some((tool,Action::Install));
    let managed=!row.preferred_system&&row.managed.is_some();
    let active=if managed{&row.managed}else{&row.system};
    let wait=p.text("检测中…","Checking…");let missing=if scan{wait}else{p.text("未检测到","Unavailable")};
    let usage=p.text("使用中","In use");let use_label=p.text("使用","Use");
    let hint=p.text("可手动选择托管版或系统版；下载和预览会使用当前选中的来源。安装不会修改系统 PATH。","Choose managed or system tools. Downloads and previews use the selected source. Installation leaves PATH unchanged.");
    let install=if row.invalid.is_some(){p.text("修复","Repair")}else if row.managed.is_none(){p.text("下载并切换","Download and switch")}else{p.text("更新","Update")};
    let note=t.note.get().filter(|(id,_)|*id==tool);
    view!{
    <div class="dep-head">
    <svg class="dep-logo" class:media=media viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d=path/></svg>
    <div><div class="dep-line"><h2>{name}</h2>{active.clone().filter(|_|!scan).map(|v|view!{<span class="dep-chip dep-info" title=hint>{v}</span>})}</div>
    <div class="dep-info">{if media{p.text("用于处理和合并媒体文件","Processes and merges media files")}else{p.text("视频下载引擎","Video download engine")}}</div></div>
    <button class="dep-refresh" aria-label=refresh title=refresh disabled=locked on:click=move |_|run(Action::Scan)><svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path d="M3 12a9 9 0 0 1 15-6l3 3m0-6v6h-6m6 3a9 9 0 0 1-15 6l-3-3m0 6v-6h6"/></svg></button></div>
    <div class="dep-line dep-managed">
    <span>{if media{p.text("应用管理版","Managed")}else{p.text("稳定版","Stable")}}</span>
    <span class="dep-info">{if scan{wait.to_owned()}else{row.managed.clone().unwrap_or_else(||p.text("未安装","Not installed").into())}}</span>
    {(managed&&!scan).then(||view!{<span class="dep-active" title=hint>{usage}</span>})}
    <div class="dep-line dep-controls">
    {if installing{view!{<Progress name=name/>}.into_any()}else{view!{
    {(row.managed.is_some()&&!managed).then(||view!{<button disabled=locked on:click=move |_|run(Action::Managed)>{use_label}</button>})}
    <button disabled=locked on:click=move |_|run(Action::Check)>{if checking{wait}else{p.text("检查更新","Check for updates")}}</button>
    {if row.up_to_date&&!checking{view!{<span class="dep-info" role="status">{p.text("已是最新","Up to date")}</span>}.into_any()}else{view!{<button class="primary" disabled=locked()||(row.managed.is_some()&&row.latest.is_none()) on:click=move |_|run(Action::Install)>{install}</button>}.into_any()}}
    }.into_any()}}
    </div>
    {row.invalid.as_ref().map(|e|view!{<span class="dep-note" role="alert">{message(p,e)}</span>})}
    {row.latest.clone().filter(|_|!checking&&!row.up_to_date).map(|v|view!{<span class="dep-note dep-info">{name}" → "{v}</span>})}
    {note.map(|(_,msg)|view!{<span class="dep-note" role=if msg=="Installed"{"status"}else{"alert"}>{message(p,&msg)}</span>})}
    </div>
    <div class="dep-system"><div class="dep-line"><span>{p.text("系统版","System")}</span>
    <span class="dep-info">{if scan{wait.into()}else{row.system.clone().unwrap_or_else(||missing.into())}}</span>
    {(!scan&&!managed&&row.system.is_some()).then(||view!{<span class="dep-active" title=hint>{usage}</span>})}
    {media.then(||view!{<span class="dep-info">"· FFprobe "{if scan{wait.into()}else{data.probe.clone().unwrap_or_else(||missing.into())}}</span>})}
    {(!row.preferred_system&&row.system.is_some()&&!scan).then(||view!{<button class="dep-use" disabled=locked on:click=move |_|run(Action::System)>{use_label}</button>})}</div>
    <span class="dep-info dep-source" title=p.text("从 GitHub 的 yt-dlp 和 FFmpeg-Builds 获取发布包，校验 SHA-256 后启用。需要 curl，解压需要 tar。","Releases from yt-dlp and FFmpeg-Builds on GitHub are verified with SHA-256. Requires curl and tar for archives.")>{repo}</span></div>
    }
    }}</section>}
}
#[component]
fn Progress(name: &'static str) -> impl IntoView {
    let p = expect_context::<Prefs>();
    let t = expect_context::<Tools>();
    view! {<div class="dep-progress" role="status">{move ||match t.phase.get(){
    Phase::Download(n)=>view!{<span>{p.text("下载中","Downloading")}{n.map(|v|format!(" {v}%"))}</span><progress aria-label=name max="100" value=n.map(|v|v.to_string())></progress>}.into_any(),
    Phase::Verify=>p.text("正在校验…","Verifying…").into_any(),
    Phase::Extract=>p.text("正在解压…","Extracting…").into_any(),
    Phase::Install=>p.text("正在安装…","Installing…").into_any(),
    }}</div>}
}
