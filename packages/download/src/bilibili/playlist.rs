//! B 站视频列表：多 P 与 UGC 合集解析。
use super::api;
use crate::playlist::{PlaylistEntry, PlaylistError, PlaylistPreview, paginate};
use qt_hook_core::proxy::Proxy;
use reqwest::Client;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tokio::sync::OnceCell;
use url::Url;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct VideoTarget {
    pub(super) id: String,
    pub(super) query: String,
    pub(super) page: u32,
}

pub(super) fn video_target(url: &Url) -> Option<VideoTarget> {
    let path = url.path().trim_matches('/');
    let rest = path.strip_prefix("video/")?;
    let segment = rest.split('/').next()?;
    let (id, query) = if let Some(bvid) = segment.strip_prefix("BV") {
        let valid = !bvid.is_empty()
            && segment.len() <= 32
            && segment.chars().all(|c| c.is_ascii_alphanumeric());
        if !valid {
            return None;
        }
        (segment.to_owned(), format!("bvid={segment}"))
    } else {
        let aid = segment.strip_prefix("av")?;
        let aid = aid.parse::<u64>().ok().filter(|aid| *aid > 0)?;
        (format!("av{aid}"), format!("aid={aid}"))
    };
    let page = url
        .query_pairs()
        .find_map(|(key, value)| (key == "p").then(|| value.parse::<u32>().ok()).flatten())
        .filter(|page| (1..=100_000).contains(page))
        .unwrap_or(1);
    Some(VideoTarget { id, query, page })
}

/// 普通视频的规范化地址，与列表解析后入队条目保持一致。
pub(super) fn canonical_url(url: &Url) -> Option<String> {
    let target = video_target(url)?;
    if !target.id.starts_with("BV") {
        return None;
    }
    Some(if target.page > 1 {
        format!(
            "https://www.bilibili.com/video/{}?p={}",
            target.id, target.page
        )
    } else {
        format!("https://www.bilibili.com/video/{}", target.id)
    })
}

const VIEW_TTL: Duration = Duration::from_secs(120);
const VIEW_CAPACITY: usize = 32;

type ViewRequest = OnceCell<(Instant, Arc<Value>)>;

#[derive(PartialEq, Eq)]
struct ViewKey {
    id: String,
    proxy: Proxy,
    session: Option<[u8; 32]>,
}

impl ViewKey {
    fn new(target: &VideoTarget, proxy: Proxy, cookie: Option<&str>) -> Self {
        Self {
            id: target.id.clone(),
            proxy,
            session: cookie.map(|cookie| Sha256::digest(cookie.as_bytes()).into()),
        }
    }
}

#[derive(Default)]
struct ViewCache(Vec<(ViewKey, Arc<ViewRequest>)>);

impl ViewCache {
    fn request(&mut self, key: ViewKey) -> Arc<ViewRequest> {
        self.0.retain(|(_, entry)| {
            entry.get().map_or_else(
                || Arc::strong_count(entry) > 1,
                |(at, _)| at.elapsed() < VIEW_TTL,
            )
        });
        if let Some(index) = self.0.iter().position(|(cached, _)| *cached == key) {
            let pair = self.0.remove(index);
            let request = Arc::clone(&pair.1);
            self.0.push(pair);
            return request;
        }
        let request = Arc::new(OnceCell::new());
        if self.0.len() == VIEW_CAPACITY {
            let Some(index) = self.0.iter().position(|(_, entry)| entry.get().is_some()) else {
                return request;
            };
            self.0.remove(index);
        }
        self.0.push((key, Arc::clone(&request)));
        request
    }
}

static VIEW_CACHE: Mutex<ViewCache> = Mutex::new(ViewCache(Vec::new()));

pub(super) async fn view(
    client: &Client,
    target: &VideoTarget,
    proxy: Proxy,
    cookie: Option<&str>,
) -> Result<Arc<Value>, PlaylistError> {
    let request = VIEW_CACHE
        .lock()
        .unwrap_or_else(|error| error.into_inner())
        .request(ViewKey::new(target, proxy, cookie));
    let (_, data) = request
        .get_or_try_init(|| async {
            let api_url = format!(
                "https://api.bilibili.com/x/web-interface/view?{}",
                target.query
            );
            let referer = format!("https://www.bilibili.com/video/{}", target.id);
            let data = api::api(client, &api_url, &referer, cookie).await?;
            Ok((Instant::now(), Arc::new(data)))
        })
        .await?;
    Ok(Arc::clone(data))
}

