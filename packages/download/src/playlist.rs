//! 播放列表/选集预览：B 站专用解析入口、分页与 yt-dlp 回退。
use crate::auth::DownloadAuthSettings;
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::PathBuf, process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command, time::timeout};
use url::Url;

pub const FIRST_PAGE: usize = 100;
pub const NEXT_PAGE: usize = 50;
const MAX_BYTES: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaylistEntry {
    pub index: usize,
    pub id: String,
    pub title: String,
    pub url: String,
    pub duration: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PlaylistPreview {
    pub title: String,
    pub total: usize,
    pub truncated: bool,
    pub next_start: Option<usize>,
    pub focus_id: Option<String>,
    pub warnings: Vec<String>,
    pub entries: Vec<PlaylistEntry>,
}

impl PlaylistEntry {
    // 身份只用于去重，入队仍保留原地址。
    pub fn identity(&self) -> String {
        let Ok(mut url) = Url::parse(self.url.trim()) else {
            return self.url.trim().to_owned();
        };
        if let Some(target) = crate::bilibili::preview_target(&url) {
            return target;
        }
        let video = if is_youtube_host(&url) && url.path() == "/watch" {
            url.query_pairs()
                .find(|(k, _)| k == "v")
                .map(|(_, v)| v.into_owned())
        } else if url.host_str() == Some("youtu.be") {
            url.path_segments()
                .and_then(|mut parts| parts.next())
                .map(str::to_owned)
        } else {
            None
        };
        if let Some(id) = video.filter(|id| !id.is_empty()) {
            return format!("youtube:{id}");
        }
        url.set_fragment(None);
        url.into()
    }
}

impl PlaylistPreview {
    pub fn append_page(&mut self, start: usize, next: Self) {
        if self.next_start != Some(start) {
            return;
        }
        let mut seen: HashSet<_> = self.entries.iter().map(PlaylistEntry::identity).collect();
        let mut indices: HashSet<_> = self.entries.iter().map(|e| e.index).collect();
        let mut spare = indices.iter().copied().max().unwrap_or_default();
        for mut entry in next.entries {
            if !seen.insert(entry.identity()) {
                continue;
            }
            // 源序号冲突时只调整新行，不改变已有勾选。
            while !indices.insert(entry.index) {
                spare = spare.wrapping_add(1);
                entry.index = spare;
            }
            self.entries.push(entry);
        }
        self.total = self.total.max(next.total);
        self.warnings.extend(next.warnings);
        self.next_start = next.next_start.filter(|&cursor| cursor > start);
        self.truncated = self.next_start.is_some();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlaylistError {
    pub code: &'static str,
}

impl PlaylistError {
    pub fn new(code: &'static str) -> Self {
        Self { code }
    }
}

impl std::fmt::Display for PlaylistError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code)
    }
}

impl std::error::Error for PlaylistError {}

pub fn is_bilibili_link(link: &str) -> bool {
    let Ok(url) = Url::parse(link.trim()) else {
        return false;
    };
    is_bilibili_host(&url)
}

/// 可能包含多个条目的链接：B 站全部链接与 YouTube 列表/频道。
pub fn is_list_candidate(link: &str) -> bool {
    let Ok(url) = Url::parse(link.trim()) else {
        return false;
    };
    is_bilibili_host(&url) || youtube_list(&url)
}

pub fn is_youtube_video_list(link: &str) -> bool {
    Url::parse(link.trim()).is_ok_and(|url| youtube_list(&url) && !youtube_required_list(&url))
}

pub fn requires_playlist(link: &str) -> bool {
    let Ok(url) = Url::parse(link.trim()) else {
        return false;
    };
    crate::bilibili::requires_playlist(&url) || youtube_required_list(&url)
}

/// 普通 B 站视频的规范化地址，用于在解析列表的同时预热清晰度探测。
pub fn preview_target(link: &str) -> Option<String> {
    let url = Url::parse(link.trim()).ok()?;
    crate::bilibili::preview_target(&url)
}

fn is_youtube_host(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(|host| {
            let host = host.to_ascii_lowercase();
            host == "youtube.com"
                || host.ends_with(".youtube.com")
                || host == "youtube-nocookie.com"
                || host.ends_with(".youtube-nocookie.com")
        })
}

fn youtube_list_path(url: &Url) -> bool {
    let path = url.path();
    path.starts_with("/playlist")
        || path.starts_with("/@")
        || path.starts_with("/channel/")
        || path.starts_with("/c/")
        || path.starts_with("/user/")
}

