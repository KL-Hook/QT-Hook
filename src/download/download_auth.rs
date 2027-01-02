use super::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::HtmlInputElement;

#[derive(Default)]
pub(super) enum CookieInput {
    #[default]
    Empty,
    Pasted(String),
    Reading,
    File {
        name: String,
        text: String,
    },
    ReadFailed,
}

impl CookieInput {
    pub(super) fn blocks_save(&self) -> bool {
        matches!(self, Self::Reading | Self::ReadFailed)
    }

    pub(super) fn text_for_save(&self) -> Option<&str> {
        match self {
            Self::Pasted(text) if !text.trim().is_empty() => Some(text),
            Self::File { text, .. } => Some(text),
            _ => None,
        }
    }
}

fn pick_cookie(e: web_sys::Event, input: RwSignal<CookieInput>) {
    const MAX_BYTES: f64 = 8.0 * 1024.0 * 1024.0;
    let picker = event_target::<HtmlInputElement>(&e);
    let Some(file) = picker.files().and_then(|files| files.get(0)) else {
        return;
    };
    picker.set_value("");
    if file.size() > MAX_BYTES {
        input.set(CookieInput::ReadFailed);
        return;
    }
    input.set(CookieInput::Reading);
    spawn_local(async move {
        let result = JsFuture::from(file.array_buffer())
            .await
            .ok()
            .and_then(|buffer| String::from_utf8(js_sys::Uint8Array::new(&buffer).to_vec()).ok());
        input.try_set(match result {
            Some(text) => CookieInput::File {
                name: file.name(),
                text,
            },
            None => CookieInput::ReadFailed,
        });
    });
}

#[component]
pub(super) fn AuthSource(settings: RwSignal<Value>) -> impl IntoView {
    let p = expect_context::<Prefs>();
    view! {
    <label>{move||p.text("Cookie 来源","Cookie source")}<select disabled=move||settings.with(Value::is_null) prop:value=move||settings.with(|s|string(&s["mode"])) on:change=move|e|settings.update(|s|s["mode"]=json!(event_target_value(&e)))><option value="off">{move||p.text("不使用","Off")}</option><option value="browser">{move||p.text("从浏览器读取","Read from browser")}</option><option value="file">{move||p.text("导入或粘贴 Cookie","Import or paste cookies")}</option></select></label>
    }
}

#[component]
fn BrowserFields(settings: RwSignal<Value>, browsers: RwSignal<Value>) -> impl IntoView {
    let p = expect_context::<Prefs>();
    let browser = Memo::new(move |_| settings.with(|s| string(&s["browser"])));
    let profile = Memo::new(move |_| settings.with(|s| string(&s["profile"])));
    let profiles = Memo::new(move |_| {
        let id = browser.get();
        browsers.with(|b| {
            list(b)
                .iter()
                .find(|b| b["id"] == id)
                .map(|b| list(&b["profiles"]).to_vec())
                .unwrap_or_default()
        })
    });
    let manual = RwSignal::new(false);
    view! {
        <label>{p.text("浏览器", "Browser")}
            <select required prop:value=move || browser.get() on:change=move |e| {
                let id = event_target_value(&e);
                let first = browsers.with(|b| list(b).iter().find(|b| b["id"] == id)
                    .map(|b| b["profiles"][0]["value"].clone()).unwrap_or_default());
                manual.set(false);
                settings.update(|s| { s["browser"] = json!(id); s["profile"] = first; });
            }>
                <option value="">{p.text("请选择", "Choose")}</option>
                {move || browsers.with(|b| list(b).iter().map(|b| {
                    let id = string(&b["id"]);
                    let selected = browser.get_untracked() == id;
                    view! { <option value=id selected=selected>{string(&b["label"])}</option> }
                }).collect_view())}
            </select>
        </label>
        <Show when=move || !browser.with(|id| id.is_empty() || id == "safari")>
            {move || {
                let rows = profiles.get();
                let current = profile.get_untracked();
                if rows.is_empty() {
                    return view! { <small class="wide" role="status">{p.text("未检测到浏览器配置。请先在浏览器中创建配置，或导入 Cookie 文件。", "No browser profiles found. Create a browser profile first or import a cookie file.")}</small> }.into_any();
                }
                if manual.get() || (!current.is_empty() && !rows.iter().any(|row| row["value"] == current)) {
                    view! {
                        <label>{p.text("配置文件", "Profile")}
                            <input required placeholder=p.text("输入配置目录名", "Enter profile folder name")
                                prop:value=move || profile.get() on:input=move |e| settings.update(|s| s["profile"] = json!(event_target_value(&e))) />
                        </label>
                        <button type="button" on:click=move |_| {
                            settings.update(|s| s["profile"] = profiles.with(|rows| rows.first().map(|row| row["value"].clone()).unwrap_or_default()));
                            manual.set(false);
                        }>{p.text("从列表选择", "Choose from list")}</button>
                    }.into_any()
                } else {
                    view! {
                        <label>{p.text("配置文件", "Profile")}
                            <select prop:value=move || profile.get() on:change=move |e| {
                                let selected = event_target_value(&e);
                                if selected == "custom" { manual.set(true); }
                                settings.update(|s| s["profile"] = if selected.is_empty() || selected == "custom" { Value::Null } else { json!(selected) });
                            }>
                                <option value="" selected=current.is_empty()>{p.text("默认配置", "Default profile")}</option>
                                {rows.iter().map(|row| {
                                    let value = string(&row["value"]);
                                    let selected = value == current;
                                    view! { <option value=value selected=selected>{string(&row["label"])}</option> }
                                }).collect_view()}
                                <option value="custom">{p.text("手动输入…", "Enter manually…")}</option>
                            </select>
                        </label>
                    }.into_any()
                }
            }}
        </Show>
    }
}

