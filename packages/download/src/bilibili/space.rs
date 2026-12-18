//! UP 主空间：投稿列表与合集/系列列表。
use super::{api, space_cache};
use crate::auth::DownloadAuthSettings;
use crate::playlist::{PlaylistEntry, PlaylistError, PlaylistPreview, paginate};
use futures_util::StreamExt;
use reqwest::Client;
use serde_json::Value;
use std::{collections::HashSet, path::Path};
use url::Url;

const UPLOAD_PAGE: usize = 30;
const LIST_PAGE: usize = 20;
const ARCHIVE_PAGE: usize = 30;
const MAX_ENTRIES: usize = 1000;
const MAX_GROUP_PAGES: u64 = 40;

pub(super) async fn read_uploads(
    client: &Client,
    mid: u64,
    start: usize,
    limit: usize,
    auth: &DownloadAuthSettings,
    tools: &Path,
) -> Result<PlaylistPreview, PlaylistError> {
    let start = start.max(1);
    let limit = limit.max(1);
    let first_page = ((start - 1) / UPLOAD_PAGE + 1) as u64;
    let referer = format!("https://space.bilibili.com/{mid}/upload/video");
    let cookie = match Url::parse(&referer) {
        Ok(url) => crate::auth::bilibili_cookie_header(auth, tools, &url).await,
        Err(_) => None,
    };
    let mut page = first_page;
    let mut entries = Vec::new();
    let mut total = 0usize;
    loop {
        let url = format!(
            "https://api.bilibili.com/x/series/recArchivesByKeywords?mid={mid}&keywords=&order=pubdate&tid=0&pn={page}&ps={UPLOAD_PAGE}"
        );
        let data = api::api(client, &url, &referer, cookie.as_deref())
            .await
            .inspect_err(|error| {
                tracing::warn!(
                    stage = "space-uploads",
                    code = error.code,
                    "bilibili uploads failed"
                );
            })?;
        let archives = data["archives"].as_array().cloned().unwrap_or_default();
        if archives.is_empty() {
            if entries.is_empty() {
                return Err(PlaylistError::new("playlist_empty"));
            }
            total = entries.len();
            break;
        }
        let (page_entries, page_total) = parse_uploads(&data, page, UPLOAD_PAGE)?;
        total = page_total.max(total);
        entries.extend(page_entries);
        let reached = entries.last().map_or(start, |entry| entry.index);
        if reached >= start + limit || reached >= total || page >= first_page + 20 {
            break;
        }
        page += 1;
    }
    Ok(paginate(
        format!("UP 主 {mid} 的投稿"),
        entries,
        total,
        None,
        Vec::new(),
        start,
        limit,
    ))
}

fn archive_entries(archives: &[Value]) -> Vec<PlaylistEntry> {
    let mut entries = Vec::new();
    for archive in archives {
        let Some(bvid) = archive["bvid"].as_str().filter(|bvid| !bvid.is_empty()) else {
            continue;
        };
        let title = archive["title"]
            .as_str()
            .map(str::trim)
            .filter(|title| !title.is_empty())
            .unwrap_or(bvid)
            .to_owned();
        entries.push(PlaylistEntry {
            index: 0,
            id: bvid.to_owned(),
            title,
            url: format!("https://www.bilibili.com/video/{bvid}"),
            duration: archive["duration"]
                .as_f64()
                .filter(|duration| *duration > 0.0),
        });
    }
    entries
}

fn parse_uploads(
    data: &Value,
    page: u64,
    page_size: usize,
) -> Result<(Vec<PlaylistEntry>, usize), PlaylistError> {
    let archives = data["archives"].as_array().cloned().unwrap_or_default();
    let mut entries = archive_entries(&archives);
    if entries.is_empty() {
        return Err(PlaylistError::new("playlist_empty"));
    }
    let base = page.saturating_sub(1).saturating_mul(page_size as u64) as usize;
    for (offset, entry) in entries.iter_mut().enumerate() {
        entry.index = base + offset + 1;
    }
    let total = data["page"]["total"]
        .as_u64()
        .map(|total| total as usize)
        .unwrap_or(base + entries.len())
        .max(base + entries.len());
    Ok((entries, total))
}

