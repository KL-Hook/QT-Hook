//! Download orchestration patterned after Youwee: separate option validation,
//! process execution, and task-scoped progress reporting.
mod space_cache;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    collections::HashSet,
    error::Error,
    fmt, fs,
    io::{Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::{Manager, WebviewWindow, ipc::Channel};

const PROGRESS_PREFIX: &str = "QT_PROGRESS:";
const HEIGHT_PREFIX: &str = "QT_HEIGHT:";
const FILE_PREFIX: &str = "QT_FILE:";
const DESTINATION_PREFIX: &str = "[download] Destination: ";
const MAX_TASKS: usize = 1_000;
static DOWNLOADS: Mutex<Downloads> = Mutex::new(Downloads {
    exiting: false,
    batch: None,
});

struct Downloads {
    exiting: bool,
    batch: Option<Arc<Mutex<TaskControl>>>,
}

#[derive(Default)]
struct TaskControl {
    exiting: bool,
    pending: HashSet<String>,
    paused: bool,
    cancelled: HashSet<String>,
    child: Option<(String, Child)>,
}

impl TaskControl {
    fn is_cancelled(&self, id: &str) -> bool {
        self.exiting || self.paused || self.cancelled.contains(id)
    }

    fn cancel(&mut self, id: &str) -> bool {
        if !self.pending.contains(id) {
            return false;
        }
        self.cancelled.insert(id.to_owned());
        if self.child.as_ref().is_some_and(|(active, _)| active == id) {
            self.stop();
        }
        true
    }

    fn finish_interruption(&mut self, id: &str) -> Option<TaskEvent> {
        if !self.pending.remove(id) {
            return None;
        }
        if self.cancelled.remove(id) || self.exiting {
            return Some(TaskEvent::Cancelled { id: id.to_owned() });
        }
        self.paused
            .then(|| TaskEvent::Waiting { id: id.to_owned() })
    }

    fn pause_all(&mut self) -> Vec<String> {
        self.paused = true;
        self.stop();
        self.pending.difference(&self.cancelled).cloned().collect()
    }

    fn spawn(&mut self, id: &str, mut command: Command) -> Result<(), &'static str> {
        if self.is_cancelled(id) {
            return Err("download_cancelled");
        }
        #[cfg(unix)]
        {
            use std::os::unix::process::CommandExt;
            command.process_group(0);
        }
        let child = command.spawn().map_err(|_| "yt_dlp_unavailable")?;
        self.child = Some((id.to_owned(), child));
        Ok(())
    }

    fn stop(&mut self) {
        if let Some((_, mut child)) = self.child.take() {
            terminate_child(&mut child);
        }
    }
}

fn terminate_child(child: &mut Child) {
    #[cfg(unix)]
    {
        // SAFETY: spawn places the owned, unreaped child in its own process group.
        unsafe { libc::kill(-(child.id() as i32), libc::SIGKILL) };
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        if let Some(root) = std::env::var_os("SystemRoot")
            && let Ok(mut killer) = Command::new(PathBuf::from(root).join("System32/taskkill.exe"))
                .args(["/PID", &child.id().to_string(), "/T", "/F"])
                .creation_flags(0x08000000) // CREATE_NO_WINDOW
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
        {
            let start = Instant::now();
            loop {
                match killer.try_wait() {
                    Ok(Some(_)) => break,
                    Ok(None) if start.elapsed() < Duration::from_secs(2) => {
                        std::thread::sleep(Duration::from_millis(25));
                    }
                    _ => {
                        let _ = killer.kill();
                        let _ = killer.wait();
                        break;
                    }
                }
            }
        }
    }
    let _ = child.kill();
    let _ = child.wait();
}

struct RunGuard(Arc<Mutex<TaskControl>>);
impl RunGuard {
    fn acquire(pending: HashSet<String>) -> Result<Self, &'static str> {
        let mut downloads = DOWNLOADS.lock().map_err(|_| "download_failed")?;
        if downloads.exiting || downloads.batch.is_some() {
            return Err("download_busy");
        }
        let control = Arc::new(Mutex::new(TaskControl {
            pending,
            ..Default::default()
        }));
        downloads.batch = Some(control.clone());
        Ok(Self(control))
    }
}
impl Drop for RunGuard {
    fn drop(&mut self) {
        if let Ok(mut control) = self.0.lock() {
            control.stop();
        }
        if let Ok(mut downloads) = DOWNLOADS.lock() {
            downloads.batch = None;
        }
    }
}

pub(crate) fn shutdown_downloads() {
    let batch = DOWNLOADS.lock().ok().and_then(|mut downloads| {
        downloads.exiting = true;
        downloads.batch.clone()
    });
    if let Some(batch) = batch
        && let Ok(mut control) = batch.lock()
    {
        control.exiting = true;
        control.stop();
    }
}

#[tauri::command]
pub(crate) async fn cancel_download(window: WebviewWindow, id: String) -> Result<bool, String> {
    super::require_main(&window)?;
    if id.is_empty() || id.len() > 128 {
        return Err("invalid_request".into());
    }
    let batch = DOWNLOADS
        .lock()
        .map_err(|_| "download_failed")?
        .batch
        .clone();
    tauri::async_runtime::spawn_blocking(move || {
        batch.map_or(Ok(false), |batch| {
            Ok(batch.lock().map_err(|_| "download_failed")?.cancel(&id))
        })
    })
    .await
    .map_err(|_| "download_failed")?
}

#[tauri::command]
pub(crate) async fn pause_downloads(window: WebviewWindow) -> Result<Vec<String>, String> {
    super::require_main(&window)?;
    let batch = DOWNLOADS
        .lock()
        .map_err(|_| "download_failed")?
        .batch
        .clone();
    tauri::async_runtime::spawn_blocking(move || {
        batch.map_or(Ok(Vec::new()), |batch| {
            Ok(batch.lock().map_err(|_| "download_failed")?.pause_all())
        })
    })
    .await
    .map_err(|_| "download_failed")?
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DownloadRequest {
    id: String,
    url: String,
    quality: Option<String>,
    #[serde(default)]
    exact_height: bool,
    format: String,
    #[serde(default)]
    format_id: Option<String>,
}

struct MediaOptions {
    url: tauri::Url,
    height: String,
    output_template: String,
    video: bool,
    format: String,
    format_id: Option<String>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DownloadOptions {
    #[serde(default)]
    speed_limit_mb: Option<u8>,
    #[serde(default)]
    subtitles: bool,
    #[serde(default)]
    subtitle_languages: Option<String>,
    #[serde(default)]
    embed_metadata: bool,
}

impl DownloadOptions {
    fn validate(&self) -> Result<(), &'static str> {
        if let Some(limit) = self.speed_limit_mb
            && !matches!(limit, 2 | 5 | 10 | 20)
        {
            return Err("invalid_request");
        }
        if let Some(languages) = &self.subtitle_languages
            && (languages.len() > 128
                || !languages.bytes().all(|byte| {
                    byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'*' | b',' | b'_' | b'-')
                }))
        {
            return Err("invalid_request");
        }
        Ok(())
    }

    fn speed_limit(&self) -> Option<String> {
        self.speed_limit_mb.map(|limit| format!("{limit}M"))
    }

    fn subtitle_languages(&self) -> &str {
        self.subtitle_languages
            .as_deref()
            .filter(|languages| !languages.is_empty())
            .unwrap_or("all,-live_chat")
    }
}

fn media_url(value: &str) -> Result<tauri::Url, &'static str> {
    let url = tauri::Url::parse(value).map_err(|_| "invalid_request")?;
    if !matches!(url.scheme(), "https" | "http")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Err("invalid_request");
    }
    Ok(url)
}

fn validate(request: &DownloadRequest) -> Result<MediaOptions, &'static str> {
    let url = media_url(&request.url)?;
    let (height, selection) = match request.quality.as_deref() {
        None | Some("best") if request.exact_height => return Err("invalid_request"),
        None => (String::new(), "audio".to_owned()),
        Some("best") => (String::new(), "best".to_owned()),
        Some(quality) => {
            let height = quality
                .strip_suffix('p')
                .and_then(|value| value.parse::<u32>().ok())
                .filter(|value| (1..=16384).contains(value))
                .ok_or("invalid_request")?;
            let (operator, mode) = if request.exact_height {
                ("=", "exact")
            } else {
                ("<=", "max")
            };
            (
                format!("[height{operator}{height}]"),
                format!("{mode}-{height}p"),
            )
        }
    };
    let format = request.format.to_ascii_lowercase();
    let video = request.quality.is_some();
    if !(video && matches!(format.as_str(), "mp4" | "webm" | "mkv")
        || !video && matches!(format.as_str(), "mp3" | "m4a" | "opus"))
    {
        return Err("invalid_request");
    }
    let format_id = request
        .format_id
        .as_deref()
        .map(str::trim)
        .filter(|id| !id.is_empty());
    if let Some(id) = format_id
        && (id.len() > 64
            || !id
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')))
    {
        return Err("invalid_request");
    }
    // Keep both the requested and resolved format before the title: long titles are trimmed,
    // and a fallback must not mask a later download of the requested stream.
    let pick = format_id.map(|id| format!("-f{id}")).unwrap_or_default();
    let output_template =
        format!("[{selection}-{format}{pick}] [%(id)s] [%(format_id)s] %(title)s.%(ext)s");
    Ok(MediaOptions {
        url,
        height,
        output_template,
        video,
        format,
        format_id: format_id.map(str::to_owned),
    })
}

fn ytdlp_command(ytdlp: &Path, url: &tauri::Url) -> Command {
    let mut command = Command::new(ytdlp);
    command.args([
        "--ignore-config",
        "--no-plugin-dirs",
        "--no-playlist",
        "--playlist-items",
        "1",
    ]);
    if matches!(url.host_str(), Some("youtu.be"))
        || url.domain().is_some_and(|host| {
            host == "youtube.com"
                || host.ends_with(".youtube.com")
                || host == "youtube-nocookie.com"
                || host.ends_with(".youtube-nocookie.com")
        })
    {
        // yt-dlp enables Deno by default. Also allow an installed Node.js runtime.
        command.args(["--js-runtimes", "node"]);
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    command
}

#[derive(Clone, Deserialize, Serialize)]
pub(crate) struct PreviewFormat {
    id: String,
    height: u32,
    label: String,
    ext: String,
}

#[derive(Deserialize, Serialize)]
pub(crate) struct VideoPreview {
    title: Option<String>,
    thumbnail: Option<String>,
    duration: Option<f64>,
    #[serde(default)]
    heights: Vec<u32>,
    #[serde(default)]
    formats: Vec<PreviewFormat>,
}

fn read_video_preview(
    ytdlp: &Path,
    url: &tauri::Url,
    proxy: &crate::network::ProxySettings,
    auth: &super::download_auth::DownloadAuthSettings,
) -> Result<VideoPreview, &'static str> {
    let mut output = tempfile::tempfile().map_err(|_| "preview_unavailable")?;
    let mut stderr = tempfile::tempfile().map_err(|_| "preview_unavailable")?;
    let mut command = ytdlp_command(ytdlp, url);
    super::network::apply_download_proxy(&mut command, proxy);
    let _cookies = super::download_auth::apply_cookie_args(&mut command, auth, url)?;
    let mut child = command
        .args([
            "--skip-download",
            "--ignore-no-formats-error",
            "--socket-timeout",
            "12",
            "--retries",
            "2",
            "--extractor-retries",
            "2",
            "--retry-sleep",
            "http:exp=1:4",
            "--retry-sleep",
            "extractor:exp=1:4",
            "--print",
            "%(.{title,thumbnail,duration})j",
            "--print",
            "%(formats.:.{format_id,height,vcodec,acodec,format_note,tbr,ext})j",
            "--",
        ])
        .arg(url.as_str())
        .stdin(Stdio::null())
        .stderr(stderr.try_clone().map_err(|_| "preview_unavailable")?)
        .stdout(output.try_clone().map_err(|_| "preview_unavailable")?)
        .spawn()
        .map_err(|_| "yt_dlp_unavailable")?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => {
                let mut tail = String::new();
                if let Ok(len) = stderr.metadata().map(|meta| meta.len())
                    && stderr
                        .seek(SeekFrom::Start(len.saturating_sub(8192)))
                        .is_ok()
                {
                    let _ = stderr.take(8192).read_to_string(&mut tail);
                }
                return Err(
                    if tail.contains("confirm you’re not a bot")
                        || tail.contains("confirm you're not a bot")
                    {
                        "preview_youtube_auth_required"
                    } else {
                        "preview_unavailable"
                    },
                );
            }
            Ok(None) if start.elapsed() < Duration::from_secs(60) => {
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("preview_unavailable");
            }
        }
    }
    output.rewind().map_err(|_| "preview_unavailable")?;
    #[derive(Deserialize)]
    struct Format {
        format_id: Option<String>,
        height: Option<u32>,
        vcodec: Option<String>,
        acodec: Option<String>,
        format_note: Option<String>,
        tbr: Option<f64>,
        ext: Option<String>,
    }
    struct Candidate {
        format: PreviewFormat,
        bitrate: f64,
        note: String,
    }
    let mut text = String::new();
    output
        .take(512 * 1024)
        .read_to_string(&mut text)
        .map_err(|_| "preview_unavailable")?;
    let mut lines = text.lines();
    let mut preview: VideoPreview =
        serde_json::from_str(lines.next().ok_or("preview_unavailable")?)
            .map_err(|_| "preview_unavailable")?;
    if let Some(formats) = lines
        .next()
        .and_then(|line| serde_json::from_str::<Vec<Format>>(line).ok())
    {
        let mut candidates: Vec<Candidate> = formats
            .into_iter()
            // Video-only formats pair with the best audio; combined formats stay out of the
            // exact pick and remain available through the height fallback.
            .filter(|format| {
                format.vcodec.as_deref() != Some("none") && format.acodec.as_deref() == Some("none")
            })
            .filter_map(|format| {
                let id = format.format_id?;
                if id.is_empty() || id.len() > 64 {
                    return None;
                }
                let height = format
                    .height
                    .filter(|height| (1..=16384).contains(height))?;
                let note = format
                    .format_note
                    .map(|note| note.trim().to_string())
                    .filter(|note| !note.is_empty());
                let label = note.clone().unwrap_or_else(|| format!("{height}p"));
                Some(Candidate {
                    format: PreviewFormat {
                        id,
                        height,
                        label,
                        ext: format.ext.unwrap_or_default(),
                    },
                    bitrate: format.tbr.unwrap_or_default(),
                    note: note.unwrap_or_default(),
                })
            })
            .collect();
        candidates.sort_by(|a, b| {
            b.format
                .height
                .cmp(&a.format.height)
                .then(b.bitrate.total_cmp(&a.bitrate))
        });
        let mut seen = HashSet::new();
        for candidate in candidates {
            if preview.formats.len() >= 64 {
                break;
            }
            // Candidates are sorted by bitrate, so the first entry for a height keeps the
            // highest-bitrate variant (Bilibili's VIP 1080P high bitrate shares a height with 1080P).
            if seen.insert((candidate.format.height, candidate.note)) {
                preview.formats.push(candidate.format);
            }
        }
        preview.heights = {
            let mut heights: Vec<u32> =
                preview.formats.iter().map(|format| format.height).collect();
            heights.dedup();
            heights
        };
    }
    preview.thumbnail = preview.thumbnail.as_deref().and_then(|value| {
        let mut thumbnail = media_url(value).ok()?;
        if thumbnail.scheme() == "http"
            && thumbnail
                .host_str()
                .is_some_and(|host| host.ends_with(".hdslb.com"))
        {
            thumbnail.set_scheme("https").ok()?;
        }
        Some(thumbnail.into())
    });
    Ok(preview)
}

