use std::{
    collections::{HashMap, HashSet, VecDeque},
    path::Path,
    time::{Duration, Instant},
};
use sysinfo::{Disks, Networks, System};

#[derive(Clone, Copy, Debug, Default)]
pub struct Metrics {
    pub cpu: f64,
    pub memory: (u64, u64),
    pub disk: (u64, u64),
    pub io: Option<(f64, f64)>,
    pub network: Option<(f64, f64)>,
}

type Counters = HashMap<std::ffi::OsString, (u64, u64)>;
fn rates(old: &Counters, new: &Counters, elapsed: Duration) -> Option<(f64, f64)> {
    let seconds = elapsed.as_secs_f64();
    if seconds == 0.0 {
        return None;
    }
    new.iter()
        .filter_map(|(key, (a, b))| {
            let (x, y) = old.get(key)?;
            Some((
                a.saturating_sub(*x) as f64 / seconds,
                b.saturating_sub(*y) as f64 / seconds,
            ))
        })
        .reduce(|a, b| (a.0 + b.0, a.1 + b.1))
}

#[derive(Hash, PartialEq, Eq)]
enum Volume<'a> {
    Device(u64),
    Mount(&'a Path),
}

fn sum_capacity<'a>(
    mounts: impl IntoIterator<Item = (&'a Path, Option<u64>, u64, u64)>,
) -> (u64, u64) {
    let mut seen = HashSet::new();
    let mut used = 0u64;
    let mut total = 0u64;
    for (path, id, size, available) in mounts {
        // 卷名可能相同；无法识别设备时只合并相同挂载点。
        if seen.insert(id.map_or(Volume::Mount(path), Volume::Device)) {
            used = used.saturating_add(size.saturating_sub(available));
            total = total.saturating_add(size);
        }
    }
    (used, total)
}

/// 返回去重后的（已用字节数，总字节数）。
pub fn disk_capacity(disks: &Disks) -> (u64, u64) {
    sum_capacity(disks.iter().map(|disk| {
        let path = disk.mount_point();
        #[cfg(unix)]
        let id = {
            use std::os::unix::fs::MetadataExt;
            // 挂载点暂时不可读时，尝试枚举磁盘时取得的设备 ID。
            path.metadata().map(|m| m.dev()).ok().or_else(|| disk.id())
        };
        #[cfg(not(unix))]
        let id = disk.id();
        (path, id, disk.total_space(), disk.available_space())
    }))
}

pub struct Sampler {
    system: System,
    disks: Disks,
    networks: Networks,
    previous: Option<(Instant, Counters, Counters)>,
}
impl Sampler {
    pub fn new() -> Result<Self, sysinfo::Error> {
        Ok(Self {
            system: System::new()?,
            disks: Disks::new()?,
            networks: Networks::new()?,
            previous: None,
        })
    }
    // 首次读取只建立计数器基线，不把开机以来的流量算入首个区间。
    pub fn sample(&mut self) -> Option<(Instant, Metrics)> {
        self.system.refresh_cpu_usage();
        self.system.refresh_memory();
        self.disks.refresh(true);
        self.networks.refresh(true);
        let now = Instant::now();
        let disk = disk_capacity(&self.disks);
        let mut io = Counters::new();
        for d in &self.disks {
            let usage = d.usage();
            io.insert(
                d.name().to_owned(),
                (usage.total_read_bytes, usage.total_written_bytes),
            );
        }
        let net = self
            .networks
            .iter()
            .map(|(name, n)| (name.clone(), (n.total_received(), n.total_transmitted())))
            .collect();
        let prev = self.previous.take();
        let result = prev.map(|(at, old_io, old_net)| {
            let elapsed = now.duration_since(at);
            (
                now,
                Metrics {
                    cpu: self.system.global_cpu_usage() as f64,
                    memory: (self.system.used_memory(), self.system.total_memory()),
                    disk,
                    io: rates(&old_io, &io, elapsed),
                    network: rates(&old_net, &net, elapsed),
                },
            )
        });
        self.previous = Some((now, io, net));
        result
    }
}

struct Frame {
    at: Instant,
    ms: i64,
    metrics: Metrics,
    gap: bool,
    sequence: u64,
}

