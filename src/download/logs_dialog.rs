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
                    .filter(|task| {
                        ["log_count", "diagnostic_revision"]
                            .iter()
                            .any(|&key| task[key].as_u64().is_some_and(|n| n > 0))
                    })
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

    let log_key = Memo::new(move |_| {
        let id = selected.get()?;
        tasks.with(|rows| {
            rows.iter().find(|task| task["id"] == id).map(|task| {
                (
                    id,
                    task["log_count"].as_u64().unwrap_or_default(),
                    task["diagnostic_revision"].as_u64().unwrap_or_default(),
                )
            })
        })
    });
    let logs = LocalResource::new(move || {
        let key = if open.get() { log_key.get() } else { None };
        async move {
            if let Some((id, _, _)) = key {
                let result = call(
                    "download_action",
                    json!({"request":{"action":"logs","id":id}}),
                )
                .await;
                Some((id, result))
            } else {
                None
            }
        }
    });

    Effect::new(move |_| {
        selected.track();
        if let Some(el) = body.get() {
            el.set_scroll_top(0);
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
            let selected_id = selected.get();
            match logs.get().flatten().filter(|(id, _)| Some(*id) == selected_id) {
                Some((_, Ok(value))) => {
                    let events=list(&value["events"]);
                    let stages = if events.is_empty() {
                        let count=current()["log_count"].as_u64().unwrap_or_default();
                        let text=if count==0 {
                            p.text("暂无下载阶段记录。开始下载后，这里会显示传输、合并音视频和错误等阶段。","No download stages yet. Stages such as transfer, merging, and errors appear here after a download starts.")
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
                    };
                    view! {
                        <section class="log-section" aria-labelledby="preview-diagnostics-title">
                            <h3 id="preview-diagnostics-title">{p.text("预览诊断", "Preview diagnostics")}</h3>
                            {preview_diagnostics(p, &value)}
                        </section>
                        <section class="log-section" aria-labelledby="download-events-title">
                            <h3 id="download-events-title">{p.text("下载阶段", "Download stages")}</h3>
                            {stages}
                        </section>
                    }.into_any()
                }
                Some((_, Err(_))) => view!{<p role="alert" class="playlist-state">{p.text("日志读取失败，请重试。","Could not read logs. Please try again.")}</p>}.into_any(),
                None => view!{<p class="playlist-state">{p.text("正在读取日志…","Loading logs…")}</p>}.into_any(),
            }
        }
    }}
    </div>
    </dialog>}
}

