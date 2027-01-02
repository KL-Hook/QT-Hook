use qt_hook_download::video;
use ring::digest::{SHA256, digest};
use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex, Weak},
};
use tokio::sync::{OnceCell, Semaphore};

const COVER_CACHE_LIMIT: usize = 64;
static COVERS: LazyLock<Mutex<HashMap<String, String>>> = LazyLock::new(Mutex::default);
static COVER_SLOTS: Semaphore = Semaphore::const_new(6);
type CoverRequest = OnceCell<Option<String>>;
static INFLIGHT: LazyLock<Mutex<HashMap<String, Weak<CoverRequest>>>> =
    LazyLock::new(Mutex::default);

pub(super) fn cached_cover(key: &str) -> Option<String> {
    COVERS.lock().ok()?.get(key).cloned()
}

pub(super) async fn load_cover(
    link: &str,
    thumbnail: Option<&str>,
    resized: Option<&str>,
) -> Option<String> {
    let key = resized.unwrap_or(link);
    if let Some(data) = cached_cover(key) {
        return Some(data);
    }
    let request = {
        let mut pending = INFLIGHT.lock().unwrap_or_else(|error| error.into_inner());
        pending.retain(|_, request| request.strong_count() > 0);
        if let Some(request) = pending.get(key).and_then(Weak::upgrade) {
            request
        } else {
            let request = Arc::new(OnceCell::new());
            pending.insert(key.to_owned(), Arc::downgrade(&request));
            request
        }
    };
    request
        .get_or_init(|| async {
            let data = get(key, async {
                let _permit = COVER_SLOTS.acquire().await.ok()?;
                if let Some(url) = resized
                    && let Some(data) = video::thumbnail_data(url).await
                {
                    return Some(data);
                }
                if let Some(url) = thumbnail
                    && video::thumbnail_supported(url)
                    && let Some(data) = video::thumbnail_data(url).await
                {
                    return Some(data);
                }
                if let Some(data) = video::bilibili_course_cover(link).await {
                    return Some(data);
                }
                video::youtube_cover(link).await
            })
            .await?;
            if let Ok(mut cache) = COVERS.lock() {
                if cache.len() >= COVER_CACHE_LIMIT
                    && !cache.contains_key(key)
                    && let Some(oldest) = cache.keys().next().cloned()
                {
                    cache.remove(&oldest);
                }
                cache.insert(key.to_owned(), data.clone());
            }
            Some(data)
        })
        .await
        .clone()
}

const MAX_ENTRY: u64 = 3 * 1024 * 1024;
const BUDGET: u64 = 128 * 1024 * 1024;

pub(super) async fn get(link: &str, fetch: impl Future<Output = Option<String>>) -> Option<String> {
    let Some(root) = dirs::cache_dir() else {
        return fetch.await;
    };
    let key = digest(&SHA256, link.as_bytes());
    let name: String = key.as_ref().iter().map(|b| format!("{b:02x}")).collect();
    cached(
        root.join("qt-hook/covers")
            .join(name)
            .with_extension("cover"),
        fetch,
    )
    .await
}

async fn cached(path: PathBuf, fetch: impl Future<Output = Option<String>>) -> Option<String> {
    if let Ok(meta) = tokio::fs::symlink_metadata(&path).await
        && meta.is_file()
        && meta.len() <= MAX_ENTRY
        && let Ok(bytes) = tokio::fs::read(&path).await
        && let Some((sum, data)) = bytes.split_at_checked(32)
        && digest(&SHA256, data).as_ref() == sum
        && data.starts_with(b"data:image/")
        && let Ok(data) = std::str::from_utf8(data)
    {
        return Some(data.to_owned());
    }
    let data = fetch.await?;
    let copy = data.clone();
    let _ = tokio::task::spawn_blocking(move || save(&path, &copy)).await;
    Some(data)
}

fn save(path: &Path, data: &str) -> io::Result<()> {
    let dir = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    tmp.write_all(digest(&SHA256, data.as_bytes()).as_ref())?;
    tmp.write_all(data.as_bytes())?;
    tmp.persist(path)?;
    let mut files = Vec::new();
    let mut size = 0;
    for entry in fs::read_dir(dir)?.flatten() {
        if entry.path().extension().is_some_and(|ext| ext == "cover")
            && let Ok(meta) = entry.metadata()
            && meta.is_file()
        {
            size += meta.len();
            files.push((meta.modified().ok(), entry.path(), meta.len()));
        }
    }
    if size > BUDGET {
        files.sort_unstable();
        for (_, file, len) in files {
            if size <= BUDGET {
                break;
            }
            if fs::remove_file(file).is_ok() {
                size -= len;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn offline_restart_and_corruption() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.cover");
        let image = "data:image/jpeg;base64,/9j/";
        let fetch = || async { Some(image.to_owned()) };
        assert_eq!(cached(path.clone(), fetch()).await.as_deref(), Some(image));
        assert_eq!(
            cached(path.clone(), async { panic!("不应联网") })
                .await
                .as_deref(),
            Some(image)
        );
        fs::write(&path, b"broken")?;
        assert!(cached(path.clone(), async { None }).await.is_none());
        assert_eq!(cached(path.clone(), fetch()).await.as_deref(), Some(image));
        assert_eq!(cached(path, async { None }).await.as_deref(), Some(image));
        Ok(())
    }
}
