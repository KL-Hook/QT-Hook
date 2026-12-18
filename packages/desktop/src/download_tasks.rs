//! 下载任务状态、后台清晰度探测与手动清晰度选择。
use dioxus::prelude::*;
use qt_hook_download::{
    Error, Job, State,
    auth::DownloadAuthSettings,
    media::{Format, Media},
    video::{self, PreviewFormat, VideoPreview},
};
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{OnceCell, Semaphore};

const PREVIEW_TTL: Duration = Duration::from_secs(300);
const PREVIEW_CACHE_LIMIT: usize = 32;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PreviewState {
    Probing,
    Done,
    NeedsAuth,
    Failed,
}

#[derive(Clone)]
pub(super) struct Task {
    pub id: u64,
    pub job: Job,
    pub url: String,
    pub format: Format,
    pub quality: Option<u16>,
    pub heights: Vec<u16>,
    pub formats: Vec<PreviewFormat>,
    pub selected_height: Option<u16>,
    pub selected_format_id: Option<String>,
    probe: Option<dioxus::core::Task>,
    pub preview: PreviewState,
}

impl PartialEq for Task {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.preview == other.preview
            && self.selected_height == other.selected_height
            && self.selected_format_id == other.selected_format_id
            && self.heights == other.heights
            && self.formats == other.formats
    }
}

impl Task {
    pub fn new(job: Job, url: String, media: &Media) -> Self {
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            job,
            url,
            format: media.format,
            quality: media.height,
            heights: Vec::new(),
            formats: Vec::new(),
            selected_height: None,
            selected_format_id: None,
            probe: None,
            preview: PreviewState::Probing,
        }
    }

    pub fn is_audio(&self) -> bool {
        self.format.is_audio()
    }

    pub fn can_change_resolution(&self) -> bool {
        !self.is_audio()
            && matches!(
                self.job.state(),
                State::Waiting | State::Paused | State::Failed(_)
            )
    }

    pub fn media(&self) -> Media {
        let (height, format_id, exact) = if let Some(id) = &self.selected_format_id {
            let height = self
                .formats
                .iter()
                .find(|format| &format.id == id)
                .map(|format| format.height)
                .or(self.selected_height);
            (height, Some(id.clone()), true)
        } else if let Some(height) = self.selected_height {
            (Some(height), None, true)
        } else {
            (self.quality, None, false)
        };
        Media {
            format: self.format,
            height,
            format_id,
            exact_height: exact,
        }
    }

    pub fn visible_formats(&self) -> Vec<PreviewFormat> {
        self.formats
            .iter()
            .filter(|format| {
                self.format == Format::Mkv
                    || format.ext.is_empty()
                    || format.ext.eq_ignore_ascii_case(self.format.ext())
            })
            .cloned()
            .collect()
    }

    pub fn set_resolution(&mut self, value: &str) {
        match value {
            "auto" | "" => {
                self.selected_height = None;
                self.selected_format_id = None;
            }
            value if value.starts_with("id:") => {
                let id = &value[3..];
                if let Some(format) = self.formats.iter().find(|format| format.id == id) {
                    self.selected_height = Some(format.height);
                    self.selected_format_id = Some(format.id.clone());
                }
            }
            value => {
                if let Some(height) = value
                    .strip_suffix('p')
                    .and_then(|height| height.parse::<u16>().ok())
                    && self.heights.contains(&height)
                {
                    self.selected_height = Some(height);
                    self.selected_format_id = None;
                }
            }
        }
        self.job.update_media(self.media());
    }

    pub fn apply_preview(&mut self, preview: VideoPreview) {
        let selected = self
            .selected_format_id
            .as_ref()
            .and_then(|id| preview.formats.iter().find(|format| &format.id == id));
        let height_kept = self
            .selected_height
            .filter(|height| preview.heights.contains(height));
        let by_height = height_kept.and_then(|height| {
            preview.formats.iter().find(|format| {
                format.height == height
                    && (self.format == Format::Mkv
                        || format.ext.is_empty()
                        || format.ext.eq_ignore_ascii_case(self.format.ext()))
            })
        });
        let picked = selected.or(by_height);
        self.selected_height = picked.map(|format| format.height).or(height_kept);
        self.selected_format_id = picked.map(|format| format.id.clone());
        self.heights = preview.heights;
        self.formats = preview.formats;
        self.preview = PreviewState::Done;
        self.job
            .update_preview(preview.title, preview.thumbnail, preview.duration);
        self.job.update_media(self.media());
    }

    pub fn cancel_probe(&mut self) {
        if let Some(probe) = self.probe.take() {
            probe.cancel();
        }
    }

    fn retry_preview(&mut self) {
        self.cancel_probe();
        self.preview = PreviewState::Probing;
        self.heights.clear();
        self.formats.clear();
        self.selected_height = None;
        self.selected_format_id = None;
        self.job.update_media(self.media());
    }
}