fn preview_diagnostics(p: Prefs, value: &Value) -> impl IntoView + use<> {
    let records = list(&value["diagnostics"])
        .iter()
        .filter_map(|event| diagnostic_record(p, event))
        .collect::<Vec<_>>();
    let count = records.len();
    if count == 0 {
        return view! {
            <p class="playlist-state">{p.text("暂无预览诊断记录。", "No preview diagnostics yet.")}</p>
        }.into_any();
    }

    // Only the formatted diagnostic fields enter the share box, never the task row or raw response.
    let share = records
        .iter()
        .map(|(summary, fields)| {
            if fields.is_empty() {
                summary.clone()
            } else {
                format!("{summary} — {fields}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    let count_line = value["diagnostics_limit"].as_u64().map(|limit| {
        format!(
            "{}: {count} / {limit}",
            p.text("记录数 / 上限", "Records / limit")
        )
    });
    view! {
        {count_line.map(|line| view! { <p class="log-diagnostic-count">{line}</p> })}
        <details class="log-share">
            <summary>{p.text("可分享的脱敏日志", "Shareable redacted log")}</summary>
            <textarea readonly rows="5" aria-label=p.text("选择并复制脱敏日志", "Select and copy the redacted log") prop:value=share></textarea>
        </details>
        <ol class="log-events">
            {records.into_iter().map(|(summary, fields)| view! {
                <li class="log-event">
                    <span class="log-event-dot" aria-hidden="true"></span>
                    <div>
                        <strong>{summary}</strong>
                        {(!fields.is_empty()).then(|| view! { <p class="log-diagnostic-fields">{fields}</p> })}
                    </div>
                </li>
            }).collect_view()}
        </ol>
    }.into_any()
}

fn diagnostic_record(p: Prefs, event: &Value) -> Option<(String, String)> {
    let kind = event["kind"].as_str()?;
    let title = match kind {
        "preview_started" => p.text("开始预览探测", "Preview started"),
        "preview_finished" => p.text("预览探测结束", "Preview finished"),
        "preview_cancelled" => p.text("预览探测已取消", "Preview cancelled"),
        _ => return None,
    };
    let mut summary = title.to_owned();
    if let Some(at) = event["at"].as_str().filter(|at| {
        (20..=40).contains(&at.len())
            && at.bytes().all(|b| {
                b.is_ascii_digit() || matches!(b, b'-' | b'+' | b':' | b'.' | b'T' | b'Z' | b' ')
            })
    }) {
        summary = format!("{at} · {summary}");
    }
    if let Some(attempt) = event["attempt"].as_u64() {
        summary.push_str(&format!(" · {} #{attempt}", p.text("尝试", "Attempt")));
    }

    let choice = |key: &str, choices: &[(&str, &'static str, &'static str)]| {
        let value = event[key].as_str()?;
        choices
            .iter()
            .find_map(|&(code, zh, en)| (value == code).then(|| p.text(zh, en)))
    };
    let code = |key: &str, allowed: &[&str]| {
        event[key]
            .as_str()
            .filter(|value| allowed.contains(value))
            .map(str::to_owned)
    };
    let number = |key: &str, suffix: &str| event[key].as_u64().map(|n| format!("{n}{suffix}"));
    let finished = kind == "preview_finished";
    let fields = if kind == "preview_started" {
        vec![
            (
                p.text("触发原因", "Trigger"),
                choice(
                    "trigger",
                    &[
                        ("added", "添加任务", "Task added"),
                        ("auth_changed", "认证设置变更", "Authentication changed"),
                        ("download_retry", "重试下载", "Download retry"),
                        ("manual_probe", "手动探测", "Manual probe"),
                    ],
                )
                .map(str::to_owned),
            ),
            (
                p.text("认证模式", "Authentication mode"),
                choice(
                    "auth_mode",
                    &[
                        ("off", "关闭", "Off"),
                        ("browser", "浏览器", "Browser"),
                        ("file", "文件", "File"),
                    ],
                )
                .map(str::to_owned),
            ),
            (
                p.text("浏览器", "Browser"),
                code(
                    "browser",
                    &[
                        "brave", "chrome", "chromium", "edge", "firefox", "opera", "safari",
                        "vivaldi", "whale",
                    ],
                ),
            ),
            (
                p.text("强制刷新 Cookie", "Force Cookie refresh"),
                event["force_cookie_refresh"].as_bool().map(|refresh| {
                    if refresh {
                        p.text("是", "Yes")
                    } else {
                        p.text("否", "No")
                    }
                    .to_owned()
                }),
            ),
        ]
    } else if finished {
        vec![
            (
                p.text("来源", "Source"),
                choice(
                    "source",
                    &[
                        ("cache", "缓存", "Cache"),
                        ("shared", "共享探测", "Shared probe"),
                        ("live", "实时探测", "Live probe"),
                        ("queue", "队列", "Queue"),
                    ],
                )
                .map(str::to_owned),
            ),
            (p.text("耗时", "Elapsed"), number("elapsed_ms", " ms")),
            (
                p.text("结果", "Outcome"),
                choice(
                    "outcome",
                    &[
                        ("ready", "就绪", "Ready"),
                        ("limited", "受限", "Limited"),
                        ("no_formats", "无可用格式", "No formats"),
                        ("failed", "失败", "Failed"),
                    ],
                )
                .map(str::to_owned),
            ),
            (
                p.text("Cookie 状态", "Cookie status"),
                cookie_status(p, event, "cookie_issue"),
            ),
            (
                p.text("原生探测 Cookie 状态", "Native probe Cookie status"),
                (event["native_cookie_issue"] != event["cookie_issue"])
                    .then(|| cookie_status(p, event, "native_cookie_issue"))
                    .flatten(),
            ),
            (
                p.text("错误码", "Error code"),
                code(
                    "error",
                    &["Link", "Folder", "Launcher", "Transfer", "Queue", "Auth"],
                ),
            ),
            (
                p.text("格式数量", "Format count"),
                number("format_count", ""),
            ),
            (p.text("最高画质", "Max quality"), number("max_height", "p")),
            (
                p.text("原生探测结果码", "Native outcome code"),
                code("native_outcome", &["no_result", "limited", "ready"]),
            ),
            (
                p.text("回退探测结果码", "Fallback outcome code"),
                code(
                    "fallback_outcome",
                    &[
                        "no_formats",
                        "ready",
                        "anonymous",
                        "auth_error",
                        "tool_error",
                        "failed",
                    ],
                ),
            ),
        ]
    } else {
        Vec::new()
    };
    let details = fields
        .into_iter()
        .filter_map(|(label, value)| value.map(|value| format!("{label}: {value}")))
        .collect::<Vec<_>>()
        .join(" · ");
    Some((summary, details))
}

fn cookie_status(p: Prefs, event: &Value, key: &str) -> Option<String> {
    let code = event[key].as_str()?;
    let label = match code {
        "Decrypt" => p.text(
            "浏览器 Cookie 无法解密，请改用「粘贴 Cookie」",
            "Browser Cookie could not be decrypted; switch to Paste cookie",
        ),
        "Locked" => p.text(
            "Cookie 数据库无法复制，请完全退出浏览器后重试",
            "Cookie database could not be copied; quit the browser completely and retry",
        ),
        "MissingProfile" => p.text("找不到 Cookie 数据库", "Cookie database not found"),
        "Failed" => p.text("Cookie 读取失败", "Could not read Cookie"),
        "NotLoggedIn" => p.text("未登录或登录已过期", "Not signed in or session expired"),
        "PreviewOnly" => p.text("仅有试看", "Preview only"),
        "Restricted" => p.text("播放权限受限", "Playback restricted"),
        "LoginUnknown" => p.text("未能确认登录状态", "Could not verify sign-in status"),
        _ => return None,
    };
    Some(format!("{label} ({code})"))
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
