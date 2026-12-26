use std::{collections::BTreeMap, sync::Arc};

use chrono::{Days, Local, NaiveDate};
use qt_hook_monitor::Metrics;
use qt_hook_usage::Usage;
use serde_json::{Value, json};
#[cfg(not(test))]
use sysinfo::{Disks, System};

const MAX_SAFE: u64 = (1 << 53) - 1;

// Next-web 的 String.length 按 UTF-16 码元计数。
fn label(text: &str, mut remaining: usize) -> String {
    text.trim()
        .chars()
        .filter(|c| !c.is_control())
        .take_while(|c| {
            if c.len_utf16() > remaining {
                return false;
            }
            remaining -= c.len_utf16();
            true
        })
        .collect()
}

pub fn device(name: &str) -> Value {
    let mut value = device_info();
    let name = label(name, 256);
    value["name"] = if name.is_empty() {
        value["hostname"].clone()
    } else {
        json!(name)
    };
    value
}

// 本地配对测试不采集真实主机信息。
#[cfg(test)]
fn device_info() -> Value {
    json!({"hostname":"mock-host", "os":"mock", "osId":"mock", "kernel":"mock", "arch":"mock", "cpu":"mock", "appVersion":"0", "cores":1, "threads":1, "memoryBytes":0, "diskBytes":0, "bootTimeMs":0})
}

pub(crate) fn hostname() -> String {
    #[cfg(test)]
    return "mock-host".into();
    #[cfg(not(test))]
    label(&System::host_name().unwrap_or_default(), 256)
}

#[cfg(not(test))]
fn device_info() -> Value {
    let hostname = hostname();
    let mut system = System::new().ok();
    if let Some(system) = &mut system {
        system.refresh_cpu_usage();
        system.refresh_memory();
    }
    let cpus = system.as_ref().map_or(&[][..], System::cpus);
    let disk_bytes = Disks::new_with_refreshed_list()
        .map_or(0, |disks| qt_hook_monitor::disk_capacity(&disks).1);
    let os = System::long_os_version().or_else(|_| System::name());
    json!({
        "hostname": hostname,
        "os": label(&os.unwrap_or_default(), 256),
        "osId": label(&System::distribution_id(), 256),
        "kernel": label(&System::kernel_version().unwrap_or_default(), 256),
        "arch": label(&System::cpu_arch(), 256),
        "cpu": label(cpus.first().map_or("", |cpu| cpu.brand()), 256),
        "appVersion": label(env!("CARGO_PKG_VERSION"), 256),
        "cores": System::physical_core_count().unwrap_or_default(),
        "threads": cpus.len(),
        "memoryBytes": system.as_ref().map_or(0, System::total_memory).min(MAX_SAFE),
        "diskBytes": disk_bytes.min(MAX_SAFE),
        "bootTimeMs": System::boot_time().unwrap_or_default().saturating_mul(1000).min(MAX_SAFE),
    })
}

fn bounded(value: f64, max: f64) -> f64 {
    if value.is_finite() {
        value.clamp(0.0, max)
    } else {
        0.0
    }
}

pub fn sample(metrics: &Metrics, time: i64) -> Value {
    let (read, write) = metrics.io.unwrap_or_default();
    let (received, transmitted) = metrics.network.unwrap_or_default();
    json!({
        "time": time.clamp(0, MAX_SAFE as i64),
        "cpuPercent": bounded(metrics.cpu, 100.0),
        "memoryUsed": metrics.memory.0.min(MAX_SAFE),
        "memoryTotal": metrics.memory.1.min(MAX_SAFE),
        "diskUsed": metrics.disk.0.min(MAX_SAFE),
        "diskTotal": metrics.disk.1.min(MAX_SAFE),
        "diskReadBytesPerSecond": bounded(read, MAX_SAFE as f64),
        "diskWriteBytesPerSecond": bounded(write, MAX_SAFE as f64),
        "networkReceivedBytesPerSecond": bounded(received, MAX_SAFE as f64),
        "networkTransmittedBytesPerSecond": bounded(transmitted, MAX_SAFE as f64),
    })
}

pub(crate) type Icons = BTreeMap<String, Arc<[u8]>>;

pub fn apps(usage: &Usage) -> Value {
    shared(usage).0
}

pub fn icon(usage: &Usage, hash: &str) -> Option<Arc<[u8]>> {
    shared(usage).1.remove(hash)
}

pub(crate) fn shared(usage: &Usage) -> (Value, Icons) {
    apps_on(usage, Local::now().date_naive(), qt_hook_usage::web_icon)
}

