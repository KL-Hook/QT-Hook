//! 单视频信息与清晰度/格式探测（用于 B 站高码率等 format_id 选择）。
use crate::Error;
use crate::auth::DownloadAuthSettings;
use serde::Deserialize;
use std::{collections::HashSet, path::Path, time::Duration};
use url::Url;

const MAX_BYTES: usize = 512 * 1024;
const MAX_THUMBNAIL_BYTES: usize = 2 * 1024 * 1024;

fn thumbnail_host(host: &str) -> bool {
    let host = host.to_ascii_lowercase();
    host.ends_with(".ytimg.com")
        || host == "ytimg.com"
        || host == "img.youtube.com"
        || host == "pbs.twimg.com"
        || host == "archive.biliimg.com"
        || host.ends_with(".hdslb.com")
}

/// 缩略图是否可由应用代理原生拉取，避免 WebView 直连受限或防盗链。
pub fn thumbnail_supported(link: &str) -> bool {
    crate::parse_link(link)
        .ok()
        .and_then(|url| url.host_str().map(thumbnail_host))
        .unwrap_or(false)
}

/// B 站任务卡使用小尺寸 CDN 封面，原始地址仍用于保存和回退。
pub fn bilibili_task_thumbnail(link: &str) -> Option<String> {
    let mut url = crate::parse_link(link).ok()?;
    if !url.host_str()?.ends_with(".hdslb.com") || url.query().is_some() {
        return None;
    }
    let path = url.path();
    let ext = path.rsplit_once('.')?.1;
    if path.contains('@') || !matches!(ext, "jpg" | "jpeg" | "png" | "webp") {
        return None;
    }
    let resized = format!("{path}@320w_180h_1c.webp");
    url.set_path(&resized);
    url.set_fragment(None);
    Some(url.into())
}

fn data_url(mime: &str, bytes: &[u8]) -> String {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    format!("data:{mime};base64,{}", STANDARD.encode(bytes))
}

/// 通过应用代理拉取缩略图并转为 data URL。
pub async fn thumbnail_data(link: &str) -> Option<String> {
    let url = crate::parse_link(link).ok()?;
    if !url.host_str().is_some_and(thumbnail_host) {
        return None;
    }
    let client = crate::proxy::http_client(crate::proxy::current(), Duration::from_secs(8)).ok()?;
    let response = client.get(url).send().await.ok()?;
    if !response.status().is_success() {
        return None;
    }
    let content_type = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !content_type.starts_with("image/")
        || response
            .content_length()
            .is_some_and(|len| len as usize > MAX_THUMBNAIL_BYTES)
    {
        return None;
    }
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or("image/jpeg")
        .trim()
        .to_owned();
    let bytes = response.bytes().await.ok()?;
    if bytes.is_empty() || bytes.len() > MAX_THUMBNAIL_BYTES {
        return None;
    }
    Some(data_url(&mime, &bytes))
}

pub async fn bilibili_course_cover(link: &str) -> Option<String> {
    let url = crate::parse_link(link).ok()?;
    for cover in crate::bilibili::course_covers(&url)
        .await?
        .into_iter()
        .flatten()
    {
        if let Some(data) = thumbnail_data(&cover).await {
            return Some(data);
        }
    }
    None
}

fn youtube_video_id(link: &str) -> Option<String> {
    let url = crate::parse_link(link).ok()?;
    let host = url.host_str()?.to_ascii_lowercase();
    let host = host
        .strip_prefix("www.")
        .or_else(|| host.strip_prefix("m."))
        .unwrap_or(&host);
    let id = if host == "youtu.be" {
        url.path_segments()?.next()?.to_owned()
    } else if host == "youtube.com" || host == "youtube-nocookie.com" {
        let path = url.path();
        if path == "/watch" {
            url.query_pairs()
                .find_map(|(key, value)| (key == "v").then(|| value.into_owned()))?
        } else {
            let rest = path
                .strip_prefix("/shorts/")
                .or_else(|| path.strip_prefix("/live/"))
                .or_else(|| path.strip_prefix("/embed/"))?;
            rest.split('/').next()?.to_owned()
        }
    } else {
        return None;
    };
    let valid = id.len() == 11
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
    valid.then_some(id)
}