#[tauri::command]
pub(crate) async fn get_download_preview(
    window: WebviewWindow,
    state: tauri::State<'_, crate::desktop::DesktopState>,
    url: String,
) -> Result<VideoPreview, String> {
    let dependencies = super::dependencies::directory(&window)?;
    let url = media_url(&url)?;
    let auth = super::download_auth::load(window.app_handle())?;
    let proxy = super::network::effective_proxy(
        state
            .settings
            .lock()
            .map_err(|_| "preview_unavailable")?
            .proxy
            .clone(),
    );
    tauri::async_runtime::spawn_blocking(move || {
        let ytdlp = super::dependencies::download_ytdlp(&dependencies)?;
        read_video_preview(&ytdlp, &url, &proxy, &auth)
    })
    .await
    .map_err(|_| "preview_unavailable")?
    .map_err(String::from)
}

const PLAYLIST_MAX_LIMIT: usize = 200;
// The collection endpoint returns every episode in one response, so keep a much higher cap and
// let the frontend reveal entries progressively instead of hiding episodes behind the probe limit.
const COLLECTION_MAX_ENTRIES: usize = 1000;

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PlaylistEntry {
    index: usize,
    id: String,
    title: String,
    url: String,
    duration: Option<f64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PlaylistPreview {
    title: String,
    total: usize,
    truncated: bool,
    /// 下一页的起始序号；缺省表示当前列表已取完。
    #[serde(skip_serializing_if = "Option::is_none")]
    next_start: Option<usize>,
    /// 打开列表时需要定位的条目，例如用户正在观看的 PGC 剧集。
    #[serde(skip_serializing_if = "Option::is_none")]
    focus_id: Option<String>,
    /// 非致命告警（如部分合集补全失败），空时不序列化，保持前端契约兼容。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    warnings: Vec<String>,
    entries: Vec<PlaylistEntry>,
}

/// 列表解析错误：对外只暴露稳定 code（IPC / 前端使用），detail 仅写入日志。
#[derive(Debug)]
struct PlaylistError {
    code: &'static str,
    detail: String,
}

impl PlaylistError {
    fn new(code: &'static str, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: detail.into(),
        }
    }

    fn from_static(code: &'static str) -> Self {
        Self {
            code,
            detail: String::new(),
        }
    }

    fn code(&self) -> &'static str {
        self.code
    }
}

impl fmt::Display for PlaylistError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.detail.is_empty() {
            f.write_str(self.code)
        } else {
            write!(f, "{}: {}", self.code, self.detail)
        }
    }
}

impl Error for PlaylistError {}

impl From<&'static str> for PlaylistError {
    fn from(code: &'static str) -> Self {
        Self::from_static(code)
    }
}

/// 日志用的 URL 标签：只保留 host + path，避免把查询参数中的令牌写入日志。
fn playlist_url_label(url: &tauri::Url) -> String {
    let host = url.host_str().unwrap_or("<unknown>");
    format!("{}://{}{}", url.scheme(), host, url.path())
}

fn playlist_api_label(url: &str) -> String {
    match tauri::Url::parse(url) {
        Ok(parsed) => playlist_url_label(&parsed),
        Err(_) => url.to_owned(),
    }
}

fn map_playlist_error(stage: &str, url_label: &str, error: PlaylistError) -> String {
    eprintln!("QT-Hook playlist {stage} failed for {url_label}: {error}");
    error.code().to_owned()
}

#[derive(Deserialize)]
struct RawPlaylist {
    title: Option<String>,
    playlist_count: Option<usize>,
    entries: Option<Vec<RawPlaylistEntry>>,
}

#[derive(Deserialize)]
struct RawPlaylistEntry {
    id: Option<String>,
    title: Option<String>,
    url: Option<String>,
    webpage_url: Option<String>,
    duration: Option<f64>,
}

// Multi-page videos, collections and series all come back as flat entries; entries without a
// usable webpage URL are dropped instead of failing the whole list. `start` is the 1-based
// index of the first entry in this page, so paginated pages keep stable, unique indexes.
fn parse_playlist(text: &str, start: usize, limit: usize) -> Result<PlaylistPreview, &'static str> {
    let raw: RawPlaylist = serde_json::from_str(text).map_err(|_| "playlist_unavailable")?;
    let start = start.max(1);
    let mut entries: Vec<PlaylistEntry> = Vec::new();
    let mut scanned = 0usize;
    for entry in raw.entries.unwrap_or_default() {
        scanned += 1;
        let Some(candidate) = entry.webpage_url.or(entry.url) else {
            continue;
        };
        let Ok(url) = media_url(&candidate) else {
            continue;
        };
        let id = entry.id.unwrap_or_default();
        let title = entry
            .title
            .map(|title| title.trim().to_string())
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| {
                if id.is_empty() {
                    format!("Item {}", entries.len() + 1)
                } else {
                    id.clone()
                }
            });
        entries.push(PlaylistEntry {
            index: start + scanned - 1,
            id,
            title,
            url: url.into(),
            duration: entry.duration,
        });
    }
    if entries.is_empty() {
        return Err("playlist_empty");
    }
    let fetched = entries.len();
    // yt-dlp 总是多取一条用于判断后面是否还有条目，所以 fetched > limit 时必有下一页。
    let truncated = fetched > limit;
    entries.truncate(limit);
    let reached = start + scanned - 1;
    Ok(PlaylistPreview {
        title: raw
            .title
            .map(|title| title.trim().to_string())
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| "Playlist".into()),
        total: raw.playlist_count.unwrap_or(reached).max(reached),
        truncated,
        next_start: truncated.then_some(reached),
        focus_id: None,
        warnings: Vec::new(),
        entries,
    })
}

#[derive(Deserialize)]
struct ViewResponse {
    data: Option<ViewData>,
}

#[derive(Deserialize)]
struct ViewData {
    bvid: Option<String>,
    title: Option<String>,
    duration: Option<f64>,
    pages: Option<Vec<ViewPage>>,
    ugc_season: Option<UgcSeason>,
}

#[derive(Deserialize)]
struct ViewPage {
    page: Option<usize>,
    part: Option<String>,
    duration: Option<f64>,
}

#[derive(Deserialize)]
struct UgcSeason {
    title: Option<String>,
    sections: Option<Vec<UgcSection>>,
}

#[derive(Deserialize)]
struct UgcSection {
    episodes: Option<Vec<UgcEpisode>>,
}

#[derive(Deserialize)]
struct UgcEpisode {
    bvid: Option<String>,
    title: Option<String>,
    arc: Option<UgcArc>,
}

#[derive(Deserialize)]
struct UgcArc {
    duration: Option<f64>,
}

fn collection_preview(season: UgcSeason, limit: usize) -> Result<PlaylistPreview, &'static str> {
    let mut entries: Vec<PlaylistEntry> = Vec::new();
    for section in season.sections.unwrap_or_default() {
        for episode in section.episodes.unwrap_or_default() {
            let Some(bvid) = episode.bvid.filter(|bvid| !bvid.is_empty()) else {
                continue;
            };
            let title = episode
                .title
                .map(|title| title.trim().to_string())
                .filter(|title| !title.is_empty())
                .unwrap_or_else(|| bvid.clone());
            entries.push(PlaylistEntry {
                index: entries.len() + 1,
                id: bvid.clone(),
                title,
                url: format!("https://www.bilibili.com/video/{bvid}"),
                duration: episode.arc.and_then(|arc| arc.duration),
            });
        }
    }
    if entries.is_empty() {
        return Err("playlist_empty");
    }
    let total = entries.len();
    let truncated = total > limit;
    entries.truncate(limit);
    Ok(PlaylistPreview {
        title: season
            .title
            .map(|title| title.trim().to_string())
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| "合集".into()),
        total,
        truncated,
        // 合集接口一次返回全部剧集，不做分页加载。
        next_start: None,
        focus_id: None,
        warnings: Vec::new(),
        entries,
    })
}

fn video_pages_preview(data: ViewData, url: &tauri::Url) -> Result<PlaylistPreview, &'static str> {
    let bvid = data.bvid.ok_or("playlist_unavailable")?;
    let title = data
        .title
        .map(|title| title.trim().to_owned())
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| bvid.clone());
    let pages = data.pages.unwrap_or_default();
    if pages.len() <= 1 {
        // 单视频只用于让前端确认“不是列表”，不再额外运行 yt-dlp 列表探测。
        return Ok(PlaylistPreview {
            title: title.clone(),
            total: 1,
            truncated: false,
            next_start: None,
            focus_id: None,
            warnings: Vec::new(),
            entries: vec![PlaylistEntry {
                index: 1,
                id: bvid.clone(),
                title,
                url: format!("https://www.bilibili.com/video/{bvid}"),
                duration: data
                    .duration
                    .or_else(|| pages.first().and_then(|page| page.duration)),
            }],
        });
    }
    let current_page = url
        .query_pairs()
        .find(|(key, _)| key == "p")
        .and_then(|(_, value)| value.parse::<usize>().ok())
        .filter(|page| *page > 1);
    let entries = pages
        .into_iter()
        .filter_map(|page| {
            let number = page.page?;
            let part = page
                .part
                .map(|part| part.trim().to_owned())
                .filter(|part| !part.is_empty());
            Some(PlaylistEntry {
                index: 0,
                id: format!("{bvid}?p={number}"),
                title: part
                    .map_or_else(|| format!("P{number}"), |part| format!("P{number} {part}")),
                url: format!("https://www.bilibili.com/video/{bvid}?p={number}"),
                duration: page.duration,
            })
        })
        .collect::<Vec<_>>();
    let mut preview = paginate_entries(title, &entries, 1, COLLECTION_MAX_ENTRIES)?;
    preview.focus_id = current_page.map(|page| format!("{bvid}?p={page}"));
    Ok(preview)
}

