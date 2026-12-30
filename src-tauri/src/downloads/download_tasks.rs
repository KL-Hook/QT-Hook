//! 下载任务状态、后台清晰度探测与手动清晰度选择。
use qt_hook_download::{
    Error, Job, State,
    auth::{Browser, CookieIssue, CookieMode, DownloadAuthSettings},
    media::{Format, Media},
    video::{self, PreviewFormat, ProbeDiagnostics, VideoMetadata, VideoPreview},
};
use serde::Serialize;
use std::{
    collections::{HashMap, VecDeque},
    path::PathBuf,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::{OnceCell, Semaphore, watch};

const PREVIEW_TTL: Duration = Duration::from_secs(300);
const PREVIEW_CACHE_LIMIT: usize = 32;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
pub(super) const DIAGNOSTICS_LIMIT: usize = 64;

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ProbeTrigger {
    Added,
    AuthChanged,
    DownloadRetry,
    ManualProbe,
}

#[derive(Clone, Serialize)]
pub(super) struct Diagnostic {
    at: String,
    attempt: u64,
    #[serde(flatten)]
    event: DiagnosticEvent,
}

#[derive(Clone, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
enum DiagnosticEvent {
    PreviewStarted {
        trigger: ProbeTrigger,
        auth_mode: CookieMode,
        browser: Option<Browser>,
        force_cookie_refresh: bool,
    },
    PreviewFinished {
        source: &'static str,
        elapsed_ms: u64,
        outcome: &'static str,
        cookie_issue: Option<CookieIssue>,
        native_cookie_issue: Option<CookieIssue>,
        error: Option<Error>,
        format_count: usize,
        max_height: Option<u16>,
        native_outcome: Option<&'static str>,
        fallback_outcome: Option<&'static str>,
    },
    PreviewCancelled,
}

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
    pub created_at: i64,
    pub job: Job,
    pub url: String,
    pub format: Format,
    pub quality: Option<u16>,
    pub heights: Vec<u16>,
    pub formats: Vec<PreviewFormat>,
    pub selected_height: Option<u16>,
    pub selected_format_id: Option<String>,
    pub selection_fallback: bool,
    pub cookie_issue: Option<CookieIssue>,
    probe: Option<tokio::task::AbortHandle>,
    probe_generation: u64,
    metadata_revision: u64,
    pub diagnostic_revision: u64,
    pub diagnostics: VecDeque<Diagnostic>,
    pub preview: PreviewState,
}

