use super::*;

#[component]
pub(super) fn LogsDialog(open: RwSignal<bool>) -> impl IntoView {
    let d = expect_context::<Downloads>();
    let p = expect_context::<Prefs>();
    let modal = NodeRef::<leptos::html::Dialog>::new();
    let body = NodeRef::<leptos::html::Div>::new();
    let selected = RwSignal::new(None::<u64>);
    let tasks = Memo::new(move |_| list(&d.get("tasks")).to_vec());

    Effect::new(move |_| {
        let is_open = open.get();
        if is_open {
            let rows = tasks.get();
            let current = selected.get();
            let valid = current.is_some_and(|id| rows.iter().any(|task| task["id"] == id));
            if !valid {
                let id = rows
                    .iter()
                    .filter(|task| task["log_count"].as_u64().is_some_and(|n| n > 0))
                    .chain(rows.iter())
                    .find_map(|task| task["id"].as_u64());
                if id != current {
                    selected.set(id);
                }
            }
        }
        if let Some(el) = modal.get() {
            if is_open && !el.open() {
                let _ = el.show_modal();
            } else if !is_open && el.open() {
                el.close();
            }
        }
    });

    let logs = LocalResource::new(move || {
        let id = selected.get();
        tasks.with(|rows| {
            rows.iter()
                .find(|task| task["id"] == id.unwrap_or_default())
                .map(|task| task["log_count"].as_u64().unwrap_or_default())
        });
        async move {
            if let Some(id) = id {
                call(
                    "download_action",
                    json!({"request":{"action":"logs","id":id}}),
                )
                .await
            } else {
                Ok(Value::Null)
            }
        }
    });

    Effect::new(move |_| {
        logs.get();
        if let Some(el) = body.get() {
            el.set_scroll_top(el.scroll_height());
        }
    });

    let current = move || {
        let id = selected.get().unwrap_or_default();
        tasks
            .with(|rows| rows.iter().find(|task| task["id"] == id).cloned())
            .unwrap_or_default()
    };
    let close = move |_| open.set(false);

    view! {
    <dialog class="log-dialog" node_ref=modal aria-labelledby="download-logs-title" on:cancel=move|e:leptos::ev::Event|{e.prevent_default();open.set(false)}>
    <header class="playlist-head">
        <div class="playlist-title">
            <strong id="download-logs-title">{move||p.text("任务日志","Task logs")}</strong>
        </div>
        <button type="button" class="icon-button" title=move||p.text("关闭","Close") aria-label=move||p.text("关闭","Close") on:click=close>
            <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M6 18 18 6"/></svg>
        </button>
    </header>
    <div class="log-toolbar">
        <label>{move||p.text("选择任务","Select task")}
            <select aria-label=move||p.text("选择任务","Select task") on:change=move|e|{
                let value = event_target_value(&e).parse::<u64>().ok();
                selected.set(value);
            }>
            {move||tasks.with(|rows| rows.iter().map(|task|{
                let id=task["id"].as_u64().unwrap_or_default();
                let title=string(&task["title"]);
                let title=if title.is_empty(){format!("#{id}")}else{title};
                view!{<option value=id selected=move||selected.get()==Some(id)>{title}</option>}
            }).collect_view())}
        </select>
        </label>
        <span class="badge" class:state-3=move||current()["status"]=="done" class:state-4=move||current()["status"]=="failed">
            {move||status_label(p, &string(&current()["status"]))}
        </span>
    </div>
    <div class="log-body" node_ref=body>
    {move||{
        if tasks.get().is_empty() {
            view!{<p class="playlist-state">{p.text("暂无下载任务。","No download tasks yet.")}</p>}.into_any()
        } else {
            match logs.get() {
                Some(Ok(value)) => {
                    let events=list(&value["events"]);
                    if events.is_empty() {
                        let count=current()["log_count"].as_u64().unwrap_or_default();
                        let text=if count==0 {
                            p.text("暂无日志输出。开始下载后，这里会显示传输、合并音视频和错误等阶段。","No log output yet. Stages such as transfer, merging, and errors appear here after a download starts.")
                        } else {
                            p.text("暂无可展示的阶段记录。","No visible stage records yet.")
                        };
                        view!{<p class="playlist-state">{text}</p>}.into_any()
                    } else {
                        view!{<ol class="log-events">{events.iter().map(|event|{
                            let kind=string(&event["kind"]);
                            let label=event_label(p,&kind);
                            view!{<li class=format!("log-event event-{kind}")><span class="log-event-dot" aria-hidden="true"></span><span>{label}</span></li>}
                        }).collect_view()}</ol>}.into_any()
                    }
                }
                Some(Err(_)) => view!{<p role="alert" class="playlist-state">{p.text("日志读取失败，请重试。","Could not read logs. Please try again.")}</p>}.into_any(),
                None => view!{<p class="playlist-state">{p.text("正在读取日志…","Loading logs…")}</p>}.into_any(),
            }
        }
    }}
    </div>
    </dialog>}
}

fn status_label(p: Prefs, status: &str) -> String {
    let label = match status {
        "running" => p.text("下载中", "Downloading"),
        "paused" => p.text("已暂停", "Paused"),
        "done" => p.text("已完成", "Completed"),
        "failed" => p.text("失败", "Failed"),
        "cancelled" => p.text("已取消", "Cancelled"),
        _ => p.text("等待中", "Waiting"),
    };
    label.to_owned()
}

fn event_label(p: Prefs, kind: &str) -> String {
    let label = match kind {
        "merge" => p.text("合并音视频", "Merging audio and video"),
        "audio" => p.text("提取音频", "Extracting audio"),
        "transfer" => p.text("传输数据", "Transferring data"),
        "warning" => p.text("工具警告", "Tool warning"),
        "error" => p.text("下载出错", "Download error"),
        "info" => p.text("工具信息", "Tool information"),
        _ => p.text("处理中", "Working"),
    };
    label.to_owned()
}