fn youtube_list(url: &Url) -> bool {
    if is_youtube_host(url) {
        if youtube_list_path(url) {
            return true;
        }
        let path = url.path();
        if (path.starts_with("/watch")
            || path.starts_with("/shorts/")
            || path.starts_with("/live/"))
            && url
                .query_pairs()
                .any(|(key, value)| key == "list" && !value.is_empty())
        {
            return true;
        }
    }
    url.host_str()
        .is_some_and(|host| host.eq_ignore_ascii_case("youtu.be"))
        && url
            .query_pairs()
            .any(|(key, value)| key == "list" && !value.is_empty())
}

fn youtube_required_list(url: &Url) -> bool {
    is_youtube_host(url) && youtube_list_path(url)
}

pub(crate) fn is_bilibili_host(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some_and(|host| {
            host.eq_ignore_ascii_case("bilibili.com")
                || host.to_ascii_lowercase().ends_with(".bilibili.com")
        })
}

/// 从完整列表（索引从 1 开始）中截取一页，多取一条判断是否还有下一页。
pub(crate) fn paginate(
    title: String,
    mut entries: Vec<PlaylistEntry>,
    total: usize,
    focus_id: Option<String>,
    warnings: Vec<String>,
    start: usize,
    limit: usize,
) -> PlaylistPreview {
    let start = start.max(1);
    entries.retain(|entry| entry.index >= start);
    let limit = limit.max(1);
    let more = entries.len() > limit;
    entries.truncate(limit);
    let reached = entries.last().map_or(start - 1, |entry| entry.index);
    let mut seen = HashSet::new();
    entries.retain(|entry| seen.insert(entry.identity()));
    PlaylistPreview {
        title,
        total: total.max(reached),
        truncated: more,
        next_start: more.then(|| reached + 1),
        focus_id,
        warnings,
        entries,
    }
}

pub async fn preview(
    link: String,
    start: usize,
    limit: usize,
    tools: PathBuf,
    auth: DownloadAuthSettings,
) -> Result<PlaylistPreview, PlaylistError> {
    let url = crate::parse_link(&link).map_err(|_| PlaylistError::new("playlist_unavailable"))?;
    let limit = limit.max(1);
    if is_bilibili_host(&url) {
        match crate::bilibili::preview(&url, &tools, &auth, start, limit).await {
            Ok(Some(preview)) => return Ok(preview),
            Ok(None) => {}
            Err(error) => return Err(error),
        }
    }
    let result = read_ytdlp(&url, start, limit, &tools, &auth).await;
    match result {
        Err(error)
            if error.code == "playlist_empty"
                && is_bilibili_host(&url)
                && !auth.is_configured() =>
        {
            Err(PlaylistError::new("playlist_empty_anonymous"))
        }
        other => other,
    }
}

async fn read_ytdlp(
    url: &Url,
    start: usize,
    limit: usize,
    tools: &std::path::Path,
    auth: &DownloadAuthSettings,
) -> Result<PlaylistPreview, PlaylistError> {
    let mut cmd: Command = crate::downloader(tools).await;
    let _cookie = crate::auth::apply_cookie_args(&mut cmd, auth, tools, url)
        .await
        .map_err(|_| PlaylistError::new("playlist_unavailable"))?;
    crate::apply_site_args(&mut cmd, url);
    let end = start.saturating_add(limit).max(1);
    cmd.args([
        "--ignore-config",
        "--flat-playlist",
        "--skip-download",
        "--socket-timeout",
        "12",
        "--retries",
        "2",
        "--extractor-retries",
        "2",
        "--playlist-start",
    ])
    .arg(start.max(1).to_string())
    .arg("--playlist-end")
    .arg(end.to_string())
    .args(["--dump-single-json", "--", url.as_str()])
    .stdout(Stdio::piped())
    .stderr(Stdio::null());
    let mut child = cmd
        .spawn()
        .map_err(|_| PlaylistError::new("playlist_unavailable"))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| PlaylistError::new("playlist_unavailable"))?;
    let mut output = Vec::new();
    timeout(Duration::from_secs(60), async {
        stdout
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut output)
            .await
            .map_err(|_| PlaylistError::new("playlist_unavailable"))?;
        let status = child
            .wait()
            .await
            .map_err(|_| PlaylistError::new("playlist_unavailable"))?;
        if output.len() > MAX_BYTES || !status.success() {
            return Err(PlaylistError::new("playlist_unavailable"));
        }
        Ok(())
    })
    .await
    .map_err(|_| PlaylistError::new("playlist_unavailable"))??;
    parse_ytdlp(&output, start, limit)
}

