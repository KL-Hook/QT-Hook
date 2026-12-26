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
    let show_logs = RwSignal::new(false);
    let count = Memo::new(move |_| row.with(|t| t["log_count"].as_u64().unwrap_or_default()));
    let logs = LocalResource::new(move || {
        let show = show_logs.get();
        count.track();
        async move {
            if show {
                call(
                    "download_action",
                    json!({"request":{"action":"logs","id":id}}),
                )
                .await
                .unwrap_or_default()
            } else {
                Value::Null
            }
        }
    });
    let state = move || row.with(|t| string(&t["status"]));
    let percent = move || row.with(|t| t["percent"].as_u64());
    let select_label = move || {
        format!(
            "{} {}",
            p.text("选择", "Select"),
            row.with(|t| string(&t["title"]))
        )
    };
    view! {<article class="job">
    <Show when=move||selecting.get()><input type="checkbox" aria-label=select_label prop:checked=move||checked.with(|s|s.contains(&id)) on:change=move|_|checked.update(|s|{if !s.remove(&id){s.insert(id);}})/></Show>
    <div class="thumb" aria-hidden="true"><svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor"><path d="M4 5h16v14H4z M10 9l5 3-5 3z"/></svg>{move||cover.get().flatten().filter(|v|v.starts_with("data:image/")).map(|src|view!{<img src=src alt=""/>})}</div>
    <div class="job-info">
    <div class="job-title" title=move||row.with(|t|string(&t["title"]))>{move||row.with(|t|string(&t["title"]))}</div>
    <div class="job-meta"><b>{move||row.with(|t|string(&t["format"]))}</b><span class="badge" class:state-3=move||state()=="done" class:state-4=move||state()=="failed">{move||match state().as_str(){"running"=>p.text("下载中","Downloading"),"paused"=>p.text("已暂停","Paused"),"done"=>p.text("已完成","Completed"),"failed"=>p.text("失败","Failed"),"cancelled"=>p.text("已取消","Cancelled"),_=>p.text("等待中","Waiting")}}</span>
    {move||row.with(|t|t["resolution"][1].as_u64().map(|h|view!{<span>{format!("{h}p")}</span>}))}
    {move||row.with(|t|t["duration"].as_f64().filter(|s|*s>0.).map(|s|{let s=s as u64;view!{<span>{format!("{}:{:02}",s/60,s%60)}</span>}}))}
    {move||row.with(|t|{let formats=list(&t["formats"]);let heights=list(&t["heights"]);let choice=string(&t["choice"]);(t["editable"]==true&&(!formats.is_empty()||!heights.is_empty())).then(||view!{<span class="job-quality-field"><select class="job-quality" aria-label=p.text("指定画质","Select quality") on:change=move|e|d.send(json!({"action":"quality","id":id,"value":event_target_value(&e)}))>
    <option value="auto" selected=choice=="auto">{let auto=p.text("自动","Auto");let picked=&t["automatic"];if let Some(h)=picked["height"].as_u64(){format!("{auto} · {h}p · {}",string(&picked["label"]))}else if let Some(h)=heights.iter().filter_map(Value::as_u64).filter(|h|t["quality"].as_u64().is_none_or(|limit|*h<=limit)).max(){format!("{auto} · {h}p")}else{auto.to_owned()}}</option>
    {if formats.is_empty(){heights.iter().filter_map(Value::as_u64).map(|h|{let value=format!("{h}p");let selected=choice==value;let label=value.clone();view!{<option value=value selected=selected>{label}</option>}}).collect_view()}else{formats.iter().map(|f|{let value=format!("id:{}",string(&f["id"]));view!{<option value=value.clone() selected=choice==value>{format!("{}p · {}",f["height"],string(&f["label"]))}</option>}}).collect_view()}}
    </select></span>})})}
    </div>
    {move||row.with(|t|{let hint=match (t["preview"].as_str(),t["error"].as_str(),t["fallback"]==true){(_,Some("Auth"),_)|(Some("NeedsAuth"),_,_)=>p.text("需要登录 Cookie","Sign-in cookies required"),(_,Some("Launcher"),_)=>p.text("请检查 yt-dlp 和 FFmpeg","Check yt-dlp and FFmpeg"),(_,Some("Folder"),_)=>p.text("下载目录不可用","Download folder unavailable"),(_,Some(_),_)=>p.text("下载失败，可重试","Download failed; you can retry"),(_,_,true)=>p.text("已回退到可用画质","Fell back to an available format"),(Some("Probing"),_,_)=>p.text("正在读取视频信息…","Reading video information…"),_=>""};(!hint.is_empty()).then(||view!{<small class="job-hint">{hint}</small>})})}
    {move||(state()=="running"||percent().is_some()&&matches!(state().as_str(),"waiting"|"paused")).then(||view!{<div class="job-progress"><progress max="100" value=percent() aria-label=p.text("下载进度","Download progress")></progress><span>{percent().map(|n|format!("{n}%"))}</span><span class="job-speed">{row.with(|t|t["speed"].as_f64().map(|n|format!("{:.1} MiB/s",n/1_048_576.)))}</span></div>})}
    <Show when=move||show_logs.get()><ul class="job-hint">{move||logs.get().map(|v|list(&v).iter().rev().map(|e|view!{<li>{match e.as_str(){Some("merge")=>p.text("合并音视频","Merging audio and video"),Some("audio")=>p.text("提取音频","Extracting audio"),Some("error")=>p.text("下载出错","Download error"),Some("warning")=>p.text("工具警告","Tool warning"),_=>p.text("传输数据","Transferring data")}}</li>}).collect_view())}</ul></Show>
    </div>
    <Show when=move||!selecting.get()><div class="job-controls">
    {move||{let items=match state().as_str(){"waiting"|"running"=>vec![("pause","暂停","Pause","M9 5v14m6-14v14"),("cancel","取消","Cancel","M6 6l12 12M18 6 6 18")],"paused"=>vec![("resume","恢复","Resume","m8 5 12 7-12 7z"),("cancel","取消","Cancel","M6 6l12 12M18 6 6 18")],"failed"=>vec![("retry","重试","Retry","M4 11a8 8 0 1 1 2 6M4 5v6h6"),("remove","移除","Remove","M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13m-8 4v5m4-5v5")],_=>vec![("remove","移除","Remove","M4 7h16M9 7V4h6v3M6 7l1 13h10l1-13m-8 4v5m4-5v5")]};items.into_iter().map(|(op,z,en,path)|view!{<button type="button" title=move||p.text(z,en) aria-label=move||p.text(z,en) on:click=move|_|d.operate(vec![id],op)><ActionIcon path=path/></button>}).collect_view()}}
    {move||(state()=="done").then(||view!{<button type="button" title=move||p.text("打开目录","Open folder") aria-label=move||p.text("打开目录","Open folder") on:click=move|_|d.send(json!({"action":"open","id":id}))><ActionIcon path="M3 18V6h6l2 2h10v3M3 18l3-7h16l-3 7z"/></button>})}
    {move||(row.with(|t|matches!(t["preview"].as_str(),Some("Failed"|"NeedsAuth")))&&!matches!(state().as_str(),"done"|"cancelled")).then(||view!{<button type="button" title=move||p.text("重试预览","Retry preview") aria-label=move||p.text("重试预览","Retry preview") on:click=move|_|d.operate(vec![id],"probe")><ActionIcon path="M3 12s3-6 9-6 9 6 9 6-3 6-9 6-9-6-9-6zm12 0a3 3 0 1 1-6 0 3 3 0 0 1 6 0z"/></button>})}
    <button type="button" title=move||p.text("日志","Logs") aria-label=move||p.text("日志","Logs") disabled=move||count.get()==0 aria-expanded=move||show_logs.get().to_string() on:click=move|_|show_logs.update(|v| *v = !*v)><ActionIcon path="M6 3h8l4 4v14H6zM14 3v5h4M9 12h6m-6 4h6"/></button>
    </div></Show>
    </article>}
}

#[component]
fn ActionIcon(path: &'static str) -> impl IntoView {
    view! {<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.7" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d=path/></svg>}
}