pub(super) async fn read_video(
    client: &Client,
    url: &Url,
    proxy: Proxy,
    cookie: Option<&str>,
) -> Result<Option<PlaylistPreview>, PlaylistError> {
    let target = video_target(url).ok_or_else(|| PlaylistError::new("playlist_unavailable"))?;
    let data = view(client, &target, proxy, cookie)
        .await
        .inspect_err(|error| {
            tracing::warn!(
                stage = "video-view",
                code = error.code,
                "bilibili video view failed"
            );
        })?;
    let title = data["title"]
        .as_str()
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .unwrap_or("Bilibili")
        .to_owned();
    let bvid = data["bvid"]
        .as_str()
        .filter(|bvid| !bvid.is_empty())
        .unwrap_or(&target.id);
    if let Some(preview) = video_pages_preview(&title, bvid, &data["pages"], target.page) {
        return Ok(Some(preview));
    }
    if let Some(preview) = collection_preview(&title, bvid, &data["ugc_season"]) {
        return Ok(Some(preview));
    }
    Ok(Some(single_preview(&title, bvid, &data)))
}

fn single_preview(title: &str, bvid: &str, data: &Value) -> PlaylistPreview {
    let duration = data["pages"]
        .as_array()
        .and_then(|pages| pages.first())
        .and_then(|page| page["duration"].as_f64())
        .filter(|duration| *duration > 0.0)
        .or_else(|| data["duration"].as_f64().filter(|duration| *duration > 0.0));
    let entry = PlaylistEntry {
        index: 1,
        id: bvid.to_owned(),
        title: title.to_owned(),
        url: format!("https://www.bilibili.com/video/{bvid}"),
        duration,
    };
    paginate(
        title.to_owned(),
        vec![entry],
        1,
        Some(bvid.to_owned()),
        Vec::new(),
        1,
        1,
    )
}

pub(super) fn valid_page(page: u32, count: usize) -> u32 {
    if page == 0 || page as usize > count {
        1
    } else {
        page
    }
}

fn video_pages_preview(
    title: &str,
    bvid: &str,
    pages: &Value,
    page: u32,
) -> Option<PlaylistPreview> {
    let pages = pages.as_array()?;
    if pages.len() <= 1 {
        return None;
    }
    let entries = pages
        .iter()
        .enumerate()
        .map(|(index, page)| {
            let number = index + 1;
            let id = format!("{bvid}?p={number}");
            let part = page["part"]
                .as_str()
                .map(str::trim)
                .filter(|part| !part.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("P{number}"));
            PlaylistEntry {
                index: number,
                url: format!("https://www.bilibili.com/video/{id}"),
                id: id.clone(),
                title: part,
                duration: page["duration"].as_f64().filter(|duration| *duration > 0.0),
            }
        })
        .collect::<Vec<_>>();
    let current = valid_page(page, pages.len());
    let focus = format!("{bvid}?p={current}");
    let total = entries.len();
    Some(paginate(
        title.to_owned(),
        entries,
        total,
        Some(focus),
        Vec::new(),
        1,
        total,
    ))
}

