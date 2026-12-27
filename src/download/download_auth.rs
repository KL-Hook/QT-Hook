use super::*;

#[component]
pub(super) fn Auth(settings: RwSignal<Value>, browsers: RwSignal<Value>) -> impl IntoView {
    let p = expect_context::<Prefs>();
    let change = move |key: &str, value: Value| settings.update(|s| s[key] = value);
    view! {
    <label>{move||p.text("Cookie 来源","Cookie source")}<select disabled=move||settings.with(Value::is_null) prop:value=move||settings.with(|s|string(&s["mode"])) on:change=move|e|change("mode",json!(event_target_value(&e)))><option value="off">{move||p.text("不使用","Off")}</option><option value="browser">{move||p.text("从浏览器读取","Read from browser")}</option><option value="file">{move||p.text("从文件读取","Read from file")}</option></select></label>
    {move||settings.with(|s|matches!(s["mode"].as_str(),Some("file"|"browser"))).then(||view!{<label>{p.text("Cookie 保存时间（分钟）","Cookie lifetime (minutes)")}<input required type="number" min="1" max="43200" prop:value=move||settings.with(|s|s["cookieTtlMinutes"].to_string()) on:input=move|e|change("cookieTtlMinutes",json!(event_target_value(&e).parse::<u32>().unwrap_or(10080))) /></label>})}
    {move||match settings.with(|s|string(&s["mode"])).as_str(){
    "browser"=>view!{
    <label>{p.text("浏览器","Browser")}<select required on:change=move|e|{change("browser",json!(event_target_value(&e)));change("profile",Value::Null);}><option value="">{p.text("请选择","Choose")}</option>{move||browsers.with(|b|list(b).iter().map(|b|{let id=string(&b["id"]);let selected=settings.with(|s|s["browser"]==id);view!{<option value=id selected=selected>{string(&b["label"])}</option>}}).collect_view())}</select></label>
    <label>{p.text("用户配置","Profile")}<select on:change=move|e|{let value=event_target_value(&e);change("profile",if value.is_empty(){Value::Null}else{json!(value)})}><option value="">{p.text("默认","Default")}</option>{move||browsers.with(|b|list(b).iter().find(|b|settings.with(|s|s["browser"]==b["id"])).map(|b|list(&b["profiles"]).iter().map(|r|{let value=string(&r["value"]);let selected=settings.with(|s|s["profile"]==value);view!{<option value=value selected=selected>{string(&r["label"])}</option>}}).collect_view()))}</select></label>
    }.into_any(),
    "file"=>view!{<label class="wide">{p.text("Cookie 文件路径","Cookie file path")}<input required prop:value=move||settings.with(|s|string(&s["cookieFile"])) on:input=move|e|change("cookieFile",json!(event_target_value(&e))) /></label>}.into_any(),_=>().into_any()}}
    }
}