// 视频详情同时包含合集和分 P 信息，一次请求即可区分单视频、多 P 与合集。
// 返回 Ok(None) 表示不是该解析器适用的链接；返回 Err 表示适用但失败，上层记录后回退 yt-dlp。
async fn read_bilibili_video(
    client: &reqwest::Client,
    url: &tauri::Url,
) -> Result<Option<PlaylistPreview>, PlaylistError> {
    if !url
        .host_str()
        .is_some_and(|host| host == "bilibili.com" || host.ends_with(".bilibili.com"))
    {
        return Ok(None);
    }
    let mut parts = url.path().split('/').filter(|part| !part.is_empty());
    if parts.next() != Some("video") {
        return Ok(None);
    }
    let Some(id) = parts.next() else {
        return Ok(None);
    };
    let query = if id.starts_with("BV") {
        format!("bvid={id}")
    } else {
        let Some(aid) = id.strip_prefix("av") else {
            return Ok(None);
        };
        format!("aid={aid}")
    };
    let label = format!("bilibili view ({query})");
    let response = client
        .get(format!(
            "https://api.bilibili.com/x/web-interface/view?{query}"
        ))
        .header("Referer", "https://www.bilibili.com")
        .send()
        .await
        .map_err(|error| {
            PlaylistError::new(
                "playlist_unavailable",
                format!("{label} request failed: {error}"),
            )
        })?;
    let status = response.status();
    if status.as_u16() == 412 {
        return Err(PlaylistError::new(
            "playlist_empty_anonymous",
            format!("{label} returned 412"),
        ));
    }
    if !status.is_success() {
        return Err(PlaylistError::new(
            "playlist_unavailable",
            format!("{label} returned HTTP {status}"),
        ));
    }
    let body = response.text().await.map_err(|error| {
        PlaylistError::new(
            "playlist_unavailable",
            format!("{label} body read failed: {error}"),
        )
    })?;
    let view: ViewResponse = serde_json::from_str(&body).map_err(|error| {
        PlaylistError::new(
            "playlist_unavailable",
            format!("{label} json parse failed: {error}"),
        )
    })?;
    let Some(mut data) = view.data else {
        // 接口可访问但 data 缺失，视为解析失败，交由上层记录后回退 yt-dlp。
        return Err(PlaylistError::new(
            "playlist_empty",
            format!("{label} returned empty data"),
        ));
    };
    if let Some(season) = data.ugc_season.take() {
        let focus_id = data.bvid.clone();
        let mut preview = collection_preview(season, COLLECTION_MAX_ENTRIES)?;
        // 合集/系列中的每个条目都有独立 BV，因此可以像 PGC 当前集一样定位。
        preview.focus_id = focus_id;
        return Ok(Some(preview));
    }
    Ok(Some(video_pages_preview(data, url)?))
}

#[derive(Deserialize)]
struct BilibiliResponse<T> {
    code: i32,
    data: Option<T>,
    result: Option<T>,
}

async fn bilibili_api<T: DeserializeOwned>(
    client: &reqwest::Client,
    url: String,
    referer: &str,
) -> Result<T, PlaylistError> {
    let label = playlist_api_label(&url);
    let response = client
        .get(&url)
        .header("Referer", referer)
        .send()
        .await
        .map_err(|error| {
            PlaylistError::new(
                "playlist_unavailable",
                format!("{label} request failed: {error}"),
            )
        })?;
    let status = response.status();
    if status.as_u16() == 412 {
        return Err(PlaylistError::new(
            "playlist_empty_anonymous",
            format!("{label} returned 412"),
        ));
    }
    if !status.is_success() {
        return Err(PlaylistError::new(
            "playlist_unavailable",
            format!("{label} returned HTTP {status}"),
        ));
    }
    let body = response.text().await.map_err(|error| {
        PlaylistError::new(
            "playlist_unavailable",
            format!("{label} body read failed: {error}"),
        )
    })?;
    let parsed: BilibiliResponse<T> = serde_json::from_str(&body).map_err(|error| {
        PlaylistError::new(
            "playlist_unavailable",
            format!("{label} json parse failed: {error}"),
        )
    })?;
    match parsed.code {
        0 => parsed.data.or(parsed.result).ok_or_else(|| {
            PlaylistError::new("playlist_empty", format!("{label} returned empty data"))
        }),
        -352 | -401 | -403 => Err(PlaylistError::new(
            "playlist_empty_anonymous",
            format!("{label} returned business code {}", parsed.code),
        )),
        _ => Err(PlaylistError::new(
            "playlist_unavailable",
            format!("{label} returned business code {}", parsed.code),
        )),
    }
}

#[derive(Deserialize)]
struct SpaceArchive {
    bvid: Option<String>,
    title: Option<String>,
    duration: Option<f64>,
}

fn space_archive_entry(archive: SpaceArchive, group: Option<&str>) -> Option<PlaylistEntry> {
    let bvid = archive.bvid?.trim().to_owned();
    if bvid.is_empty() {
        return None;
    }
    let title = archive
        .title
        .map(|title| title.trim().to_owned())
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| bvid.clone());
    let title = group
        .filter(|group| !group.is_empty())
        .map_or_else(|| title.clone(), |group| format!("{group} · {title}"));
    Some(PlaylistEntry {
        index: 0,
        id: bvid.clone(),
        title,
        url: format!("https://www.bilibili.com/video/{bvid}"),
        duration: archive.duration,
    })
}

fn paginate_entries(
    title: String,
    entries: &[PlaylistEntry],
    start: usize,
    limit: usize,
) -> Result<PlaylistPreview, &'static str> {
    let total = entries.len();
    let offset = start.max(1) - 1;
    let mut page = entries
        .get(offset..)
        .unwrap_or_default()
        .iter()
        .take(limit)
        .cloned()
        .collect::<Vec<_>>();
    for (index, entry) in page.iter_mut().enumerate() {
        entry.index = offset + index + 1;
    }
    if page.is_empty() {
        return Err("playlist_empty");
    }
    let next_start = (offset + page.len() < total).then_some(offset + page.len() + 1);
    Ok(PlaylistPreview {
        title,
        total,
        truncated: next_start.is_some(),
        next_start,
        focus_id: None,
        warnings: Vec::new(),
        entries: page,
    })
}

#[derive(Deserialize)]
struct UploadData {
    archives: Option<Vec<SpaceArchive>>,
    page: Option<UploadPage>,
}

#[derive(Deserialize)]
struct UploadPage {
    total: Option<usize>,
}

fn upload_preview(
    mid: u64,
    data: UploadData,
    start: usize,
) -> Result<PlaylistPreview, &'static str> {
    let total = data.page.and_then(|page| page.total).unwrap_or(0);
    let entries: Vec<_> = data
        .archives
        .unwrap_or_default()
        .into_iter()
        .filter_map(|archive| space_archive_entry(archive, None))
        .enumerate()
        .map(|(offset, mut entry)| {
            entry.index = start + offset;
            entry
        })
        .collect();
    if entries.is_empty() {
        return Err("playlist_empty");
    }
    let reached = start + entries.len() - 1;
    let next_start = (reached < total).then_some(reached + 1);
    Ok(PlaylistPreview {
        title: format!("UP 主 {mid} 的投稿"),
        total: total.max(reached),
        truncated: next_start.is_some(),
        next_start,
        focus_id: None,
        warnings: Vec::new(),
        entries,
    })
}

async fn read_space_uploads(
    client: &reqwest::Client,
    mid: u64,
    start: usize,
    limit: usize,
) -> Result<PlaylistPreview, PlaylistError> {
    // 旧的 x/space/wbi/arc/search 需要 WBI 且容易风控；该接口同样返回 UP 主全部投稿。
    let page_size = limit.min(100);
    let page = (start.max(1) - 1) / page_size + 1;
    let data: UploadData = bilibili_api(
        client,
        format!(
            "https://api.bilibili.com/x/series/recArchivesByKeywords?mid={mid}&keywords=&pn={page}&ps={page_size}"
        ),
        &format!("https://space.bilibili.com/{mid}/upload/video"),
    )
    .await?;
    Ok(upload_preview(mid, data, start)?)
}

#[derive(Deserialize)]
struct SpaceListsData {
    items_lists: Option<SpaceItemsLists>,
}

#[derive(Deserialize)]
struct SpaceItemsLists {
    page: Option<UploadPage>,
    seasons_list: Option<Vec<SpaceGroup>>,
    series_list: Option<Vec<SpaceGroup>>,
}

#[derive(Deserialize)]
struct SpaceGroup {
    archives: Option<Vec<SpaceArchive>>,
    meta: Option<SpaceGroupMeta>,
}

#[derive(Deserialize)]
struct SpaceGroupMeta {
    name: Option<String>,
    title: Option<String>,
    total: Option<usize>,
    season_id: Option<u64>,
}

#[derive(Deserialize)]
struct SpaceArchivesData {
    archives: Option<Vec<SpaceArchive>>,
    page: Option<UploadPage>,
}

async fn read_full_season(
    client: &reqwest::Client,
    mid: u64,
    season_id: u64,
) -> Result<Vec<SpaceArchive>, PlaylistError> {
    let mut archives = Vec::new();
    for page in 1..=20 {
        let data: SpaceArchivesData = bilibili_api(
            client,
            format!(
                "https://api.bilibili.com/x/polymer/web-space/seasons_archives_list?mid={mid}&season_id={season_id}&sort_reverse=false&page_num={page}&page_size=100"
            ),
            &format!("https://space.bilibili.com/{mid}/lists"),
        )
        .await?;
        let total = data.page.and_then(|page| page.total).unwrap_or(0);
        let page_archives = data.archives.unwrap_or_default();
        let count = page_archives.len();
        archives.extend(page_archives);
        if count == 0 || archives.len() >= total {
            break;
        }
    }
    Ok(archives)
}

/// Runs `fetch` for each item with at most `limit` concurrent tasks, returning results
/// in the same order as `items`. Bounding concurrency avoids flooding Bilibili (which
/// answers with 412) when many collections need a full-season fetch at once.
async fn run_bounded<T, R, F, Fut>(items: Vec<T>, limit: usize, fetch: F) -> Vec<R>
where
    T: Send + 'static,
    R: Send + 'static,
    F: Fn(T) -> Fut + Clone + Send + 'static,
    Fut: std::future::Future<Output = R> + Send + 'static,
{
    let limit = limit.max(1);
    let mut results: Vec<Option<R>> = (0..items.len()).map(|_| None).collect();
    let mut iter = items.into_iter().enumerate();
    loop {
        let batch: Vec<(usize, T)> = iter.by_ref().take(limit).collect();
        if batch.is_empty() {
            break;
        }
        let handles: Vec<_> = batch
            .into_iter()
            .map(|(idx, item)| {
                let fetch = fetch.clone();
                tauri::async_runtime::spawn(async move { (idx, fetch(item).await) })
            })
            .collect();
        for handle in handles {
            match handle.await {
                Ok((idx, value)) => results[idx] = Some(value),
                Err(error) => panic!("bounded concurrent task panicked: {error}"),
            }
        }
    }
    results.into_iter().map(Option::unwrap).collect()
}

/// Merge collection/series groups into ordered, de-duplicated entries.
/// `season_results[idx]` holds the concurrently-fetched full archive list for the group
/// at that index: `None` means no fetch was needed, `Some(Ok)` replaces the partial
/// archives, and `Some(Err)` keeps the partial archives and records a warning. Group
/// order is preserved so the preview matches what the user sees on Bilibili.
fn merge_space_groups(
    groups: Vec<SpaceGroup>,
    mut season_results: Vec<Option<Result<Vec<SpaceArchive>, PlaylistError>>>,
) -> (Vec<PlaylistEntry>, Vec<String>) {
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    let mut warnings = Vec::new();
    for (idx, group) in groups.into_iter().enumerate() {
        let Some(meta) = group.meta else {
            continue;
        };
        let name = meta
            .name
            .or(meta.title)
            .map(|name| name.trim().to_owned())
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| "合集".into());
        let mut archives = group.archives.unwrap_or_default();
        if let Some(result) = season_results.get_mut(idx).and_then(Option::take) {
            match result {
                Ok(full) => archives = full,
                Err(_error) => {
                    warnings.push(format!("合集「{name}」的完整列表加载失败，仅显示部分内容"));
                }
            }
        }
        for archive in archives {
            if let Some(entry) = space_archive_entry(archive, Some(&name))
                && seen.insert(entry.url.clone())
            {
                entries.push(entry);
            }
        }
    }
    (entries, warnings)
}

async fn read_space_lists(
    client: &reqwest::Client,
    mid: u64,
    start: usize,
    limit: usize,
    auth: &super::download_auth::DownloadAuthSettings,
) -> Result<PlaylistPreview, PlaylistError> {
    let snapshot = space_cache::load(mid, auth, start, fetch_space_lists(client, mid)).await?;
    Ok(snapshot.page(mid, start, limit)?)
}