fn apps_on(
    usage: &Usage,
    today: NaiveDate,
    mut lookup: impl FnMut(&str) -> Option<(String, Arc<[u8]>)>,
) -> (Value, Icons) {
    let mut totals = BTreeMap::<&str, [u64; 3]>::new();
    for id in usage.running.keys() {
        totals.entry(id).or_default();
    }
    for offset in 0..30 {
        let day = (today - Days::new(offset)).to_string();
        if let Some(entries) = usage.store.days.get(&day) {
            for (id, seconds) in entries {
                let sums = totals.entry(id).or_default();
                for (sum, days) in sums.iter_mut().zip([1, 7, 30]) {
                    if offset < days {
                        *sum = sum.saturating_add(*seconds).min(MAX_SAFE);
                    }
                }
            }
        }
    }
    let mut items = Vec::new();
    for (id, sums) in totals {
        let running = usage.running.get(id);
        let stored = usage.store.names.get(id);
        let name = running.or(stored).map_or(id, String::as_str);
        if (sums[2] == 0 && running.is_none())
            || usage.store.is_excluded(id, name)
            || stored.is_some_and(|old| old != name && usage.store.is_excluded(id, old))
        {
            continue;
        }
        let original = id;
        let id = label(id, 128);
        if id.is_empty() {
            continue;
        }
        let mut name = label(name, 128);
        if name.is_empty() {
            name.clone_from(&id);
        }
        items.push((id, name, sums, running.is_some(), original));
    }
    items.sort_by(|a, b| b.2[2].cmp(&a.2[2]).then_with(|| a.1.cmp(&b.1)));
    let mut icons = Icons::new();
    let apps = items
        .into_iter()
        .take(50)
        .map(|(id, name, [today, week, month], running, original)| {
            let mut app = json!({
                "id": id, "name": name, "running": running,
                "todaySeconds": today, "weekSeconds": week, "monthSeconds": month,
            });
            if let Some((hash, bytes)) = lookup(original) {
                app["icon"] = json!(hash);
                icons.insert(hash, bytes);
            }
            app
        })
        .collect();
    (apps, icons)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_matches_pair_schema() {
        let value = device(" \t");
        assert_eq!(value["name"], value["hostname"]);
        assert_eq!(value.as_object().map(|o| o.len()), Some(13));
        for key in [
            "name",
            "hostname",
            "os",
            "osId",
            "kernel",
            "arch",
            "cpu",
            "appVersion",
        ] {
            assert!(value[key].as_str().is_some_and(|s| {
                s.encode_utf16().count() <= 256 && !s.chars().any(char::is_control)
            }));
        }
        for key in ["cores", "threads", "memoryBytes", "diskBytes", "bootTimeMs"] {
            assert!(value[key].as_u64().is_some_and(|n| n <= MAX_SAFE));
        }
        assert_eq!(device(" 工作\n站 ")["name"], "工作站");
    }

    #[test]
    fn sample_preserves_units_and_directions() {
        let value = sample(
            &Metrics {
                cpu: 12.5,
                memory: (1, 2),
                disk: (3, 4),
                io: Some((5.5, 6.5)),
                network: Some((7.5, 8.5)),
            },
            1700000000000,
        );
        assert!(
            value["time"]
                .as_u64()
                .is_some_and(|n| n > 1_000_000_000_000)
        );
        assert_eq!(
            value,
            json!({
                "time": value["time"], "cpuPercent": 12.5,
                "memoryUsed": 1, "memoryTotal": 2, "diskUsed": 3, "diskTotal": 4,
                "diskReadBytesPerSecond": 5.5, "diskWriteBytesPerSecond": 6.5,
                "networkReceivedBytesPerSecond": 7.5, "networkTransmittedBytesPerSecond": 8.5,
            })
        );
    }

    #[test]
    fn missing_and_invalid_metrics_are_numbers() {
        let value = sample(
            &Metrics {
                cpu: 101.0,
                memory: (0, u64::MAX),
                network: Some((f64::NAN, -1.0)),
                ..Metrics::default()
            },
            1,
        );
        assert_eq!(value["cpuPercent"], 100.0);
        assert_eq!(value["memoryTotal"], MAX_SAFE);
        assert_eq!(value["networkReceivedBytesPerSecond"], 0.0);
        assert_eq!(value["networkTransmittedBytesPerSecond"], 0.0);
        assert_eq!(value["diskReadBytesPerSecond"], 0.0);
        assert_eq!(value["diskWriteBytesPerSecond"], 0.0);
    }

    #[test]
    fn apps_use_rolling_local_days_and_respect_exclusions() {
        let today = NaiveDate::default();
        let mut usage = Usage::default();
        for offset in [0, 6, 7, 29, 30] {
            usage.store.days.insert(
                (today - Days::new(offset)).to_string(),
                [("a".into(), 10), ("b".into(), 90)].into(),
            );
        }
        usage.store.names.insert("b".into(), "Private".into());
        usage.store.excluded.insert("private".into());
        usage.running.insert("b".into(), "Renamed".into());
        usage.running.insert("c".into(), "New".into());
        assert_eq!(
            apps_on(&usage, today, |id| {
                assert_ne!(id, "b");
                None
            })
            .0,
            json!([
                {"id":"a", "name":"a", "todaySeconds":10, "weekSeconds":20,
                 "monthSeconds":40, "running":false},
                {"id":"c", "name":"New", "todaySeconds":0, "weekSeconds":0,
                 "monthSeconds":0, "running":true}
            ])
        );
    }

    #[test]
    fn apps_limit_after_ranking_and_clip_utf16() {
        let mut usage = Usage::default();
        assert_eq!(apps(&usage), json!([]));
        for i in 0..51 {
            usage.running.insert(format!("app{i:02}"), "Test".into());
        }
        let id = "x".repeat(150);
        usage.running.insert(id.clone(), "a\n𠀀".repeat(50));
        let day = NaiveDate::default();
        usage
            .store
            .days
            .insert(day.to_string(), [(id, u64::MAX)].into());
        let hash = "a".repeat(64);
        let (value, icons) = apps_on(&usage, day, |id| {
            assert!(!matches!(id, "app49" | "app50"));
            (id.len() == 150).then(|| (hash.clone(), Arc::from(&b"webp"[..])))
        });
        assert_eq!(icons.len(), 1);
        assert_eq!(&*icons[&hash], b"webp");
        assert_eq!(value[0]["icon"], hash);
        assert!(value[1].get("icon").is_none());
        assert_eq!(value.as_array().map(Vec::len), Some(50));
        assert_eq!(value[0]["id"], "x".repeat(128));
        assert_eq!(value[0]["name"], "a𠀀".repeat(42) + "a");
        assert_eq!(value[0]["monthSeconds"], MAX_SAFE);
        assert_eq!(value[49]["id"], "app48");
    }
}