pub fn is_youtube_link(link: &str) -> bool {
    youtube_video_id(link).is_some()
}

/// YouTube 封面兜底：用视频 ID 构造稳定地址并原生拉取，规避失效缩略图与代理限制。
pub async fn youtube_cover(link: &str) -> Option<String> {
    let id = youtube_video_id(link)?;
    let client = crate::proxy::http_client(crate::proxy::current(), Duration::from_secs(8)).ok()?;
    for size in ["maxresdefault", "mqdefault", "hqdefault", "default"] {
        let url = format!("https://i.ytimg.com/vi/{id}/{size}.jpg");
        let Ok(response) = client.get(&url).send().await else {
            continue;
        };
        if !response.status().is_success()
            || !response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .is_some_and(|value| value.as_bytes().starts_with(b"image/jpeg"))
        {
            continue;
        }
        let Ok(bytes) = response.bytes().await else {
            continue;
        };
        if bytes.is_empty()
            || bytes.len() > MAX_THUMBNAIL_BYTES
            || !bytes.starts_with(&[0xff, 0xd8, 0xff])
        {
            continue;
        }
        return Some(data_url("image/jpeg", &bytes));
    }
    None
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, Deserialize)]
pub struct PreviewFormat {
    pub id: String,
    pub height: u16,
    pub label: String,
    pub ext: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct VideoPreview {
    pub title: Option<String>,
    pub thumbnail: Option<String>,
    pub duration: Option<f64>,
    pub heights: Vec<u16>,
    pub formats: Vec<PreviewFormat>,
    /// 浏览器 Cookie 未能生效的原因（仅在清晰度受登录限制时设置）。
    pub cookie_issue: Option<crate::auth::CookieIssue>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct VideoMetadata {
    pub title: String,
    pub thumbnail: Option<String>,
    pub duration: Option<f64>,
}

#[derive(Deserialize)]
struct RawInfo {
    title: Option<String>,
    thumbnail: Option<String>,
    duration: Option<f64>,
}

#[derive(Deserialize)]
struct RawFormat {
    format_id: Option<String>,
    height: Option<u32>,
    vcodec: Option<String>,
    acodec: Option<String>,
    format_note: Option<String>,
    fps: Option<f64>,
    tbr: Option<f64>,
    ext: Option<String>,
}

#[derive(Clone, Default)]
pub struct ProbeDiagnostics {
    pub native_outcome: Option<&'static str>,
    pub fallback_outcome: Option<&'static str>,
    pub native_cookie_issue: Option<crate::auth::CookieIssue>,
}

pub async fn probe(
    link: &str,
    tools: &Path,
    auth: &DownloadAuthSettings,
    force_cookie_refresh: bool,
    mut on_metadata: impl FnMut(VideoMetadata) + Send,
) -> (Result<VideoPreview, Error>, ProbeDiagnostics) {
    let mut diagnostics = ProbeDiagnostics::default();
    let url = match crate::parse_link(link) {
        Ok(url) => url,
        Err(error) => return (Err(error), diagnostics),
    };
    let native =
        crate::bilibili::probe(&url, tools, auth, force_cookie_refresh, &mut on_metadata).await;
    diagnostics.native_cookie_issue = native.as_ref().and_then(|p| p.cookie_issue);
    diagnostics.native_outcome = Some(match native.as_ref() {
        None => "no_result",
        Some(p) if crate::bilibili::limited_quality(p) => "limited",
        Some(_) => "ready",
    });
    let result = match native {
        Some(preview) if !crate::bilibili::limited_quality(&preview) => Ok(preview),
        native => {
            let browser_issue = diagnostics.native_cookie_issue;
            let fallback = probe_with_public_retry(&url, auth, |settings| {
                let url = &url;
                async move { probe_fallback(url, tools, &settings, force_cookie_refresh).await }
            })
            .await
            .map(|mut preview| {
                if let Some(issue) = browser_issue
                    && auth.mode == crate::auth::CookieMode::Browser
                    && crate::bilibili::limited_quality(&preview)
                {
                    preview.cookie_issue = Some(issue);
                }
                preview
            });
            diagnostics.fallback_outcome = Some(match &fallback {
                Ok(p) if p.heights.is_empty() && p.formats.is_empty() => "no_formats",
                Ok(_) if browser_issue.is_some() => "anonymous",
                Ok(_) => "ready",
                Err(Error::Auth) => "auth_error",
                Err(Error::Launcher) => "tool_error",
                Err(_) => "failed",
            });
            match (native, fallback) {
                (Some(native), Ok(fallback)) => Ok(higher_quality(native, fallback)),
                (Some(native), Err(_))
                    if !native.heights.is_empty() || native.cookie_issue.is_some() =>
                {
                    Ok(native)
                }
                (_, fallback) => fallback,
            }
        }
    };
    (result, diagnostics)
}

fn max_height(preview: &VideoPreview) -> Option<u16> {
    preview.heights.iter().copied().max()
}

/// 合并两个探测结果，优先展示与下载一致的高清晰度，并保留登录相关提示。
fn higher_quality(native: VideoPreview, fallback: VideoPreview) -> VideoPreview {
    if max_height(&fallback) > max_height(&native) {
        let mut chosen = fallback;
        chosen.title = native.title.or(chosen.title);
        chosen.thumbnail = native.thumbnail.or(chosen.thumbnail);
        chosen.duration = native.duration.or(chosen.duration);
        if crate::bilibili::limited_quality(&chosen) {
            chosen.cookie_issue = native.cookie_issue;
        }
        chosen
    } else {
        native
    }
}

async fn probe_with_public_retry<Fut>(
    url: &Url,
    auth: &DownloadAuthSettings,
    mut probe: impl FnMut(DownloadAuthSettings) -> Fut,
) -> Result<VideoPreview, Error>
where
    Fut: Future<Output = Result<VideoPreview, Error>>,
{
    let result = probe(auth.clone()).await;
    let public_preview = crate::is_youtube(url)
        || matches!(
            url.host_str(),
            Some("x.com" | "www.x.com" | "twitter.com" | "www.twitter.com" | "mobile.twitter.com")
        );
    if public_preview
        && auth.mode != crate::auth::CookieMode::Off
        && matches!(result, Err(Error::Auth | Error::Transfer))
        && let Ok(preview) = probe(DownloadAuthSettings::default()).await
    {
        return Ok(preview);
    }
    result
}

async fn probe_fallback(
    url: &Url,
    tools: &Path,
    auth: &DownloadAuthSettings,
    force_cookie_refresh: bool,
) -> Result<VideoPreview, Error> {
    let mut cmd = crate::downloader(tools).await?;
    let _cookie = crate::auth::apply_cookie_args(&mut cmd, auth, tools, url, force_cookie_refresh)
        .await
        .map_err(|_| Error::Auth)?;
    crate::apply_site_args(&mut cmd, url);
    if crate::is_youtube(url) {
        cmd.args([
            "--extractor-args",
            "youtube:player_client=default,-web,-web_safari",
        ]);
    }
    cmd.args([
        "--ignore-config",
        "--skip-download",
        "--no-playlist",
        "--playlist-items",
        "1",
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
        "%(formats.:.{format_id,height,vcodec,acodec,format_note,fps,tbr,ext})j",
        "--",
    ])
    .arg(url.as_str());
    let output = crate::probe_output(cmd, MAX_BYTES).await?;
    parse(&output)
}

pub(crate) fn clean_thumbnail(raw: Option<&str>) -> Option<String> {
    let raw = raw?.trim();
    let mut url = Url::parse(raw).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    if url.scheme() == "http"
        && url
            .host_str()
            .is_some_and(|host| host.to_ascii_lowercase().ends_with("hdslb.com"))
    {
        let _ = url.set_scheme("https");
    }
    Some(url.to_string())
}

pub(crate) fn parse(output: &[u8]) -> Result<VideoPreview, Error> {
    let text = String::from_utf8_lossy(output);
    let mut lines = text.lines().filter(|line| !line.trim().is_empty());
    let info: Option<RawInfo> =
        serde_json::from_str(lines.next().ok_or(Error::Transfer)?).map_err(|_| Error::Transfer)?;
    let formats: Vec<RawFormat> = match lines.next() {
        Some(line) => serde_json::from_str(line).map_err(|_| Error::Transfer)?,
        None => Vec::new(),
    };
    let info = info.unwrap_or(RawInfo {
        title: None,
        thumbnail: None,
        duration: None,
    });
    let mut video_only = Vec::new();
    let mut muxed = Vec::new();
    for format in formats {
        let Some(id) = format.format_id else {
            continue;
        };
        let Some(height) = format.height else {
            continue;
        };
        let height = height.clamp(1, 16_384) as u16;
        let vcodec = format.vcodec.as_deref();
        let acodec = format.acodec.as_deref();
        if id.is_empty() || id.len() > 64 || vcodec == Some("none") {
            continue;
        }
        let label = format
            .format_note
            .as_deref()
            .map(str::trim)
            .filter(|label| !label.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| format!("{height}P"));
        let label = match format.fps {
            Some(fps) if fps > 0.0 => format!("{label} · {fps} fps"),
            _ => label,
        };
        let ext = format.ext.unwrap_or_default();
        let candidate = (
            height,
            format.tbr.unwrap_or(0.0),
            PreviewFormat {
                id,
                height,
                label,
                ext,
            },
        );
        if acodec == Some("none") {
            video_only.push(candidate);
        } else {
            muxed.push(candidate);
        }
    }
    // 优先使用分离的视频流；仅当站点只提供合并流（如 X 直播回放）时回退到合并流。
    let candidates = if video_only.is_empty() {
        muxed
    } else {
        video_only
    };
    Ok(build_preview(
        info.title,
        info.thumbnail,
        info.duration,
        candidates,
    ))
}

pub(crate) fn build_preview(
    title: Option<String>,
    thumbnail: Option<String>,
    duration: Option<f64>,
    mut candidates: Vec<(u16, f64, PreviewFormat)>,
) -> VideoPreview {
    candidates.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then(b.1.total_cmp(&a.1))
            .then(a.2.id.cmp(&b.2.id))
    });
    let mut seen = HashSet::new();
    let mut seen_heights = HashSet::new();
    let mut heights = Vec::new();
    let mut formats = Vec::new();
    let mut counts = std::collections::HashMap::new();
    for (_, _, f) in &candidates {
        *counts.entry(f.height).or_insert(0) += 1;
    }
    for (_height, rate, mut format) in candidates {
        if seen.insert(format.id.clone()) {
            if counts[&format.height] > 1 {
                if rate > 0.0 {
                    format.label.push_str(&format!(" · {rate:.0} kbps"));
                }
                format.label.push_str(&format!(" · {}", format.id));
            }
            if seen_heights.insert(format.height) {
                heights.push(format.height);
            }
            formats.push(format);
            if formats.len() == 64 {
                break;
            }
        }
    }
    VideoPreview {
        title: title
            .map(|title| title.trim().to_owned())
            .filter(|title| !title.is_empty()),
        thumbnail: clean_thumbnail(thumbnail.as_deref()),
        duration: duration.filter(|duration| *duration > 0.0),
        heights,
        formats,
        cookie_issue: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_small_bilibili_task_cover_only_for_plain_cdn_images() {
        assert_eq!(
            bilibili_task_thumbnail("https://i0.hdslb.com/bfs/archive/a.jpg").as_deref(),
            Some("https://i0.hdslb.com/bfs/archive/a.jpg@320w_180h_1c.webp")
        );
        assert!(bilibili_task_thumbnail("https://i0.hdslb.com/a.jpg?x=1").is_none());
        assert!(bilibili_task_thumbnail("https://i0.hdslb.com/a.jpg@640w.webp").is_none());
        assert!(bilibili_task_thumbnail("https://other.example/a.jpg").is_none());
    }

    #[tokio::test]
    async fn retries_public_preview_without_cookies_only_on_supported_sites()
    -> Result<(), Box<dyn std::error::Error>> {
        use crate::auth::CookieMode;

        let auth = DownloadAuthSettings {
            mode: CookieMode::Browser,
            ..Default::default()
        };
        for (link, public) in [
            ("https://www.youtube.com/watch?v=example", true),
            ("https://x.com/example/status/123", true),
            ("https://www.bilibili.com/video/example", false),
            ("https://x.com.example.org/video/123", false),
        ] {
            let mut attempts = Vec::new();
            let result = probe_with_public_retry(&Url::parse(link)?, &auth, |settings| {
                attempts.push(settings.mode);
                std::future::ready(if settings.mode == CookieMode::Off {
                    parse(b"{\"title\":\"Public video\"}\n[{\"format_id\":\"18\",\"height\":360}]")
                } else {
                    Err(Error::Transfer)
                })
            })
            .await;
            if public {
                let preview = result.map_err(|_| "public preview failed")?;
                assert_eq!(preview.title.as_deref(), Some("Public video"));
                assert_eq!(preview.heights, vec![360]);
                assert_eq!(attempts, [CookieMode::Browser, CookieMode::Off]);
            } else {
                assert!(matches!(result, Err(Error::Transfer)));
                assert_eq!(attempts, [CookieMode::Browser]);
            }
        }
        Ok(())
    }

    #[test]
    fn parses_formats_and_cleans_thumbnail() -> Result<(), Box<dyn std::error::Error>> {
        let output = concat!(
            "{\"title\":\" 示例 \",\"thumbnail\":\"http://i0.hdslb.com/a.jpg\",\"duration\":95.5}\n",
            "[{\"format_id\":\"30080\",\"height\":1080,\"vcodec\":\"avc1\",\"acodec\":\"none\",\"format_note\":\"高清 1080P60\",\"tbr\":3000,\"ext\":\"mp4\"},",
            "{\"format_id\":\"80\",\"height\":1080,\"vcodec\":\"avc1\",\"acodec\":\"none\",\"format_note\":\"高清 1080P\",\"tbr\":2000,\"ext\":\"mp4\"},",
            "{\"format_id\":\"81\",\"height\":1080,\"vcodec\":\"avc1\",\"acodec\":\"mp4a\",\"format_note\":\"高清 1080P 合并\",\"tbr\":2000,\"ext\":\"mp4\"},",
            "{\"format_id\":\"30280\",\"height\":192,\"vcodec\":\"none\",\"acodec\":\"mp4a\",\"format_note\":\"音频\",\"tbr\":128,\"ext\":\"m4a\"},",
            "{\"format_id\":\"16\",\"height\":360,\"vcodec\":\"avc1\",\"acodec\":\"none\",\"format_note\":\"流畅 360P\",\"tbr\":500,\"ext\":\"mp4\"}]"
        );
        let preview = parse(output.as_bytes()).ok().ok_or("parse failed")?;
        assert_eq!(preview.title.as_deref(), Some("示例"));
        assert_eq!(
            preview.thumbnail.as_deref(),
            Some("https://i0.hdslb.com/a.jpg")
        );
        assert_eq!(preview.duration, Some(95.5));
        assert_eq!(preview.heights, vec![1080, 360]);
        assert_eq!(preview.formats.len(), 3);
        assert_eq!(preview.formats[0].id, "30080");
        assert_eq!(preview.formats[1].label, "高清 1080P · 2000 kbps · 80");
        assert_ne!(preview.formats[0].label, preview.formats[1].label);
        assert!(parse(b"not json").is_err());
        Ok(())
    }

    #[test]
    fn keeps_formats_without_codec_metadata() -> Result<(), Box<dyn std::error::Error>> {
        let output = concat!(
            "{\"title\":\"203 慕兰之战27\",\"duration\":1277.76}\n",
            "[{\"format_id\":\"32\",\"height\":480,\"format_note\":\"480P 标清\",\"ext\":\"mp4\"}]"
        );
        let preview = parse(output.as_bytes()).ok().ok_or("parse failed")?;
        assert_eq!(preview.heights, vec![480]);
        assert_eq!(preview.formats.len(), 1);
        assert_eq!(preview.formats[0].id, "32");
        Ok(())
    }

    #[test]
    fn falls_back_to_muxed_formats() -> Result<(), Box<dyn std::error::Error>> {
        let output = concat!(
            "{\"title\":\"USSF-491 Mission\"}\n",
            "[{\"format_id\":\"replay-1200\",\"height\":480,\"vcodec\":\"avc1.64001f\",\"acodec\":\"mp4a.40.2\",\"format_note\":null,\"tbr\":1200,\"ext\":\"mp4\"},",
            "{\"format_id\":\"replay-16000\",\"height\":2160,\"vcodec\":\"avc1.640033\",\"acodec\":\"mp4a.40.2\",\"format_note\":null,\"tbr\":16000,\"ext\":\"mp4\"}]"
        );
        let preview = parse(output.as_bytes()).ok().ok_or("parse failed")?;
        assert_eq!(preview.heights, vec![2160, 480]);
        assert_eq!(preview.formats.len(), 2);
        assert_eq!(preview.formats[0].id, "replay-16000");
        assert_eq!(preview.formats[0].label, "2160P");
        Ok(())
    }

    #[test]
    fn fallback_only_fills_missing_episode_fields() {
        let native = VideoPreview {
            title: Some("204 慕兰之战28".into()),
            thumbnail: Some("episode.jpg".into()),
            duration: Some(1194.0),
            cookie_issue: Some(crate::auth::CookieIssue::PreviewOnly),
            ..Default::default()
        };
        let fallback = VideoPreview {
            title: Some("整季".into()),
            thumbnail: Some("season.png".into()),
            duration: Some(1193.365),
            heights: vec![480],
            ..Default::default()
        };
        let chosen = higher_quality(native.clone(), fallback);
        assert_eq!(
            chosen,
            VideoPreview {
                heights: vec![480],
                ..native
            }
        );
    }

    #[test]
    fn fallback_keeps_higher_quality_and_login_hint() {
        let native = VideoPreview {
            heights: vec![480],
            cookie_issue: Some(crate::auth::CookieIssue::NotLoggedIn),
            ..Default::default()
        };
        let fallback = VideoPreview {
            heights: vec![1080, 480],
            ..Default::default()
        };
        let chosen = higher_quality(native.clone(), fallback);
        assert_eq!(chosen.heights, vec![1080, 480]);
        assert_eq!(chosen.cookie_issue, None);

        let still_limited = VideoPreview {
            heights: vec![480, 360],
            ..Default::default()
        };
        let limited_native = VideoPreview {
            heights: vec![360],
            cookie_issue: Some(crate::auth::CookieIssue::NotLoggedIn),
            ..Default::default()
        };
        let chosen = higher_quality(limited_native, still_limited);
        assert_eq!(chosen.heights, vec![480, 360]);
        assert_eq!(
            chosen.cookie_issue,
            Some(crate::auth::CookieIssue::NotLoggedIn)
        );

        let lower = VideoPreview {
            heights: vec![360],
            ..Default::default()
        };
        assert_eq!(higher_quality(native.clone(), lower), native);
    }
}
