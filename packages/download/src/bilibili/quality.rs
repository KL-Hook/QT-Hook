//! B 站清晰度快速探测：直接调用站点接口，避免启动 yt-dlp。
use super::{api, bilibili_path, playlist};
use crate::auth::{CookieIssue, CookieMode, DownloadAuthSettings};
use crate::video::{PreviewFormat, VideoMetadata, VideoPreview};
use qt_hook_core::proxy::Proxy;
use reqwest::Client;
use serde_json::Value;
use std::{path::Path, time::Duration};
use url::Url;

const TIMEOUT: Duration = Duration::from_secs(8);
const PLAYURL_QUERY: &str = "qn=127&fnval=4048&fnver=0&fourk=1";

pub(super) async fn probe(
    url: &Url,
    tools: &Path,
    auth: &DownloadAuthSettings,
    force_cookie_refresh: bool,
    on_metadata: &mut (impl FnMut(VideoMetadata) + Send),
) -> Option<VideoPreview> {
    let path = bilibili_path(url)?;
    let target = episode_id(&path)
        .map(Target::Episode)
        .or_else(|| playlist::video_target(url).map(|target| Target::Video(Box::new(target))))?;
    let proxy = crate::proxy::current();
    let client = crate::proxy::http_client(proxy, TIMEOUT).ok()?;
    let (cookie, mut issue) = crate::auth::bilibili_cookie_header_with_issue_force(
        auth,
        tools,
        url,
        force_cookie_refresh,
    )
    .await;
    let mut preview = probe_target(&client, &target, proxy, cookie.as_deref(), on_metadata).await;
    if auth.mode == CookieMode::Off || preview.as_ref().is_some_and(|p| !low_quality(p)) {
        return preview;
    }
    let mut login = match cookie.as_deref() {
        None => Some(false),
        Some(header) => nav_login(&client, header).await,
    };
    if auth.mode == CookieMode::Browser
        && login == Some(false)
        && !(cfg!(windows)
            && (force_cookie_refresh || issue.is_some_and(CookieIssue::blocks_browser_retry)))
    {
        let (fresh, fresh_issue) =
            crate::auth::refresh_bilibili_cookie_with_issue(auth, tools).await;
        if let Some(fresh) = fresh
            && Some(fresh.as_str()) != cookie.as_deref()
        {
            issue = fresh_issue;
            if let Some(retried) =
                probe_target(&client, &target, proxy, Some(&fresh), on_metadata).await
            {
                preview = Some(retried);
            }
            if preview.as_ref().is_some_and(|p| !low_quality(p)) {
                return preview;
            }
            login = nav_login(&client, &fresh).await;
        } else {
            issue = fresh_issue.or(issue);
        }
    }
    let mut preview = preview.unwrap_or_default();
    preview.cookie_issue = playback_issue(
        login,
        issue,
        preview.cookie_issue == Some(CookieIssue::PreviewOnly),
    );
    Some(preview)
}

fn playback_issue(
    login: Option<bool>,
    issue: Option<CookieIssue>,
    trial: bool,
) -> Option<CookieIssue> {
    match login {
        Some(true) => issue
            .filter(|issue| issue.blocks_browser_retry())
            .or(trial.then_some(CookieIssue::Restricted)),
        Some(false) => issue.or(Some(CookieIssue::NotLoggedIn)),
        None => issue.or(Some(CookieIssue::LoginUnknown)),
    }
}

async fn probe_target(
    client: &Client,
    target: &Target,
    proxy: Proxy,
    cookie: Option<&str>,
    on_metadata: &mut (impl FnMut(VideoMetadata) + Send),
) -> Option<VideoPreview> {
    match target {
        Target::Episode(ep) => bangumi(client, *ep, cookie, on_metadata).await,
        Target::Video(target) => video(client, target, proxy, cookie, on_metadata).await,
    }
}

pub(crate) fn low_quality(preview: &VideoPreview) -> bool {
    preview.cookie_issue.is_some() || preview.heights.iter().all(|&height| height <= 480)
}

async fn nav_login(client: &Client, cookie: &str) -> Option<bool> {
    let value = api::get(
        client,
        "https://api.bilibili.com/x/web-interface/nav",
        "https://www.bilibili.com/",
        Some(cookie),
    )
    .await
    .ok()?;
    match value["code"].as_i64()? {
        0 => value["data"]["isLogin"].as_bool(),
        -101 => Some(false),
        _ => None,
    }
}

enum Target {
    Video(Box<playlist::VideoTarget>),
    Episode(u64),
}