pub(super) async fn read_lists(
    client: &Client,
    mid: u64,
    start: usize,
    limit: usize,
    auth: &DownloadAuthSettings,
    tools: &Path,
) -> Result<PlaylistPreview, PlaylistError> {
    let key = space_cache::key(mid, auth);
    let snapshot = if let Some(snapshot) = space_cache::load(&key) {
        snapshot
    } else {
        let url = Url::parse(&format!("https://space.bilibili.com/{mid}/lists"))
            .map_err(|_| PlaylistError::new("playlist_unavailable"))?;
        let cookie = crate::auth::bilibili_cookie_header(auth, tools, &url).await;
        let snapshot = fetch_all(client, mid, cookie.as_deref()).await?;
        space_cache::store(key, snapshot.clone());
        snapshot
    };
    let total = snapshot.entries.len();
    Ok(paginate(
        snapshot.title,
        snapshot.entries,
        total,
        None,
        snapshot.warnings,
        start.max(1),
        limit,
    ))
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum GroupKind {
    Season,
    Series,
}

#[derive(Clone, Debug, PartialEq)]
struct Group {
    kind: GroupKind,
    id: u64,
    name: String,
    total: usize,
    inline: Vec<PlaylistEntry>,
}

fn parse_group(item: &Value, kind: GroupKind) -> Option<Group> {
    let meta = &item["meta"];
    let id = match kind {
        GroupKind::Season => meta["season_id"].as_u64(),
        GroupKind::Series => meta["series_id"].as_u64(),
    }?;
    if id == 0 {
        return None;
    }
    let name = meta["name"]
        .as_str()
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            format!(
                "{} {id}",
                match kind {
                    GroupKind::Season => "合集",
                    GroupKind::Series => "系列",
                }
            )
        });
    let inline = archive_entries(
        item["archives"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or(&[]),
    );
    let total = meta["total"]
        .as_u64()
        .map(|total| total as usize)
        .unwrap_or(inline.len())
        .max(inline.len());
    Some(Group {
        kind,
        id,
        name,
        total,
        inline,
    })
}

fn parse_groups(data: &Value) -> Vec<Group> {
    let items = &data["items_lists"];
    let mut groups = Vec::new();
    for item in items["seasons_list"].as_array().into_iter().flatten() {
        if let Some(group) = parse_group(item, GroupKind::Season) {
            groups.push(group);
        }
    }
    for item in items["series_list"].as_array().into_iter().flatten() {
        if let Some(group) = parse_group(item, GroupKind::Series) {
            groups.push(group);
        }
    }
    groups
}

async fn fetch_all(
    client: &Client,
    mid: u64,
    cookie: Option<&str>,
) -> Result<space_cache::Snapshot, PlaylistError> {
    let referer = format!("https://space.bilibili.com/{mid}/lists");
    let mut groups = Vec::new();
    let mut page = 1u64;
    loop {
        let url = format!(
            "https://api.bilibili.com/x/polymer/web-space/seasons_series_list?mid={mid}&page_num={page}&page_size={LIST_PAGE}"
        );
        let data = api::api(client, &url, &referer, cookie)
            .await
            .inspect_err(|error| {
                tracing::warn!(
                    stage = "space-lists",
                    code = error.code,
                    "bilibili lists failed"
                );
            })?;
        let parsed = parse_groups(&data);
        let empty = parsed.is_empty();
        groups.extend(parsed);
        let page_info = if data["items_lists"]["page"].is_object() {
            &data["items_lists"]["page"]
        } else {
            &data["page"]
        };
        let total = page_info["total"].as_u64().unwrap_or(0);
        let size = page_info["page_size"].as_u64().unwrap_or(LIST_PAGE as u64);
        if empty || total == 0 || page.saturating_mul(size) >= total || page >= 50 {
            break;
        }
        page += 1;
    }
    if groups.is_empty() {
        return Err(PlaylistError::new(if cookie.is_some() {
            "playlist_empty"
        } else {
            "playlist_empty_anonymous"
        }));
    }
    let mut results =
        futures_util::stream::iter(groups.into_iter().enumerate().map(|(position, group)| {
            let client = client.clone();
            let cookie = cookie.map(str::to_owned);
            async move {
                let entries = fetch_group(&client, mid, &group, cookie.as_deref()).await;
                (position, group.name, entries)
            }
        }))
        .buffer_unordered(4)
        .collect::<Vec<_>>()
        .await;
    results.sort_by_key(|(position, _, _)| *position);
    let (entries, warnings) = merge_groups(
        results
            .into_iter()
            .map(|(_, name, entries)| (name, entries))
            .collect(),
    );
    if entries.is_empty() {
        return Err(PlaylistError::new("playlist_empty"));
    }
    Ok(space_cache::Snapshot {
        title: format!("UP 主 {mid} 的合集与系列"),
        entries,
        warnings,
    })
}