pub(super) fn effective_quality(
    preset: Option<u16>,
    heights: &[u16],
    selected_height: Option<u16>,
) -> Option<u16> {
    if let Some(height) = selected_height.filter(|height| heights.contains(height)) {
        return Some(height);
    }
    match preset {
        None => heights.iter().copied().max(),
        Some(limit) => heights
            .iter()
            .copied()
            .filter(|height| *height <= limit)
            .max(),
    }
}

struct CachedPreview {
    preview: VideoPreview,
    at: Instant,
}

fn cache() -> &'static Mutex<HashMap<String, CachedPreview>> {
    static CACHE: OnceLock<Mutex<HashMap<String, CachedPreview>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

static AUTH_EPOCH: AtomicU64 = AtomicU64::new(0);

fn preview_key(url: &str, auth: &DownloadAuthSettings) -> String {
    // 回切同一配置也不复用旧探测。
    let epoch = AUTH_EPOCH.load(Ordering::Relaxed);
    format!(
        "{epoch}:{url}\n{:?}|{}|{}|{}",
        auth.mode,
        auth.browser.map(|browser| browser.as_str()).unwrap_or(""),
        auth.profile.as_deref().unwrap_or(""),
        auth.cookie_file
            .as_deref()
            .and_then(|path| path.to_str())
            .unwrap_or("")
    )
}

fn invalidate_previews() {
    AUTH_EPOCH.fetch_add(1, Ordering::Relaxed);
    if let Ok(mut cache) = cache().lock() {
        cache.clear();
    }
    if let Ok(mut pending) = inflight().lock() {
        pending.clear();
    }
}

fn cached(url: &str) -> Option<VideoPreview> {
    let mut cache = cache().lock().ok()?;
    cache.retain(|_, entry| entry.at.elapsed() < PREVIEW_TTL);
    cache.get(url).map(|entry| entry.preview.clone())
}

fn store(url: &str, preview: &VideoPreview) {
    if preview.heights.is_empty() && preview.formats.is_empty() {
        return;
    }
    if let Ok(mut cache) = cache().lock() {
        cache.retain(|_, entry| entry.at.elapsed() < PREVIEW_TTL);
        if cache.len() >= PREVIEW_CACHE_LIMIT
            && !cache.contains_key(url)
            && let Some(key) = cache.keys().next().cloned()
        {
            cache.remove(&key);
        }
        cache.insert(
            url.to_owned(),
            CachedPreview {
                preview: preview.clone(),
                at: Instant::now(),
            },
        );
    }
}

const COVER_CACHE_LIMIT: usize = 64;

fn covers() -> &'static Mutex<HashMap<String, String>> {
    static COVERS: OnceLock<Mutex<HashMap<String, String>>> = OnceLock::new();
    COVERS.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 已加载的封面 data URL，供任务卡重挂载时直接复用，避免重复请求和闪烁。
pub(super) fn cached_cover(link: &str) -> Option<String> {
    covers().lock().ok()?.get(link).cloned()
}

fn store_cover(link: &str, data: &str) {
    if let Ok(mut cache) = covers().lock() {
        if cache.len() >= COVER_CACHE_LIMIT
            && !cache.contains_key(link)
            && let Some(key) = cache.keys().next().cloned()
        {
            cache.remove(&key);
        }
        cache.insert(link.to_owned(), data.to_owned());
    }
}

/// 通过应用代理获取封面并缓存；YouTube 缩略图失效时回退到按视频 ID 构造的地址。
pub(super) async fn load_cover(link: String, thumbnail: Option<String>) -> Option<String> {
    if let Some(data) = cached_cover(&link) {
        return Some(data);
    }
    let supported = thumbnail.as_deref().is_some_and(video::thumbnail_supported);
    if !supported && !video::is_youtube_link(&link) {
        return None;
    }
    let data = match thumbnail.as_deref() {
        Some(url) if supported => match video::thumbnail_data(url).await {
            Some(data) => Some(data),
            None => video::youtube_cover(&link).await,
        },
        _ => video::youtube_cover(&link).await,
    };
    if let Some(data) = &data {
        store_cover(&link, data);
    }
    data
}

