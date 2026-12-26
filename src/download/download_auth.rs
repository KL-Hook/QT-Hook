use super::*;

#[component]
pub(super) fn Auth() -> impl IntoView {
    let d = expect_context::<Downloads>();
    let p = expect_context::<Prefs>();
    let settings = RwSignal::new(Value::Null);
    let browsers = RwSignal::new(Value::Null);
    let failed = RwSignal::new(false);
    let busy = RwSignal::new(false);
    spawn_local(async move {
        match call(
            "download_action",
            json!({"request":{"action":"read_options"}}),
        )
        .await
        {
            Ok(mut v) => {
                settings.try_set(v["settings"].take());
                browsers.try_set(v["browsers"].take());
            }
            Err(_) => {
                failed.try_set(true);
            }
        }
    });
    let change = move |key: &str, value: Value| settings.update(|s| s[key] = value);
    view! {<form class="dialog-fields" on:submit=move|e|{e.prevent_default();if busy.get()||settings.with(Value::is_null){return}let values=settings.get();busy.set(true);spawn_local(async move{let success=d.execute(json!({"action":"save_auth","settings":values})).await;failed.try_set(!success);busy.try_set(false);});}>
    <strong class="wide">{move||p.text("登录 Cookie","Sign-in cookies")}</strong>
    <label>{move||p.text("来源","Source")}<select disabled=move||settings.with(Value::is_null) prop:value=move||settings.with(|s|string(&s["mode"])) on:change=move|e|change("mode",json!(event_target_value(&e)))><option value="off">{move||p.text("不使用","Off")}</option><option value="browser">{move||p.text("浏览器","Browser")}</option><option value="file">{move||p.text("文件","File")}</option></select></label>
    {move||match settings.with(|s|string(&s["mode"])).as_str(){
    "browser"=>view!{
    <label>{p.text("浏览器","Browser")}<select required on:change=move|e|{change("browser",json!(event_target_value(&e)));change("profile",Value::Null);}><option value="">{p.text("请选择","Choose")}</option>{move||browsers.with(|b|list(b).iter().map(|b|{let id=string(&b["id"]);let selected=settings.with(|s|s["browser"]==id);view!{<option value=id selected=selected>{string(&b["label"])}</option>}}).collect_view())}</select></label>
    <label>{p.text("用户配置","Profile")}<select on:change=move|e|{let value=event_target_value(&e);change("profile",if value.is_empty(){Value::Null}else{json!(value)})}><option value="">{p.text("默认","Default")}</option>{move||browsers.with(|b|list(b).iter().find(|b|settings.with(|s|s["browser"]==b["id"])).map(|b|list(&b["profiles"]).iter().map(|r|{let value=string(&r["value"]);let selected=settings.with(|s|s["profile"]==value);view!{<option value=value selected=selected>{string(&r["label"])}</option>}}).collect_view()))}</select></label>
    }.into_any(),
    "file"=>view!{<label>{p.text("Cookie 文件路径","Cookie file path")}<input required prop:value=move||settings.with(|s|string(&s["cookieFile"])) on:input=move|e|change("cookieFile",json!(event_target_value(&e)))/></label>}.into_any(),_=>().into_any()}}
    {move||settings.with(|s|matches!(s["mode"].as_str(),Some("file"|"browser"))).then(||view!{<label>{p.text("缓存有效期（分钟）","Cache lifetime (minutes)")}<input required type="number" min="1" max="43200" prop:value=move||settings.with(|s|s["cookieTtlMinutes"].to_string()) on:input=move|e|change("cookieTtlMinutes",json!(event_target_value(&e).parse::<u32>().unwrap_or(10080)))/></label>})}
    <div class="wide settings-submit"><button class="primary" disabled=move||busy.get()||settings.with(Value::is_null)>{move||p.text("保存 Cookie 设置","Save cookie settings")}</button></div>
    {move||failed.get().then(||view!{<p role="alert">{p.text("无法读取或保存 Cookie 设置","Could not read or save cookie settings")}</p>})}
    </form>}
}