async fn fetch_group(
    client: &Client,
    mid: u64,
    group: &Group,
    cookie: Option<&str>,
) -> Result<Vec<PlaylistEntry>, PlaylistError> {
    if !group.inline.is_empty() && group.inline.len() >= group.total {
        return Ok(group.inline.clone());
    }
    let referer = format!("https://space.bilibili.com/{mid}/lists");
    let mut entries = Vec::new();
    let mut page = 1u64;
    loop {
        let url = match group.kind {
            GroupKind::Season => format!(
                "https://api.bilibili.com/x/polymer/web-space/seasons_archives_list?mid={mid}&season_id={}&sort_reverse=false&page_num={page}&page_size={ARCHIVE_PAGE}",
                group.id
            ),
            GroupKind::Series => format!(
                "https://api.bilibili.com/x/series/archives?mid={mid}&series_id={}&only_normal=true&sort=desc&pn={page}&ps={ARCHIVE_PAGE}",
                group.id
            ),
        };
        let data = api::api(client, &url, &referer, cookie).await?;
        let archives = data["archives"].as_array().cloned().unwrap_or_default();
        if archives.is_empty() {
            break;
        }
        entries.extend(archive_entries(&archives));
        let total = data["page"]["total"]
            .as_u64()
            .map(|total| total as usize)
            .unwrap_or(group.total)
            .max(entries.len());
        if entries.len() >= total || page >= MAX_GROUP_PAGES {
            break;
        }
        page += 1;
    }
    if entries.is_empty() {
        return Err(PlaylistError::new("playlist_empty"));
    }
    Ok(entries)
}

fn merge_groups(
    results: Vec<(String, Result<Vec<PlaylistEntry>, PlaylistError>)>,
) -> (Vec<PlaylistEntry>, Vec<String>) {
    let multiple = results.len() > 1;
    let mut seen = HashSet::new();
    let mut merged = Vec::new();
    let mut warnings = Vec::new();
    for (name, result) in results {
        if merged.len() >= MAX_ENTRIES {
            break;
        }
        match result {
            Ok(entries) => {
                for mut entry in entries {
                    if !seen.insert(entry.id.clone()) {
                        continue;
                    }
                    entry.index = merged.len() + 1;
                    if multiple {
                        entry.title = format!("[{name}] {}", entry.title);
                    }
                    merged.push(entry);
                    if merged.len() >= MAX_ENTRIES {
                        break;
                    }
                }
            }
            Err(error) => {
                tracing::warn!(
                    stage = "space-group",
                    code = error.code,
                    "bilibili group failed"
                );
                warnings.push(format!("「{name}」加载失败"));
            }
        }
    }
    (merged, warnings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_uploads_page() -> Result<(), Box<dyn std::error::Error>> {
        let data: Value = serde_json::from_str(
            r#"{
                "archives": [
                    {"bvid": "BV1", "title": "A", "duration": 30},
                    {"bvid": "BV2", "title": "", "duration": 0}
                ],
                "page": {"total": 150}
            }"#,
        )?;
        let (entries, total) = parse_uploads(&data, 2, 100)?;
        assert_eq!(total, 150);
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].index, 101);
        assert_eq!(entries[1].title, "BV2");
        assert!(parse_uploads(&serde_json::json!({"archives": []}), 1, 100).is_err());
        Ok(())
    }

    #[test]
    fn parses_groups_and_merges_with_prefix() -> Result<(), Box<dyn std::error::Error>> {
        let data: Value = serde_json::from_str(
            r#"{
                "items_lists": {
                    "seasons_list": [
                        {"meta": {"season_id": 10, "name": "课程", "total": 2}, "archives": [
                            {"bvid": "BV1", "title": "一", "duration": 10}
                        ]},
                        {"meta": {"season_id": 11, "name": "", "total": 1}}
                    ],
                    "series_list": [
                        {"meta": {"series_id": 20, "name": "系列", "total": 1}}
                    ]
                }
            }"#,
        )?;
        let groups = parse_groups(&data);
        assert_eq!(groups.len(), 3);
        assert_eq!(groups[0].kind, GroupKind::Season);
        assert_eq!(groups[0].total, 2);
        assert_eq!(groups[2].kind, GroupKind::Series);
        let (merged, warnings) = merge_groups(vec![
            (
                "课程".into(),
                Ok(vec![PlaylistEntry {
                    index: 0,
                    id: "BV1".into(),
                    title: "一".into(),
                    url: "https://www.bilibili.com/video/BV1".into(),
                    duration: Some(10.0),
                }]),
            ),
            (
                "系列".into(),
                Ok(vec![
                    PlaylistEntry {
                        index: 0,
                        id: "BV1".into(),
                        title: "重复".into(),
                        url: "https://www.bilibili.com/video/BV1".into(),
                        duration: None,
                    },
                    PlaylistEntry {
                        index: 0,
                        id: "BV2".into(),
                        title: "二".into(),
                        url: "https://www.bilibili.com/video/BV2".into(),
                        duration: None,
                    },
                ]),
            ),
            (
                "坏合集".into(),
                Err(PlaylistError::new("playlist_unavailable")),
            ),
        ]);
        assert_eq!(merged.len(), 2);
        assert_eq!(merged[0].title, "[课程] 一");
        assert_eq!(merged[1].title, "[系列] 二");
        assert_eq!(merged[1].index, 2);
        assert_eq!(warnings, vec!["「坏合集」加载失败"]);
        Ok(())
    }
}
