use super::*;

#[component]
pub(super) fn Card(
    id: u64,
    selecting: RwSignal<bool>,
    checked: RwSignal<BTreeSet<u64>>,
) -> impl IntoView {
    let p = expect_context::<Prefs>();
    let d = expect_context::<Downloads>();
    let row = Memo::new(move |_| {
        list(&d.get("tasks"))
            .iter()
            .find(|t| t["id"] == id)
            .cloned()
            .unwrap_or_default()
    });
    let available =
        Memo::new(move |_| row.with(|t| t["thumbnail"] == true || t["preview"] != "Probing"));
    let cover = LocalResource::new(move || {
        let available = available.get();
        async move {
            if available {
                call("download_cover", json!({"id":id}))
                    .await
                    .ok()
                    .and_then(|v| v.as_str().map(str::to_owned))
            } else {
                None
            }
        }
    });
    let title = Memo::new(move |_| row.with(|t| string(&t["title"])));
    let state = Memo::new(move |_| row.with(|t| string(&t["status"])));
    let percent = move || row.with(|t| t["percent"].as_u64());
    let duration = Memo::new(move |_| {
        row.with(|t| {
            t["duration"].as_f64().filter(|s| *s > 0.).map(|s| {
                let s = s as u64;
                if s >= 3600 {
                    format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
                } else {
                    format!("{}:{:02}", s / 60, s % 60)
                }
            })
        })
    });
    let created = Memo::new(move |_| {
        row.with(|t| {
            t["created"].as_i64().filter(|s| *s > 0).map(|s| {
                let date = js_sys::Date::new(&JsValue::from_f64(s as f64 * 1000.));
                format!(
                    "{:04}-{:02}-{:02} {:02}:{:02}",
                    date.get_full_year(),
                    date.get_month() + 1,
                    date.get_date(),
                    date.get_hours(),
                    date.get_minutes()
                )
            })
        })
    });
    let title_hint = move || match created.get() {
        Some(time) => format!("{}\n{} {time}", title.get(), p.text("添加于", "Added")),
        None => title.get(),
    };
    let select_label = move || format!("{} {}", p.text("选择", "Select"), title.get());
    view! {<article class="job" class:job-selecting=move||selecting.get() class:job-selected=move||selecting.get()&&checked.with(|s|s.contains(&id))>
    <Show when=move||selecting.get()><input class="job-check" type="checkbox" aria-label=select_label prop:checked=move||checked.with(|s|s.contains(&id)) on:change=move|_|checked.update(|s|{if !s.remove(&id){s.insert(id);}})/></Show>
    <div class="thumb" aria-hidden="true"><svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor"><path d="M4 5h16v14H4z M10 9l5 3-5 3z"/></svg>{move||cover.get().flatten().filter(|v|v.starts_with("data:image/")).map(|src|view!{<img src=src alt=""/>})}</div>
    <div class="job-info">
    <div class="job-title" title=title_hint>{move||title.get()}</div>
    <div class="job-meta"><b class="job-format">{move||row.with(|t|string(&t["format"]).to_uppercase())}</b>
    {move||row.with(|t|{let formats=list(&t["formats"]);let heights=list(&t["heights"]);let choice=string(&t["choice"]);if t["editable"]==true&&(!formats.is_empty()||!heights.is_empty()) {view!{<span class="job-quality-field"><select class="job-quality" aria-label=p.text("指定画质","Select quality") on:change=move|e|d.send(json!({"action":"quality","id":id,"value":event_target_value(&e)}))>
    <option value="auto" selected=choice=="auto">{let picked=&t["automatic"];if let Some(label)=picked["label"].as_str().filter(|label|!label.is_empty()){label.to_owned()}else if let Some(h)=heights.iter().filter_map(Value::as_u64).filter(|h|t["quality"].as_u64().is_none_or(|limit|*h<=limit)).max(){format!("{h}P")}else{p.text("自动","Auto").to_owned()}}</option>
    {if formats.is_empty(){heights.iter().filter_map(Value::as_u64).map(|h|{let value=format!("{h}p");let selected=choice==value;view!{<option value=value selected=selected>{format!("{h}P")}</option>}}).collect_view()}else{formats.iter().map(|f|{let value=format!("id:{}",string(&f["id"]));let label=string(&f["label"]);view!{<option value=value.clone() selected=choice==value>{label}</option>}}).collect_view()}}
    </select></span>}.into_any()}else{t["resolution"][1].as_u64().map(|h|view!{<span class="job-quality-static">{format!("{h}P")}</span>}).into_any()}})}
    {move||duration.get().map(|value|view!{<span class="job-duration" title=move||p.text("媒体时长","Media duration")>{value}</span>})}
    </div>
    {move||row.with(|t|{let hint=match (t["preview"].as_str(),t["error"].as_str(),t["cookie_issue"].as_str(),t["fallback"]==true){(_,_,Some("Decrypt"),_)=>p.text("无法解密浏览器 Cookie。请在下载设置中导入或粘贴 Netscape cookies.txt。","Could not decrypt browser cookies. Import or paste Netscape cookies.txt in Download settings."),(_,_,Some("Locked"),_)=>p.text("无法读取浏览器 Cookie 数据库。请完全退出浏览器后重试，或在下载设置中导入或粘贴 Netscape cookies.txt。","Could not read the browser cookie database. Quit the browser completely and retry, or import or paste Netscape cookies.txt in Download settings."),(_,_,Some("MissingProfile"),_)=>p.text("未找到所选浏览器配置。请在下载设置中重新检测并选择配置。","The selected browser profile was not found. Detect browsers again and choose a profile in Download settings."),(_,_,Some("Failed"),_)=>p.text("已找到浏览器配置，但未能读取 Cookie。请在下载设置中导入或粘贴 Netscape cookies.txt。","The browser profile was found, but its cookies could not be read. Import or paste Netscape cookies.txt in Download settings."),(_,_,Some("NotLoggedIn"),_)=>p.text("未获取到 B 站登录 Cookie，请重新登录或粘贴 Cookie","No signed-in Bilibili cookie; sign in again or paste cookies"),(_,_,Some("PreviewOnly"),_)=>p.text("当前仅能试看，登录 Cookie 可能无效或权限不足","Preview only; cookies may be invalid or access is restricted"),(_,_,Some("Restricted"),_)=>p.text("当前 Cookie 已登录，但该视频需要更高播放权限","Signed in, but this video requires higher playback access"),(_,_,Some("LoginUnknown"),_)=>p.text("无法确认 B 站登录状态，请检查 Cookie 和网络","Could not verify Bilibili sign-in; check cookies and network"),(_,Some("Auth"),_,_)|(Some("NeedsAuth"),_,_,_)=>p.text("需要登录 Cookie","Sign-in cookies required"),(_,Some("Launcher"),_,_)=>p.text("请检查 yt-dlp 和 FFmpeg","Check yt-dlp and FFmpeg"),(_,Some("Folder"),_,_)=>p.text("下载目录不可用","Download folder unavailable"),(_,Some(_),_,_)=>p.text("下载失败，可重试","Download failed; you can retry"),(_,_,_,true)=>p.text("已回退到可用画质","Fell back to an available format"),(_,_,_,_) if t["max_height"].as_u64().is_some_and(|height| height<=480)=>p.text("当前最高可用清晰度为 480P，可能受到登录状态或视频权限限制","The highest available quality is 480p; sign-in status or video access may limit it"),(Some("Probing"),_,_,_)=>p.text("正在读取视频信息…","Reading video information…"),_=>""};(!hint.is_empty()).then(||view!{<small class="job-hint">{hint}</small>})})}
    {move || {
        let status = state.get();
        if !matches!(status.as_str(), "running" | "waiting" | "paused" | "stopping") {
            return None;
        }
        let n = percent()?;
        let speed = (status == "running").then(|| row.with(|t| t["speed"].as_f64())).flatten();
        Some(view! {
            <div class="job-progress">
                <progress max="100" value=n aria-label=p.text("下载进度", "Download progress")></progress>
                <span>{format!("{n}%")}</span>
                {speed.map(|n| view! { <span class="job-speed">{format!("{:.1} MiB/s", n / 1_048_576.)}</span> })}
            </div>
        })
    }}
    </div>
    <div class="job-side">
    <span class="job-status" class:state-running=move||state.get()=="running" class:state-3=move||state.get()=="done" class:state-4=move||state.get()=="failed">{move||match state.get().as_str(){"running"=>p.text("下载中","Downloading"),"stopping"=>p.text("停止中","Stopping"),"paused"=>p.text("已暂停","Paused"),"done"=>p.text("已完成","Completed"),"failed"=>p.text("失败","Failed"),"cancelled"=>p.text("已取消","Cancelled"),_=>p.text("等待中","Waiting")}}</span>
    <Show when=move||!selecting.get()><div class="job-controls">
    {move || {
        const REMOVE: (&str, &str, &str, &str) = (
            "remove", "删除任务", "Remove task", "M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13m-8 4v5m4-5v5",
        );
        let actions = match state.get().as_str() {
            "running" => vec![("pause", "暂停", "Pause", "M9 5v14m6-14v14")],
            "paused" | "stopping" => vec![("resume", "继续", "Resume", "m8 5 12 7-12 7z"), REMOVE],
            "done" => vec![("open", "打开目录", "Open folder", "M3 18V6h6l2 2h10v3M3 18l3-7h16l-3 7z"), REMOVE],
            "failed" => vec![("retry", "重试", "Retry", "M4 11a8 8 0 1 1 2 6M4 5v6h6"), REMOVE],
            _ => vec![REMOVE],
        };
        actions.into_iter().map(|(op, zh, en, path)| view! {
            <button type="button" class:remove-task=op=="remove"
                title=move || p.text(zh, en) aria-label=move || p.text(zh, en)
                on:click=move |_| {
                    if op == "open" {
                        d.send(json!({"action":"open","id":id}));
                    } else {
                        d.operate(vec![id], op);
                    }
                }>
                <ActionIcon path=path />
            </button>
        }).collect_view()
    }}
    </div></Show>
    </div>
    </article>}
}

#[component]
pub(super) fn ActionIcon(path: &'static str) -> impl IntoView {
    view! {<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d=path/></svg>}
}