#[cfg(test)]
impl PartialEq for Task {
    fn eq(&self, other: &Self) -> bool {
        self.id == other.id
            && self.metadata_revision == other.metadata_revision
            && self.selection_fallback == other.selection_fallback
            && self.cookie_issue == other.cookie_issue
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
            created_at: chrono::Utc::now().timestamp(),
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            job,
            url,
            format: media.format,
            quality: media.height,
            heights: Vec::new(),
            formats: Vec::new(),
            selected_height: None,
            selected_format_id: None,
            selection_fallback: false,
            cookie_issue: None,
            probe: None,
            probe_generation: 0,
            metadata_revision: 0,
            diagnostic_revision: 0,
            diagnostics: VecDeque::new(),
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

    pub(super) fn automatic_format(&self) -> Option<&PreviewFormat> {
        if self.is_audio() {
            return None;
        }
        // 探测结果已按分辨率和码率降序排列，优先匹配目标容器和画质上限。
        let capped = || {
            self.formats
                .iter()
                .filter(|f| self.quality.is_none_or(|max| f.height <= max))
        };
        capped()
            .find(|f| self.matches_container(f))
            .or_else(|| capped().next())
    }

    pub fn media(&self) -> Media {
        Media {
            format: self.format,
            height: self.selected_height.or(self.quality),
            format_id: self.selected_format_id.clone().or_else(|| {
                if self.selected_height.is_some() {
                    return None;
                }
                self.automatic_format().map(|f| f.id.clone())
            }),
            exact_height: self.selected_height.is_some(),
        }
    }

    fn matches_container(&self, format: &PreviewFormat) -> bool {
        self.format == Format::Mkv
            || format.ext.is_empty()
            || format.ext.eq_ignore_ascii_case(self.format.ext())
    }

    pub fn visible_formats(&self) -> Vec<PreviewFormat> {
        self.formats
            .iter()
            .filter(|format| self.matches_container(format))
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
        self.selection_fallback = false;
        self.job.update_media(self.media());
    }

    pub fn apply_preview(&mut self, preview: VideoPreview) {
        self.heights = preview.heights;
        self.formats = preview.formats;
        if let Some(height) = self.selected_height {
            let options = self.visible_formats();
            let same_height = |f: &&PreviewFormat| f.height == height;
            let picked = options
                .iter()
                .filter(same_height)
                .find(|f| Some(&f.id) == self.selected_format_id.as_ref())
                .or_else(|| options.iter().find(same_height));
            let id = picked.map(|f| f.id.clone());
            if picked.is_none() && !(self.formats.is_empty() && self.heights.contains(&height)) {
                self.selected_height = None;
            }
            self.selection_fallback |= self.selected_height.is_none()
                || (self.selected_format_id.is_some() && self.selected_format_id != id);
            self.selected_format_id = id;
        }
        self.preview = PreviewState::Done;
        self.cookie_issue = preview.cookie_issue;
        self.job
            .update_preview(preview.title, preview.thumbnail, preview.duration);
        self.job.update_media(self.media());
    }

    fn apply_metadata(&mut self, metadata: VideoMetadata) {
        self.job
            .update_preview(Some(metadata.title), metadata.thumbnail, metadata.duration);
        self.metadata_revision += 1;
    }

    fn record(&mut self, event: DiagnosticEvent) {
        if self.diagnostics.len() == DIAGNOSTICS_LIMIT {
            self.diagnostics.pop_front();
        }
        self.diagnostic_revision += 1;
        self.diagnostics.push_back(Diagnostic {
            at: chrono::Local::now().to_rfc3339_opts(chrono::SecondsFormat::Millis, false),
            attempt: self.probe_generation,
            event,
        });
    }

    pub fn cancel_probe(&mut self) {
        if let Some(probe) = self.probe.take() {
            probe.abort();
            self.record(DiagnosticEvent::PreviewCancelled);
        }
        self.probe_generation += 1;
    }

    fn retry_preview(&mut self) {
        self.cancel_probe();
        self.preview = PreviewState::Probing;
        self.cookie_issue = None;
        self.heights.clear();
        self.formats.clear();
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

pub(super) fn invalidate_previews() {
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
    let empty = preview.heights.is_empty() && preview.formats.is_empty();
    if empty || preview.cookie_issue.is_some() {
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

type PreviewResult = Result<VideoPreview, Error>;
type ResolvedPreview = (PreviewResult, ProbeDiagnostics, &'static str);

struct Probe {
    metadata: watch::Sender<Option<VideoMetadata>>,
    result: OnceCell<ResolvedPreview>,
}

fn inflight() -> &'static Mutex<HashMap<String, Arc<Probe>>> {
    static INFLIGHT: OnceLock<Mutex<HashMap<String, Arc<Probe>>>> = OnceLock::new();
    INFLIGHT.get_or_init(|| Mutex::new(HashMap::new()))
}

struct Pending<'a>(&'a str, Arc<Probe>);

impl<'a> Pending<'a> {
    fn new(key: &'a str) -> Self {
        let mut map = inflight().lock().unwrap_or_else(|error| error.into_inner());
        let probe = map.entry(key.to_owned()).or_insert_with(|| {
            Arc::new(Probe {
                metadata: watch::channel(None).0,
                result: OnceCell::new(),
            })
        });
        Self(key, probe.clone())
    }
}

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

async fn resolve_preview(
    url: &str,
    tools: &std::path::Path,
    auth: &DownloadAuthSettings,
    slots: &Semaphore,
    pending: &Pending<'_>,
    force_cookie_refresh: bool,
) -> ResolvedPreview {
    let key = pending.0;
    if !force_cookie_refresh && let Some(preview) = cached(key) {
        return (Ok(preview), ProbeDiagnostics::default(), "cache");
    }
    let mut ran = false;
    let (result, diagnostics, source) = pending
        .1
        .result
        .get_or_init(|| async {
            ran = true;
            let Ok(_permit) = slots.acquire().await else {
                return (Err(Error::Queue), ProbeDiagnostics::default(), "queue");
            };
            if !force_cookie_refresh && let Some(preview) = cached(key) {
                return (Ok(preview), ProbeDiagnostics::default(), "cache");
            }
            let (result, diagnostics) =
                video::probe(url, tools, auth, force_cookie_refresh, |metadata| {
                    pending.1.metadata.send_if_modified(|current| {
                        if current.as_ref() == Some(&metadata) {
                            return false;
                        }
                        *current = Some(metadata);
                        true
                    });
                })
                .await;
            if let Ok(preview) = &result {
                store(key, preview);
            }
            (result, diagnostics, "live")
        })
        .await
        .clone();
    let source = if !ran && source == "live" {
        "shared"
    } else {
        source
    };
    (result, diagnostics, source)
}

/// 后台探测任务信息与清晰度；同一链接缓存 5 分钟，最多同时探测 3 个任务。
pub(super) fn spawn_preview(
    tasks: &Arc<Mutex<Vec<Task>>>,
    id: u64,
    tools: PathBuf,
    auth: DownloadAuthSettings,
    slots: Arc<Semaphore>,
    force_cookie_refresh: bool,
    trigger: ProbeTrigger,
) {
    // 原页面信号改为进程级任务列表；探测仅弱引用列表，避免持有整个服务。
    let target = Arc::downgrade(tasks);
    let mut list = tasks.lock().unwrap_or_else(|e| e.into_inner());
    let Some(task) = list.iter_mut().find(|task| task.id == id) else {
        return;
    };
    task.retry_preview();
    let started = Instant::now();
    task.record(DiagnosticEvent::PreviewStarted {
        trigger,
        auth_mode: auth.mode,
        browser: auth.browser.filter(|_| auth.mode == CookieMode::Browser),
        force_cookie_refresh: force_cookie_refresh && auth.mode == CookieMode::Browser,
    });
    let url = task.url.clone();
    let key = preview_key(&url, &auth);
    let generation = task.probe_generation;
    let epoch = AUTH_EPOCH.load(Ordering::Relaxed);
    task.probe = Some(
        tokio::spawn(async move {
            let pending = Pending::new(&key);
            let mut updates = pending.1.metadata.subscribe();
            updates.mark_changed();
            let result =
                resolve_preview(&url, &tools, &auth, &slots, &pending, force_cookie_refresh);
            tokio::pin!(result);
            let result = loop {
                tokio::select! {
                    biased;
                    Ok(()) = updates.changed() => {
                        let metadata = updates.borrow_and_update().clone();
                        if let Some(metadata) = metadata {
                            let Some(list) = target.upgrade() else { return };
                            let mut list = list.lock().unwrap_or_else(|e| e.into_inner());
                            let Some(task) = active_probe(&mut list, id, generation, epoch) else {
                                return;
                            };
                            task.apply_metadata(metadata);
                        }
                    }
                    result = &mut result => break result,
                }
            };
            let Some(list) = target.upgrade() else { return };
            let mut list = list.lock().unwrap_or_else(|e| e.into_inner());
            let Some(task) = active_probe(&mut list, id, generation, epoch) else {
                return;
            };
            if matches!(updates.has_changed(), Ok(true))
                && let Some(metadata) = updates.borrow_and_update().clone()
            {
                task.apply_metadata(metadata);
            }
            task.probe = None;
            let (result, diagnostics, source) = result;
            let preview = result.as_ref().ok();
            let cookie_issue = preview.and_then(|p| p.cookie_issue);
            let max_height = preview.and_then(|p| p.heights.iter().copied().max());
            let format_count = preview.map_or(0, |p| p.formats.len());
            let outcome = match preview {
                None => "failed",
                Some(_) if max_height.is_none() && format_count == 0 => "no_formats",
                Some(_) if cookie_issue.is_some() => "limited",
                Some(_) => "ready",
            };
            task.record(DiagnosticEvent::PreviewFinished {
                source,
                elapsed_ms: started.elapsed().as_millis().try_into().unwrap_or(u64::MAX),
                outcome,
                cookie_issue,
                native_cookie_issue: diagnostics.native_cookie_issue,
                error: result.as_ref().err().copied(),
                format_count,
                max_height,
                native_outcome: diagnostics.native_outcome,
                fallback_outcome: diagnostics.fallback_outcome,
            });
            match result {
                Ok(preview) => task.apply_preview(preview),
                Err(Error::Auth) => task.preview = PreviewState::NeedsAuth,
                Err(_) => task.preview = PreviewState::Failed,
            }
        })
        .abort_handle(),
    );
}

fn active_probe(tasks: &mut [Task], id: u64, generation: u64, epoch: u64) -> Option<&mut Task> {
    if AUTH_EPOCH.load(Ordering::Relaxed) != epoch {
        return None;
    }
    tasks.iter_mut().find(|task| {
        task.id == id
            && task.probe_generation == generation
            && !matches!(task.job.state(), State::Done | State::Cancelled)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diagnostics_are_bounded_and_only_serialize_safe_fields() -> Result<(), String> {
        let (_runtime, mut task) = task(None)?;
        task.url = "https://example.org/v?token=not-for-logs".into();
        task.probe_generation = 1;
        for _ in 0..DIAGNOSTICS_LIMIT {
            task.record(DiagnosticEvent::PreviewCancelled);
        }
        task.probe_generation = 2;
        task.record(DiagnosticEvent::PreviewFinished {
            source: "live",
            elapsed_ms: 123,
            outcome: "limited",
            cookie_issue: Some(CookieIssue::Decrypt),
            native_cookie_issue: Some(CookieIssue::Decrypt),
            error: None,
            format_count: 2,
            max_height: Some(480),
            native_outcome: Some("limited"),
            fallback_outcome: Some("auth_error"),
        });
        let value = serde_json::to_value(&task.diagnostics).map_err(|e| e.to_string())?;
        assert_eq!(task.diagnostics.len(), DIAGNOSTICS_LIMIT);
        assert_eq!(task.diagnostic_revision, DIAGNOSTICS_LIMIT as u64 + 1);
        let last = &value[DIAGNOSTICS_LIMIT - 1];
        assert_eq!(last["attempt"], 2);
        assert_eq!(last["kind"], "preview_finished");
        assert_eq!(last["cookie_issue"], "Decrypt");
        assert_eq!(last["outcome"], "limited");
        let at = last["at"].as_str().ok_or("missing timestamp")?;
        assert!(chrono::DateTime::parse_from_rfc3339(at).is_ok());
        assert!(!value.to_string().contains("not-for-logs"));
        Ok(())
    }

    #[tokio::test]
    async fn distinguishes_cached_shared_and_unavailable_queue() -> Result<(), String> {
        let key = "diagnostics-source-test";
        let pending = Pending::new(key);
        let tools = std::path::Path::new("");
        let auth = DownloadAuthSettings::default();
        let slots = Semaphore::new(0);
        slots.close();
        // 已完成的在途探测结果无需启动外部工具。
        pending
            .1
            .result
            .set((Err(Error::Auth), ProbeDiagnostics::default(), "live"))
            .map_err(|_| "result already set")?;
        let (_, _, source) = resolve_preview("", tools, &auth, &slots, &pending, true).await;
        assert_eq!(source, "shared");
        let preview = VideoPreview {
            heights: vec![480],
            ..Default::default()
        };
        store(key, &preview);
        let (result, _, source) = resolve_preview("", tools, &auth, &slots, &pending, false).await;
        assert_eq!(source, "cache");
        assert_eq!(result, Ok(preview));
        let other = Pending::new("diagnostics-queue-test");
        let (result, _, source) = resolve_preview("", tools, &auth, &slots, &other, true).await;
        assert_eq!(source, "queue");
        assert_eq!(result, Err(Error::Queue));
        Ok(())
    }

    #[test]
    fn automatic_format_honors_cap_and_manual_selection() -> Result<(), String> {
        let (_runtime, mut task) = task(Some(1080))?;
        let format = |id: &str, height, ext: &str| PreviewFormat {
            id: id.into(),
            height,
            ext: ext.into(),
            label: id.into(),
        };
        task.apply_preview(VideoPreview {
            heights: vec![1440, 522, 390],
            formats: vec![
                format("big", 1440, "mp4"),
                format("alt", 522, "webm"),
                format("best", 522, "mp4"),
                format("small", 390, "mp4"),
            ],
            ..Default::default()
        });
        assert_eq!(task.media().format_id.as_deref(), Some("best"));
        assert!(!task.media().exact_height);
        task.set_resolution("id:small");
        assert_eq!(task.media().format_id.as_deref(), Some("small"));
        task.set_resolution("auto");
        assert_eq!(task.media().format_id.as_deref(), Some("best"));
        Ok(())
    }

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
        let mut preview = VideoPreview {
            heights: vec![480],
            cookie_issue: Some(CookieIssue::Locked),
            ..Default::default()
        };
        store(&old, &preview);
        assert!(cached(&old).is_none());
        preview.cookie_issue = None;
        preview.heights = vec![1080];
        store(&old, &preview);
        assert_eq!(cached(&old).as_ref(), Some(&preview));
        task.apply_preview(preview.clone());
        task.set_resolution("1080p");
        assert!(task.media().exact_height);
        invalidate_previews();
        assert!(cached(&old).is_none());
        store(&old, &preview);
        assert!(cached(&preview_key(&task.url, &auth)).is_none());
        task.retry_preview();
        assert!(task.heights.is_empty() && task.media().exact_height);
        assert_eq!(task.job.data().media.height, Some(1080));
        assert_eq!(task.preview, PreviewState::Probing);
        task.apply_preview(preview);
        assert_eq!(task.selected_height, Some(1080));
        assert!(!task.selection_fallback);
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
    fn shows_metadata_before_formats_without_changing_selection() -> Result<(), String> {
        let (_runtime, mut task) = task(Some(720))?;
        task.heights = vec![1080];
        task.set_resolution("1080p");
        let original = task.clone();
        task.apply_metadata(VideoMetadata {
            title: "北极星".into(),
            thumbnail: Some("https://i0.hdslb.com/a.jpg".into()),
            duration: Some(60.0),
        });
        assert!(task != original);
        assert_eq!(task.preview, PreviewState::Probing);
        assert_eq!(task.job.data().title, "北极星");
        assert_eq!(task.media().height, Some(1080));
        Ok(())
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
            cookie_issue: None,
        };
        task.apply_preview(preview.clone());
        assert_eq!(task.preview, PreviewState::Done);
        assert_eq!(task.job.data().title, "示例");
        let auto = task.media();
        assert_eq!(auto.height, Some(1080));
        assert_eq!(auto.format_id.as_deref(), Some("30080"));
        assert!(!auto.exact_height);
        task.set_resolution("id:30080");
        let picked = task.media();
        assert_eq!(picked.height, Some(1080));
        assert_eq!(picked.format_id.as_deref(), Some("30080"));
        assert!(picked.exact_height);
        task.retry_preview();
        assert_eq!(task.job.data().media.format_id.as_deref(), Some("30080"));
        task.apply_preview(preview.clone());
        assert!(!task.selection_fallback);
        assert_eq!(task.selected_format_id.as_deref(), Some("30080"));
        task.set_resolution("720p");
        assert_eq!(task.media().height, Some(720));
        assert_eq!(task.media().format_id, None);
        task.apply_preview(preview);
        assert_eq!(task.selected_height, Some(720));
        assert_eq!(task.selected_format_id.as_deref(), Some("64"));
        task.set_resolution("auto");
        let reset = task.media();
        assert_eq!(reset.height, Some(1080));
        assert_eq!(reset.format_id.as_deref(), Some("30080"));
        assert!(!reset.exact_height);
        assert_eq!(task.selected_height, None);
        assert_eq!(task.selected_format_id, None);
        Ok(())
    }
}