#[derive(Deserialize)]
struct RawPlaylist {
    title: Option<String>,
    playlist_count: Option<usize>,
    entries: Option<Vec<RawEntry>>,
    id: Option<serde_json::Value>,
    webpage_url: Option<String>,
    url: Option<String>,
    duration: Option<f64>,
}

#[derive(Deserialize)]
struct RawEntry {
    id: Option<serde_json::Value>,
    title: Option<String>,
    webpage_url: Option<String>,
    url: Option<String>,
    duration: Option<f64>,
}

pub(crate) fn parse_ytdlp(
    output: &[u8],
    start: usize,
    limit: usize,
) -> Result<PlaylistPreview, PlaylistError> {
    let raw: RawPlaylist =
        serde_json::from_slice(output).map_err(|_| PlaylistError::new("playlist_unavailable"))?;
    let RawPlaylist {
        title: list_title,
        playlist_count,
        entries,
        id,
        webpage_url,
        url,
        duration,
    } = raw;
    let raw_entries = match entries {
        Some(entries) => entries,
        None => vec![RawEntry {
            id,
            title: list_title.clone(),
            webpage_url,
            url,
            duration,
        }],
    };
    let start = start.max(1);
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    // 分页游标按源列表的位置计算，过滤无效项不能缩短窗口。
    let limit = limit.max(1);
    let reached = (start - 1).saturating_add(raw_entries.len());
    let more = start.checked_add(limit).is_some()
        && (raw_entries.len() > limit
            || (raw_entries.len() == limit && playlist_count.is_some_and(|n| n > reached)));
    for (offset, item) in raw_entries.into_iter().take(limit).enumerate() {
        let Some(url) = [item.webpage_url, item.url]
            .into_iter()
            .flatten()
            .find_map(|link| crate::parse_link(&link).ok())
        else {
            continue;
        };
        let url = url.to_string();
        let index = start.saturating_add(offset);
        let title = item
            .title
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| url.clone());
        let id = item
            .id
            .and_then(|value| match value {
                serde_json::Value::String(text) => Some(text),
                serde_json::Value::Number(number) => Some(number.to_string()),
                _ => None,
            })
            .unwrap_or_else(|| index.to_string());
        let entry = PlaylistEntry {
            index,
            id,
            title,
            url,
            duration: item.duration.filter(|duration| *duration > 0.0),
        };
        if seen.insert(entry.identity()) {
            entries.push(entry);
        }
    }
    if entries.is_empty() && !more && start == 1 {
        return Err(PlaylistError::new("playlist_empty"));
    }
    let title = list_title
        .filter(|title| !title.trim().is_empty())
        .unwrap_or_default();
    Ok(PlaylistPreview {
        title,
        total: playlist_count.unwrap_or(reached).max(reached),
        truncated: more,
        next_start: more.then(|| start + limit),
        focus_id: None,
        warnings: Vec::new(),
        entries,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paginates_and_marks_more() {
        let entries = (1..=5)
            .map(|index| PlaylistEntry {
                index,
                id: index.to_string(),
                title: format!("item {index}"),
                url: format!("https://example.org/{index}"),
                duration: Some(index as f64),
            })
            .collect();
        let page = paginate("list".into(), entries, 5, None, Vec::new(), 2, 2);
        assert_eq!(page.entries.len(), 2);
        assert_eq!(page.entries[0].index, 2);
        assert!(page.truncated);
        assert_eq!(page.next_start, Some(4));
        assert_eq!(page.total, 5);
    }

    #[test]
    fn parses_ytdlp_playlist_json() -> Result<(), Box<dyn std::error::Error>> {
        let json = r#"{
            "title": "Demo",
            "playlist_count": 3,
            "entries": [
                {"id": "a", "title": "A", "webpage_url": "https://example.org/a", "duration": 12},
                {"id": "b", "title": "", "url": "https://example.org/b"},
                {"id": "c", "title": "C", "webpage_url": "https://example.org/c"}
            ]
        }"#;
        let preview = parse_ytdlp(json.as_bytes(), 1, 2)?;
        assert_eq!(preview.title, "Demo");
        assert_eq!(preview.entries.len(), 2);
        assert!(preview.truncated);
        assert_eq!(preview.next_start, Some(3));
        assert_eq!(preview.total, 3);
        assert_eq!(preview.entries[1].title, "https://example.org/b");
        assert!(parse_ytdlp(br#"{"entries":[]}"#, 1, 10).is_err());
        Ok(())
    }

    #[test]
    fn raw_positions_survive_filtering() -> Result<(), PlaylistError> {
        let page = parse_ytdlp(br#"{"entries":[{}, {"url":"https://example.org/a"},{"url":"https://example.org/a"},{}]}"#, 4, 3)?;
        assert_eq!(page.next_start, Some(7));
        assert_eq!(page.entries.len(), 1);
        assert_eq!(page.entries[0].index, 5);
        Ok(())
    }

    #[test]
    fn repeated_page_advances_to_distinct_part() -> Result<(), PlaylistError> {
        let raw = br#"{"entries":[{"url":"https://www.bilibili.com/video/BV1"},{"url":"https://www.bilibili.com/video/BV1?p=1"},{"url":"https://www.bilibili.com/video/BV1?p=2"}]}"#;
        let mut page = parse_ytdlp(raw, 1, 2)?;
        assert_eq!(page.entries.len(), 1);
        page.append_page(3, parse_ytdlp(raw, 3, 2)?);
        assert_eq!(page.next_start, Some(5));
        assert_eq!(page.entries.len(), 1);
        let mut last = parse_ytdlp(raw, 5, 3)?;
        last.entries[1].index = 1;
        page.append_page(5, last);
        assert_eq!(page.entries.len(), 2);
        assert_eq!(page.entries[0].index, 1);
        assert_ne!(page.entries[1].index, 1);
        assert!(page.entries[1].url.ends_with("?p=2"));
        assert!(!page.truncated);
        Ok(())
    }

    #[test]
    fn stale_or_stuck_cursor_cannot_loop() -> Result<(), PlaylistError> {
        let raw = br#"{"entries":[{"url":"https://youtu.be/a"},{"url":"https://www.youtube.com/watch?v=a&list=1"}]}"#;
        let mut page = parse_ytdlp(raw, 1, 1)?;
        let mut next = parse_ytdlp(raw, 2, 2)?;
        assert_eq!(next.entries.len(), 1);
        next.next_start = Some(2);
        page.append_page(1, next.clone());
        assert_eq!(page.next_start, Some(2));
        page.append_page(2, next);
        assert_eq!(page.next_start, None);
        assert!(!page.truncated);
        Ok(())
    }

    #[test]
    fn classifies_youtube_playlists_and_channels() {
        assert!(is_list_candidate(
            "https://www.youtube.com/watch?v=_Klr2PQxvQ8&list=PLJEZDlUEtOf5rZjVFnijy6wSW-laKiY0l"
        ));
        assert!(is_list_candidate("https://www.youtube.com/@mikecode-ns7tq"));
        assert!(is_list_candidate(
            "https://www.youtube.com/playlist?list=PLJEZDlUEtOf5rZjVFnijy6wSW-laKiY0l"
        ));
        assert!(is_list_candidate(
            "https://youtu.be/_Klr2PQxvQ8?list=PLJEZDlUEtOf5rZjVFnijy6wSW-laKiY0l"
        ));
        assert!(!is_list_candidate(
            "https://www.youtube.com/watch?v=wOHuJB76Ikk"
        ));
        assert!(!is_list_candidate(
            "https://x.com/SpaceX/status/2133450016438018557"
        ));
        assert!(!requires_playlist(
            "https://www.youtube.com/watch?v=_Klr2PQxvQ8&list=PLJEZDlUEtOf5rZjVFnijy6wSW-laKiY0l"
        ));
        assert!(requires_playlist("https://www.youtube.com/@mikecode-ns7tq"));
        assert!(requires_playlist(
            "https://www.youtube.com/playlist?list=PLJEZDlUEtOf5rZjVFnijy6wSW-laKiY0l"
        ));
        assert!(!requires_playlist(
            "https://www.youtube.com/watch?v=wOHuJB76Ikk"
        ));
    }

    #[test]
    fn classifies_bilibili_links() {
        assert!(is_bilibili_link(
            "https://www.bilibili.com/video/BV1xx411c7mD"
        ));
        assert!(is_bilibili_link("https://space.bilibili.com/354"));
        assert!(!is_bilibili_link("https://notbilibili.com/video"));
        assert!(requires_playlist("https://space.bilibili.com/354"));
        assert!(requires_playlist(
            "https://www.bilibili.com/bangumi/play/ss123"
        ));
        assert!(!requires_playlist(
            "https://www.bilibili.com/video/BV1xx411c7mD"
        ));
    }
}
