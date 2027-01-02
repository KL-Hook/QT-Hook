use crate::ipc::{Prefs, call, desktop};
use leptos::{prelude::*, task::spawn_local};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use wasm_bindgen::prelude::*;
mod download_auth;
mod logs_dialog;
mod playlist_dialog;
mod task_card;

// 在应用根部先订阅再读快照，切换路由不重复注册，也不让迟到的响应覆盖新状态。
#[wasm_bindgen(
    inline_js = "export async function listenDownloads(cb){return window.__TAURI__.event.listen('downloads-changed',()=>cb())}"
)]
extern "C" {
    #[wasm_bindgen(catch,js_name=listenDownloads)]
    async fn listen_downloads(callback: &js_sys::Function) -> Result<js_sys::Function, JsValue>;
}
#[derive(Clone, Copy)]
pub struct Downloads {
    state: RwSignal<Value>,
    error: RwSignal<String>,
    busy: RwSignal<bool>,
    url: RwSignal<String>,
    audio: RwSignal<bool>,
    video_format: RwSignal<String>,
    audio_format: RwSignal<String>,
    height: RwSignal<Option<u16>>,
    playlist: RwSignal<Value>,
    selected: RwSignal<BTreeSet<usize>>,
}
impl Downloads {
    pub fn new() -> Self {
        let d = Self {
            state: RwSignal::new(Value::Null),
            error: RwSignal::new(String::new()),
            busy: RwSignal::new(false),
            url: RwSignal::new(String::new()),
            audio: RwSignal::new(false),
            video_format: RwSignal::new("Mp4".into()),
            audio_format: RwSignal::new("Mp3".into()),
            height: RwSignal::new(Some(1080)),
            playlist: RwSignal::new(Value::Null),
            selected: RwSignal::new(BTreeSet::new()),
        };
        if desktop() {
            let owner = Owner::current();
            spawn_local(async move {
                let cb = Closure::<dyn Fn()>::new(move || d.send(json!({"action":"read"})));
                match listen_downloads(cb.as_ref().unchecked_ref()).await {
                    Ok(stop) => {
                        let cleanup = send_wrapper::SendWrapper::new((stop, cb));
                        if let Some(owner) = owner {
                            owner.with(|| {
                                on_cleanup(move || {
                                    let (stop, _cb) = cleanup.take();
                                    let _ = stop.call0(&JsValue::NULL);
                                })
                            });
                        }
                    }
                    Err(_) => d.error.set("Queue".into()),
                }
                d.send(json!({"action":"read"}));
            })
        }
        d
    }
    fn get(self, key: &str) -> Value {
        self.state.with(|v| v["data"][key].clone())
    }
    fn send(self, request: Value) {
        spawn_local(async move {
            self.execute(request).await;
        })
    }
    async fn execute(self, request: Value) -> bool {
        if request["action"] != "read" {
            self.error.set(String::new())
        }
        match call("download_action", json!({"request":request})).await {
            Ok(v) => {
                if self
                    .state
                    .with_untracked(|s| s["revision"].as_u64() < v["revision"].as_u64())
                {
                    self.state.set(v)
                }
                true
            }
            Err(e) => {
                self.error
                    .set(e.as_string().unwrap_or_else(|| "Queue".into()));
                false
            }
        }
    }
    fn operate(self, ids: Vec<u64>, operation: &str) {
        self.send(json!({"action":"tasks","ids":ids,"operation":operation}))
    }
}
fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn string(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}
fn group(v: &Value) -> usize {
    match v["status"].as_str() {
        Some("waiting" | "paused") => 1,
        Some("running") => 2,
        Some("done") => 3,
        Some("failed") => 4,
        _ => 5,
    }
}
#[component]
pub fn DownloadPage() -> impl IntoView {
    let p = expect_context::<Prefs>();
    let d = expect_context::<Downloads>();
    let tab = RwSignal::new(0usize);
    let selecting = RwSignal::new(false);
    let checked = RwSignal::new(BTreeSet::<u64>::new());
    let visible = Memo::new(move |_| {
        list(&d.get("tasks"))
            .iter()
            .filter(|t| tab.get() == 0 || tab.get() == group(t))
            .filter_map(|t| t["id"].as_u64())
            .collect::<Vec<_>>()
    });
    let options = RwSignal::new(false);
    let logs_open = RwSignal::new(false);
    let ready = move || !d.state.with(Value::is_null);
    let paused = move || d.get("paused") == true;
    let toggle_select = move |_| {
        selecting.update(|s| *s = !*s);
        checked.set(Default::default())
    };
    view! {<article class="download">
    <form class="download-composer" aria-label=move||p.text("添加下载","Add download") on:submit=move|e|{e.prevent_default();d.preview(1)}>
    <div class="add-line"><div class="url-field"><input required aria-label=move||p.text("视频链接","Video URL") placeholder=move||p.text("添加视频链接...","Add video URL...") prop:value=move||d.url.get() disabled=move||d.busy.get() on:input=move|e|d.url.set(event_target_value(&e))/></div>
    <button class="primary" disabled=move||!ready()||d.busy.get()||d.url.get().trim().is_empty()>{move||if d.busy.get(){p.text("读取中…","Loading…")}else{p.text("添加","Add")}}</button></div>
    <div class="media-options"><div class="switch-mode">{[(false,"视频","Video"),(true,"音频","Audio")].into_iter().map(|(a,z,en)|view!{<button type="button" aria-pressed=move||(d.audio.get()==a).to_string() on:click=move|_|d.audio.set(a)>{move||p.text(z,en)}</button>}).collect_view()}</div>
    <label class="format">{move||{let (formats,current)=if d.audio.get(){(vec!["Mp3","M4a","Opus"],d.audio_format)}else{(vec!["Mp4","Mkv"],d.video_format)};view!{<select aria-label=p.text("格式","Format") on:change=move|e|current.set(event_target_value(&e))>{formats.into_iter().map(|f|view!{<option value=f selected=current.get_untracked()==f>{f.to_uppercase()}</option>}).collect_view()}</select>}}}</label>
    <label><select aria-label=move||p.text("最高画质","Max quality") disabled=move||d.audio.get() on:change=move|e|d.height.set(event_target_value(&e).parse().ok())>
    <option value="best">{move||p.text("最佳画质","Best quality")}</option>
    {[(4320,"8K 超高清","8K UHD"),(2160,"4K 超高清","4K UHD"),(1440,"2K 超清","2K QHD"),
      (1080,"全高清 1080p","Full HD 1080p"),(720,"高清 720p","HD 720p"),
      (480,"标清 480p","SD 480p"),(360,"低清 360p","Low 360p")].into_iter().map(|(h,zh,en)|view!{
        <option value=h selected=d.height.get_untracked()==Some(h)>{move||p.text(zh,en)}</option>
    }).collect_view()}</select></label></div>
    {move||{let msg=if !desktop(){p.text("请在桌面应用中下载","Open the desktop app to download")}else if d.get("protected")==true{p.text("无法读取下载任务，已保留原文件。本次任务不会保存。","Cannot read saved tasks. This session will not be saved.")}else if d.get("write_error")==true{p.text("无法保存下载任务，请检查磁盘空间和写入权限。","Cannot save tasks. Check disk space and write permissions.")}else{match d.error.get().as_str(){""=>"","Link"=>p.text("请检查视频链接或网络连接","Check the URL or connection"),"Auth" => p.text("需要登录 Cookie，请检查下载设置","Sign-in cookies required. Check download options."),
                            code if code.starts_with("download_auth_") => p.text("需要登录 Cookie，请检查下载设置","Sign-in cookies required. Check download options."),"Folder"=>p.text("请检查下载目录和限速","Check download folder and rate"),_=>p.text("操作失败，请重试","Operation failed. Retry.")}};(!msg.is_empty()).then(||view!{<span role="alert">{msg}</span>})}}
    </form>
    <section class="download-queue" aria-label=move||p.text("下载队列","Download queue")>
    <div class="queue-toolbar"><div class="status-tabs" role="group" aria-label=move||p.text("按状态筛选","Filter by status")>{[
        ("全部","All","m3 8 9-5 9 5-9 5-9-5Zm0 4 9 5 9-5M3 16l9 5 9-5"),
        ("等待中","Queued","M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM12 7v5l3 2"),
        ("进行中","Running","M12 3v12m-4-4 4 4 4-4M4 16v4h16v-4"),
        ("已完成","Completed","M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM8 12l3 3 5-6"),
        ("失败","Failed","M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM12 7v6m0 3h.01"),
        ("已取消","Cancelled","M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0ZM8 8l8 8m0-8-8 8"),
    ].into_iter().enumerate().map(|(i,(z,en,path))|view!{<button type="button" aria-pressed=move||(tab.get()==i).to_string() on:click=move|_|{tab.set(i);options.set(false);checked.set(Default::default())}><task_card::ActionIcon path=path/><span>{move||p.text(z,en)}</span><span class="queue-count">{move||list(&d.get("tasks")).iter().filter(|t|i==0||group(t)==i).count()}</span></button>}).collect_view()}
    </div><button class="queue-select" type="button" aria-pressed=move||selecting.get().to_string() on:click=toggle_select><task_card::ActionIcon path="m3 7 2 2 4-4m3 2h9M3 15l2 2 4-4m3 2h9"/>{move||if selecting.get(){p.text("完成","Done")}else{p.text("选择","Select")}}</button></div>
    <div class="job-list">
    {move||visible.get().is_empty().then(||view!{<p class="job-hint">{if desktop()&&!ready(){p.text("加载中…","Loading…")}else{p.text("暂无下载任务","No downloads yet")}}</p>})}
    <For each=move||visible.get() key=|id|*id children=move|id|view!{<task_card::Card id=id selecting=selecting checked=checked/>}/>
    </div>
    </section>
    <footer class="download-toolbar">{move||if selecting.get(){view!{
    <span class="queue-selection-count" aria-live="polite">{move||format!("{} {}",p.text("已选","Selected"),checked.with(BTreeSet::len))}</span>
    <button disabled=move||visible.with(Vec::is_empty) on:click=move|_|checked.set(visible.get().into_iter().collect())>{p.text("全选","Select all")}</button>
    {[("pause","暂停","Pause"),("resume","恢复","Resume"),("cancel","取消","Cancel"),("retry","重试","Retry"),("remove","移除","Remove")].into_iter().map(|(op,z,en)|view!{<button disabled=move||checked.with(BTreeSet::is_empty) on:click=move|_|{d.operate(checked.get().into_iter().collect(),op);checked.set(Default::default())}>{p.text(z,en)}</button>}).collect_view()}
    }.into_any()}else{view!{
    <button class="toolbar-action" type="button" disabled=move||!ready() on:click=move|_|d.send(json!({"action":"open"}))><task_card::ActionIcon path="M3 19V6h6l2 2h9v3M3 19l4-8h15l-4 8Z"/>{move||p.text("下载目录","Download folder")}</button>
    <button class="toolbar-action" type="button" disabled=move||!ready() on:click=move|_|{d.error.set(String::new());options.set(true)}><task_card::ActionIcon path="M3 7h4m4 0h10M3 17h10m4 0h4M11 7a2 2 0 1 1-4 0 2 2 0 0 1 4 0ZM17 17a2 2 0 1 1-4 0 2 2 0 0 1 4 0Z"/>{move||p.text("下载设置","Download settings")}</button>
    <button class="toolbar-action" type="button" disabled=move||!ready() on:click=move|_|logs_open.set(true)><task_card::ActionIcon path="M6 3h12v18H6zM9 8h6m-6 4h6m-6 4h4"/>{move||p.text("日志","Logs")}</button>
    <button class="primary" type="button" disabled=move||!list(&d.get("tasks")).iter().any(|t|matches!(t["status"].as_str(),Some("waiting"|"running"))) on:click=move|_|d.send(json!({"action":"pause","paused":!paused()}))>{move||if paused(){view!{<task_card::ActionIcon path="m8 4 13 8-13 8Z"/>}}else{view!{<task_card::ActionIcon path="M9 5v14m6-14v14"/>}}}{move||if paused(){p.text("开始下载","Start downloads")}else{p.text("全部暂停","Pause all")}}</button>}.into_any()}}</footer>
    <Options close=options/>
    <logs_dialog::LogsDialog open=logs_open/>
    <playlist_dialog::Playlist/>
    </article>}
}
#[component]
fn Options(close: RwSignal<bool>) -> impl IntoView {
    let p = expect_context::<Prefs>();
    let dialog = NodeRef::<leptos::html::Dialog>::new();
    let saving = RwSignal::new(false);
    Effect::new(move |_| {
        let open = close.get();
        if let Some(el) = dialog.get() {
            if open && !el.open() {
                let _ = el.show_modal();
            }
            if !open && el.open() {
                el.close();
            }
        }
    });
    view! {<dialog class="download-dialog settings-sheet download-settings" node_ref=dialog aria-labelledby="download-settings-title" on:cancel=move|e:leptos::ev::Event|{e.prevent_default();if !saving.get(){close.set(false);}}>
    <header class="playlist-head">
        <div class="playlist-title">
            <strong id="download-settings-title">{move||p.text("下载设置","Download options")}</strong>
        </div>
        <button type="button" class="icon-button" title=move||p.text("关闭","Close") aria-label=move||p.text("关闭","Close") disabled=move||saving.get() on:click=move|_|close.set(false)>
            <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M6 18 18 6"/></svg>
        </button>
    </header>
    <Show when=move||close.get()><OptionsFields close=close saving=saving/></Show>
    </dialog>}
}