type PreviewResult = Result<VideoPreview, Error>;

type Probe = Arc<OnceCell<PreviewResult>>;
fn inflight() -> &'static Mutex<HashMap<String, Probe>> {
    static INFLIGHT: OnceLock<Mutex<HashMap<String, Probe>>> = OnceLock::new();
    INFLIGHT.get_or_init(|| Mutex::new(HashMap::new()))
}

/// 同一链接只启动一次 yt-dlp，并发请求（预热与任务卡）共用同一个结果。
async fn resolve_preview(
    url: &str,
    tools: &std::path::Path,
    auth: &DownloadAuthSettings,
    slots: &Semaphore,
    key: String,
) -> PreviewResult {
    if let Some(preview) = cached(&key) {
        return Ok(preview);
    }
    let cell = {
        let mut map = inflight().lock().unwrap_or_else(|error| error.into_inner());
        map.entry(key.clone())
            .or_insert_with(|| Arc::new(OnceCell::new()))
            .clone()
    };
    // 最后一个等待者退出时清理，包括页面卸载和请求取消。
    struct Pending<'a>(&'a str, Probe);
    impl Drop for Pending<'_> {
        fn drop(&mut self) {
            let mut map = inflight().lock().unwrap_or_else(|e| e.into_inner());
            if Arc::strong_count(&self.1) == 2
                && map.get(self.0).is_some_and(|p| Arc::ptr_eq(p, &self.1))
            {
                map.remove(self.0);
            }
        }
    }
    let pending = Pending(&key, cell);
    pending
        .1
        .get_or_init(|| async {
            let Ok(_permit) = slots.acquire().await else {
                return Err(Error::Queue);
            };
            if let Some(preview) = cached(&key) {
                return Ok(preview);
            }
            let result = video::probe(url, tools, auth).await;
            if let Ok(preview) = &result {
                store(&key, preview);
            }
            result
        })
        .await
        .clone()
}

/// 入队前预热探测（解析列表的同时启动 yt-dlp），任务卡可直接复用同一次探测。
pub(super) fn prewarm_preview(
    url: String,
    tools: PathBuf,
    auth: DownloadAuthSettings,
    slots: Arc<Semaphore>,
) {
    let key = preview_key(&url, &auth);
    spawn(async move {
        let _ = resolve_preview(&url, &tools, &auth, &slots, key).await;
    });
}

pub(super) fn refresh_previews(
    tasks: Signal<Vec<Task>>,
    auth: DownloadAuthSettings,
    tools: PathBuf,
    slots: Arc<Semaphore>,
) {
    invalidate_previews();
    let retry: Vec<_> = tasks
        .peek()
        .iter()
        .filter(|task| !matches!(task.job.state(), State::Done | State::Cancelled))
        .map(|task| task.id)
        .collect();
    for id in retry {
        spawn_preview(tasks, id, tools.clone(), auth.clone(), slots.clone());
    }
}

