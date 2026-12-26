use super::Metrics;
use crate::ipc::Prefs;
use leptos::prelude::*;
const GIB: f64 = 1073741824.0;

fn rate_parts(value: Option<f64>) -> (String, &'static str) {
    let Some(value) = value else {
        return ("—".into(), "");
    };
    let (scale, precision, unit) = if value < 1e3 {
        (1.0, 0, "B/s")
    } else if value < 1e6 {
        (1e3, if value < 1e4 { 2 } else { 0 }, "KB/s")
    } else if value < 1e9 {
        (1e6, if value < 1e7 { 2 } else { 1 }, "MB/s")
    } else {
        (1e9, 2, "GB/s")
    };
    (format!("{:.*}", precision, value / scale), unit)
}

fn rate_text(value: f64) -> String {
    let (number, unit) = rate_parts(Some(value));
    format!("{number} {unit}")
}

struct Series {
    pub label: &'static str,
    pub color: &'static str,
    pub path: String,
    pub area: String,
    pub current: String,
}

fn make_series(
    label: &'static str,
    color: &'static str,
    values: Vec<Option<f64>>,
    xs: &[f64],
    max: f64,
    current: Option<f64>,
    rate: bool,
) -> Series {
    let mut path = String::new();
    let mut area = String::new();
    let mut first = None;
    let mut last = 0.0;
    // 缺失采样处断线，末尾追加空点让最后一段也按同一规则闭合。
    for (x, value) in xs.iter().copied().zip(values).chain([(0.0, None)]) {
        if let Some(v) = value {
            let y = 150.0 * (1.0 - (v / max).clamp(0.0, 1.0));
            let op = if first.is_some() { 'L' } else { 'M' };
            first.get_or_insert(x);
            let point = format!("{op}{x:.1} {y:.1}");
            path.push_str(&point);
            area.push_str(&point);
            last = x;
        } else if let Some(start) = first.take() {
            area.push_str(&format!("L{last:.1} 150 L{start:.1} 150 Z"));
        }
    }
    let current = match current {
        Some(value) if rate => rate_text(value),
        Some(value) => format!("{value:.2}"),
        None => "—".into(),
    };
    Series {
        label,
        color,
        path,
        area,
        current,
    }
}

type Rate = fn(&Metrics) -> Option<(f64, f64)>;
fn rate_pair(
    entries: &[(f64, Option<Metrics>)],
    xs: &[f64],
    get: Rate,
    labels: [&'static str; 2],
) -> (f64, Option<f64>, Vec<Series>) {
    let pairs: Vec<_> = entries
        .iter()
        .map(|(_, m)| m.as_ref().and_then(get))
        .collect();
    // 纵轴取两个方向的单项峰值，卡片数字才用最新值之和。
    let max = pairs
        .iter()
        .flatten()
        .fold(1.0_f64, |peak, &(a, b)| peak.max(a).max(b));
    let total = pairs.last().copied().flatten().map(|(a, b)| a + b);
    let series = |label, color, pick: fn((f64, f64)) -> f64| {
        let values: Vec<_> = pairs.iter().map(|p| p.map(pick)).collect();
        let current = values.last().copied().flatten();
        make_series(label, color, values, xs, max, current, true)
    };
    (
        max,
        total,
        vec![
            series(labels[0], "var(--accent)", |p| p.0),
            series(labels[1], "var(--muted)", |p| p.1),
        ],
    )
}

#[test]
fn missing_rate_is_not_idle() {
    for (io, expected) in [(None, ("—", "")), (Some((0., 0.)), ("0", "B/s"))] {
        let m = Metrics {
            io,
            ..Metrics::default()
        };
        let (_, total, _) = rate_pair(&[(0., Some(m))], &[0.], |m| m.io, ["", ""]);
        assert_eq!(rate_parts(total), (expected.0.to_owned(), expected.1));
    }
}

#[test]
fn gaps_close_each_area() {
    let s = make_series(
        "",
        "",
        vec![Some(1.0), None, Some(0.0)],
        &[0.0, 1.0, 2.0],
        1.0,
        Some(0.0),
        false,
    );
    assert_eq!(s.path, "M0.0 0.0M2.0 150.0");
    assert_eq!(s.area.matches('Z').count(), 2);
}
fn rate_tick(value: f64) -> String {
    if value <= 0.0 {
        "0".into()
    } else {
        rate_text(value)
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

// 原版图表只依赖时间偏移和指标；在 WASM 端不加载系统采样库。
pub(super) fn charts(state: &super::Snapshot, minutes: u8, l: Prefs) -> impl IntoView {
    let span_secs = f64::from(minutes) * 60.;
    let entries: Vec<_> = state
        .history
        .iter()
        .map(|point| (point.age_ms as f64 / 1000., point.metrics))
        .collect();
    let xs: Vec<f64> = entries
        .iter()
        .map(|(age, _)| 600.0 * (1.0 - (age / span_secs).clamp(0.0, 1.0)))
        .collect();
    let last = entries.last().and_then(|(_, metrics)| *metrics);
    let time = state
        .latest_ms
        .map(|ms| {
            let date = js_sys::Date::new(&wasm_bindgen::JsValue::from_f64(ms as f64));
            format!("{:02}:{:02}", date.get_hours(), date.get_minutes())
        })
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

    view! {<div class="monitor-grid">{cards.into_iter().map(|card| {
        let legend=(card.series.len()>1).then(||view!{<div class="monitor-legend">{card.series.iter().map(|s|view!{
            <div><i class=if s.color=="var(--accent)" {"accent"}else{"muted"}></i><span>{s.label}</span><b>{s.current.clone()}</b></div>
        }).collect_view()}</div>});
        view!{<div class="monitor-card">
        <div class="monitor-card-head"><div class="monitor-card-title"><svg viewBox="0 0 24 24" aria-hidden="true"><path d=card.icon/></svg><span>{card.title}</span></div>
        {card.detail.map(|v|view!{<span class="monitor-detail">{v}</span>})}</div>
        <div class="monitor-value"><strong>{card.value}</strong><span>{card.unit}</span></div>
        <div class="monitor-chart"><div class="monitor-y">{card.ticks.into_iter().map(|v|view!{<span>{v}</span>}).collect_view()}</div>
        <svg viewBox="0 0 600 150" preserveAspectRatio="none" role="img" aria-label=card.title>
        <path d="M0 0H600 M0 37.5H600 M0 75H600 M0 112.5H600 M0 150H600" stroke="var(--border)"/>
        {card.series.into_iter().map(|s|view!{
            <path d=s.area fill=s.color opacity="0.12" stroke="none"/>
            <path d=s.path fill="none" stroke=s.color stroke-width="2" vector-effect="non-scaling-stroke"/>
        }).collect_view()}</svg></div>
        <div class="monitor-time">{card.time}</div>{legend}</div>}
    }).collect_view()}</div>}
}