#[component]
fn OptionsFields(close: RwSignal<bool>, saving: RwSignal<bool>) -> impl IntoView {
    let d = expect_context::<Downloads>();
    let p = expect_context::<Prefs>();
    let folder = RwSignal::new(string(&d.get("folder")));
    let rate = RwSignal::new(d.get("rate").to_string());
    let rate_presets = ["0", "1", "2", "5", "10", "20", "50"];
    let custom_rate =
        RwSignal::new(rate.with_untracked(|value| !rate_presets.contains(&value.as_str())));
    let picking_folder = RwSignal::new(false);
    let settings = RwSignal::new(Value::Null);
    let browsers = RwSignal::new(Value::Null);
    let cookie_input = RwSignal::new(download_auth::CookieInput::default());
    let cookie_input_blocked = move || {
        settings.with(|s| s["mode"] == "file")
            && cookie_input.with(download_auth::CookieInput::blocks_save)
    };
    let load_failed = RwSignal::new(false);
    spawn_local(async move {
        match call(
            "download_action",
            json!({"request":{"action":"read_options"}}),
        )
        .await
        {
            Ok(mut v) => {
                browsers.try_set(v["browsers"].take());
                settings.try_set(v["settings"].take());
            }
            Err(_) => {
                load_failed.try_set(true);
            }
        }
    });
    let submit = move |e: leptos::ev::SubmitEvent| {
        e.prevent_default();
        if saving.get() || settings.with(Value::is_null) || cookie_input_blocked() {
            return;
        }
        let Ok(rate) = rate.get().parse::<u32>() else {
            return;
        };
        let mut request =
            json!({"action":"options","folder":folder.get(),"rate":rate,"settings":settings.get()});
        if request["settings"]["mode"] == "file" {
            cookie_input.with(|input| {
                if let Some(text) = input.text_for_save() {
                    request["pasted_cookie"] = Value::String(text.to_owned());
                }
            });
        }
        saving.set(true);
        spawn_local(async move {
            let success = d.execute(request).await;
            saving.try_set(false);
            if success {
                close.try_set(false);
            }
        });
    };
    view! {
    <form class="download-options" on:submit=submit>
        <fieldset class="settings-fields" disabled=move||saving.get()>
            <div class="dialog-fields">
                <div class="wide folder-field">
                    <input required aria-label=move||p.text("下载目录","Download location") prop:value=move||folder.get() on:input=move|e|folder.set(event_target_value(&e))/>
                    <button type="button" class="icon-button" disabled=move||picking_folder.get()
                        title=move||p.text("选择下载目录","Choose download folder") aria-label=move||p.text("选择下载目录","Choose download folder")
                        on:click=move|_|{
                            picking_folder.set(true);
                            let request=json!({"action":"pick_folder","folder":folder.get()});
                            spawn_local(async move {
                                if let Ok(value)=call("download_action",json!({"request":request})).await
                                    && let Some(path)=value.as_str() {
                                    folder.try_set(path.to_owned());
                                }
                                picking_folder.try_set(false);
                            });
                        }>
                        <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" aria-hidden="true"><path d="M3 18V6h6l2 2h10v3M3 18l3-7h16l-3 7z"/></svg>
                    </button>
                </div>
                <download_auth::AuthSource settings=settings/>
                <download_auth::AuthFields settings=settings browsers=browsers cookie_input=cookie_input/>
                <label>{move||p.text("下载限速","Download speed limit")}
                    <select on:change=move|e|{
                        let value=event_target_value(&e);
                        custom_rate.set(value=="custom");
                        if value!="custom" { rate.set(value); }
                    }>
                        {rate_presets.into_iter().map(|value|view!{
                            <option value=value selected=move||!custom_rate.get()&&rate.with(|r|r==value)>
                                {move||if value=="0" { p.text("不限","Unlimited").to_owned() } else { format!("{value} MiB/s") }}
                            </option>
                        }).collect_view()}
                        <option value="custom" selected=move||custom_rate.get()>{move||p.text("自定义","Custom")}</option>
                    </select>
                </label>
                <Show when=move||custom_rate.get()>
                    <label>{move||p.text("自定义限速（MiB/s）","Custom limit (MiB/s)")}
                        <input required type="number" min="0" max="4294967295" prop:value=move||rate.get() on:input=move|e|rate.set(event_target_value(&e))/>
                    </label>
                </Show>
            </div>
        </fieldset>
        <div class="settings-submit">
            {move||{
                let code = d.error.get();
                let message = if load_failed.get() {
                    p.text("无法读取 Cookie 设置。","Could not read cookie settings.")
                } else {
                    match code.as_str() {
                        "" => "",
                        "Folder" => p.text("请输入有效的绝对下载路径。","Enter a valid absolute download path."),
                        "download_auth_invalid_file" => p.text("Cookie 内容无效：请导入 Netscape cookies.txt，或粘贴含文件头的完整内容。","Invalid cookies: import a Netscape cookies.txt file or paste its complete contents, including the header."),
                        "download_auth_storage" => p.text("无法写入设置文件，请检查应用数据目录权限、磁盘空间或文件是否被占用。","Could not write settings; check the app data folder permissions, disk space, or a locked file."),
                        "download_auth_file_required" => p.text("请选择 Cookie 文件或粘贴 Cookie 内容。","Choose a cookie file or paste cookie text."),
                        "download_auth_browser_required" => p.text("请选择浏览器。","Choose a browser."),
                        "download_auth_browser_unavailable" => p.text("所选浏览器不可用，请重新检测。","The selected browser is unavailable; detect again."),
                        "download_auth_invalid_profile" => p.text("用户配置无效，请重新选择。","Invalid browser profile; choose again."),
                        _ => p.text("无法保存，请检查 Cookie 设置和目录权限。","Could not save. Check cookie settings and folder permissions."),
                    }
                };
                (!message.is_empty()).then(||view!{<p role="alert">{message}</p>})
            }}
            <button class="primary" disabled=move||saving.get()||settings.with(Value::is_null)||cookie_input_blocked()>{move||if saving.get(){p.text("保存中…","Saving…")}else{p.text("保存","Save")}}</button>
        </div>
    </form>
    }
}
