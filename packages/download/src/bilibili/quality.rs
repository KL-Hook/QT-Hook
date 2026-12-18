//! B 站清晰度快速探测：直接调用站点接口，避免启动 yt-dlp。
use super::{api, bilibili_path, playlist};
use crate::auth::DownloadAuthSettings;
use crate::video::{PreviewFormat, VideoPreview};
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
) -> Option<VideoPreview> {
    let path = bilibili_path(url)?;
    let target = episode_id(&path)
        .map(Target::Episode)
        .or_else(|| playlist::video_target(url).map(|target| Target::Video(Box::new(target))))?;
    let client = crate::proxy::http_client(crate::proxy::current(), TIMEOUT).ok()?;
    let cookie = crate::auth::bilibili_cookie_header(auth, tools, url).await;
    match target {
        Target::Episode(ep) => bangumi(&client, ep, cookie.as_deref()).await,
        Target::Video(target) => video(&client, &target, cookie.as_deref()).await,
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
    cookie: Option<&str>,
) -> Option<VideoPreview> {
    let referer = format!("https://www.bilibili.com/video/{}", target.id);
    let view_url = format!(
        "https://api.bilibili.com/x/web-interface/view?{}",
        target.query
    );
    let view = api::api(client, &view_url, &referer, cookie).await.ok()?;
    let mut title = view["title"].as_str()?.trim().to_owned();
    if title.is_empty() {
        return None;
    }
    let pages = view["pages"].as_array().cloned().unwrap_or_default();
    let current = playlist::valid_page(target.page, pages.len());
    let page = pages.get(current as usize - 1);
    let cid = page
        .and_then(|page| page["cid"].as_u64())
        .or_else(|| view["cid"].as_u64())?;
    if pages.len() > 1 {
        let part = page
            .and_then(|page| page["part"].as_str())
            .unwrap_or_default();
        title = format!("{title} p{current:02} {part}");
    }
    let duration = page
        .and_then(|page| page["duration"].as_f64())
        .or_else(|| view["duration"].as_f64());
    let thumbnail = view["pic"].as_str().map(str::to_owned);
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

async fn bangumi(client: &Client, ep: u64, cookie: Option<&str>) -> Option<VideoPreview> {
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
    let thumbnail = episode["cover"].as_str().map(str::to_owned);
    let duration = episode["duration"].as_f64().map(|ms| ms / 1000.0);
    let play_url =
        format!("https://api.bilibili.com/pgc/player/web/playurl?ep_id={ep}&{PLAYURL_QUERY}");
    let play = api::pgc(client, &play_url, &referer, cookie).await.ok()?;
    formats(&play, title, thumbnail, duration)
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