async fn fetch_space_lists(
    client: &reqwest::Client,
    mid: u64,
) -> Result<space_cache::Snapshot, PlaylistError> {
    let mut groups = Vec::new();
    for page in 1..=20 {
        let data: SpaceListsData = bilibili_api(
            client,
            format!(
                "https://api.bilibili.com/x/polymer/web-space/seasons_series_list?mid={mid}&page_num={page}&page_size=50"
            ),
            &format!("https://space.bilibili.com/{mid}/lists"),
        )
        .await?;
        let Some(lists) = data.items_lists else {
            break;
        };
        let total = lists.page.and_then(|page| page.total).unwrap_or(0);
        let seasons = lists.seasons_list.unwrap_or_default();
        let series = lists.series_list.unwrap_or_default();
        let count = seasons.len() + series.len();
        groups.extend(seasons);
        groups.extend(series);
        if count == 0 || groups.len() >= total {
            break;
        }
    }
    // Which collections are missing archives and need a full-season fetch. The index maps
    // back to `groups` so the final merge preserves the original ordering.
    let mut season_results: Vec<Option<Result<Vec<SpaceArchive>, PlaylistError>>> =
        (0..groups.len()).map(|_| None).collect();
    let mut pending: Vec<(usize, u64)> = Vec::new();
    for (idx, group) in groups.iter().enumerate() {
        let Some(meta) = group.meta.as_ref() else {
            continue;
        };
        let archives_len = group.archives.as_ref().map(|a| a.len()).unwrap_or(0);
        let expected = meta.total.unwrap_or(archives_len);
        if let Some(season_id) = meta.season_id
            && archives_len < expected
        {
            pending.push((idx, season_id));
        }
    }
    if !pending.is_empty() {
        // Bound concurrency: Bilibili returns 412 when too many requests hit at once.
        const SEASON_CONCURRENCY: usize = 4;
        let owned_client = client.clone();
        let fetch = move |(idx, season_id): (usize, u64)| {
            let client = owned_client.clone();
            async move {
                (
                    idx,
                    season_id,
                    read_full_season(&client, mid, season_id).await,
                )
            }
        };
        let fetched = run_bounded(pending, SEASON_CONCURRENCY, fetch).await;
        for (idx, season_id, result) in fetched {
            if let Err(ref error) = result {
                eprintln!(
                    "QT-Hook playlist: failed to load full season {season_id} (mid {mid}): {error}"
                );
            }
            season_results[idx] = Some(result);
        }
    }
    let (entries, warnings) = merge_space_groups(groups, season_results);
    Ok(space_cache::Snapshot { entries, warnings })
}

#[derive(Deserialize)]
struct PgcSeason {
    title: Option<String>,
    season_title: Option<String>,
    episodes: Option<Vec<PgcEpisode>>,
}

#[derive(Deserialize)]
struct PgcEpisode {
    id: Option<u64>,
    title: Option<String>,
    long_title: Option<String>,
    duration: Option<f64>,
    link: Option<String>,
    share_url: Option<String>,
}

fn bangumi_preview(
    season: PgcSeason,
    focus_id: Option<u64>,
) -> Result<PlaylistPreview, &'static str> {
    let title = season
        .season_title
        .or(season.title)
        .map(|title| title.trim().to_owned())
        .filter(|title| !title.is_empty())
        .unwrap_or_else(|| "剧集".into());
    let entries = season
        .episodes
        .unwrap_or_default()
        .into_iter()
        .filter_map(|episode| {
            let id = episode.id?;
            let title = [episode.title.as_deref(), episode.long_title.as_deref()]
                .into_iter()
                .flatten()
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .collect::<Vec<_>>()
                .join(" ");
            let url = episode
                .link
                .or(episode.share_url)
                .filter(|url| url.starts_with("https://www.bilibili.com/bangumi/play/"))
                .unwrap_or_else(|| format!("https://www.bilibili.com/bangumi/play/ep{id}"));
            Some(PlaylistEntry {
                index: 0,
                id: id.to_string(),
                title: if title.is_empty() {
                    format!("第 {id} 集")
                } else {
                    title
                },
                url,
                // PGC 接口的时长单位是毫秒。
                duration: episode.duration.map(|duration| duration / 1000.0),
            })
        })
        .collect::<Vec<_>>();
    // 剧集一次返回，保证第 200 集之后的当前集也能直接定位，不受首屏分页限制。
    let mut preview = paginate_entries(title, &entries, 1, COLLECTION_MAX_ENTRIES)?;
    preview.focus_id = focus_id.map(|id| id.to_string());
    Ok(preview)
}

#[derive(Debug, Eq, PartialEq)]
enum BangumiTarget {
    Season(u64),
    Episode(u64),
}

async fn read_bangumi(
    client: &reqwest::Client,
    target: BangumiTarget,
) -> Result<PlaylistPreview, PlaylistError> {
    let (query, focus_id) = match target {
        BangumiTarget::Season(id) => (format!("season_id={id}"), None),
        BangumiTarget::Episode(id) => (format!("ep_id={id}"), Some(id)),
    };
    let season: PgcSeason = bilibili_api(
        client,
        format!("https://api.bilibili.com/pgc/view/web/season?{query}"),
        "https://www.bilibili.com",
    )
    .await?;
    Ok(bangumi_preview(season, focus_id)?)
}

fn read_playlist(
    ytdlp: &Path,
    url: &tauri::Url,
    proxy: &crate::network::ProxySettings,
    auth: &super::download_auth::DownloadAuthSettings,
    start: usize,
    limit: usize,
) -> Result<PlaylistPreview, &'static str> {
    let mut output = tempfile::tempfile().map_err(|_| "playlist_unavailable")?;
    let mut command = Command::new(ytdlp);
    let start = start.max(1);
    // 多取一条（playlist-end + 1）用来判断后面是否还有条目，供「加载更多」使用。
    let end = start + limit;
    // Deliberately not using ytdlp_command(): that one forces --no-playlist --playlist-items 1.
    command.args([
        "--ignore-config",
        "--no-plugin-dirs",
        "--flat-playlist",
        "--skip-download",
        "--socket-timeout",
        "12",
        "--retries",
        "2",
        "--extractor-retries",
        "2",
        "--retry-sleep",
        "http:exp=1:4",
        "--retry-sleep",
        "extractor:exp=1:4",
        "--playlist-start",
        &start.to_string(),
        "--playlist-end",
        &end.to_string(),
        "--dump-single-json",
        "--",
    ]);
    super::network::apply_download_proxy(&mut command, proxy);
    let _cookies = super::download_auth::apply_cookie_args(&mut command, auth, url)?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000);
    }
    let mut child = command
        .arg(url.as_str())
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(output.try_clone().map_err(|_| "playlist_unavailable")?)
        .spawn()
        .map_err(|_| "yt_dlp_unavailable")?;
    let began = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return Err("playlist_unavailable"),
            Ok(None) if began.elapsed() < Duration::from_secs(60) => {
                std::thread::sleep(Duration::from_millis(50));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return Err("playlist_unavailable");
            }
        }
    }
    output.rewind().map_err(|_| "playlist_unavailable")?;
    let mut text = String::new();
    output
        .take(8 * 1024 * 1024)
        .read_to_string(&mut text)
        .map_err(|_| "playlist_unavailable")?;
    // 已配置 Cookie 时的空结果基本可以确定是该 UP 主没有投稿，未配置时更可能是匿名风控。
    match parse_playlist(&text, start, limit) {
        Err("playlist_empty") if !auth.is_configured() => Err("playlist_empty_anonymous"),
        result => result,
    }
}

#[derive(Debug, Eq, PartialEq)]
enum SpaceTarget {
    Uploads(u64),
    Lists(u64),
}

fn space_target(url: &tauri::Url) -> Option<SpaceTarget> {
    let host = url.host_str()?.to_ascii_lowercase();
    if !(host == "bilibili.com" || host.ends_with(".bilibili.com")) {
        return None;
    }
    let segments: Vec<_> = url
        .path()
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    let (mid, rest) = if host.starts_with("space.") {
        (segments.first()?, &segments[1..])
    } else if segments.first() == Some(&"space") {
        (segments.get(1)?, &segments[2..])
    } else {
        return None;
    };
    let mid = mid.parse::<u64>().ok()?;
    Some(if rest.first() == Some(&"lists") {
        SpaceTarget::Lists(mid)
    } else {
        SpaceTarget::Uploads(mid)
    })
}

fn bangumi_target(url: &tauri::Url) -> Option<BangumiTarget> {
    let host = url.host_str()?.to_ascii_lowercase();
    if !(host == "bilibili.com" || host.ends_with(".bilibili.com")) {
        return None;
    }
    let segments: Vec<_> = url
        .path()
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    if segments.get(0..2) != Some(&["bangumi", "play"]) {
        return None;
    }
    let id = segments.get(2)?;
    if let Some(id) = id.strip_prefix("ss") {
        return id.parse::<u64>().ok().map(BangumiTarget::Season);
    }
    id.strip_prefix("ep")?
        .parse::<u64>()
        .ok()
        .map(BangumiTarget::Episode)
}

/// Shared HTTP client for Bilibili playlist previews. Reusing one client keeps the
/// underlying connection pool alive across paginated requests instead of rebuilding it
/// (and re-doing the TLS handshake) on every preview / load-more call.
pub(crate) struct PlaylistClient(
    pub std::sync::Mutex<(crate::network::ProxySettings, reqwest::Client)>,
);

pub(crate) fn build_playlist_client(
    proxy: crate::network::ProxySettings,
) -> Result<reqwest::Client, &'static str> {
    let builder = reqwest::Client::builder()
        .user_agent("Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/131.0.0.0 Safari/537.36")
        .timeout(Duration::from_secs(15));
    let builder =
        crate::network::apply_proxy(builder, proxy).map_err(|_| "playlist_unavailable")?;
    builder.build().map_err(|_| "playlist_unavailable")
}

#[tauri::command]
pub(crate) async fn get_playlist_preview(
    window: WebviewWindow,
    state: tauri::State<'_, crate::desktop::DesktopState>,
    client: tauri::State<'_, PlaylistClient>,
    url: String,
    limit: Option<usize>,
    start: Option<usize>,
) -> Result<PlaylistPreview, String> {
    let dependencies = super::dependencies::directory(&window)?;
    let url = media_url(&url)?;
    let auth = super::download_auth::load(window.app_handle())?;
    let proxy = state
        .settings
        .lock()
        .map_err(|_| "playlist_unavailable")?
        .proxy
        .clone();
    let limit = limit.unwrap_or(100).clamp(1, PLAYLIST_MAX_LIMIT);
    let start = start.unwrap_or(1).max(1);
    // Reuse the pooled client, rebuilding it only when the proxy setting changes so
    // Bilibili API requests honour the same proxy as the yt-dlp fallback.
    let client = {
        let mut guard = client.0.lock().map_err(|_| "playlist_unavailable")?;
        if guard.0 != proxy {
            *guard = (proxy.clone(), build_playlist_client(proxy.clone())?);
        }
        guard.1.clone()
    };
    let proxy = super::network::effective_proxy(proxy);
    let label = playlist_url_label(&url);
    if let Some(target) = bangumi_target(&url) {
        return read_bangumi(&client, target)
            .await
            .map_err(|error| map_playlist_error("bangumi", &label, error));
    }
    if let Some(target) = space_target(&url) {
        let result = match target {
            SpaceTarget::Uploads(mid) => read_space_uploads(&client, mid, start, limit).await,
            SpaceTarget::Lists(mid) => read_space_lists(&client, mid, start, limit, &auth).await,
        };
        return result.map_err(|error| map_playlist_error("space", &label, error));
    }
    match read_bilibili_video(&client, &url).await {
        Ok(Some(preview)) => return Ok(preview),
        Ok(None) => {} // 不是 B 站视频链接，继续走 yt-dlp 回退。
        Err(error) => {
            // B 站视频接口失败时仍回退 yt-dlp，但记录失败原因。
            eprintln!("QT-Hook playlist bilibili video parser failed for {label}: {error}");
        }
    }
    tauri::async_runtime::spawn_blocking(move || {
        let ytdlp = super::dependencies::download_ytdlp(&dependencies)?;
        read_playlist(&ytdlp, &url, &proxy, &auth, start, limit)
    })
    .await
    .map_err(|_| "playlist_unavailable".to_owned())?
    .map_err(|code| {
        eprintln!("QT-Hook playlist yt-dlp fallback failed for {label}: {code}");
        code.to_owned()
    })
}

#[cfg(test)]
mod playlist_tests {
    use super::parse_playlist;
    use super::{SpaceArchive, SpaceGroup, SpaceGroupMeta, merge_space_groups, run_bounded};
    use std::sync::atomic::{AtomicUsize, Ordering};

