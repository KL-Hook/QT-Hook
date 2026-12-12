use super::{PlaylistEntry, PlaylistError, PlaylistPreview, paginate_entries};
use crate::download_auth::DownloadAuthSettings;
use sha2::{Digest, Sha256};
use std::{
    collections::VecDeque,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const TTL: Duration = Duration::from_secs(120);
const CAPACITY: usize = 8;
const MAX_ENTRIES: usize = 10_000;

pub(super) struct Snapshot {
    pub(super) entries: Vec<PlaylistEntry>,
    pub(super) warnings: Vec<String>,
}

impl Snapshot {
    pub(super) fn page(
        &self,
        mid: u64,
        start: usize,
        limit: usize,
    ) -> Result<PlaylistPreview, &'static str> {
        let mut page = paginate_entries(
            format!("UP 主 {mid} 的合集与系列"),
            &self.entries,
            start,
            limit,
        )?;
        page.warnings.clone_from(&self.warnings);
        Ok(page)
    }
}

#[derive(PartialEq, Eq, Clone, Copy)]
struct Key {
    mid: u64,
    scope: [u8; 32],
}

struct Slot {
    key: Key,
    created: Instant,
    snapshot: Option<Arc<Snapshot>>,
}

#[derive(Default)]
struct Cache(VecDeque<Slot>);

impl Cache {
    fn lookup(&mut self, key: Key, start: usize, now: Instant) -> Option<Arc<Snapshot>> {
        self.0.retain(|slot| now.duration_since(slot.created) < TTL);
        if let Some(index) = self.0.iter().position(|slot| slot.key == key) {
            if start > 1 {
                return self.0[index].snapshot.clone();
            }
            self.0.remove(index);
        }
        if self.0.len() == CAPACITY {
            self.0.pop_front();
        }
        self.0.push_back(Slot {
            key,
            created: now,
            snapshot: None,
        });
        None
    }
}

pub(super) async fn load(
    mid: u64,
    auth: &DownloadAuthSettings,
    start: usize,
    fetch: impl Future<Output = Result<Snapshot, PlaylistError>>,
) -> Result<Arc<Snapshot>, PlaylistError> {
    static CACHE: Mutex<Cache> = Mutex::new(Cache(VecDeque::new()));
    // The space API uses an anonymous client. Partition by auth configuration as well,
    // without keeping browser profile or cookie file paths in the cache.
    let Ok(settings) = serde_json::to_vec(auth) else {
        return fetch.await.map(Arc::new);
    };
    let key = Key {
        mid,
        scope: Sha256::digest(settings).into(),
    };
    let created = {
        let mut cache = CACHE.lock().unwrap_or_else(|err| err.into_inner());
        if let Some(snapshot) = cache.lookup(key, start, Instant::now()) {
            return Ok(snapshot);
        }
        cache.0.iter().find(|slot| slot.key == key).unwrap().created
    };
    let snapshot = Arc::new(fetch.await?);
    if (1..=MAX_ENTRIES).contains(&snapshot.entries.len()) {
        let mut cache = CACHE.lock().unwrap_or_else(|err| err.into_inner());
        // A slow response must not replace a newer first-page refresh.
        if let Some(slot) = cache
            .0
            .iter_mut()
            .find(|slot| slot.key == key && slot.created == created)
        {
            slot.snapshot.get_or_insert_with(|| snapshot.clone());
        }
    }
    Ok(snapshot)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snapshot() -> Snapshot {
        Snapshot {
            entries: (1..=3)
                .map(|i| PlaylistEntry {
                    index: 0,
                    id: i.to_string(),
                    title: String::new(),
                    url: String::new(),
                    duration: None,
                })
                .collect(),
            warnings: vec!["partial".into()],
        }
    }

    #[test]
    fn later_pages_reuse_snapshot_until_refresh() {
        tauri::async_runtime::block_on(async {
            let auth = DownloadAuthSettings::default();
            let first = load(42, &auth, 1, async { Ok(snapshot()) }).await.unwrap();
            let next = load(42, &auth, 2, async { panic!("unexpected fetch") })
                .await
                .unwrap();
            assert!(Arc::ptr_eq(&first, &next));
            let page = next.page(42, 2, 1).unwrap();
            assert_eq!(page.total, 3);
            assert_eq!(page.next_start, Some(3));
            assert_eq!(page.entries[0].index, 2);
            assert_eq!(page.entries[0].id, "2");
            assert_eq!(page.warnings, ["partial"]);
            assert_eq!(first.entries[1].index, 0);
            let other = serde_json::from_str(r#"{"mode":"browser","browser":"firefox"}"#).unwrap();
            let isolated = load(42, &other, 2, async { Ok(snapshot()) }).await.unwrap();
            assert!(!Arc::ptr_eq(&first, &isolated));
            let refreshed = load(42, &auth, 1, async { Ok(snapshot()) }).await.unwrap();
            assert!(!Arc::ptr_eq(&first, &refreshed));
        });
    }

    #[test]
    fn cache_expires_and_evicts_oldest() {
        let mut cache = Cache::default();
        let now = Instant::now();
        let key = Key {
            mid: 1,
            scope: [0; 32],
        };
        cache.lookup(key, 1, now);
        cache.0[0].snapshot = Some(Arc::new(snapshot()));
        assert!(cache.lookup(key, 2, now + TTL).is_none());
        for mid in 2..=CAPACITY as u64 + 1 {
            cache.lookup(Key { mid, ..key }, 1, now + TTL);
        }
        assert_eq!(cache.0.len(), CAPACITY);
        assert_eq!(cache.0[0].key.mid, 2);
    }
}
