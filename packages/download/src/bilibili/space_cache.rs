//! UP 主合集/系列列表的短期缓存（120 秒、最多 8 个空间、按 Cookie 配置分区）。
use crate::auth::DownloadAuthSettings;
use crate::playlist::PlaylistEntry;
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

const TTL: Duration = Duration::from_secs(120);
const CAPACITY: usize = 8;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Snapshot {
    pub title: String,
    pub entries: Vec<PlaylistEntry>,
    pub warnings: Vec<String>,
}

static CACHE: Mutex<Vec<(String, Instant, Snapshot)>> = Mutex::new(Vec::new());

pub(super) fn key(mid: u64, auth: &DownloadAuthSettings) -> String {
    format!(
        "{mid}:{:?}:{}:{}:{}",
        auth.mode,
        auth.browser
            .map(|browser| browser.as_str())
            .unwrap_or_default(),
        auth.profile.as_deref().unwrap_or_default(),
        auth.cookie_file
            .as_deref()
            .and_then(|path| path.to_str())
            .unwrap_or_default()
    )
}

pub(super) fn load(key: &str) -> Option<Snapshot> {
    let mut cache = CACHE.lock().ok()?;
    cache.retain(|(_, at, _)| at.elapsed() < TTL);
    cache
        .iter()
        .find(|(cached, _, _)| cached == key)
        .map(|(_, _, snapshot)| snapshot.clone())
}

pub(super) fn store(key: String, snapshot: Snapshot) {
    if let Ok(mut cache) = CACHE.lock() {
        cache.retain(|(cached, at, _)| cached != &key && at.elapsed() < TTL);
        while cache.len() >= CAPACITY {
            cache.remove(0);
        }
        cache.push((key, Instant::now(), snapshot));
    }
}

#[cfg(test)]
pub(super) fn clear() {
    if let Ok(mut cache) = CACHE.lock() {
        cache.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::{Browser, CookieMode};

    fn snapshot(title: &str) -> Snapshot {
        Snapshot {
            title: title.into(),
            entries: Vec::new(),
            warnings: Vec::new(),
        }
    }

    #[test]
    fn caches_by_key_and_evicts_oldest() {
        clear();
        let auth = DownloadAuthSettings::default();
        let first_key = key(1, &auth);
        store(first_key.clone(), snapshot("one"));
        assert_eq!(load(&first_key), Some(snapshot("one")));
        let other = DownloadAuthSettings {
            mode: CookieMode::Browser,
            browser: Some(Browser::Chrome),
            ..Default::default()
        };
        assert_ne!(key(1, &auth), key(1, &other));
        for index in 0..CAPACITY {
            store(format!("extra-{index}"), snapshot("extra"));
        }
        assert_eq!(load(&first_key), None);
        assert!(load("extra-0").is_some());
        assert!(load(&format!("extra-{}", CAPACITY - 1)).is_some());
        clear();
    }
}