    const SAMPLE: &str = r#"{
        "_type": "playlist",
        "title": "合集测试",
        "playlist_count": 3,
        "entries": [
            {"id": "BV1", "title": "P1", "url": "https://www.bilibili.com/video/BV1?p=1"},
            {"id": "BV1", "title": "P2", "webpage_url": "https://www.bilibili.com/video/BV1?p=2"},
            {"id": "BV1", "title": "P3", "url": "https://www.bilibili.com/video/BV1?p=3"}
        ]
    }"#;

    #[test]
    fn parses_multi_page_entries() {
        let preview = parse_playlist(SAMPLE, 1, 100).unwrap();
        assert_eq!(preview.title, "合集测试");
        assert_eq!(preview.total, 3);
        assert!(!preview.truncated);
        assert_eq!(preview.next_start, None);
        assert_eq!(preview.entries.len(), 3);
        assert_eq!(preview.entries[1].index, 2);
        assert!(preview.entries[1].url.contains("p=2"));
    }

    #[test]
    fn truncates_and_points_to_next_page() {
        let preview = parse_playlist(SAMPLE, 1, 2).unwrap();
        assert_eq!(preview.entries.len(), 2);
        assert!(preview.truncated);
        assert_eq!(preview.total, 3);
        assert_eq!(preview.next_start, Some(3));
    }

    #[test]
    fn offsets_indexes_by_start() {
        let preview = parse_playlist(SAMPLE, 11, 2).unwrap();
        assert_eq!(preview.entries[0].index, 11);
        assert_eq!(preview.entries[1].index, 12);
        assert_eq!(preview.next_start, Some(13));
        assert_eq!(preview.total, 13);
    }

    #[test]
    fn classifies_space_uploads_and_lists() {
        let uploads = [
            "https://space.bilibili.com/354/video",
            "https://space.bilibili.com/354",
            "https://space.bilibili.com/354/upload/video",
            "https://space.bilibili.com/354/dynamic?spm_id_from=333.1",
            "https://www.bilibili.com/space/354",
            "https://m.bilibili.com/space/354/",
        ];
        for case in uploads {
            let url = tauri::Url::parse(case).unwrap();
            assert_eq!(
                super::space_target(&url),
                Some(super::SpaceTarget::Uploads(354)),
                "{case}"
            );
        }
        let url =
            tauri::Url::parse("https://space.bilibili.com/354/lists?spm_id_from=333.1").unwrap();
        assert_eq!(
            super::space_target(&url),
            Some(super::SpaceTarget::Lists(354))
        );
        assert_eq!(
            super::space_target(
                &tauri::Url::parse("https://space.bilibili.com/abc/video").unwrap()
            ),
            None
        );
    }

    #[test]
    fn classifies_bangumi_seasons_and_episodes() {
        let season = tauri::Url::parse(
            "https://www.bilibili.com/bangumi/play/ss28747?spm_id_from=333.337.0.0",
        )
        .unwrap();
        assert_eq!(
            super::bangumi_target(&season),
            Some(super::BangumiTarget::Season(28747))
        );
        let episode = tauri::Url::parse("https://www.bilibili.com/bangumi/play/ep12345").unwrap();
        assert_eq!(
            super::bangumi_target(&episode),
            Some(super::BangumiTarget::Episode(12345))
        );
        let video = tauri::Url::parse("https://www.bilibili.com/video/BV1xx").unwrap();
        assert_eq!(super::bangumi_target(&video), None);
    }

    #[test]
    fn parses_space_upload_page() {
        let data: super::UploadData = serde_json::from_str(
            r#"{
                "archives": [
                    {"bvid": "BV1", "title": "第一个投稿", "duration": 61},
                    {"bvid": "BV2", "title": "第二个投稿", "duration": 62}
                ],
                "page": {"num": 1, "size": 2, "total": 22}
            }"#,
        )
        .unwrap();
        let preview = super::upload_preview(8019404, data, 1).unwrap();
        assert_eq!(preview.title, "UP 主 8019404 的投稿");
        assert_eq!(preview.total, 22);
        assert_eq!(preview.next_start, Some(3));
        assert_eq!(preview.entries.len(), 2);
        assert_eq!(preview.entries[1].index, 2);
        assert_eq!(preview.entries[0].url, "https://www.bilibili.com/video/BV1");
    }

    #[test]
    fn parses_bangumi_episode_list() {
        let season: super::PgcSeason = serde_json::from_str(
            r#"{
                "season_title": "测试番剧",
                "episodes": [
                    {"id": 101, "title": "1", "long_title": "第一集", "duration": 1440000, "link": "https://www.bilibili.com/bangumi/play/ep101"},
                    {"id": 102, "title": "2", "long_title": "第二集", "duration": 1500000}
                ]
            }"#,
        ).unwrap();
        let preview = super::bangumi_preview(season, Some(102)).unwrap();
        assert_eq!(preview.title, "测试番剧");
        assert_eq!(preview.focus_id.as_deref(), Some("102"));
        assert_eq!(preview.total, 2);
        assert_eq!(preview.entries[0].title, "1 第一集");
        assert_eq!(preview.entries[0].duration, Some(1440.0));
        assert_eq!(
            preview.entries[1].url,
            "https://www.bilibili.com/bangumi/play/ep102"
        );
    }

    #[test]
    fn detects_single_video_from_view_pages() {
        let data: super::ViewData = serde_json::from_str(
            r#"{
                "bvid": "BV1aeyjzFEkp",
                "title": "单视频",
                "duration": 123,
                "pages": [{"page": 1, "part": "", "duration": 123}]
            }"#,
        )
        .unwrap();
        let url =
            tauri::Url::parse("https://www.bilibili.com/video/BV1aeyjzFEkp/?spm_id_from=333.1007")
                .unwrap();
        let preview = super::video_pages_preview(data, &url).unwrap();
        assert_eq!(preview.total, 1);
        assert_eq!(preview.entries.len(), 1);
        assert_eq!(preview.entries[0].duration, Some(123.0));
        assert_eq!(preview.focus_id, None);
    }

    #[test]
    fn builds_multi_page_list_and_focuses_current_part() {
        let data: super::ViewData = serde_json::from_str(
            r#"{
                "bvid": "BV1",
                "title": "多 P 视频",
                "pages": [
                    {"page": 1, "part": "上篇", "duration": 60},
                    {"page": 2, "part": "中篇", "duration": 61},
                    {"page": 3, "part": "下篇", "duration": 62}
                ]
            }"#,
        )
        .unwrap();
        let url = tauri::Url::parse("https://www.bilibili.com/video/BV1?p=2").unwrap();
        let preview = super::video_pages_preview(data, &url).unwrap();
        assert_eq!(preview.total, 3);
        assert_eq!(preview.focus_id.as_deref(), Some("BV1?p=2"));
        assert_eq!(preview.entries[1].title, "P2 中篇");
        assert_eq!(
            preview.entries[2].url,
            "https://www.bilibili.com/video/BV1?p=3"
        );
    }

    #[test]
    fn parses_ugc_season_collection() {
        let season: super::UgcSeason = serde_json::from_str(
            r#"{
                "title": "合集·示例",
                "sections": [{"episodes": [
                    {"bvid": "BV1aaa", "title": "第一集", "arc": {"duration": 100}},
                    {"bvid": "BV1bbb", "title": "第二集", "arc": {"duration": 200}}
                ]}]
            }"#,
        )
        .unwrap();
        let preview = super::collection_preview(season, 100).unwrap();
        assert_eq!(preview.title, "合集·示例");
        assert_eq!(preview.entries.len(), 2);
        assert_eq!(preview.total, 2);
        assert!(!preview.truncated);
        assert_eq!(
            preview.entries[0].url,
            "https://www.bilibili.com/video/BV1aaa"
        );
        assert_eq!(preview.entries[1].duration, Some(200.0));
    }

    #[test]
    fn rejects_entries_without_url() {
        let result = parse_playlist(r#"{"entries": [{"id": "x", "title": "no url"}]}"#, 1, 100);
        assert_eq!(result.err(), Some("playlist_empty"));
    }

    #[test]
    fn playlist_error_keeps_code_and_detail() {
        let error = super::PlaylistError::new("playlist_empty", "view returned empty data");
        assert_eq!(error.code(), "playlist_empty");
        let rendered = error.to_string();
        assert!(rendered.contains("playlist_empty"));
        assert!(rendered.contains("view returned empty data"));
    }

    #[test]
    fn playlist_error_from_static_has_no_detail() {
        let error: super::PlaylistError = "playlist_unavailable".into();
        assert_eq!(error.code(), "playlist_unavailable");
        assert_eq!(error.to_string(), "playlist_unavailable");
    }

    #[test]
    fn url_label_omits_query_tokens() {
        let url =
            tauri::Url::parse("https://space.bilibili.com/123/lists?token=secret&spm=1").unwrap();
        let label = super::playlist_url_label(&url);
        assert_eq!(label, "https://space.bilibili.com/123/lists");
        assert!(!label.contains("token"));
        assert!(!label.contains("secret"));
    }

    #[test]
    fn warnings_omitted_when_empty() {
        let data: super::UploadData = serde_json::from_str(
            r#"{"archives":[{"bvid":"BV1","title":"t","duration":1}],"page":{"num":1,"size":1,"total":1}}"#,
        )
        .unwrap();
        let preview = super::upload_preview(1, data, 1).unwrap();
        let json = serde_json::to_value(&preview).unwrap();
        assert!(json.get("warnings").is_none());
    }

    #[test]
    fn warnings_serialized_when_present() {
        let data: super::UploadData = serde_json::from_str(
            r#"{"archives":[{"bvid":"BV1","title":"t","duration":1}],"page":{"num":1,"size":1,"total":1}}"#,
        )
        .unwrap();
        let mut preview = super::upload_preview(1, data, 1).unwrap();
        preview.warnings = vec!["部分合集加载失败".into()];
        let json = serde_json::to_value(&preview).unwrap();
        let warnings = json
            .get("warnings")
            .and_then(|value| value.as_array())
            .unwrap();
        assert_eq!(warnings.len(), 1);
        assert_eq!(warnings[0], "部分合集加载失败");
    }

    #[test]
    fn build_playlist_client_succeeds() {
        // The client is built for a given proxy; get_playlist_preview caches one per
        // proxy setting in managed State instead of rebuilding its pool on every call.
        let client = super::build_playlist_client(crate::network::ProxySettings::Direct)
            .expect("playlist client should build");
        let _cloned = client.clone();
    }

    fn space_group(
        name: &str,
        bvids: &[&str],
        total: Option<usize>,
        season_id: Option<u64>,
    ) -> SpaceGroup {
        SpaceGroup {
            archives: Some(
                bvids
                    .iter()
                    .map(|bvid| SpaceArchive {
                        bvid: Some((*bvid).to_owned()),
                        title: None,
                        duration: None,
                    })
                    .collect(),
            ),
            meta: Some(SpaceGroupMeta {
                name: Some(name.to_owned()),
                title: None,
                total,
                season_id,
            }),
        }
    }

    #[test]
    fn merge_preserves_group_order_and_dedupes_by_url() {
        let groups = vec![
            space_group("合集A", &["BV1"], None, None),
            space_group("合集B", &["BV1", "BV2"], None, None),
        ];
        let results = vec![None, None];
        let (entries, warnings) = merge_space_groups(groups, results);
        assert!(warnings.is_empty());
        // BV1 appears in both groups; only the first (合集A) is kept, then BV2.
        assert_eq!(entries.len(), 2);
        assert!(entries[0].title.starts_with("合集A"));
        assert!(entries[1].title.starts_with("合集B"));
    }

    #[test]
    fn merge_uses_full_archives_when_fetch_succeeds() {
        let groups = vec![space_group("合集A", &["BV1"], Some(3), Some(1))];
        let results = vec![Some(Ok(vec![
            SpaceArchive {
                bvid: Some("BV1".into()),
                title: None,
                duration: None,
            },
            SpaceArchive {
                bvid: Some("BV2".into()),
                title: None,
                duration: None,
            },
            SpaceArchive {
                bvid: Some("BV3".into()),
                title: None,
                duration: None,
            },
        ]))];
        let (entries, warnings) = merge_space_groups(groups, results);
        assert!(warnings.is_empty());
        assert_eq!(entries.len(), 3);
    }

    #[test]
    fn merge_keeps_partial_archives_and_warns_when_fetch_fails() {
        let groups = vec![space_group("合集X", &["BV1"], Some(5), Some(7))];
        let results = vec![Some(Err(super::PlaylistError::from_static(
            "playlist_unavailable",
        )))];
        let (entries, warnings) = merge_space_groups(groups, results);
        // Partial archives from the group listing are still shown...
        assert_eq!(entries.len(), 1);
        // ...and the user is warned that the list is incomplete.
        assert_eq!(warnings.len(), 1);
        assert!(warnings[0].contains("合集X"));
    }

    #[test]
    fn merge_skips_groups_without_meta() {
        let groups = vec![
            SpaceGroup {
                archives: Some(vec![]),
                meta: None,
            },
            space_group("合集B", &["BV2"], None, None),
        ];
        let results = vec![None, None];
        let (entries, _) = merge_space_groups(groups, results);
        assert_eq!(entries.len(), 1);
        assert!(entries[0].title.starts_with("合集B"));
    }

    #[test]
    fn run_bounded_returns_results_in_input_order() {
        let fetch = |i: usize| async move { i * 10 };
        let results = tauri::async_runtime::block_on(async {
            run_bounded(vec![1, 2, 3, 4, 5], 2, fetch).await
        });
        assert_eq!(results, vec![10, 20, 30, 40, 50]);
    }

    #[test]
    fn run_bounded_never_exceeds_the_concurrency_limit() {
        use std::sync::Arc;
        let in_flight = Arc::new(AtomicUsize::new(0));
        let max_seen = Arc::new(AtomicUsize::new(0));
        let limit = 3usize;
        let count = 10usize;
        let fetch = {
            let in_flight = in_flight.clone();
            let max_seen = max_seen.clone();
            move |_| {
                let in_flight = in_flight.clone();
                let max_seen = max_seen.clone();
                async move {
                    let n = in_flight.fetch_add(1, Ordering::SeqCst) + 1;
                    max_seen.fetch_max(n, Ordering::SeqCst);
                    // Occupy the task briefly so siblings in the same batch overlap.
                    tauri::async_runtime::spawn_blocking(|| {
                        std::thread::sleep(std::time::Duration::from_millis(25));
                    })
                    .await
                    .unwrap();
                    in_flight.fetch_sub(1, Ordering::SeqCst);
                }
            }
        };
        tauri::async_runtime::block_on(async {
            run_bounded(vec![(); count], limit, fetch).await;
        });
        assert_eq!(in_flight.load(Ordering::SeqCst), 0);
        assert_eq!(max_seen.load(Ordering::SeqCst), limit);
    }
}

