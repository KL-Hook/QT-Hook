use super::*;

#[component]
pub(super) fn AuthSource(settings: RwSignal<Value>) -> impl IntoView {
    let p = expect_context::<Prefs>();
    view! {
    <label>{move||p.text("Cookie 来源","Cookie source")}<select disabled=move||settings.with(Value::is_null) prop:value=move||settings.with(|s|string(&s["mode"])) on:change=move|e|settings.update(|s|s["mode"]=json!(event_target_value(&e)))><option value="off">{move||p.text("不使用","Off")}</option><option value="browser">{move||p.text("从浏览器读取","Read from browser")}</option><option value="file">{move||p.text("粘贴 Cookie","Paste cookie")}</option></select></label>
    }
}

#[component]
pub(super) fn AuthFields(
    settings: RwSignal<Value>,
    browsers: RwSignal<Value>,
    pasted_cookie: RwSignal<String>,
) -> impl IntoView {
    let p = expect_context::<Prefs>();
    let change = move |key: &str, value: Value| settings.update(|s| s[key] = value);
    view! {
    {move||settings.with(|s|matches!(s["mode"].as_str(),Some("file"|"browser"))).then(||view!{<label>{p.text("Cookie 保存时间（分钟）","Cookie lifetime (minutes)")}<input required type="number" min="1" max="43200" prop:value=move||settings.with(|s|s["cookieTtlMinutes"].to_string()) on:input=move|e|change("cookieTtlMinutes",json!(event_target_value(&e).parse::<u32>().unwrap_or(10080))) /></label>})}
    {move||match settings.with(|s|string(&s["mode"])).as_str(){
    "browser"=>view!{
    <p class="wide">{p.text("如果 Edge 或 Chrome 的 Cookie 无法解密，请在「粘贴 Cookie」中粘贴 Netscape 文本或明文 JSON 数组。仅在提示数据库被占用时，完全退出浏览器后再试。","If Edge or Chrome cookies cannot be decrypted, switch to Paste cookie and paste Netscape text or a plain JSON array. If the database is locked, quit the browser completely and retry.")}</p>
    <label>{p.text("浏览器","Browser")}<select required on:change=move|e|{change("browser",json!(event_target_value(&e)));change("profile",Value::Null);}><option value="">{p.text("请选择","Choose")}</option>{move||browsers.with(|b|list(b).iter().map(|b|{let id=string(&b["id"]);let selected=settings.with(|s|s["browser"]==id);view!{<option value=id selected=selected>{string(&b["label"])}</option>}}).collect_view())}</select></label>
    <label>{p.text("用户配置","Profile")}<select on:change=move|e|{let value=event_target_value(&e);change("profile",if value.is_empty(){Value::Null}else{json!(value)})}><option value="">{p.text("默认","Default")}</option>{move||browsers.with(|b|list(b).iter().find(|b|settings.with(|s|s["browser"]==b["id"])).map(|b|list(&b["profiles"]).iter().map(|r|{let value=string(&r["value"]);let selected=settings.with(|s|s["profile"]==value);view!{<option value=value selected=selected>{string(&r["label"])}</option>}}).collect_view()))}</select></label>
    }.into_any(),
    "file"=>view!{
        <label class="wide">{p.text("Cookie 内容（明文 JSON 或 Netscape）","Cookie text (plain JSON or Netscape)")}
            <textarea class="cookie-paste" rows="4" spellcheck="false" autocomplete="off" autocapitalize="off"
                required=move||settings.with(|s|s["cookieFile"].as_str().is_none_or(str::is_empty))
                placeholder=move||if settings.with(|s|s["cookieFile"].as_str().is_some_and(|path|!path.is_empty())) {
                    p.text("留空保留现有 Cookie，粘贴新内容可替换","Leave blank to keep the current cookie, or paste to replace it")
                } else {
                    p.text("粘贴明文 Cookie JSON 数组，或含文件头的 Netscape 内容","Paste a plain JSON cookie array or Netscape text with its header")
                }
                prop:value=move||pasted_cookie.get() on:input=move|e|pasted_cookie.set(event_target_value(&e)) />
        </label>
    }.into_any(),_=>().into_any()}}
    }
}
