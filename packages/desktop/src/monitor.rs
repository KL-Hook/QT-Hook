use super::{Preferences, dashboard};
use dioxus::prelude::*;
use qt_hook_core::Settings;
use qt_hook_monitor::{History, Metrics, Sampler};
use std::time::Duration;
use ui::Toggle;

const GIB: f64 = 1073741824.0;

#[derive(Default)]
pub(super) struct Feed {
    pub(super) latest: Option<(i64, Metrics)>,
    history: History,
    failed: bool,
    waiting: bool,
}

impl Feed {
    #[cfg(all(debug_assertions, unix))]
    pub(super) fn samples(
        &self,
        window_ms: u64,
        after_ms: u64,
        now_ms: i64,
    ) -> (bool, Vec<serde_json::Value>) {
        const HISTORY_WINDOW_MS: u64 = 30 * 60 * 1000;
        let window = window_ms.min(HISTORY_WINDOW_MS);
        let cutoff = now_ms.saturating_sub(window as i64);
        let entries: Vec<_> = self.history.samples_since(cutoff).collect();
        let reset = after_ms == 0 || !entries.iter().any(|(time, _)| *time == after_ms as i64);
        let samples = entries
            .into_iter()
            .filter(|(time, _)| reset || *time > after_ms as i64)
            .map(|(time, metrics)| qt_hook_dashboard::payload::sample(&metrics, time))
            .collect();
        (reset, samples)
    }
}

pub(super) fn use_monitor(interval: Option<u8>) {
    let mut feed = use_context_provider(|| Signal::new(Feed::default()));
    use_resource(use_reactive((&interval,), move |(interval,)| async move {
        // 暂停和预热时保留画面，但不向看板提供旧帧。
        {
            let mut state = feed.write();
            state.latest = None;
            state.failed = false;
            state.waiting = interval.is_some();
        }
        let Some(seconds) = interval else { return };
        let period = Duration::from_secs(seconds.into());
        let mut sampler = None;
        loop {
            let result = tokio::task::spawn_blocking(move || {
                let mut source = sampler.or_else(|| Sampler::new().ok())?;
                let point = source.sample();
                Some((source, point))
            })
            .await;
            match result {
                Ok(Some((source, point))) => {
                    sampler = Some(source);
                    let mut state = feed.write();
                    state.failed = false;
                    if let Some((at, metrics)) = point {
                        let ms = chrono::Utc::now().timestamp_millis();
                        state.latest = Some((ms, metrics));
                        state.history.push(at, metrics, ms, period);
                        state.waiting = false;
                    }
                }
                _ => {
                    sampler = None;
                    let mut state = feed.write();
                    state.latest = None;
                    state.failed = true;
                    state.waiting = true;
                }
            }
            tokio::time::sleep(period).await;
        }
    }));
}

#[path = "monitor_chart.rs"]
mod chart;
use chart::{Series, make_series, rate_pair, rate_parts};

fn rate_tick(value: f64) -> String {
    if value <= 0.0 {
        "0".into()
    } else {
        chart::rate_text(value)
    }
}

fn mem_tick(value: f64) -> String {
    if value >= 10.0 {
        format!("{value:.0}")
    } else if value >= 1.0 {
        format!("{value:.1}")
    } else {
        format!("{value:.2}")
    }
}

fn ticks(max: f64, format: impl Fn(f64) -> String) -> Vec<String> {
    [1.0, 0.75, 0.5, 0.25, 0.0]
        .into_iter()
        .map(|fraction| format(max * fraction))
        .collect()
}

struct Card {
    title: &'static str,
    icon: &'static str,
    value: String,
    unit: &'static str,
    detail: Option<String>,
    ticks: Vec<String>,
    time: String,
    series: Vec<Series>,
}

#[component]
fn Hint(title: &'static str) -> Element {
    rsx! {
        span {class:"hint",role:"img","aria-label":title,title:title,
            svg {view_box:"0 0 24 24",
                circle {cx:"12",cy:"12",r:"10"}
                path {d:"M9.09 9a3 3 0 0 1 5.83 1c0 2-3 3-3 3"}
                path {d:"M12 17h.01"}
            }
        }
    }
}

