use super::*;
use ui::Toggle;

#[component]
pub(super) fn UsageOptions(close: EventHandler<()>) -> Element {
    let Preferences {
        current, saving, ..
    } = use_context();
    let enqueue = use_context::<crate::shell::Enqueue>();
    let mut failed = use_signal(|| false);
    let worker = use_coroutine_handle::<Command>();
    let feed = use_context::<Signal<View>>();
    let mut enabled = use_signal(|| current.peek().usage_enabled);
    let mut minutes = use_signal(|| current.peek().usage_minutes);
    let original = use_signal(|| feed.peek().data.store.excluded.clone());
    let mut excluded = use_signal(|| original.peek().clone());
    let mut input = use_signal(String::new);
    let l = current.read().language;
    let tracking = l.text("启用应用使用统计", "Track app usage");
    let tracking_hint = if qt_hook_usage::SUPPORTED {
        l.text(
            "按运行时间并行累计，含后台应用。共享开启时同步汇总时长。",
            "Running apps count in parallel, including background apps. Totals sync when sharing is on.",
        )
    } else {
        l.text(
            "当前平台暂不支持应用统计",
            "App tracking is unavailable on this platform",
        )
    };
    let interval = l.text("统计间隔", "Sample interval");
    let apps = l.text("排除的应用", "Excluded apps");
    let candidate = input.read().trim().to_lowercase();
    let can_add = !candidate.is_empty()
        && !excluded
            .read()
            .iter()
            .any(|s| s.trim().to_lowercase() == candidate);

    let id = ui::modal_id();
    rsx! {
        style { {CSS} }
        dialog { id: "{id}", class: "usage-options", aria_label: l.text("统计设置与排除列表", "Tracking and exclusions"),
            onmounted: move |_| ui::show_modal(&id),
            oncancel: move |_| close.call(()),
            div { class: "uo-body",
                div { class: "uo-row",
                    {caption(tracking, tracking_hint)}
                    Toggle { label: tracking, checked: enabled(), disabled: !qt_hook_usage::SUPPORTED,
                        change: move |value| enabled.set(value) }
                }
                div { class: "uo-row",
                    {caption(interval, l.text("每隔指定时间采样一次正在运行的应用。", "Check running apps at this interval."))}
                    div { class: "uo-select",
                        select { aria_label: interval, onchange: move |e| {
                            if let Ok(n) = e.value().parse::<u8>() && Settings::USAGE_INTERVALS.contains(&n) {
                                minutes.set(n);
                            }
                        },
                            for n in Settings::USAGE_INTERVALS {
                                option { value: "{n}", selected: minutes() == n, "{n}" {l.text("分钟", " min")} }
                            }
                        }
                    }
                }
                {caption(apps, l.text("排除后停止累计并隐藏历史记录，移除排除项可再次查看。", "Excluded apps stop accumulating time. Their history is hidden until restored."))}
                form { class: "uo-add", onsubmit: move |e| {
                    e.prevent_default();
                    if can_add {
                        excluded.write().insert(input.read().trim().to_owned());
                        input.set(String::new());
                    }
                },
                    input { aria_label: l.text("应用名称或 ID", "Name or ID"), maxlength: 128,
                        placeholder: l.text("输入应用名称或标识，如 Calculator", "Enter an app name or ID, e.g. Calculator"),
                        value: input(), oninput: move |e| input.set(e.value()) }
                    button { r#type: "submit", disabled: !can_add, {l.text("添加", "Add")} }
                    button { r#type: "button", class: "uo-plain", disabled: excluded.read().is_empty(),
                        onclick: move |_| excluded.write().clear(), {l.text("清空", "Clear")} }
                }
                div { class: "uo-list", aria_label: apps, role: "group",
                    if excluded.read().is_empty() {
                        div { class: "uo-empty", {l.text("尚未排除任何应用。", "No apps excluded yet.")} }
                    }
                    for item in excluded.read().iter().cloned() {
                        div { class: "uo-item", key: "{item}",
                            span { "{item}" }
                            button { class: "uo-plain", onclick: move |_| { excluded.write().remove(&item); },
                                {l.text("移除", "Remove")} }
                        }
                    }
                }
            }
            div { class: "uo-footer",
                button { onclick: move |_| close.call(()), {l.text("取消", "Cancel")} }
                if failed() {span {role:"alert", {l.text("保存失败，请检查配置和统计目录后重试。","Save failed. Check settings and usage folders.")} }}
                button { class: "uo-save", disabled: saving(), onclick: move |_| {
                    let settings = Settings { usage_enabled:enabled(), usage_minutes:minutes(), ..current() };
                    let (done, rx) = oneshot::channel();
                    failed.set(false);
                    enqueue.call((settings, Some(commit(worker, original(), excluded(), done))));
                    spawn(async move {
                        if rx.await.unwrap_or(false) { close.call(()); } else { failed.set(true); }
                    });
                }, {l.text("保存", "Save")} }
            }
        }
    }
}

fn caption(label: &'static str, hint: &'static str) -> Element {
    rsx! {
        div { class: "uo-caption", "{label}"
            span { title: hint, aria_label: hint, role: "img",
                svg { view_box: "0 0 16 16", width: 14, height: 14, fill: "none", stroke: "currentColor",
                    stroke_width: "1.3", stroke_linecap: "round",
                    circle { cx: 8, cy: 8, r: "6.5" }
                    path { d: "M6 6a2 2 0 1 1 3 1.73Q8 8.3 8 9M8 11.2v.1" }
                }
            }
        }
    }
}

const CSS: &str = r#"
dialog.usage-options {
    --surface: light-dark(#fff, #181818);
    --field: light-dark(#f1f2f3, #282828);
    --ink: light-dark(#202020, #e5e5e5);
    width: 512px; max-width: calc(100vw - 32px); max-height: calc(100vh - 32px);
    margin: auto; padding: 0; background: var(--surface); border-radius: 20px;
    font-size: 14px; line-height: 20px;
}
.usage-options::backdrop { background: rgb(0 0 0 / 46%); }
.usage-options .uo-body { padding: 32px 24px 20px; }
.usage-options .uo-row, .usage-options .uo-item {
    display: flex; align-items: center; justify-content: space-between; gap: 12px;
}
.usage-options .uo-row { padding-bottom: 16px; border-bottom: 1px solid var(--border); }
.usage-options .uo-row + .uo-row { padding-top: 12px; margin-bottom: 16px; }
.usage-options .uo-caption { display: flex; align-items: center; gap: 7px; font-weight: 500; }
.usage-options .uo-caption span { display: flex; color: var(--muted); cursor: help; }
.usage-options button:not(.toggle) {
    background: transparent; border-radius: 999px; height: 32px; padding: 0 12px; flex: none;
}
.usage-options button.toggle { width: 32px; height: 20px; padding: 2px; flex: none; }
.usage-options button.toggle::before { width: 16px; height: 16px; background: var(--surface); }
.usage-options button.toggle[aria-checked=true]::before { transform: translateX(12px); }
.usage-options button.toggle[aria-checked=true], .usage-options button.uo-save {
    background: var(--ink); color: var(--surface); border-color: transparent;
}
.usage-options .uo-select { position: relative; flex: none; }
.usage-options .uo-select::after {
    content: ''; position: absolute; right: 18px; top: 10px; width: 6px; height: 6px;
    border: solid var(--muted); border-width: 0 1.5px 1.5px 0; transform: rotate(45deg); pointer-events: none;
}
.usage-options select, .usage-options .uo-add input {
    appearance: none; border: 0; background: var(--field); border-radius: 999px;
}
.usage-options select { min-width: 82px; height: 28px; padding: 0 32px 0 14px; }
.usage-options form.uo-add { display: flex; flex-wrap: nowrap; gap: 8px; margin: 8px 0 16px; }
.usage-options .uo-add input { flex: 1; min-width: 0; height: 36px; padding: 0 11px; }
.usage-options .uo-add input::placeholder { color: var(--muted); }
.usage-options .uo-add button { height: 36px; padding: 0 16px; }
.usage-options button.uo-plain { border-color: transparent; }
.usage-options button.uo-plain:enabled:hover { background: var(--hover); border-color: transparent; }
.usage-options button:disabled { opacity: .55; }
.usage-options .uo-list { max-height: 180px; overflow: auto; }
.usage-options .uo-empty {
    display: grid; place-items: center; min-height: 65px; color: var(--muted); font-size: 12px;
    border: 1px dashed var(--border); border-radius: 14px;
}
.usage-options .uo-item { padding: 4px 0 4px 10px; overflow-wrap: anywhere; }
.usage-options .uo-item + .uo-item { border-top: 1px solid var(--border); }
.usage-options .uo-footer {
    display: flex; justify-content: flex-end; gap: 8px; padding: 16px 24px; border-top: 1px solid var(--border);
}
"#;
