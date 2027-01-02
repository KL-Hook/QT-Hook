//! B 站链接分类与列表解析入口（视频/多 P/合集、番剧、UP 主空间）。
mod api;
mod bangumi;
mod playlist;
mod quality;
mod space;
mod space_cache;

use crate::auth::DownloadAuthSettings;
use crate::playlist::{PlaylistError, PlaylistPreview};
use std::{path::Path, time::Duration};
use url::Url;

/// 直接调用 B 站接口快速获取清晰度列表；不支持的链接返回 None 回退 yt-dlp。
pub(crate) async fn probe(
    url: &Url,
    tools: &Path,
    auth: &DownloadAuthSettings,
    force_cookie_refresh: bool,
    on_metadata: &mut (impl FnMut(crate::video::VideoMetadata) + Send),
) -> Option<crate::video::VideoPreview> {
    quality::probe(url, tools, auth, force_cookie_refresh, on_metadata).await
}

/// 试看、缺少视频轨道或仅有低清晰度时，使用 yt-dlp 复核。
pub(crate) use quality::low_quality as limited_quality;

pub(crate) fn bilibili_path(url: &Url) -> Option<String> {
    if !crate::playlist::is_bilibili_host(url) {
        return None;
    }
    let path = url.path().trim_end_matches('/');
    Some(if path.is_empty() {
        "/".into()
    } else {
        path.to_owned()
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SpaceTarget {
    pub mid: u64,
    pub uploads: bool,
}

pub(super) fn space_target(url: &Url) -> Option<SpaceTarget> {
    let host = url.host_str()?.to_ascii_lowercase();
    let parts = url
        .path()
        .split('/')
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>();
    let (mid, uploads) = if host == "space.bilibili.com" {
        let mid = parts.first()?.parse::<u64>().ok()?;
        let uploads = match parts.get(1).copied() {
            None | Some("video") | Some("upload") => true,
            Some("lists") => false,
            Some(_) => return None,
        };
        (mid, uploads)
    } else {
        if parts.first().copied() != Some("space") {
            return None;
        }
        let mid = parts.get(1)?.parse::<u64>().ok()?;
        let uploads = match parts.get(2).copied() {
            None | Some("video") => true,
            Some("lists") => false,
            Some(_) => return None,
        };
        (mid, uploads)
    };
    (mid > 0).then_some(SpaceTarget { mid, uploads })
}

fn course_episode(path: &str) -> Option<u64> {
    path.strip_prefix("/cheese/play/ep")?
        .parse()
        .ok()
        .filter(|id| *id > 0)
}

async fn course_data(
    client: &reqwest::Client,
    ep: u64,
) -> Result<serde_json::Value, PlaylistError> {
    api::api(
        client,
        &format!("https://api.bilibili.com/pugv/view/web/season?ep_id={ep}"),
        &format!("https://www.bilibili.com/cheese/play/ep{ep}"),
        None,
    )
    .await
}

pub(crate) async fn course_covers(url: &Url) -> Option<[Option<String>; 2]> {
    let ep = course_episode(&bilibili_path(url)?)?;
    let client = crate::proxy::http_client(crate::proxy::current(), Duration::from_secs(8)).ok()?;
    let data = course_data(&client, ep).await.ok()?;
    Some(course_cover_urls(&data, ep))
}

fn course_cover_urls(data: &serde_json::Value, ep: u64) -> [Option<String>; 2] {
    let lesson = data["episodes"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|lesson| lesson["id"].as_u64() == Some(ep));
    [
        lesson.and_then(|lesson| lesson["cover"].as_str()),
        data["cover"].as_str(),
    ]
    .map(|raw| {
        crate::video::clean_thumbnail(raw).filter(|url| crate::video::thumbnail_supported(url))
    })
}

fn course_list(data: &serde_json::Value, current: u64) -> Result<PlaylistPreview, PlaylistError> {
    let mut entries = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for lesson in data["episodes"].as_array().into_iter().flatten() {
        let Some(id) = lesson["id"]
            .as_u64()
            .filter(|id| *id > 0 && seen.insert(*id))
        else {
            continue;
        };
        entries.push(crate::playlist::PlaylistEntry {
            index: entries.len() + 1,
            id: id.to_string(),
            title: lesson["title"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("EP{id}")),
            url: format!("https://www.bilibili.com/cheese/play/ep{id}"),
            duration: lesson["duration"].as_f64().filter(|s| *s > 0.0),
        });
    }
    if entries.is_empty() {
        return Err(PlaylistError::new("playlist_empty"));
    }
    if !seen.contains(&current) {
        return Err(PlaylistError::new("playlist_unavailable"));
    }
    let total = entries.len();
    Ok(crate::playlist::paginate(
        data["title"].as_str().unwrap_or("Bilibili").to_owned(),
        entries,
        total,
        Some(current.to_string()),
        vec![],
        1,
        total,
    ))
}

fn bangumi_target(path: &str) -> Option<bangumi::BangumiTarget> {
    let rest = path.strip_prefix("/bangumi/play/")?;
    if let Some(id) = rest.strip_prefix("ss") {
        return id
            .parse::<u64>()
            .ok()
            .filter(|id| *id > 0)
            .map(bangumi::BangumiTarget::Season);
    }
    if let Some(id) = rest.strip_prefix("ep") {
        return id
            .parse::<u64>()
            .ok()
            .filter(|id| *id > 0)
            .map(bangumi::BangumiTarget::Episode);
    }
    None
}

pub(crate) fn requires_playlist(url: &Url) -> bool {
    let Some(path) = bilibili_path(url) else {
        return false;
    };
    space_target(url).is_some()
        || bangumi_target(&path).is_some()
        || course_episode(&path).is_some()
}

/// 可在列表解析期间并行预热清晰度探测的规范化视频地址。
pub(crate) fn preview_target(url: &Url) -> Option<String> {
    let path = bilibili_path(url)?;
    if !path.starts_with("/video/") {
        return None;
    }
    playlist::canonical_url(url)
}

pub(crate) async fn preview(
    url: &Url,
    tools: &Path,
    auth: &DownloadAuthSettings,
    start: usize,
    limit: usize,
) -> Result<Option<PlaylistPreview>, PlaylistError> {
    let Some(path) = bilibili_path(url) else {
        return Ok(None);
    };
    let proxy = crate::proxy::current();
    let client = crate::proxy::http_client(proxy, Duration::from_secs(15))
        .map_err(|_| PlaylistError::new("playlist_unavailable"))?;
    if let Some(ep) = course_episode(&path) {
        let data = course_data(&client, ep).await?;
        return course_list(&data, ep).map(Some);
    }
    if let Some(target) = bangumi_target(&path) {
        let watched = match target {
            bangumi::BangumiTarget::Season(_) => {
                let client = client.clone();
                let url = url.clone();
                let auth = auth.clone();
                let tools = tools.to_owned();
                Some(tokio::spawn(async move {
                    let header = crate::auth::bilibili_cookie_header(&auth, &tools, &url).await?;
                    api::watched_episodes(&client, &header).await
                }))
            }
            bangumi::BangumiTarget::Episode(_) => None,
        };
        return bangumi::read(&client, target, watched).await.map(Some);
    }
    if let Some(target) = space_target(url) {
        return if target.uploads {
            space::read_uploads(&client, target.mid, start, limit, auth, tools).await
        } else {
            space::read_lists(&client, target.mid, start, limit, auth, tools).await
        }
        .map(Some);
    }
    if !path.starts_with("/video/") {
        return Ok(None);
    }
    let cookie = crate::auth::bilibili_cookie_header(auth, tools, url).await;
    match playlist::read_video(&client, url, proxy, cookie.as_deref()).await {
        Ok(Some(preview)) => Ok(Some(preview)),
        Ok(None) => Ok(None),
        Err(error) => {
            tracing::warn!(
                stage = "video",
                code = error.code,
                "bilibili video list unavailable"
            );
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn course_cover_prefers_matching_lesson_and_keeps_course_fallback() {
        let course = "https://archive.biliimg.com/bfs/archive/course.jpg";
        let lesson = "https://archive.biliimg.com/bfs/archive/lesson.jpg";
        let data = serde_json::json!({"cover":course,"episodes":[
            {"id":1,"cover":"https://example.org/untrusted.jpg"},
            {"id":34771,"cover":lesson}
        ]});
        assert_eq!(
            course_cover_urls(&data, 34771),
            [Some(lesson.into()), Some(course.into())]
        );
        assert_eq!(course_cover_urls(&data, 1), [None, Some(course.into())]);
        assert_eq!(course_cover_urls(&data, 2), [None, Some(course.into())]);
    }

    #[test]
    fn course_keeps_order_and_focus() -> Result<(), String> {
        let link = Url::parse("https://www.bilibili.com/cheese/play/ep34769?csource=private_space_class_null&spm_id_from=333.1387.0.0").map_err(|e| e.to_string())?;
        assert!(requires_playlist(&link));
        let data = serde_json::json!({"title":"课程","episodes":[{"id":34835,"title":"宣传片"},{"id":34769,"title":"5.2 倾听：介绍一个基本框架","duration":756},{"id":34769}]});
        let list = course_list(&data, 34769).map_err(|e| e.code.to_string())?;
        assert_eq!(list.entries.len(), 2);
        assert_eq!(list.focus_id.as_deref(), Some("34769"));
        assert_eq!(list.entries[1].duration, Some(756.0));
        assert_eq!(
            list.entries[1].url,
            "https://www.bilibili.com/cheese/play/ep34769"
        );
        assert!(course_list(&data, 1).is_err());
        Ok(())
    }

    fn url(text: &str) -> Option<Url> {
        Url::parse(text).ok()
    }

    #[test]
    fn classifies_space_and_bangumi_links() {
        let uploads = url("https://space.bilibili.com/354");
        assert_eq!(
            uploads.as_ref().and_then(space_target),
            Some(SpaceTarget {
                mid: 354,
                uploads: true
            })
        );
        let lists = url("https://space.bilibili.com/354/lists");
        assert_eq!(
            lists.as_ref().and_then(space_target),
            Some(SpaceTarget {
                mid: 354,
                uploads: false
            })
        );
        let web = url("https://www.bilibili.com/space/354");
        assert_eq!(
            web.as_ref().and_then(space_target),
            Some(SpaceTarget {
                mid: 354,
                uploads: true
            })
        );
        let video = url("https://space.bilibili.com/354/video");
        assert_eq!(
            video.as_ref().and_then(space_target),
            Some(SpaceTarget {
                mid: 354,
                uploads: true
            })
        );
        assert_eq!(
            url("https://space.bilibili.com/0")
                .as_ref()
                .and_then(space_target),
            None
        );
        assert_eq!(
            url("https://space.bilibili.com/abc")
                .as_ref()
                .and_then(space_target),
            None
        );
        assert_eq!(
            bangumi_target("/bangumi/play/ss123"),
            Some(bangumi::BangumiTarget::Season(123))
        );
        assert_eq!(
            bangumi_target("/bangumi/play/ep456"),
            Some(bangumi::BangumiTarget::Episode(456))
        );
        assert_eq!(bangumi_target("/bangumi/play/ss"), None);
        if let Some(url) = url("https://www.bilibili.com/bangumi/play/ss123") {
            assert!(requires_playlist(&url));
        }
    }

    #[test]
    fn video_urls_are_not_required_playlists() {
        let video = url("https://www.bilibili.com/video/BV1xx411c7mD?p=2");
        assert!(video.is_some());
        assert!(!video.as_ref().is_some_and(requires_playlist));
        if let Some(url) = url("https://space.bilibili.com/354") {
            assert!(requires_playlist(&url));
        }
    }
}