// 设置草稿和看板状态不参与图表计算。
#[component]
fn MonitorCharts(minutes: u64, l: qt_hook_core::Language) -> Element {
    let feed = use_context::<Signal<Feed>>();
    let state = feed.read();
    let span = Duration::from_secs(minutes * 60);
    let span_secs = span.as_secs_f64().max(1.0);
    let entries: Vec<(f64, Option<Metrics>)> = state
        .history
        .recent(span)
        .map(|(age, metrics)| (age.as_secs_f64(), metrics))
        .collect();
    let xs: Vec<f64> = entries
        .iter()
        .map(|(age, _)| 600.0 * (1.0 - (age / span_secs).clamp(0.0, 1.0)))
        .collect();
    let last = entries.last().and_then(|(_, metrics)| *metrics);
    let time = state
        .history
        .latest_ms()
        .and_then(chrono::DateTime::from_timestamp_millis)
        .map(|dt| dt.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_else(|| "--:--".into());

    let cpu_values: Vec<Option<f64>> = entries
        .iter()
        .map(|(_, m)| m.map(|m| m.cpu).filter(|v| v.is_finite()))
        .collect();
    let cpu = cpu_values.last().copied().flatten();
    let cpu_series = make_series("CPU", "var(--accent)", cpu_values, &xs, 100.0, cpu, false);

    let mem_values: Vec<Option<f64>> = entries
        .iter()
        .map(|(_, m)| {
            m.filter(|m| m.memory.1 > 0)
                .map(|m| m.memory.0 as f64 / GIB)
        })
        .collect();
    let mem_total = last.map(|m| m.memory.1 as f64 / GIB).unwrap_or(0.0);
    let mem_max = if mem_total > 0.0 {
        mem_total
    } else {
        mem_values
            .iter()
            .flatten()
            .fold(1.0f64, |max, value| max.max(*value))
    };
    let mem_used = mem_values.last().copied().flatten();
    let mem_series = make_series(
        "Memory",
        "var(--accent)",
        mem_values,
        &xs,
        mem_max,
        mem_used,
        false,
    );

    let (disk_max, disk_total, disk_series) = rate_pair(
        &entries,
        &xs,
        |m| m.io,
        [l.text("读取", "Read"), l.text("写入", "Write")],
    );
    let disk_detail = last
        .map(|m| m.disk)
        .filter(|(_, total)| *total > 0)
        .map(|(used, total)| {
            format!(
                "{:.1}% / {:.0} GiB",
                used as f64 * 100.0 / total as f64,
                total as f64 / GIB
            )
        });

    let (net_max, net_total, net_series) = rate_pair(
        &entries,
        &xs,
        |m| m.network,
        [l.text("下载", "Download"), l.text("上传", "Upload")],
    );

    let cpu_value = cpu
        .map(|value| format!("{value:.2}"))
        .unwrap_or_else(|| "—".into());
    let mem_value = mem_used
        .map(|value| format!("{value:.2}"))
        .unwrap_or_else(|| "—".into());
    let (disk_number, disk_unit) = rate_parts(disk_total);
    let (net_number, net_unit) = rate_parts(net_total);
    let cards = [
        Card {
            title: l.text("CPU 使用率", "CPU usage"),
            icon: "M9 2v3M15 2v3M9 19v3M15 19v3M2 9h3M2 15h3M19 9h3M19 15h3M6 6h12v12H6zM9 9h6v6H9z",
            value: cpu_value,
            unit: "%",
            detail: None,
            ticks: ticks(100.0, |value| format!("{value:.0}")),
            time: time.clone(),
            series: vec![cpu_series],
        },
        Card {
            title: l.text("内存使用量", "Memory usage"),
            icon: "M3 7h18v10H3zM7 11v2M11 11v2M15 11v2M5 17v3M9 17v3M15 17v3M19 17v3",
            value: mem_value,
            unit: "GiB",
            detail: (mem_total > 0.0).then(|| format!("/ {mem_total:.1} GiB")),
            ticks: ticks(mem_max, mem_tick),
            time: time.clone(),
            series: vec![mem_series],
        },
        Card {
            title: l.text("磁盘读写速率", "Disk I/O rate"),
            icon: "M4 5h16v14H4zM4 15h16M8 12h.1M8 18h.1",
            value: disk_number,
            unit: disk_unit,
            detail: disk_detail,
            ticks: ticks(disk_max, rate_tick),
            time: time.clone(),
            series: disk_series,
        },
        Card {
            title: l.text("网络收发速率", "Network rate"),
            icon: "M12 3v6M8 7l4 4 4-4M5 13h4v4H5zM15 13h4v4h-4zM12 13v4",
            value: net_number,
            unit: net_unit,
            detail: None,
            ticks: ticks(net_max, rate_tick),
            time,
            series: net_series,
        },
    ];
    rsx! {
        div {class:"monitor-grid",
            for card in &cards {
                div {class:"monitor-card",key:"{card.title}",
                    div {class:"monitor-card-head",
                        div {class:"monitor-card-title",
                            svg {view_box:"0 0 24 24",path {d:card.icon}}
                            span {"{card.title}"}
                        }
                        if let Some(detail) = &card.detail {
                            span {class:"monitor-detail","{detail}"}
                        }
                    }
                    div {class:"monitor-value",
                        strong {"{card.value}"}
                        span {"{card.unit}"}
                    }
                    div {class:"monitor-chart",
                        div {class:"monitor-y",
                            for tick in &card.ticks {span {"{tick}"}}
                        }
                        svg {view_box:"0 0 600 150",preserve_aspect_ratio:"none",role:"img","aria-label":card.title,
                            path {d:"M0 0H600 M0 37.5H600 M0 75H600 M0 112.5H600 M0 150H600",stroke:"var(--border)"}
                            for series in &card.series {
                                if !series.area.is_empty() {
                                    path {d:"{series.area}",fill:"{series.color}",opacity:"0.12",stroke:"none"}
                                }
                                if !series.path.is_empty() {
                                    path {d:"{series.path}",fill:"none",stroke:"{series.color}",stroke_width:"2",vector_effect:"non-scaling-stroke"}
                                }
                            }
                        }
                    }
                    div {class:"monitor-time","{card.time}"}
                    if card.series.len() > 1 {
                        div {class:"monitor-legend",
                            for series in &card.series {
                                div {
                                    i {class: if series.color == "var(--accent)" {"accent"} else {"muted"}}
                                    span {"{series.label}"}
                                    b {"{series.current}"}
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn MonitorPage() -> Element {
    let Preferences {
        current,
        saving,
        save,
        ..
    } = use_context();
    let settings = current();
    let l = settings.language;
    let enabled = settings.monitor_enabled;
    let feed = use_context::<Signal<Feed>>();
    let state = feed.read();
    let mut minutes = use_signal(|| 1u64);
    let mut options_open = use_signal(|| false);
    let mut draft_enabled = use_signal(|| settings.monitor_enabled);
    let mut draft_seconds = use_signal(|| settings.monitor_seconds);
    let mut draft_background = use_signal(|| settings.monitor_background);
    let mut draft_name = use_signal(String::new);
    let mut draft_sharing = use_signal(|| false);
    let mut draft_url = use_signal(String::new);
    let mut draft_code = use_signal(String::new);
    let mut draft_interval = use_signal(|| 5u64);
    let mut draft_direct = use_signal(|| false);
    let dashboard = use_context::<Signal<dashboard::State>>();
    let dashboard_worker = use_coroutine_handle::<dashboard::Command>();
    let dash = dashboard();
    let paired = dash.paired();
    let dash_name = dash.name.clone();
    let dash_url = dash.url.clone();
    let dash_interval = dash.interval;
    let dash_enabled = dash.enabled;
    let dash_busy = dash.busy;
    let dash_status = dash.status(l);
    let dash_error = dash.error_text(l);
    let local_available = dash.local_available;
    let local_enabled = dash.local_enabled;
    let has_samples = state.history.latest_ms().is_some();
    let status = if !enabled {
        l.text("已关闭", "Off")
    } else if state.failed {
        l.text(
            "采样失败，将自动重试",
            "Sampling failed. Retrying automatically.",
        )
    } else if state.waiting || !has_samples {
        l.text("正在采样…", "Sampling…")
    } else {
        l.text("实时", "Live")
    };
    let background = l.text("后台采集", "Keep in background");
    let interval = l.text("采样间隔", "Sample interval");
    let range = l.text("时间范围", "Time range");
    let settings_title = l.text("监控设置", "Monitor settings");
    let enable = l.text("启用监控", "Enable monitoring");
    let enable_title = l.text("资源", "Resource Monitor");
    let closed_hint = l.text(
        "开启监控后开始采集本机的 CPU、内存、磁盘和网络指标。",
        "Turn on monitoring to collect CPU, memory, disk and network metrics from this device.",
    );
    let device_name = l.text("设备名称", "Device name");
    let section_monitor = l.text("资源监控", "Resource monitoring");
    let section_sharing = l.text("看板分享", "Dashboard sharing");
    let background_on_hint = l.text(
        "离开资源页后继续采集",
        "Continue sampling after leaving the monitor page",
    );
    let background_off_hint = l.text("资源监控未运行", "Resource monitoring is not running");
    let local_direct = l.text("本地直连（开发版）", "Local direct (dev)");
    let local_hint = l.text(
        "仅本机开发环境使用本地看板",
        "For the local dashboard in development only",
    );
    let upload_share = l.text("上传共享", "Upload sharing");
    let url_label = l.text("站点地址", "Site URL");
    let code_label = l.text("一次性配对码", "One-time pairing code");
    let code_hint = l.text(
        "在 Next-web 看板登录后，点击「添加设备 → 远程设备 → 生成一次性配对码」获取，5 分钟内有效。",
        "Sign in to the Next-web dashboard and choose Add device → Remote device → Generate one-time code. The code is valid for 5 minutes.",
    );
    let sync_interval = l.text("同步间隔", "Sync interval");
    let seconds_unit = l.text("秒", "s");
    let hostname = std::env::var("HOSTNAME")
        .or_else(|_| std::env::var("COMPUTERNAME"))
        .unwrap_or_default();
    rsx! {
        article { class:"monitor","aria-label":enable_title,
            div {class:"monitor-bar",
                div {class: if enabled {"monitor-status live"} else {"monitor-status off"},
                    i {}
                    span {{status}}
                }
                div {class:"monitor-bar-actions",
                    div {class:"choices",role:"group",aria_label:range,
                        for n in [1,5,15,30] {
                            button {aria_pressed:minutes()==n,onclick:move |_| minutes.set(n),"{n}" {l.text(" 分"," min")}}
                        }
                    }
                    button {class:"gear",aria_label:settings_title,title:settings_title,onclick:{
                        let name = if dash_name.trim().is_empty() { hostname.clone() } else { dash_name.clone() };
                        let url = dash_url.clone();
                        move |_| {
                            draft_enabled.set(settings.monitor_enabled);
                            draft_seconds.set(settings.monitor_seconds);
                            draft_background.set(settings.monitor_background);
                            draft_name.set(name.clone());
                            draft_sharing.set(dash_enabled);
                            draft_url.set(url.clone());
                            draft_code.set(String::new());
                            draft_interval.set(if dash_interval >= 5 { dash_interval } else { 5 });
                            draft_direct.set(local_enabled);
                            options_open.set(true);
                        }
                    },
                        svg {view_box:"0 0 24 24",
                            circle {cx:"12",cy:"12",r:"3"}
                            path {d:"M19.4 15a1.7 1.7 0 0 0 .3 1.9l.1.1a2 2 0 1 1-2.8 2.8l-.1-.1a1.7 1.7 0 0 0-1.9-.3 1.7 1.7 0 0 0-1 1.5V21a2 2 0 1 1-4 0v-.1a1.7 1.7 0 0 0-1.1-1.5 1.7 1.7 0 0 0-1.9.3l-.1.1a2 2 0 1 1-2.8-2.8l.1-.1a1.7 1.7 0 0 0 .3-1.9 1.7 1.7 0 0 0-1.5-1H3a2 2 0 1 1 0-4h.1a1.7 1.7 0 0 0 1.5-1.1 1.7 1.7 0 0 0-.3-1.9l-.1-.1a2 2 0 1 1 2.8-2.8l.1.1a1.7 1.7 0 0 0 1.9.3h.1a1.7 1.7 0 0 0 1-1.5V3a2 2 0 1 1 4 0v.1a1.7 1.7 0 0 0 1 1.5 1.7 1.7 0 0 0 1.9-.3l.1-.1a2 2 0 1 1 2.8 2.8l-.1.1a1.7 1.7 0 0 0-.3 1.9v.1a1.7 1.7 0 0 0 1.5 1H21a2 2 0 1 1 0 4h-.1a1.7 1.7 0 0 0-1.5 1z"}
                        }
                    }
                }
            }
            if !options_open() && let Some(error) = dash_error {
                p {class:"monitor-error",role:"alert","{error}"}
            }
            if !enabled && !has_samples {
                div {class:"monitor-empty",
                    svg {view_box:"0 0 24 24",
                        path {d:"M2 12h5l3-9 4 18 3-9h5"}
                    }
                    p {strong {{if state.failed {l.text("采样失败","Sampling failed")} else {l.text("已关闭","Off")}}}}
                    p {{closed_hint}}
                    button {class:"primary",disabled:saving(),onclick:move |_| save.call(Settings {monitor_enabled:true,..settings}),{enable}}
                }
            } else {
                MonitorCharts { minutes: minutes(), l }
            }
            if options_open() {
                dialog {class:"download-dialog monitor-dialog",aria_label:settings_title,
                    onmounted: move |_| {document::eval("document.querySelector('.monitor-dialog')?.showModal()");},
                    oncancel: move |_| options_open.set(false),
                    form {onsubmit:{
                        let saved_name = dash_name.clone();
                        move |event| {
                            event.prevent_default();
                            if saving() || dash_busy {return;}
                            save.call(Settings {
                                monitor_enabled: draft_enabled(),
                                monitor_seconds: draft_seconds(),
                                monitor_background: draft_background(),
                                ..settings
                            });
                            if local_available && draft_direct() != local_enabled {
                                dashboard_worker.send(dashboard::Command::Local(draft_direct()));
                            }
                            let name = draft_name().trim().to_owned();
                            let sharing = draft_sharing();
                            if paired {
                                if name != saved_name.trim() || draft_interval() != dash_interval {
                                    dashboard_worker.send(dashboard::Command::Configure(name, draft_interval()));
                                }
                                if sharing != dash_enabled {
                                    dashboard_worker.send(dashboard::Command::Enable(sharing));
                                }
                            } else if sharing {
                                dashboard_worker.send(dashboard::Command::Pair(
                                    draft_url().trim().to_owned(),
                                    name,
                                    draft_code().trim().to_owned(),
                                    draft_interval(),
                                ));
                            }
                            options_open.set(false);
                        }
                    },
                        div {class:"monitor-settings",
                            label {class:"field-label",{device_name}
                                input {r#type:"text",value:draft_name,maxlength:"256",placeholder:hostname.clone(),disabled:saving(),oninput:move |event| draft_name.set(event.value())}
                            }
                            section {class:"setting-section",
                                h3 {{section_monitor}}
                                div {class:"setting-row",
                                    span {{enable}}
                                    Toggle {label:enable,checked:draft_enabled(),disabled:saving(),change:move |value| draft_enabled.set(value)}
                                }
                                div {class:"setting-row",
                                    div {class:"setting-label",
                                        span {{background}}
                                        Hint {title:if draft_enabled() {background_on_hint} else {background_off_hint}}
                                    }
                                    Toggle {label:background,checked:draft_background(),disabled:saving() || !draft_enabled(),change:move |value| draft_background.set(value)}
                                }
                                div {class:"setting-row",
                                    span {{interval}}
                                    span {class:"select-wrap",
                                        select {aria_label:interval,disabled:saving(),value:"{draft_seconds()}",onchange:move |event| draft_seconds.set(event.value().parse().unwrap_or(2)),
                                            for n in Settings::INTERVALS {
                                                option {value:"{n}",selected:draft_seconds()==n,"{n} {seconds_unit}"}
                                            }
                                        }
                                    }
                                }
                            }
                            section {class:"setting-section",
                                h3 {{section_sharing}}
                                div {class:"setting-row",
                                    div {class:"setting-label",
                                        span {{local_direct}}
                                        Hint {title:local_hint}
                                    }
                                    Toggle {label:local_direct,checked:draft_direct(),disabled:saving() || !local_available,change:move |value| draft_direct.set(value)}
                                }
                                if draft_direct() && local_available {
                                    input {class:"local-url",r#type:"text",dir:"ltr",readonly:true,value:"http://localhost:3000/dashboard"}
                                }
                                div {class:"setting-row",
                                    div {class:"setting-label",
                                        span {{upload_share}}
                                        small {class:"setting-status",{dash_status}}
                                    }
                                    Toggle {label:upload_share,checked:draft_sharing(),disabled:saving() || dash_busy,change:move |value| draft_sharing.set(value)}
                                }
                                if draft_sharing() {
                                    small {class:"setting-status", {l.text("启用应用统计后，会同步未排除的应用使用时长和图标缩略图。", "With usage tracking on, usage times and icon thumbnails are shared for non-excluded apps.")}}
                                }
                                if draft_sharing() || paired {
                                    div {class:"share-fields",
                                        label {{url_label}
                                            input {r#type:"url",dir:"ltr",value:draft_url,placeholder:"https://",disabled:paired || saving(),oninput:move |event| draft_url.set(event.value())}
                                        }
                                        if !paired {
                                            label {class:"with-hint",
                                                span {{code_label} Hint {title:code_hint}}
                                                input {r#type:"text",inputmode:"numeric",autocomplete:"one-time-code",value:draft_code,disabled:saving(),oninput:move |event| draft_code.set(event.value())}
                                            }
                                        }
                                        if draft_sharing() {
                                            div {class:"setting-row",
                                                span {{sync_interval}}
                                                span {class:"select-wrap",
                                                    select {aria_label:sync_interval,disabled:saving() || dash_busy,value:"{draft_interval()}",onchange:move |event| draft_interval.set(event.value().parse().unwrap_or(5)),
                                                        for n in [5u64,10,30] {
                                                            option {value:"{n}",selected:draft_interval()==n,"{n} {seconds_unit}"}
                                                        }
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            if let Some(error) = dash_error {
                                p {role:"alert",{error}}
                            }
                        }
                        div {class:"actions",
                            if paired {
                                button {r#type:"button",class:"unpair",disabled:saving() || dash_busy,onclick:move |_| {
                                    dashboard_worker.send(dashboard::Command::Unpair);
                                    options_open.set(false);
                                },{l.text("解除配对","Unpair")}}
                            }
                            button {r#type:"button",onclick:move |_| options_open.set(false),{l.text("取消","Cancel")}}
                            button {class:"primary",r#type:"submit",disabled:saving() || dash_busy || (!paired && draft_sharing() && (draft_url().trim().is_empty() || draft_code().trim().is_empty())),
                                {if saving() {l.text("保存中…","Saving…")} else if !paired && draft_sharing() {l.text("配对","Pair")} else {l.text("保存","Save")}}
                            }
                        }
                    }
                }
            }
        }
    }
}