fn collection_preview(title: &str, bvid: &str, season: &Value) -> Option<PlaylistPreview> {
    let sections = season["sections"].as_array()?;
    let mut seen = HashSet::new();
    let mut entries = Vec::new();
    for episode in sections
        .iter()
        .filter_map(|section| section["episodes"].as_array())
        .flatten()
    {
        let Some(ep_bvid) = episode["bvid"].as_str().filter(|bvid| !bvid.is_empty()) else {
            continue;
        };
        if !seen.insert(ep_bvid.to_owned()) {
            continue;
        }
        let entry_title = episode["title"]
            .as_str()
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .or_else(|| {
                episode["arc"]["title"]
                    .as_str()
                    .map(str::trim)
                    .filter(|title| !title.is_empty())
            })
            .unwrap_or(ep_bvid)
            .to_owned();
        entries.push(PlaylistEntry {
            index: entries.len() + 1,
            id: ep_bvid.to_owned(),
            title: entry_title,
            url: format!("https://www.bilibili.com/video/{ep_bvid}"),
            duration: episode["arc"]["duration"]
                .as_f64()
                .filter(|duration| *duration > 0.0),
        });
    }
    if entries.len() <= 1 {
        return None;
    }
    let focus = seen.contains(bvid).then(|| bvid.to_owned());
    let total = entries.len();
    Some(paginate(
        title.to_owned(),
        entries,
        total,
        focus,
        Vec::new(),
        1,
        total,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(text: &str) -> Option<Url> {
        Url::parse(text).ok()
    }

    #[test]
    fn shares_view_across_pages_but_not_sessions_or_proxies() -> Result<(), url::ParseError> {
        let a = Url::parse("https://www.bilibili.com/video/BV123?p=1")?;
        let b = Url::parse("https://www.bilibili.com/video/BV123?p=2")?;
        let (Some(a), Some(b)) = (video_target(&a), video_target(&b)) else {
            panic!("应能解析分 P 链接");
        };
        let mut cache = ViewCache::default();
        let first = cache.request(ViewKey::new(&a, Proxy::Auto, None));
        let second = cache.request(ViewKey::new(&b, Proxy::Auto, None));
        assert!(Arc::ptr_eq(&first, &second));
        let authenticated = cache.request(ViewKey::new(&b, Proxy::Auto, Some("session=test")));
        let direct = cache.request(ViewKey::new(&b, Proxy::Direct, None));
        assert!(!Arc::ptr_eq(&first, &authenticated));
        assert!(!Arc::ptr_eq(&first, &direct));
        Ok(())
    }

    #[test]
    fn parses_video_targets() {
        let bvid = url("https://www.bilibili.com/video/BV1xx411c7mD?p=3&spm_id_from=333");
        assert_eq!(
            bvid.as_ref().and_then(video_target),
            Some(VideoTarget {
                id: "BV1xx411c7mD".into(),
                query: "bvid=BV1xx411c7mD".into(),
                page: 3
            })
        );
        let av = url("https://m.bilibili.com/video/av170001");
        assert_eq!(
            av.as_ref().and_then(video_target),
            Some(VideoTarget {
                id: "av170001".into(),
                query: "aid=170001".into(),
                page: 1
            })
        );
        assert_eq!(
            url("https://www.bilibili.com/video/xx")
                .as_ref()
                .and_then(video_target),
            None
        );
    }

    #[test]
    fn builds_canonical_preview_target() {
        let single = url("https://www.bilibili.com/video/BV1xx411c7mD?spm_id_from=333&p=1");
        assert_eq!(
            single.as_ref().and_then(canonical_url).as_deref(),
            Some("https://www.bilibili.com/video/BV1xx411c7mD")
        );
        let multi = url("https://www.bilibili.com/video/BV1xx411c7mD?p=3");
        assert_eq!(
            multi.as_ref().and_then(canonical_url).as_deref(),
            Some("https://www.bilibili.com/video/BV1xx411c7mD?p=3")
        );
        assert_eq!(
            url("https://www.bilibili.com/video/av170001")
                .as_ref()
                .and_then(canonical_url),
            None
        );
    }

    #[test]
    fn builds_single_video_preview() -> Result<(), Box<dyn std::error::Error>> {
        let data: Value =
            serde_json::from_str(r#"{"pages": [{"page": 1, "part": "正片", "duration": 557}]}"#)?;
        let preview = single_preview("单条视频", "BV1VL411U7MU", &data);
        assert_eq!(preview.entries.len(), 1);
        assert_eq!(
            preview.entries[0].url,
            "https://www.bilibili.com/video/BV1VL411U7MU"
        );
        assert_eq!(preview.entries[0].duration, Some(557.0));
        assert_eq!(preview.focus_id.as_deref(), Some("BV1VL411U7MU"));
        assert!(!preview.truncated);
        Ok(())
    }

    #[test]
    fn builds_multi_page_preview() -> Result<(), Box<dyn std::error::Error>> {
        let pages: Value = serde_json::from_str(
            r#"[
                {"part": "第一集", "duration": 120},
                {"part": "第二集", "duration": 130}
            ]"#,
        )?;
        let preview =
            video_pages_preview("课程", "BV1xx411c7mD", &pages, 2).ok_or("expected preview")?;
        assert_eq!(preview.entries.len(), 2);
        assert_eq!(preview.focus_id.as_deref(), Some("BV1xx411c7mD?p=2"));
        assert_eq!(
            preview.entries[0].url,
            "https://www.bilibili.com/video/BV1xx411c7mD?p=1"
        );
        assert_eq!(preview.entries[1].duration, Some(130.0));
        Ok(())
    }

    #[test]
    fn builds_collection_preview_and_dedupes() -> Result<(), Box<dyn std::error::Error>> {
        let season: Value = serde_json::from_str(
            r#"{
                "sections": [
                    {"episodes": [
                        {"bvid": "BV1", "title": "一", "arc": {"duration": 60}},
                        {"bvid": "BV2", "title": "二", "arc": {"duration": 70}}
                    ]},
                    {"episodes": [
                        {"bvid": "BV2", "title": "二", "arc": {"duration": 70}},
                        {"bvid": "BV3", "title": "", "arc": {"title": "三", "duration": 80}}
                    ]}
                ]
            }"#,
        )?;
        let preview = collection_preview("合集", "BV2", &season).ok_or("expected preview")?;
        assert_eq!(preview.entries.len(), 3);
        assert_eq!(preview.focus_id.as_deref(), Some("BV2"));
        assert_eq!(preview.entries[2].title, "三");
        assert!(collection_preview("合集", "BV2", &serde_json::json!({"sections": []})).is_none());
        Ok(())
    }
}