#[component]
pub(super) fn AuthFields(
    settings: RwSignal<Value>,
    browsers: RwSignal<Value>,
    cookie_input: RwSignal<CookieInput>,
) -> impl IntoView {
    let p = expect_context::<Prefs>();
    let mode = Memo::new(move |_| settings.with(|s| string(&s["mode"])));
    view! {
    <label>{move||p.text("Cookie 保存时间","Cookie lifetime")}
        <select disabled={move || !matches!(mode.get().as_str(), "file" | "browser")}
            on:change={move |e| {
                if let Ok(minutes)=event_target_value(&e).parse::<u32>() {
                    settings.update(|s|s["cookieTtlMinutes"]=json!(minutes));
                }
            }}>
            {move||{
                let current=settings.with(|s|s["cookieTtlMinutes"].as_u64()).unwrap_or(10080);
                let mut presets=vec![10,30,60,180,1440,10080,43200];
                if !presets.contains(&current) { presets.push(current); presets.sort_unstable(); }
                presets.into_iter().map(|minutes|view!{
                    <option value=minutes selected=minutes==current>{format!("{minutes} {}",p.text("分钟","min"))}</option>
                }).collect_view()
            }}
        </select>
    </label>
    {move||match mode.get().as_str(){
    "browser"=>view!{
    <BrowserFields settings=settings browsers=browsers />
    }.into_any(),
    "file"=>view!{
        <label class="wide">{p.text("导入 Netscape cookies.txt（最大 8 MiB）","Import Netscape cookies.txt (up to 8 MiB)")}
            <input class="cookie-file-picker" type="file" accept=".txt"
                disabled=move||cookie_input.with(|input|matches!(input,CookieInput::Reading))
                on:change=move|e|pick_cookie(e,cookie_input) />
        </label>
        {move||cookie_input.with(|input|match input {
            CookieInput::Reading => view!{<small class="wide" role="status">{p.text("正在读取文件…","Reading file…")}</small>}.into_any(),
            CookieInput::File { name, .. } => view!{<div class="wide cookie-file-state"><span role="status">{p.text("待导入：","Ready to import: ")}{name.clone()}</span><button type="button" on:click=move|_|cookie_input.set(CookieInput::Empty)>{p.text("取消选择","Clear selection")}</button></div>}.into_any(),
            CookieInput::ReadFailed => view!{<div class="wide cookie-file-state"><span role="alert">{p.text("无法读取文件。请选择不超过 8 MiB 的 UTF-8 文本文件。","Could not read the file. Choose a UTF-8 text file up to 8 MiB.")}</span><button type="button" on:click=move|_|cookie_input.set(CookieInput::Empty)>{p.text("取消选择","Clear selection")}</button></div>}.into_any(),
            _ => ().into_any(),
        })}
        <label class="wide">{p.text("或粘贴 Netscape Cookie 内容","Or paste Netscape cookies")}
            <textarea class="cookie-paste" rows="4" spellcheck="false" autocomplete="off" autocapitalize="off"
                disabled=move||cookie_input.with(|input|matches!(input,CookieInput::Reading))
                required=move||!cookie_input.with(|input|matches!(input,CookieInput::File { .. }))
                    && settings.with(|s|s["cookieFile"].as_str().is_none_or(str::is_empty))
                placeholder=move||if cookie_input.with(|input|matches!(input,CookieInput::File { .. })) {
                    p.text("在此粘贴会替代已选文件","Pasting here replaces the selected file")
                } else if settings.with(|s|s["cookieFile"].as_str().is_some_and(|path|!path.is_empty())) {
                    p.text("留空保留现有 Cookie，粘贴新内容可替换","Leave blank to keep the current cookie, or paste to replace it")
                } else {
                    p.text("粘贴完整的 cookies.txt 内容，包含文件头","Paste the complete cookies.txt content, including the header")
                }
                prop:value=move||cookie_input.with(|input|match input { CookieInput::Pasted(text)=>text.clone(), _=>String::new() })
                on:input=move|e|cookie_input.set(CookieInput::Pasted(event_target_value(&e))) />
        </label>
    }.into_any(),_=>().into_any()}}
    }
}