fn build_command(
    ytdlp: &Path,
    ffmpeg: Option<&Path>,
    destination: &Path,
    options: &MediaOptions,
    proxy: &crate::network::ProxySettings,
    download_options: &DownloadOptions,
    auth_path: &Path,
) -> Result<(Command, Option<tempfile::NamedTempFile>), &'static str> {
    let MediaOptions {
        url,
        height,
        output_template,
        video,
        format,
        format_id,
    } = options;
    if ffmpeg.is_none() && (!video || format == "mkv") {
        return Err("ffmpeg_required");
    }
    let mut cmd = ytdlp_command(ytdlp, url);
    super::network::apply_download_proxy(&mut cmd, proxy);
    cmd.args([
        "--max-downloads",
        "1",
        "--no-overwrites",
        "--continue",
        "--socket-timeout",
        "20",
        "--retries",
        "10",
        "--abort-on-unavailable-fragments",
        "--fragment-retries",
        "10",
        "--extractor-retries",
        "3",
        "--retry-sleep",
        "http:exp=1:30",
        "--retry-sleep",
        "fragment:exp=1:20",
        "--retry-sleep",
        "extractor:exp=1:10",
        "--no-simulate",
        "--newline",
        "--progress",
        "--progress-delta",
        "0.5",
        "--color",
        "never",
        "--progress-template",
        "download:QT_PROGRESS:%(progress._percent_str)s|%(progress.speed)j",
        "--print",
        "after_move:QT_FILE:%(filepath)j",
        "--print",
        "after_move:QT_HEIGHT:%(height)j",
        "--trim-filenames",
        "160",
        "-o",
        output_template,
    ])
    .arg("-P")
    .arg(destination);
    if let Some(limit) = download_options.speed_limit() {
        cmd.args(["--limit-rate", &limit]);
    }
    // Subtitles and embedded metadata need FFmpeg to remux the output.
    if ffmpeg.is_some() {
        if download_options.subtitles {
            cmd.args([
                "--write-subs",
                "--write-auto-subs",
                "--embed-subs",
                "--sub-langs",
                download_options.subtitle_languages(),
            ]);
        }
        if download_options.embed_metadata {
            cmd.args(["--embed-metadata", "--embed-thumbnail", "--embed-chapters"]);
        }
    }
    if let Some(ffmpeg) = ffmpeg {
        cmd.arg("--ffmpeg-location")
            .arg(ffmpeg.parent().unwrap_or(ffmpeg));
        if *video {
            let selector = if let Some(id) = format_id {
                // An exact pick (for example Bilibili's high-bitrate 1080P) plus the best audio,
                // with height-based fallbacks if that format is no longer offered.
                format!("{id}+ba/{id}/bv{height}+ba/b{height}")
            } else {
                match format.as_str() {
                    "mp4" => format!(
                        "bv{height}[ext=mp4]+ba[ext=m4a]/b{height}[ext=mp4]/bv{height}+ba/b{height}"
                    ),
                    "webm" => format!("bv{height}[ext=webm]+ba[ext=webm]/b{height}[ext=webm]"),
                    _ => format!("bv{height}+ba/b{height}"),
                }
            };
            cmd.args([
                "-f",
                &selector,
                "--merge-output-format",
                format,
                "--remux-video",
                format,
            ]);
        } else {
            cmd.args(["-f", "ba/b", "-x", "--audio-format", format]);
        }
    } else {
        cmd.args([
            "-f",
            &format!("b{height}[ext={format}]"),
            "--fixup",
            "never",
        ]);
    }
    // A queued task must respect authentication changes made since submission.
    let auth = super::download_auth::read_settings(auth_path)?;
    let cookies = super::download_auth::apply_cookie_args(&mut cmd, &auth, url)?;
    cmd.arg("--").arg(url.as_str());
    Ok((cmd, cookies))
}

#[derive(Clone, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum TaskEvent {
    Waiting {
        id: String,
    },
    Cancelled {
        id: String,
    },
    Running {
        id: String,
        percent: u8,
        speed: Option<f64>,
    },
    Completed {
        id: String,
        path: PathBuf,
        #[serde(rename = "outputAvailable")]
        output_available: bool,
        height: Option<u32>,
    },
    Failed {
        id: String,
        error: &'static str,
    },
}

fn progress_update(line: &str) -> Option<(u8, Option<f64>)> {
    let update = line.strip_prefix(PROGRESS_PREFIX)?;
    let (percent, speed) = update.split_once('|').unwrap_or((update, ""));
    let number: f32 = percent.trim().strip_suffix('%')?.parse().ok()?;
    let percent = (0.0..=100.0).contains(&number).then_some(number as u8)?;
    let speed = serde_json::from_str::<Option<f64>>(speed.trim())
        .ok()
        .flatten()
        .filter(|speed| speed.is_finite() && *speed >= 0.0);
    Some((percent, speed))
}

/// The number of tracks yt-dlp will download, taken from its "Downloading 1 format(s): 137+140" line.
fn selected_format_count(line: &str) -> Option<usize> {
    if !line.contains("Downloading ") {
        return None;
    }
    let (_, formats) = line.split_once("format(s): ")?;
    let count = formats.trim().split('+').count();
    (1..=16).contains(&count).then_some(count)
}

/// Map one track's percentage onto the whole task so a second track does not restart from zero.
fn overall_percent(track: usize, total: usize, percent: u8) -> u8 {
    let total = total.max(1);
    if total == 1 {
        return percent.min(99);
    }
    let track = track.clamp(1, total);
    ((((track - 1) as f32 + percent as f32 / 100.0) / total as f32) * 99.0) as u8
}

fn confirmed_output(line: &str, destination: &Path, format: &str) -> Option<PathBuf> {
    let file: String = serde_json::from_str(line.strip_prefix(FILE_PREFIX)?).ok()?;
    if !fs::symlink_metadata(&file).ok()?.is_file() {
        return None;
    }
    let full_path = fs::canonicalize(file).ok()?;
    if full_path.parent()? != destination
        || !full_path.is_file()
        || !full_path
            .extension()?
            .to_str()?
            .eq_ignore_ascii_case(format)
    {
        return None;
    }
    Some(full_path)
}

fn downloaded_video_height(ffmpeg: &Path, path: &Path) -> Option<u32> {
    use std::ffi::OsStr;

    let ffprobe = ffmpeg.with_file_name(if cfg!(windows) {
        "ffprobe.exe"
    } else {
        "ffprobe"
    });
    let options = [
        "-v",
        "error",
        "-protocol_whitelist",
        "file",
        "-format_whitelist",
        "mov,matroska,webm",
        "-select_streams",
        "V:0",
        "-show_entries",
        "stream=height",
        "-of",
        "csv=p=0",
        "-i",
    ];
    super::dependencies::probe_output_line(
        &ffprobe,
        options
            .into_iter()
            .map(OsStr::new)
            .chain([path.as_os_str()]),
    )?
    .parse::<u32>()
    .ok()
    .filter(|height| (1..=16384).contains(height))
}

fn classify_failure(stderr: &str) -> &'static str {
    let stderr = stderr.to_ascii_lowercase();
    if stderr.contains("requested format is not available") {
        "format_unavailable"
    } else if stderr.contains("ffmpeg not found") || stderr.contains("ffmpeg and ffprobe not found")
    {
        "ffmpeg_required"
    } else if stderr.contains("not available in your country")
        || stderr.contains("not available in your region")
        || stderr.contains("geo-restricted")
        || stderr.contains("georestricted")
    {
        "download_geo_restricted"
    } else if stderr.contains("private video")
        || stderr.contains("video is private")
        || stderr.contains("members-only")
        || stderr.contains("members only")
        || stderr.contains("video unavailable")
        || stderr.contains("has been removed")
    {
        "download_unavailable"
    } else if stderr.contains("sign in")
        || stderr.contains("log in")
        || stderr.contains("login")
        || stderr.contains("authentication")
        || stderr.contains("http error 401")
        || stderr.contains("unauthorized")
        || stderr.contains("registered users")
        || stderr.contains("cookies")
        || stderr.contains("confirm your age")
        || stderr.contains("confirm you’re not a bot")
        || stderr.contains("confirm you're not a bot")
    {
        "download_auth_required"
    } else if stderr.contains("http error 429")
        || stderr.contains("too many requests")
        || stderr.contains("rate-limit")
        || stderr.contains("rate limit")
    {
        "download_rate_limited"
    } else if stderr.contains("unsupported url")
        || stderr.contains("no suitable infoextractor")
        || stderr.contains("no suitable extractor")
    {
        "download_unsupported"
    } else if stderr.contains("no space left on device")
        || stderr.contains("disk quota exceeded")
        || stderr.contains("permission denied")
        || stderr.contains("read-only file system")
        || stderr.contains("unable to open for writing")
    {
        "download_write_failed"
    } else if stderr.contains("timed out")
        || stderr.contains("timeout")
        || stderr.contains("temporary failure")
        || stderr.contains("name or service not known")
        || stderr.contains("nodename nor servname")
        || stderr.contains("getaddrinfo")
        || stderr.contains("network is unreachable")
        || stderr.contains("connection reset")
        || stderr.contains("connection aborted")
        || stderr.contains("connection refused")
        || stderr.contains("remote end closed")
        || stderr.contains("ssl")
        || stderr.contains("tls")
        || stderr.contains("incomplete read")
        || stderr.contains("http error 5")
        || stderr.contains("bad gateway")
        || stderr.contains("service unavailable")
        || stderr.contains("gateway timeout")
    {
        "download_network_failed"
    } else {
        "download_failed"
    }
}

fn run_process(
    cmd: Command,
    destination: &Path,
    format: &str,
    task_id: &str,
    control: &Mutex<TaskControl>,
    progress: impl FnMut(u8, Option<f64>),
) -> Result<(PathBuf, Option<u32>), &'static str> {
    run_process_with_timeout(
        cmd,
        destination,
        format,
        task_id,
        control,
        progress,
        Duration::from_secs(15 * 60),
    )
}

