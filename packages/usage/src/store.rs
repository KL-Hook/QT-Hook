use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    io::{ErrorKind, Write},
    path::Path,
};

use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Days, Local, NaiveDate, TimeZone};
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

const KEEP_DAYS: u64 = 62;

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Store {
    #[serde(default)]
    pub excluded: BTreeSet<String>,
    pub days: BTreeMap<String, BTreeMap<String, u64>>,
    pub names: BTreeMap<String, String>,
}

impl Store {
    pub fn load(path: &Path) -> Result<Self> {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self::default()),
            Err(error) => return Err(error.into()),
        };
        let mut store: Self = serde_json::from_slice(&bytes).context("应用用量数据格式错误")?;
        for key in store.days.keys() {
            let date = key.parse::<NaiveDate>().context("应用用量日期无效")?;
            ensure!(date.to_string() == *key, "应用用量日期格式错误");
        }
        let mut seen = BTreeSet::new();
        store.excluded = store
            .excluded
            .into_iter()
            .map(|item| item.trim().to_owned())
            .filter(|item| !item.is_empty() && seen.insert(item.to_lowercase()))
            .collect();
        store.prune(Local::now().date_naive());
        Ok(store)
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        // 即使调用方在加载失败后回退为空状态，也不能覆盖损坏的原文件。
        Self::load(path)?;
        let parent = path
            .parent()
            .filter(|dir| !dir.as_os_str().is_empty())
            .unwrap_or(Path::new("."));
        fs::create_dir_all(parent)?;
        let mut temp = NamedTempFile::new_in(parent)?;
        temp.write_all(&serde_json::to_vec(self)?)?;
        temp.as_file().sync_all()?;
        temp.persist(path)?;
        Ok(())
    }

    pub fn is_excluded(&self, id: &str, name: &str) -> bool {
        let id = id.to_lowercase();
        let name = name.to_lowercase();
        self.excluded.iter().any(|item| {
            let item = item.trim().to_lowercase();
            !item.is_empty() && (item == id || item == name)
        })
    }

    fn prune(&mut self, today: NaiveDate) {
        let first = (today - Days::new(KEEP_DAYS - 1)).to_string();
        let last = today.to_string();
        self.days.retain(|day, _| day >= &first && day <= &last);
    }

    pub fn add(&mut self, now: DateTime<Local>, seconds: u64, running: &BTreeMap<String, String>) {
        let today = now.date_naive();
        self.prune(today);
        let mut ids = Vec::new();
        for (id, name) in running {
            if !self.is_excluded(id, name) {
                self.names.insert(id.clone(), name.clone());
                ids.push(id);
            }
        }
        if ids.is_empty() || seconds == 0 {
            return;
        }

        // 从采样结束时刻倒推，按本地日界拆分，避免把夏令时切换日当成固定 24 小时。
        let mut end = now.timestamp();
        let mut remaining = seconds;
        for offset in 0..KEEP_DAYS {
            let date = today - Days::new(offset);
            let midnight = date.and_time(chrono::NaiveTime::MIN);
            let start = Local
                .from_local_datetime(&midnight)
                .earliest()
                .map(|t| t.timestamp())
                .or_else(|| {
                    // 午夜跳时：前一天最后一秒之后即为当天起点。
                    let previous = midnight.checked_sub_signed(chrono::Duration::seconds(1))?;
                    Local
                        .from_local_datetime(&previous)
                        .latest()
                        .map(|t| t.timestamp() + 1)
                });
            let Some(start) = start else { continue };
            let delta = remaining.min((end - start).max(0) as u64);
            end = start;
            if delta == 0 {
                continue;
            }
            let day = self.days.entry(date.to_string()).or_default();
            for &id in &ids {
                let total = day.entry(id.clone()).or_default();
                *total = total.saturating_add(delta);
            }
            remaining -= delta;
            if remaining == 0 {
                break;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_at_midnight_and_accumulates() -> Result<()> {
        let now = Local
            .with_ymd_and_hms(2025, 1, 1, 0, 0, 15)
            .single()
            .context("本地时间无效")?;
        let running = BTreeMap::from([("app".into(), "App".into())]);
        let mut store = Store::default();
        store.add(now, 0, &running);
        assert!(store.days.is_empty());
        assert_eq!(store.names["app"], "App");
        store.add(now, 60, &running);
        store.add(now + chrono::Duration::seconds(10), 10, &running);
        assert_eq!(store.days["2024-12-31"]["app"], 45);
        assert_eq!(store.days["2025-01-01"]["app"], 25);
        Ok(())
    }

    #[test]
    fn retains_today_and_previous_61_dates_even_without_apps() {
        let now = Local::now();
        let mut store = Store::default();
        for offset in 0..=KEEP_DAYS {
            let date = now.date_naive() - Days::new(offset);
            store.days.insert(date.to_string(), BTreeMap::new());
        }
        store.add(now, 0, &BTreeMap::new());
        assert_eq!(store.days.len(), 62);
        assert!(
            !store
                .days
                .contains_key(&(now.date_naive() - Days::new(62)).to_string())
        );
    }

    #[test]
    fn reads_legacy_settings_and_excludes_exact_ids_or_names() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("usage.json");
        fs::write(
            &path,
            r#"{"enabled":true,"sample_minutes":5,"excluded":[" Edit ","EDIT","browser.desktop"," "],"days":{},"names":{}}"#,
        )?;
        let mut store = Store::load(&path)?;
        assert_eq!(store.excluded.len(), 2);
        store.add(
            Local::now(),
            20,
            &BTreeMap::from([
                ("Browser.desktop".into(), "Web".into()),
                ("text".into(), "edit".into()),
                ("code".into(), "Editor".into()),
            ]),
        );
        store.save(&path)?;
        let saved = Store::load(&path)?;
        assert_eq!(
            saved.names,
            BTreeMap::from([("code".into(), "Editor".into())])
        );
        assert_eq!(saved.days, store.days);
        Ok(())
    }

    #[test]
    fn missing_is_empty_but_corrupt_is_not_overwritten() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("nested/usage.json");
        let store = Store::load(&path)?;
        assert!(store.days.is_empty());
        store.save(&path)?;
        for contents in ["{", "{}", r#"{"days":{"invalid":{}},"names":{}}"#] {
            fs::write(&path, contents)?;
            assert!(Store::load(&path).is_err());
            assert!(store.save(&path).is_err());
            assert_eq!(fs::read_to_string(&path)?, contents);
        }
        Ok(())
    }
}