#[derive(Default)]
pub struct History(VecDeque<Frame>, u64);
impl History {
    pub fn push(&mut self, at: Instant, metrics: Metrics, ms: i64, period: Duration) {
        while self
            .0
            .front()
            .is_some_and(|f| at.duration_since(f.at) > Duration::from_secs(1800))
        {
            self.0.pop_front();
        }
        // 按当时的周期判定，给长周期留一秒调度余量。
        let limit = Duration::from_secs(6).max(period + Duration::from_secs(1));
        let gap = self
            .0
            .back()
            .is_some_and(|f| at.duration_since(f.at) > limit);
        self.1 += 1;
        self.0.push_back(Frame {
            at,
            ms,
            metrics,
            gap,
            sequence: self.1,
        });
    }
    pub fn latest_ms(&self) -> Option<i64> {
        self.0.back().map(|f| f.ms)
    }
    pub fn samples_since(&self, cutoff: i64) -> impl Iterator<Item = (i64, Metrics)> + '_ {
        self.0
            .iter()
            .filter(move |f| f.ms >= cutoff)
            .map(|f| (f.ms, f.metrics))
    }
    pub fn window(
        &self,
        now: Instant,
        span: Duration,
    ) -> impl Iterator<Item = (u64, i64, Metrics)> + Clone + '_ {
        self.0
            .iter()
            .filter(move |f| now.saturating_duration_since(f.at) <= span)
            .map(|f| (f.sequence, f.ms, f.metrics))
    }

    pub fn recent(&self, span: Duration) -> impl Iterator<Item = (Duration, Option<Metrics>)> + '_ {
        let end = self.0.back().map(|f| f.at);
        self.0
            .iter()
            .filter_map(move |f| {
                let age = end?.duration_since(f.at);
                (age <= span).then_some((age, f))
            })
            .flat_map(|(age, f)| {
                // 断点只用于绘图，不混入看板采样。
                f.gap
                    .then_some((age, None))
                    .into_iter()
                    .chain([(age, Some(f.metrics))])
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn same_named_volumes_count_separately() {
        let mounts = [
            (Path::new("/a/Data"), Some(1), 100, 40),
            (Path::new("/b/Data"), Some(2), 200, 50),
        ];
        assert_eq!(sum_capacity(mounts), (210, 300));
    }

    #[test]
    fn repeated_mounts_count_once() {
        let mounts = [
            (Path::new("/data"), Some(7), 100, 40),
            (Path::new("/alias"), Some(7), 100, 40),
        ];
        assert_eq!(sum_capacity(mounts), (60, 100));
    }

    #[test]
    fn missing_device_ids_fall_back_to_mount_paths() {
        let mounts = [
            (Path::new("/a/Data"), None, 100, 40),
            (Path::new("/a/Data"), None, 100, 40),
            (Path::new("/b/Data"), None, 200, 250),
        ];
        assert_eq!(sum_capacity(mounts), (60, 300));
    }

    #[test]
    fn counter_reset_and_new_device() {
        let old = Counters::from([("a".into(), (100, 10))]);
        let new = Counters::from([("a".into(), (1, 70)), ("b".into(), (500, 900))]);
        assert_eq!(rates(&old, &new, Duration::from_secs(3)), Some((0., 20.)));
        assert_eq!(rates(&old, &new, Duration::ZERO), None);
    }
    #[test]
    fn retention_and_range() {
        let start = Instant::now();
        let mut h = History::default();
        for seconds in [0, 1, 1741, 1801] {
            h.push(
                start + Duration::from_secs(seconds),
                Metrics::default(),
                seconds as i64 * 1000,
                Duration::from_secs(2),
            );
        }
        assert_eq!(h.0.len(), 3);
        assert_eq!(
            h.recent(Duration::from_secs(60))
                .filter(|(_, m)| m.is_some())
                .count(),
            2
        );
    }
    #[test]
    fn gaps_follow_original_period_without_retiming_samples() {
        let start = Instant::now();
        let mut h = History::default();
        for (seconds, period) in [(0, 2), (6, 2), (13, 2), (24, 10), (36, 10)] {
            h.push(
                start + Duration::from_secs(seconds),
                Metrics::default(),
                seconds as i64 * 1000,
                Duration::from_secs(period),
            );
        }
        let gaps: Vec<_> = h
            .recent(Duration::from_secs(60))
            .filter_map(|(age, m)| m.is_none().then_some(age.as_secs()))
            .collect();
        assert_eq!(gaps, [23, 0]);
        assert_eq!(h.latest_ms(), Some(36000));
        assert_eq!(
            h.samples_since(13000).map(|(ms, _)| ms).collect::<Vec<_>>(),
            [13000, 24000, 36000]
        );
    }
}