/// 后台探测任务信息与清晰度；同一链接缓存 5 分钟，最多同时探测 3 个任务。
pub(super) fn spawn_preview(
    mut tasks: Signal<Vec<Task>>,
    id: u64,
    tools: PathBuf,
    auth: DownloadAuthSettings,
    slots: Arc<Semaphore>,
) {
    let mut target = tasks;
    let mut list = tasks.write();
    let Some(task) = list.iter_mut().find(|task| task.id == id) else {
        return;
    };
    task.retry_preview();
    let url = task.url.clone();
    let key = preview_key(&url, &auth);
    task.probe = Some(dioxus::core::spawn_forever(async move {
        let result = resolve_preview(&url, &tools, &auth, &slots, key).await;
        let Ok(mut list) = target.try_write() else {
            return;
        };
        let Some(task) = list.iter_mut().find(|task| task.id == id) else {
            return;
        };
        task.probe = None;
        if matches!(task.job.state(), State::Done | State::Cancelled) {
            return;
        }
        match result {
            Ok(preview) => task.apply_preview(preview),
            Err(Error::Auth) => task.preview = PreviewState::NeedsAuth,
            Err(_) => task.preview = PreviewState::Failed,
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn task(quality: Option<u16>) -> Result<(tokio::runtime::Runtime, Task), String> {
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        let dir = tempfile::tempdir().map_err(|error| error.to_string())?;
        let task = runtime.block_on(async {
            let queue = qt_hook_download::Queue::start(
                qt_hook_download::history::History::start(dir.path().join("history.json")),
                dir.path().join("tools"),
                dir.path().join("download-auth.json"),
            );
            queue.pause(true);
            let media = Media {
                format: Format::Mp4,
                height: quality,
                format_id: None,
                exact_height: false,
            };
            let job = queue
                .add(
                    &qt_hook_download::media::Entry {
                        title: String::new(),
                        url: "https://example.org/v".into(),
                        thumbnail: None,
                        duration: None,
                    },
                    dir.path().to_path_buf(),
                    0,
                    media.clone(),
                )
                .map_err(|error| format!("{error:?}"))?;
            Ok::<_, String>(Task::new(job, "https://example.org/v".into(), &media))
        })?;
        Ok((runtime, task))
    }

    #[test]
    fn auth_change_discards_success_and_late_cache_writes() -> Result<(), String> {
        let (_runtime, mut task) = task(Some(720))?;
        let auth = DownloadAuthSettings::default();
        let old = preview_key(&task.url, &auth);
        let preview = VideoPreview {
            title: None,
            thumbnail: None,
            duration: None,
            heights: vec![1080],
            formats: vec![],
        };
        store(&old, &preview);
        task.apply_preview(preview.clone());
        task.set_resolution("1080p");
        assert!(task.media().exact_height);
        invalidate_previews();
        assert!(cached(&old).is_none());
        store(&old, &preview);
        assert!(cached(&preview_key(&task.url, &auth)).is_none());
        task.retry_preview();
        assert!(task.heights.is_empty() && !task.media().exact_height);
        assert_eq!(task.preview, PreviewState::Probing);
        Ok(())
    }

    #[test]
    fn card_detects_preview_and_selection_changes() -> Result<(), String> {
        let (_runtime, original) = task(None)?;
        let mut next = original.clone();
        assert!(next == original);
        next.preview = PreviewState::Failed;
        assert!(next != original);
        next.preview = original.preview;
        next.heights.push(720);
        let before = next.clone();
        next.set_resolution("720p");
        assert!(next != before);
        Ok(())
    }

    #[test]
    fn computes_effective_quality_from_preset_and_heights() {
        let heights = [2160, 1080, 720, 360];
        assert_eq!(effective_quality(Some(1080), &heights, None), Some(1080));
        assert_eq!(effective_quality(Some(1440), &heights, None), Some(1080));
        assert_eq!(effective_quality(Some(240), &heights, None), None);
        assert_eq!(effective_quality(None, &heights, None), Some(2160));
        assert_eq!(
            effective_quality(Some(1080), &heights, Some(720)),
            Some(720)
        );
    }

    #[test]
    fn selects_format_and_keeps_manual_choice_across_preview() -> Result<(), String> {
        let (_runtime, mut task) = task(Some(1080))?;
        let preview = VideoPreview {
            title: Some("示例".into()),
            thumbnail: Some("https://i0.hdslb.com/a.jpg".into()),
            duration: Some(61.0),
            heights: vec![1080, 720],
            formats: vec![
                PreviewFormat {
                    id: "30080".into(),
                    height: 1080,
                    label: "1080P60".into(),
                    ext: "mp4".into(),
                },
                PreviewFormat {
                    id: "64".into(),
                    height: 720,
                    label: "720P".into(),
                    ext: "mp4".into(),
                },
            ],
        };
        task.apply_preview(preview.clone());
        assert_eq!(task.preview, PreviewState::Done);
        assert_eq!(task.job.data().title, "示例");
        let auto = task.media();
        assert_eq!(
            (auto.height, auto.format_id, auto.exact_height),
            (Some(1080), None, false)
        );
        task.set_resolution("id:30080");
        let picked = task.media();
        assert_eq!(
            (
                picked.height,
                picked.format_id.as_deref(),
                picked.exact_height
            ),
            (Some(1080), Some("30080"), true)
        );
        task.set_resolution("720p");
        assert_eq!(task.media().height, Some(720));
        assert_eq!(task.media().format_id, None);
        task.apply_preview(preview);
        assert_eq!(task.selected_height, Some(720));
        assert_eq!(task.selected_format_id.as_deref(), Some("64"));
        task.set_resolution("auto");
        let reset = task.media();
        assert_eq!(
            (reset.height, reset.format_id.as_deref(), reset.exact_height),
            (Some(1080), None, false)
        );
        Ok(())
    }
}