fn run_process_with_timeout(
    mut cmd: Command,
    destination: &Path,
    format: &str,
    task_id: &str,
    control: &Mutex<TaskControl>,
    mut progress: impl FnMut(u8, Option<f64>),
    idle_timeout: Duration,
) -> Result<(PathBuf, Option<u32>), &'static str> {
    // Read a regular file with an independent cursor: neither silence nor an inherited
    // stdout handle can block cancellation or waiting for the direct child.
    let stdout = tempfile::NamedTempFile::new().map_err(|_| "output_unavailable")?;
    let mut reader = stdout.reopen().map_err(|_| "output_unavailable")?;
    let mut stderr = tempfile::tempfile().map_err(|_| "output_unavailable")?;
    cmd.stdin(Stdio::null())
        .stdout(stdout.reopen().map_err(|_| "output_unavailable")?)
        .stderr(stderr.try_clone().map_err(|_| "output_unavailable")?);
    control
        .lock()
        .map_err(|_| "download_failed")?
        .spawn(task_id, cmd)?;
    let mut output = None;
    let mut height = None;
    let mut previous = 0;
    let mut total_tracks = 1;
    let mut current_track = 0;
    let mut last_destination = String::new();
    let mut last_activity = Instant::now();
    let mut stderr_size = 0;
    let mut exited = None;
    let mut read_total = 0;
    let mut line = Vec::new();
    let mut discard_line = false;
    let mut buffer = [0; 8192];
    loop {
        {
            let mut state = control.lock().map_err(|_| "download_failed")?;
            if state.is_cancelled(task_id) {
                return Err("download_cancelled");
            }
            if exited.is_none() {
                let (_, child) = state.child.as_mut().ok_or("download_failed")?;
                match child.try_wait() {
                    Ok(Some(status)) => {
                        state.child = None;
                        let len = reader.metadata().map_err(|_| "download_failed")?.len();
                        exited = Some((status, len));
                    }
                    Ok(None) => {}
                    Err(_) => {
                        state.stop();
                        return Err("download_failed");
                    }
                }
            }
        }
        let limit = match exited {
            Some((_, len)) => len.saturating_sub(read_total).min(buffer.len() as u64) as usize,
            None => buffer.len(),
        };
        let read = match reader.read(&mut buffer[..limit]) {
            Ok(read) => read,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => {
                control.lock().map_err(|_| "download_failed")?.stop();
                return Err("download_failed");
            }
        };
        read_total += read as u64;
        let current_stderr = stderr
            .metadata()
            .map(|meta| meta.len())
            .unwrap_or(stderr_size);
        if read > 0 || current_stderr != stderr_size {
            last_activity = Instant::now();
            stderr_size = current_stderr;
        }
        let finished = read == 0 && exited.is_some();
        // A final line without a newline remains valid, but oversized lines are skipped.
        let suffix = finished.then_some(&b"\n"[..]);
        for part in buffer[..read]
            .split_inclusive(|byte| *byte == b'\n')
            .chain(suffix)
        {
            if !discard_line && line.len() + part.len() <= 16 * 1024 {
                line.extend_from_slice(part);
            } else {
                discard_line = true;
            }
            if !part.ends_with(b"\n") {
                continue;
            }
            if discard_line {
                line.clear();
                discard_line = false;
                continue;
            }
            let text = String::from_utf8_lossy(&line);
            let text = text.trim_end();
            if let Some(count) = selected_format_count(text) {
                total_tracks = count;
            } else if let Some(path) = text.strip_prefix(DESTINATION_PREFIX) {
                if path != last_destination {
                    last_destination = path.to_owned();
                    current_track += 1;
                    total_tracks = total_tracks.max(current_track);
                }
            } else if let Some((percent, speed)) = progress_update(text) {
                let percent = overall_percent(current_track, total_tracks, percent);
                if percent >= previous && (percent > previous || speed.is_some()) {
                    previous = percent;
                    progress(percent, speed);
                }
            } else if let Some(path) = confirmed_output(text, destination, format) {
                output = Some(path);
            } else if let Some(value) = text.strip_prefix(HEIGHT_PREFIX) {
                height = serde_json::from_str::<u32>(value)
                    .ok()
                    .filter(|value| (1..=16384).contains(value));
            }
            line.clear();
        }
        if finished {
            let mut state = control.lock().map_err(|_| "download_failed")?;
            if state.is_cancelled(task_id) {
                return Err("download_cancelled");
            }
            let (status, _) = exited.ok_or("download_failed")?;
            if (status.success() || status.code() == Some(101))
                && let Some(path) = output
            {
                state.pending.remove(task_id);
                return Ok((path, height));
            }
            break;
        }
        if read == 0 {
            if last_activity.elapsed() >= idle_timeout {
                let mut state = control.lock().map_err(|_| "download_failed")?;
                if state.is_cancelled(task_id) {
                    return Err("download_cancelled");
                }
                state.stop();
                return Err("download_stalled");
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let mut tail = Vec::new();
    if let Ok(len) = stderr.metadata().map(|meta| meta.len())
        && stderr
            .seek(SeekFrom::Start(len.saturating_sub(8192)))
            .is_ok()
    {
        let _ = stderr.take(8192).read_to_end(&mut tail);
    }
    Err(classify_failure(&String::from_utf8_lossy(&tail)))
}

#[tauri::command]
pub(crate) async fn run_download_queue(
    window: WebviewWindow,
    state: tauri::State<'_, crate::desktop::DesktopState>,
    requests: Vec<DownloadRequest>,
    events: Channel<TaskEvent>,
    options: Option<DownloadOptions>,
) -> Result<Vec<TaskEvent>, String> {
    let options = options.unwrap_or_default();
    options.validate().map_err(str::to_owned)?;
    let dependencies = super::dependencies::directory(&window)?;
    if requests.is_empty() || requests.len() > MAX_TASKS {
        return Err("invalid_request".into());
    }
    let mut ids = HashSet::new();
    if requests
        .iter()
        .any(|task| task.id.is_empty() || task.id.len() > 128 || !ids.insert(task.id.clone()))
    {
        return Err("invalid_request".into());
    }
    let proxy = super::network::effective_proxy(
        state
            .settings
            .lock()
            .map_err(|_| "download_failed")?
            .proxy
            .clone(),
    );
    let download_options = options;
    let auth_path = super::download_auth::settings_path(window.app_handle())?;
    let guard = RunGuard::acquire(ids)?;
    tauri::async_runtime::spawn_blocking(move || {
        let control = &guard.0;
        let destination = super::download_desktop::download_directory(&window, true)?;
        let ytdlp = super::dependencies::download_ytdlp(&dependencies)?;
        let ffmpeg = super::dependencies::download_ffmpeg(&dependencies);
        let mut results = Vec::with_capacity(requests.len());
        for request in requests {
            let id = request.id.clone();
            let send = |event| {
                let _ = events.send(event);
            };
            let cancelled = control
                .lock()
                .map_err(|_| "download_failed")?
                .is_cancelled(&id);
            let result = if cancelled {
                Err("download_cancelled")
            } else {
                send(TaskEvent::Running {
                    id: id.clone(),
                    percent: 0,
                    speed: None,
                });
                validate(&request).and_then(|options| {
                    let (cmd, _cookies) = build_command(
                        &ytdlp,
                        ffmpeg.as_deref(),
                        &destination,
                        &options,
                        &proxy,
                        &download_options,
                        &auth_path,
                    )?;
                    let result = run_process(
                        cmd,
                        &destination,
                        &options.format,
                        &id,
                        control,
                        |percent, speed| {
                            send(TaskEvent::Running {
                                id: id.clone(),
                                percent,
                                speed,
                            })
                        },
                    );
                    if ffmpeg.is_none() && result == Err("format_unavailable") {
                        return Err("ffmpeg_or_format_unavailable");
                    }
                    result.map(|(path, height)| {
                        let height = if options.video {
                            ffmpeg
                                .as_deref()
                                .and_then(|exe| downloaded_video_height(exe, &path))
                                .or(height)
                        } else {
                            None
                        };
                        (path, height)
                    })
                })
            };
            let mut state = control.lock().map_err(|_| "download_failed")?;
            let interruption = state.finish_interruption(&id);
            drop(state);
            let event = interruption.unwrap_or_else(|| match result {
                Ok((path, height)) => {
                    let output_available =
                        super::download_desktop::record_completed_output(&window, &id, &path);
                    TaskEvent::Completed {
                        id,
                        path,
                        height,
                        output_available,
                    }
                }
                Err("download_cancelled") => TaskEvent::Cancelled { id },
                Err(error) => TaskEvent::Failed { id, error },
            });
            // Progress is streamed; terminal states are returned once, after the batch.
            // Send terminal states as well so an early task updates before later tasks finish.
            send(event.clone());
            results.push(event);
        }
        Ok(results)
    })
    .await
    .map_err(|_| "download_failed")?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_is_bounded_and_requires_a_machine_readable_marker() {
        assert_eq!(progress_update("QT_PROGRESS: 42.7%"), Some((42, None)));
        assert_eq!(
            progress_update("QT_PROGRESS: 42.7%|1048576.0"),
            Some((42, Some(1_048_576.0)))
        );
        assert_eq!(progress_update("QT_PROGRESS:42%|null"), Some((42, None)));
        assert_eq!(progress_update("QT_PROGRESS:42%|-1"), Some((42, None)));
        assert_eq!(progress_update("QT_PROGRESS:101%"), None);
        assert_eq!(progress_update("QT_PROGRESS:NaN%"), None);
        assert_eq!(progress_update("[download] 42.7%"), None);
    }

    #[test]
    fn failures_are_classified_for_actionable_retries() {
        for (stderr, code) in [
            (
                "ERROR: Sign in to confirm you're not a bot",
                "download_auth_required",
            ),
            ("ERROR: This video is private", "download_unavailable"),
            (
                "ERROR: This video is not available in your country",
                "download_geo_restricted",
            ),
            (
                "ERROR: HTTP Error 429: Too Many Requests",
                "download_rate_limited",
            ),
            ("ERROR: Unsupported URL", "download_unsupported"),
            ("ERROR: No space left on device", "download_write_failed"),
            ("ERROR: Connection reset by peer", "download_network_failed"),
            (
                "ERROR: The read operation timed out",
                "download_network_failed",
            ),
            ("ERROR: Unknown extractor failure", "download_failed"),
        ] {
            assert_eq!(classify_failure(stderr), code, "{stderr}");
        }
    }

    #[test]
    fn merged_tracks_share_the_progress_bar() {
        assert_eq!(
            selected_format_count("[info] abc: Downloading 1 format(s): 137+140"),
            Some(2)
        );
        assert_eq!(
            selected_format_count("[info] abc: Downloading 1 format(s): 18"),
            Some(1)
        );
        assert_eq!(selected_format_count("QT_PROGRESS: 42.7%"), None);
        assert_eq!(overall_percent(1, 1, 100), 99);
        assert_eq!(overall_percent(1, 1, 40), 40);
        assert_eq!(overall_percent(1, 2, 100), 49);
        assert_eq!(overall_percent(2, 2, 0), 49);
        assert_eq!(overall_percent(2, 2, 100), 99);
        assert_eq!(overall_percent(3, 2, 100), 99);
    }

    #[test]
    fn cancelled_and_exiting_tasks_never_spawn() {
        let mut cancelled = TaskControl {
            pending: ["cancelled".to_owned()].into(),
            ..Default::default()
        };
        assert!(cancelled.cancel("cancelled"));
        assert_eq!(
            cancelled
                .spawn("cancelled", Command::new("qt-hook-missing-binary"))
                .unwrap_err(),
            "download_cancelled"
        );

        let mut exiting = TaskControl {
            exiting: true,
            pending: ["pending".to_owned()].into(),
            ..Default::default()
        };
        assert!(exiting.is_cancelled("pending"));
        assert_eq!(
            exiting
                .spawn("pending", Command::new("qt-hook-missing-binary"))
                .unwrap_err(),
            "download_cancelled"
        );
    }

    #[test]
    fn pause_returns_pending_tasks_to_waiting_but_preserves_single_cancel() {
        let mut control = TaskControl {
            pending: ["active".into(), "queued".into(), "single".into()].into(),
            ..Default::default()
        };
        assert!(control.cancel("single"));
        let mut ids = control.pause_all();
        ids.sort();
        assert_eq!(ids, ["active", "queued"]);
        for id in ids {
            assert!(control.is_cancelled(&id));
            let event = control.finish_interruption(&id).unwrap();
            assert_eq!(serde_json::to_value(event).unwrap()["status"], "waiting");
        }
        assert!(matches!(
            control.finish_interruption("single"),
            Some(TaskEvent::Cancelled { .. })
        ));
        assert!(control.finish_interruption("finished").is_none());
    }

    #[test]
    fn cancelling_finished_or_unknown_tasks_reports_noop() {
        let mut control = TaskControl::default();
        assert!(!control.cancel("finished"));
        assert!(!control.is_cancelled("finished"));

        let mut control = TaskControl {
            pending: ["queued".to_owned()].into(),
            ..Default::default()
        };
        assert!(!control.cancel("other"));
        assert!(!control.is_cancelled("other"));
        assert!(control.cancel("queued"));
        assert!(control.is_cancelled("queued"));
    }

    #[test]
    fn youtube_preview_and_download_command_enable_node() {
        for (url, youtube) in [
            ("https://www.youtube.com/watch?v=Gw0RhBzuNi0", true),
            ("https://youtu.be/Gw0RhBzuNi0", true),
            ("https://www.bilibili.com/video/BV1tnkZzAEas/", false),
            ("https://youtube.com.example.org/watch?v=Gw0RhBzuNi0", false),
        ] {
            let command = ytdlp_command(Path::new("yt-dlp"), &media_url(url).unwrap());
            let args: Vec<_> = command.get_args().collect();
            assert_eq!(
                args.windows(2)
                    .any(|pair| pair == ["--js-runtimes", "node"]),
                youtube
            );
        }
    }

    #[test]
    fn validation_rejects_credentials_and_invalid_format_pairs() {
        let mut request = DownloadRequest {
            id: "test".into(),
            url: "https://user@example.com/media".into(),
            quality: Some("720p".into()),
            exact_height: false,
            format: "MP4".into(),
            format_id: None,
        };
        assert!(validate(&request).is_err());
        request.url = "https://example.com/media".into();
        let options = validate(&request).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let auth_path = dir.path().join("auth.json");
        let command = build_command(
            Path::new("yt-dlp"),
            None,
            Path::new("output"),
            &options,
            &crate::network::ProxySettings::Auto,
            &DownloadOptions::default(),
            &auth_path,
        )
        .unwrap();
        let args: Vec<_> = command.0.get_args().collect();
        assert!(args.contains(&std::ffi::OsStr::new("--abort-on-unavailable-fragments")));
        assert!(args.windows(2).any(|pair| pair
            == [
                "-o",
                "[max-720p-mp4] [%(id)s] [%(format_id)s] %(title)s.%(ext)s"
            ]));
        assert!(args.contains(&std::ffi::OsStr::new("b[height<=720][ext=mp4]")));
        assert_eq!(
            &args[args.len() - 2..],
            &["--", "https://example.com/media"]
        );
        request.exact_height = true;
        assert_eq!(validate(&request).unwrap().height, "[height=720]");
        request.format_id = Some("bad id".into());
        assert!(validate(&request).is_err());
        request.format_id = Some("30080".into());
        let exact = validate(&request).unwrap();
        let exact_args: Vec<_> = build_command(
            Path::new("yt-dlp"),
            Some(Path::new("ffmpeg")),
            Path::new("output"),
            &exact,
            &crate::network::ProxySettings::Auto,
            &DownloadOptions::default(),
            &auth_path,
        )
        .unwrap()
        .0
        .get_args()
        .map(|arg| arg.to_string_lossy().into_owned())
        .collect();
        assert!(
            exact_args
                .iter()
                .any(|arg| arg == "30080+ba/30080/bv[height=720]+ba/b[height=720]")
        );
        assert!(exact_args.windows(2).any(|pair| pair
            == [
                "-o",
                "[exact-720p-mp4-f30080] [%(id)s] [%(format_id)s] %(title)s.%(ext)s"
            ]));
        request.format_id = None;
        request.quality = Some("best".into());
        assert!(validate(&request).is_err());
        request.exact_height = false;
        assert!(
            validate(&request)
                .unwrap()
                .output_template
                .starts_with("[best-mp4]")
        );
        request.format = "MP3".into();
        assert!(validate(&request).is_err());
        request.quality = None;
        let audio = validate(&request).unwrap();
        assert!(audio.output_template.starts_with("[audio-mp3]"));
        assert_eq!(
            build_command(
                Path::new("yt-dlp"),
                None,
                Path::new("output"),
                &audio,
                &crate::network::ProxySettings::Auto,
                &DownloadOptions::default(),
                &auth_path,
            )
            .unwrap_err(),
            "ffmpeg_required"
        );
    }

    #[test]
    fn queued_commands_use_current_authentication_settings() {
        let dir = tempfile::tempdir().unwrap();
        let auth_path = dir.path().join("auth.json");
        let cookie_path = dir.path().join("fixture.txt");
        fs::write(
            &cookie_path,
            b"# Netscape HTTP Cookie File\n# Test fixture\n",
        )
        .unwrap();
        fs::write(
            &auth_path,
            serde_json::to_vec(&serde_json::json!({
                "mode": "file",
                "cookieFile": cookie_path,
            }))
            .unwrap(),
        )
        .unwrap();
        let options = validate(&DownloadRequest {
            id: "fixture".into(),
            url: "https://example.com/media".into(),
            quality: Some("best".into()),
            exact_height: false,
            format: "mp4".into(),
            format_id: None,
        })
        .unwrap();
        let command = || {
            build_command(
                Path::new("yt-dlp"),
                None,
                dir.path(),
                &options,
                &crate::network::ProxySettings::Auto,
                &DownloadOptions::default(),
                &auth_path,
            )
            .unwrap()
        };
        let (first, first_cookies) = command();
        assert!(first_cookies.is_some());
        assert!(first.get_args().any(|arg| arg == "--cookies"));

        fs::write(&auth_path, br#"{"mode":"off"}"#).unwrap();
        let (next, next_cookies) = command();
        assert!(next_cookies.is_none());
        assert!(!next.get_args().any(|arg| arg == "--cookies"));
    }

    #[test]
    fn download_options_are_validated_and_applied() {
        assert!(
            DownloadOptions {
                speed_limit_mb: Some(3),
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            DownloadOptions {
                subtitle_languages: Some("zh.*;rm".into()),
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(DownloadOptions::default().validate().is_ok());

        let dir = tempfile::tempdir().unwrap();
        let auth_path = dir.path().join("auth.json");
        let options = validate(&DownloadRequest {
            id: "options".into(),
            url: "https://example.com/media".into(),
            quality: Some("720p".into()),
            exact_height: false,
            format: "mp4".into(),
            format_id: None,
        })
        .unwrap();
        let download_options = DownloadOptions {
            speed_limit_mb: Some(5),
            subtitles: true,
            subtitle_languages: Some("zh.*,en.*".into()),
            embed_metadata: true,
        };
        let command = build_command(
            Path::new("yt-dlp"),
            Some(Path::new("/opt/ffmpeg")),
            dir.path(),
            &options,
            &crate::network::ProxySettings::Auto,
            &download_options,
            &auth_path,
        )
        .unwrap()
        .0;
        let args: Vec<_> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();
        assert!(args.windows(2).any(|pair| pair == ["--limit-rate", "5M"]));
        assert!(args.iter().any(|arg| arg == "--continue"));
        assert!(args.windows(2).any(|pair| pair == ["--retries", "10"]));
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--fragment-retries", "10"])
        );
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--extractor-retries", "3"])
        );
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--retry-sleep", "http:exp=1:30"])
        );
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--retry-sleep", "fragment:exp=1:20"])
        );
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--retry-sleep", "extractor:exp=1:10"])
        );
        assert!(args.iter().any(|arg| arg.contains("%(progress.speed)j")));
        assert!(
            args.windows(2)
                .any(|pair| pair == ["--sub-langs", "zh.*,en.*"])
        );
        assert!(args.iter().any(|arg| arg == "--embed-subs"));
        assert!(args.iter().any(|arg| arg == "--embed-metadata"));
    }

    #[cfg(unix)]
    #[test]
    fn preview_reads_json_and_upgrades_bilibili_cover() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let extractor = dir.path().join("fixture");
        fs::write(
            &extractor,
            r#"#!/bin/sh
printf '%s\n' '{"title":"标题 | 视频","thumbnail":"http://i0.hdslb.com/cover.jpg","duration":126.315}'
printf '%s\n' '[{"format_id":"30064","height":720,"vcodec":"h264","acodec":"none","format_note":"720P","tbr":1519,"ext":"mp4"},{"format_id":"100026","height":1080,"vcodec":"av1","acodec":"none","format_note":"1080P","tbr":1355,"ext":"mp4"},{"format_id":"30080","height":1080,"vcodec":"h264","acodec":"none","format_note":"1080P 高码率","tbr":2277,"ext":"mp4"},{"format_id":"30080","height":1080,"vcodec":"h264","acodec":"none","format_note":"1080P 高码率","tbr":2277,"ext":"mp4"},{"format_id":"18","height":360,"vcodec":"h264","acodec":"aac","format_note":"360P","tbr":600,"ext":"mp4"},{"format_id":"a","height":2000,"vcodec":"none","acodec":"aac","ext":"m4a"}]'
"#,
        )
        .unwrap();
        fs::set_permissions(&extractor, fs::Permissions::from_mode(0o700)).unwrap();
        let url = media_url("https://www.bilibili.com/video/BV1o34y177CD/").unwrap();
        let preview = read_video_preview(
            &extractor,
            &url,
            &crate::network::ProxySettings::Auto,
            &Default::default(),
        )
        .unwrap();
        assert_eq!(preview.title.as_deref(), Some("标题 | 视频"));
        assert_eq!(
            preview.thumbnail.as_deref(),
            Some("https://i0.hdslb.com/cover.jpg")
        );
        assert_eq!(preview.duration, Some(126.315));
        assert_eq!(preview.heights, [1080, 720]);
        let labels: Vec<_> = preview
            .formats
            .iter()
            .map(|format| (format.height, format.label.as_str(), format.id.as_str()))
            .collect();
        assert_eq!(
            labels,
            [
                (1080, "1080P 高码率", "30080"),
                (1080, "1080P", "100026"),
                (720, "720P", "30064")
            ]
        );
    }

    #[cfg(unix)]
    #[test]
    fn cancelling_silent_process_leaves_other_tasks_pending() {
        let control = Mutex::new(TaskControl {
            pending: ["first".to_owned(), "next".to_owned()].into(),
            ..Default::default()
        });
        let dir = tempfile::tempdir().unwrap();
        let (ready, started) = std::sync::mpsc::channel();
        std::thread::scope(|scope| {
            let worker = scope.spawn(|| {
                let mut command = Command::new("/bin/sh");
                command.args(["-c", "echo QT_PROGRESS:1%; sleep 5 & wait"]);
                run_process(command, dir.path(), "mp4", "first", &control, |_, _| {
                    let _ = ready.send(());
                })
            });
            started.recv_timeout(Duration::from_secs(2)).unwrap();
            let start = Instant::now();
            {
                let mut state = control.lock().unwrap();
                assert!(!state.cancel("unknown"));
                assert!(state.cancel("first"));
                assert!(!state.is_cancelled("next"));
                assert!(state.child.is_none());
            }
            assert_eq!(worker.join().unwrap(), Err("download_cancelled"));
            assert!(start.elapsed() < Duration::from_secs(3));
        });
    }

    #[cfg(unix)]
    #[test]
    fn stalled_process_is_reaped_and_next_task_can_finish() {
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().canonicalize().unwrap();
        let control = Mutex::new(TaskControl {
            pending: ["stalled".to_owned(), "next".to_owned()].into(),
            ..Default::default()
        });
        let mut stalled = Command::new("/bin/sh");
        stalled.args(["-c", "printf QT_PROGRESS:; sleep 5 & wait"]);
        assert_eq!(
            run_process_with_timeout(
                stalled,
                &destination,
                "mp4",
                "stalled",
                &control,
                |_, _| {},
                Duration::from_millis(100)
            ),
            Err("download_stalled")
        );
        assert!(control.lock().unwrap().child.is_none());
        assert!(!control.lock().unwrap().is_cancelled("next"));

        let path = destination.join("next.mp4");
        fs::write(&path, b"fixture").unwrap();
        let marker = format!("QT_FILE:{}", serde_json::to_string(&path).unwrap());
        let mut next = Command::new("/bin/sh");
        next.args(["-c", "printf '%s' \"$1\"", "fixture"])
            .arg(marker);
        assert_eq!(
            run_process(next, &destination, "mp4", "next", &control, |_, _| {}),
            Ok((path, None))
        );
    }

    #[cfg(unix)]
    #[test]
    fn direct_child_exit_does_not_wait_for_inherited_stdout() {
        let dir = tempfile::tempdir().unwrap();
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "sleep 3 & exit 1"]);
        let start = Instant::now();
        let control = Mutex::new(TaskControl::default());
        assert_eq!(
            run_process(command, dir.path(), "mp4", "fixture", &control, |_, _| {}),
            Err("download_failed")
        );
        assert!(start.elapsed() < Duration::from_secs(2));
        assert!(control.lock().unwrap().child.is_none());
    }

    #[test]
    fn completed_event_reports_index_availability_separately_from_live_path() {
        let event = TaskEvent::Completed {
            id: "fixture".into(),
            path: PathBuf::from("video.mp4"),
            output_available: false,
            height: None,
        };
        let payload = serde_json::to_value(event).unwrap();
        assert_eq!(payload["outputAvailable"], false);
        assert_eq!(payload["path"], "video.mp4");
    }

    #[cfg(unix)]
    #[test]
    fn runner_distinguishes_progress_from_confirmed_output() {
        let dir = tempfile::tempdir().unwrap();
        let destination = dir.path().canonicalize().unwrap();
        let file = destination.join("finished media.mp4");
        let marker = format!("QT_FILE:{}", serde_json::to_string(&file).unwrap());
        let mut command = Command::new("/bin/sh");
        command.args(["-c", "printf '%s\\n' 'QT_PROGRESS:40%|1048576' 'QT_PROGRESS:20%|512' 'QT_PROGRESS:100%|2097152'; touch \"$1\"; printf '%s\\n' \"$2\" 'QT_HEIGHT:360'; exit 101", "fixture"])
            .arg(&file).arg(&marker);
        let mut progress = Vec::new();
        let control = Mutex::new(TaskControl {
            pending: ["fixture".to_owned()].into(),
            ..Default::default()
        });
        assert_eq!(
            run_process(
                command,
                &destination,
                "mp4",
                "fixture",
                &control,
                |percent, speed| { progress.push((percent, speed)) }
            ),
            Ok((file.clone(), Some(360)))
        );
        assert_eq!(progress, [(40, Some(1_048_576.0)), (99, Some(2_097_152.0))]);
        assert!(!control.lock().unwrap().cancel("fixture"));

        let mut command = Command::new("/bin/sh");
        command
            .args(["-c", "printf '%s\\n' \"$1\" 'QT_HEIGHT:NA'", "fixture"])
            .arg(&marker);
        assert_eq!(
            run_process(
                command,
                &destination,
                "mp4",
                "fixture",
                &Mutex::default(),
                |_, _| {}
            ),
            Ok((file, None))
        );

        let mut command = Command::new("/bin/sh");
        command.args([
            "-c",
            "printf '%s\\n' 'ERROR: Requested format is not available' >&2; exit 1",
        ]);
        assert_eq!(
            run_process(
                command,
                &destination,
                "mp4",
                "fixture",
                &Mutex::default(),
                |_, _| {}
            ),
            Err("format_unavailable")
        );

        let mut command = Command::new("/bin/sh");
        command.args(["-c", "exit 0"]);
        assert_eq!(
            run_process(
                command,
                &destination,
                "mp4",
                "fixture",
                &Mutex::default(),
                |_, _| {}
            ),
            Err("download_failed")
        );
    }
}
