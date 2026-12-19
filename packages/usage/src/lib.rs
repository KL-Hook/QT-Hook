#[cfg(target_os = "linux")]
mod detect;
#[cfg(any(test, target_os = "macos"))]
mod macos;
#[cfg(any(test, target_os = "windows"))]
mod windows;
#[cfg(target_os = "macos")]
use macos as detect;
#[cfg(target_os = "windows")]
use windows as detect;
#[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
mod detect {
    pub fn running() -> anyhow::Result<std::collections::BTreeMap<String, String>> {
        anyhow::bail!("平台不支持应用统计")
    }
    pub fn icon(_: &str) -> Option<Vec<u8>> {
        None
    }
}

pub const SUPPORTED: bool = cfg!(any(
    target_os = "linux",
    target_os = "windows",
    target_os = "macos"
));

mod web_icon;
pub use web_icon::web_icon;

pub fn icon_url(id: &str) -> Option<String> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let png = detect::icon(id)?;
    if png.len() > 128 * 1024 || !png.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    Some(format!("data:image/png;base64,{}", STANDARD.encode(png)))
}
mod store;
use chrono::{Days, Local, NaiveDate};
use std::{collections::BTreeMap, path::Path, time::Instant};
pub use store::Store;

pub enum Action {
    Load,
    Tick,
    Exclude(String),
    Restore(String),
    ClearExcluded,
    ClearHistory,
}

#[derive(Default, Clone)]
pub struct Usage {
    pub store: Store,
    pub running: BTreeMap<String, String>,
    last: Option<Instant>,
}
impl Usage {
    pub fn apply(&mut self, path: &Path, action: Action, minutes: u8) -> anyhow::Result<()> {
        // 保存成功后才提交，包括运行列表和采样基准。
        *self = self.clone().applied(path, action, minutes)?;
        Ok(())
    }

    pub fn applied(mut self, path: &Path, action: Action, minutes: u8) -> anyhow::Result<Self> {
        match action {
            Action::Load => {
                self.store = Store::load(path)?;
                return Ok(self);
            }
            Action::Tick => {
                let mut active = detect::running()?;
                active.retain(|id, name| !self.store.is_excluded(id, name));
                let now = Instant::now();
                self.running = active;
                let Some(seconds) = self.sample_seconds(now, minutes) else {
                    return Ok(self);
                };
                self.store.add(Local::now(), seconds, &self.running);
            }
            Action::Exclude(value) => {
                let item = value.trim();
                if !item.is_empty() && !self.store.is_excluded(item, item) {
                    self.store.excluded.insert(item.into());
                }
                self.running
                    .retain(|id, name| !self.store.is_excluded(id, name));
            }
            Action::Restore(item) => {
                self.store.excluded.remove(&item);
            }
            Action::ClearExcluded => self.store.excluded.clear(),
            Action::ClearHistory => {
                self.store.days.clear();
                self.store.names.clear();
                self.last = Some(Instant::now());
            }
        }
        self.store.save(path)?;
        Ok(self)
    }
    // 首次或恢复后只建立基准，长间隔最多计两个采样周期。
    fn sample_seconds(&mut self, now: Instant, minutes: u8) -> Option<u64> {
        let last = self.last.replace(now)?;
        Some(
            now.duration_since(last)
                .as_secs()
                .min(u64::from(minutes) * 120),
        )
    }

    pub fn pause(&mut self) {
        self.last = None;
        self.running.clear();
    }
    pub fn report(&self, end: NaiveDate, count: u8) -> Report {
        let mut totals = BTreeMap::<String, u64>::new();
        let mut daily = Vec::new();
        for offset in (0..count).rev() {
            let day = (end - Days::new(offset.into())).to_string();
            let mut sum = 0u64;
            if let Some(entries) = self.store.days.get(&day) {
                for (id, seconds) in entries {
                    let name = self.store.names.get(id).unwrap_or(id);
                    if self.store.is_excluded(id, name) {
                        continue;
                    }
                    let total = totals.entry(id.clone()).or_default();
                    *total = total.saturating_add(*seconds);
                    sum = sum.saturating_add(*seconds);
                }
            }
            daily.push((day, sum));
        }
        let today = end == Local::now().date_naive();
        if today {
            for id in self.running.keys() {
                totals.entry(id.clone()).or_default();
            }
        }
        let mut apps: Vec<_> = totals
            .into_iter()
            .map(|(id, seconds)| {
                let running = self.running.get(&id);
                let name = running
                    .or_else(|| self.store.names.get(&id))
                    .unwrap_or(&id)
                    .clone();
                App {
                    active: today && running.is_some(),
                    name,
                    id,
                    seconds,
                }
            })
            .collect();
        apps.sort_by_key(|a| std::cmp::Reverse(a.seconds));
        Report { apps, daily }
    }
}
pub struct Report {
    pub apps: Vec<App>,
    pub daily: Vec<(String, u64)>,
}
pub struct App {
    pub id: String,
    pub name: String,
    pub active: bool,
    pub seconds: u64,
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_edits_preserve_all_state() -> anyhow::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("usage.json");
        std::fs::write(&path, "invalid")?;
        let mut usage = Usage {
            last: Some(Instant::now()),
            ..Usage::default()
        };
        usage.running.insert("app".into(), "App".into());
        usage.store.add(Local::now(), 60, &usage.running);
        usage.store.excluded.insert("other".into());
        let before = usage.clone();
        for action in [
            Action::Exclude("app".into()),
            Action::Restore("other".into()),
            Action::ClearExcluded,
            Action::ClearHistory,
        ] {
            assert!(usage.apply(&path, action, 1).is_err());
            assert_eq!(usage.store.days, before.store.days);
            assert_eq!(usage.store.names, before.store.names);
            assert_eq!(usage.store.excluded, before.store.excluded);
            assert_eq!(usage.running, before.running);
            assert_eq!(usage.last, before.last);
        }
        assert_eq!(std::fs::read_to_string(path)?, "invalid");
        let valid = dir.path().join("valid.json");
        usage.apply(&valid, Action::Exclude("app".into()), 1)?;
        assert!(usage.running.is_empty());
        assert!(Store::load(&valid)?.excluded.contains("app"));
        Ok(())
    }

    #[test]
    fn sample_baseline_cap_and_resume() {
        use std::time::Duration;
        let mut usage = Usage::default();
        let t = Instant::now();
        assert_eq!(usage.sample_seconds(t, 2), None);
        assert_eq!(usage.sample_seconds(t, 2), Some(0));
        assert_eq!(
            usage.sample_seconds(t + Duration::from_secs(300), 2),
            Some(240)
        );
        assert_eq!(
            usage.sample_seconds(t + Duration::from_secs(310), 2),
            Some(10)
        );
        usage.pause();
        assert_eq!(usage.sample_seconds(t + Duration::from_secs(500), 2), None);
    }

    #[test]
    fn report_filters_and_ranks() {
        let mut usage = Usage::default();
        let today = Local::now().date_naive();
        usage.store.days.insert(
            today.to_string(),
            BTreeMap::from([("a".into(), 60), ("b".into(), 120)]),
        );
        usage.store.days.insert(
            (today - Days::new(6)).to_string(),
            BTreeMap::from([("a".into(), 90)]),
        );
        assert_eq!(usage.report(today, 1).apps[0].id, "b");
        assert_eq!(usage.report(today, 7).apps[0].seconds, 150);
        usage.store.excluded.insert("A".into());
        let report = usage.report(today, 7);
        assert_eq!(report.apps.len(), 1);
        assert_eq!(report.daily.iter().map(|p| p.1).sum::<u64>(), 120);
    }
}
