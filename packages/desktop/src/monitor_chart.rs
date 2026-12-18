use qt_hook_monitor::Metrics;

pub(super) fn rate_parts(value: Option<f64>) -> (String, &'static str) {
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

pub(super) fn rate_text(value: f64) -> String {
    let (number, unit) = rate_parts(Some(value));
    format!("{number} {unit}")
}

pub(super) struct Series {
    pub label: &'static str,
    pub color: &'static str,
    pub path: String,
    pub area: String,
    pub current: String,
}

pub(super) fn make_series(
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

pub(super) fn rate_pair(
    entries: &[(f64, Option<Metrics>)],
    xs: &[f64],
    get: fn(&Metrics) -> Option<(f64, f64)>,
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