fn episode_id(path: &str) -> Option<u64> {
    let rest = path.strip_prefix("/bangumi/play/ep")?;
    rest.parse::<u64>().ok().filter(|id| *id > 0)
}

async fn video(
    client: &Client,
    target: &playlist::VideoTarget,
    proxy: Proxy,
    cookie: Option<&str>,
    on_metadata: &mut (impl FnMut(VideoMetadata) + Send),
) -> Option<VideoPreview> {
    let referer = format!("https://www.bilibili.com/video/{}", target.id);
    let view = playlist::view(client, target, proxy, cookie).await.ok()?;
    let mut title = view["title"].as_str()?.trim().to_owned();
    if title.is_empty() {
        return None;
    }
    let pages = view["pages"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let current = playlist::valid_page(target.page, pages.len());
    let page = pages.get(current as usize - 1);
    let cid = page
        .and_then(|page| page["cid"].as_u64())
        .or_else(|| view["cid"].as_u64());
    if pages.len() > 1 {
        let part = page
            .and_then(|page| page["part"].as_str())
            .unwrap_or_default();
        title = format!("{title} p{current:02} {part}");
    }
    let duration = page
        .and_then(|page| page["duration"].as_f64())
        .or_else(|| view["duration"].as_f64());
    let thumbnail = view["pic"]
        .as_str()
        .and_then(|raw| crate::video::clean_thumbnail(Some(raw)));
    on_metadata(VideoMetadata {
        title: title.clone(),
        thumbnail: thumbnail.clone(),
        duration,
    });
    let cid = cid?;
    let id_query = view["bvid"]
        .as_str()
        .filter(|bvid| !bvid.is_empty())
        .map(|bvid| format!("bvid={bvid}"))
        .unwrap_or_else(|| target.query.clone());
    let play_url =
        format!("https://api.bilibili.com/x/player/playurl?{id_query}&cid={cid}&{PLAYURL_QUERY}");
    let play = api::api(client, &play_url, &referer, cookie).await.ok()?;
    formats(&play, title, thumbnail, duration)
}

fn find_episode(info: &Value, ep: u64) -> Option<&Value> {
    let matches = |episode: &&Value| {
        episode["id"].as_u64() == Some(ep) || episode["ep_id"].as_u64() == Some(ep)
    };
    info["episodes"]
        .as_array()
        .and_then(|episodes| episodes.iter().find(matches))
        .or_else(|| {
            info["section"].as_array().and_then(|sections| {
                sections
                    .iter()
                    .filter_map(|section| section["episodes"].as_array())
                    .flatten()
                    .find(matches)
            })
        })
}

async fn bangumi(
    client: &Client,
    ep: u64,
    cookie: Option<&str>,
    on_metadata: &mut (impl FnMut(VideoMetadata) + Send),
) -> Option<VideoPreview> {
    let referer = format!("https://www.bilibili.com/bangumi/play/ep{ep}");
    let info_url = format!("https://api.bilibili.com/pgc/view/web/season?ep_id={ep}");
    let info = api::pgc(client, &info_url, &referer, cookie).await.ok()?;
    let episode = find_episode(&info, ep)?;
    let title = [
        episode["title"].as_str().unwrap_or_default().trim(),
        episode["long_title"].as_str().unwrap_or_default().trim(),
    ]
    .into_iter()
    .filter(|part| !part.is_empty())
    .collect::<Vec<_>>()
    .join(" ");
    if title.is_empty() {
        return None;
    }
    let thumbnail = crate::video::clean_thumbnail(episode["cover"].as_str());
    let duration = episode["duration"].as_f64().map(|ms| ms / 1000.0);
    on_metadata(VideoMetadata {
        title: title.clone(),
        thumbnail: thumbnail.clone(),
        duration,
    });
    let play_url =
        format!("https://api.bilibili.com/pgc/player/web/playurl?ep_id={ep}&{PLAYURL_QUERY}");
    let play = api::pgc(client, &play_url, &referer, cookie)
        .await
        .unwrap_or_default();
    Some(episode_preview(&play, title, thumbnail, duration))
}

fn episode_preview(
    play: &Value,
    title: String,
    thumbnail: Option<String>,
    duration: Option<f64>,
) -> VideoPreview {
    // 分集信息与播放权限独立；没有 DASH 时仍保留原生元数据。
    let mut preview =
        formats(play, title.clone(), thumbnail.clone(), duration).unwrap_or_else(|| {
            crate::video::build_preview(Some(title), thumbnail, duration, Vec::new())
        });
    if matches!(play["is_preview"], Value::Bool(true)) || play["is_preview"].as_u64() == Some(1) {
        preview.cookie_issue = Some(CookieIssue::PreviewOnly);
    }
    preview
}

fn formats(
    play: &Value,
    title: String,
    thumbnail: Option<String>,
    duration: Option<f64>,
) -> Option<VideoPreview> {
    let videos = play["dash"]["video"].as_array()?;
    let mut candidates = Vec::new();
    for video in videos {
        let Some(id) = video["baseUrl"]
            .as_str()
            .or_else(|| video["base_url"].as_str())
            .or_else(|| video["url"].as_str())
            .and_then(format_id)
        else {
            continue;
        };
        let Some(height) = video["height"]
            .as_u64()
            .filter(|height| (1..=16_384).contains(height))
        else {
            continue;
        };
        let height = height as u16;
        let tbr = video["bandwidth"].as_f64().unwrap_or(0.0) / 1000.0;
        candidates.push((
            height,
            tbr,
            PreviewFormat {
                id,
                height,
                label: match video.get("frameRate").or_else(|| video.get("frame_rate")) {
                    Some(fps) if fps.is_number() || fps.is_string() => {
                        format!("{height}P · {} fps", fps.to_string().trim_matches('"'))
                    }
                    _ => format!("{height}P"),
                },
                ext: "mp4".into(),
            },
        ));
    }
    if candidates.is_empty() {
        return None;
    }
    Some(crate::video::build_preview(
        Some(title),
        thumbnail,
        duration,
        candidates,
    ))
}

/// 与 yt-dlp 一致，从 DASH 流地址的文件名中提取格式 ID（如 `-30120.m4s`）。
fn format_id(url: &str) -> Option<String> {
    let before = url.split(".m4s").next()?;
    if before.len() == url.len() {
        return None;
    }
    let id = &before[before.rfind('-')? + 1..];
    (!id.is_empty() && id.len() <= 32 && id.bytes().all(|byte| byte.is_ascii_digit()))
        .then(|| id.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_login_limited_quality() {
        let preview = |heights: Vec<u16>| VideoPreview {
            heights,
            ..Default::default()
        };
        assert!(low_quality(&preview(vec![480, 360])));
        assert!(!low_quality(&preview(vec![1080, 480])));
        assert!(low_quality(&preview(Vec::new())));
    }

    #[test]
    fn trial_without_dash_keeps_episode_info() {
        let play = serde_json::json!({"is_preview": 1, "quality": 32});
        let cover = "https://i0.hdslb.com/episode.jpg";
        let preview = episode_preview(
            &play,
            "204 慕兰之战28".into(),
            Some(cover.into()),
            Some(1194.0),
        );
        assert!(low_quality(&preview));
        assert_eq!(preview.cookie_issue, Some(CookieIssue::PreviewOnly));
        assert_eq!(preview.thumbnail.as_deref(), Some(cover));
        assert_eq!(preview.duration, Some(1194.0));
        assert!(preview.heights.is_empty());
    }

    #[test]
    fn login_and_trial_are_independent() {
        assert_eq!(playback_issue(Some(true), None, false), None);
        assert_eq!(
            playback_issue(Some(true), None, true),
            Some(CookieIssue::Restricted)
        );
        assert_eq!(
            playback_issue(Some(false), None, true),
            Some(CookieIssue::NotLoggedIn)
        );
        assert_eq!(
            playback_issue(None, None, false),
            Some(CookieIssue::LoginUnknown)
        );
        assert_eq!(
            playback_issue(Some(false), Some(CookieIssue::Locked), true),
            Some(CookieIssue::Locked)
        );
    }

    #[test]
    fn extracts_format_id_from_dash_urls() {
        assert_eq!(
            format_id("https://upos.example/upgcxcode/1/2/31870356198-1-30120.m4s?e=abc")
                .as_deref(),
            Some("30120")
        );
        assert_eq!(
            format_id("https://upos.example/31870356198_hr1-1-30125.m4s?e=abc").as_deref(),
            Some("30125")
        );
        assert_eq!(format_id("https://upos.example/video.mp4"), None);
        assert_eq!(format_id("https://upos.example/-x.m4s"), None);
    }

    #[test]
    fn finds_episode_in_sections() {
        let info = serde_json::json!({
            "episodes": [{"id": 11, "title": "正片"}],
            "section": [{"episodes": [{"id": 21, "title": "PV"}]}]
        });
        assert_eq!(
            find_episode(&info, 11).and_then(|ep| ep["title"].as_str()),
            Some("正片")
        );
        assert_eq!(
            find_episode(&info, 21).and_then(|ep| ep["title"].as_str()),
            Some("PV")
        );
        assert!(find_episode(&info, 99).is_none());
    }
}
