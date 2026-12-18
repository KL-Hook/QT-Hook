//! B 站番剧（PGC）整季列表解析与当前集定位。
use super::api;
use crate::playlist::{PlaylistEntry, PlaylistError, PlaylistPreview, paginate};
use reqwest::Client;
use serde_json::Value;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum BangumiTarget {
    Season(u64),
    Episode(u64),
}

pub(super) async fn read(
    client: &Client,
    target: BangumiTarget,
    watched: Option<tokio::task::JoinHandle<Option<Vec<u64>>>>,
) -> Result<PlaylistPreview, PlaylistError> {
    let (query, referer) = match target {
        BangumiTarget::Season(id) => (
            format!("season_id={id}"),
            format!("https://www.bilibili.com/bangumi/play/ss{id}"),
        ),
        BangumiTarget::Episode(id) => (
            format!("ep_id={id}"),
            format!("https://www.bilibili.com/bangumi/play/ep{id}"),
        ),
    };
    let result = api::pgc(
        client,
        &format!("https://api.bilibili.com/pgc/view/web/season?{query}"),
        &referer,
        None,
    )
    .await
    .inspect_err(|error| {
        tracing::warn!(
            stage = "bangumi",
            code = error.code,
            "bilibili bangumi failed"
        );
    })?;
    let watched = match watched {
        Some(handle) => handle.await.ok().flatten().unwrap_or_default(),
        None => Vec::new(),
    };
    parse_season(&result, target, &watched)
}

fn ep_title(episode: &Value, index: usize) -> String {
    let short = episode["title"]
        .as_str()
        .map(str::trim)
        .filter(|title| !title.is_empty());
    let long = episode["long_title"]
        .as_str()
        .map(str::trim)
        .filter(|title| !title.is_empty());
    match (short, long) {
        (Some(short), Some(long)) if short != long => format!("{short} {long}"),
        (Some(short), Some(_)) => short.to_owned(),
        (Some(short), None) => short.to_owned(),
        (None, Some(long)) => long.to_owned(),
        (None, None) => format!("第{}集", index + 1),
    }
}

pub(super) fn parse_season(
    result: &Value,
    target: BangumiTarget,
    watched: &[u64],
) -> Result<PlaylistPreview, PlaylistError> {
    let title = result["title"]
        .as_str()
        .or_else(|| result["season_title"].as_str())
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .unwrap_or("Bilibili")
        .to_owned();
    let mut episodes = result["episodes"].as_array().cloned().unwrap_or_default();
    let main_ready = match target {
        BangumiTarget::Episode(ep_id) => episodes
            .iter()
            .any(|episode| episode["id"].as_u64() == Some(ep_id)),
        BangumiTarget::Season(_) => !episodes.is_empty(),
    };
    if !main_ready {
        for section in result["section"].as_array().into_iter().flatten() {
            if let Some(items) = section["episodes"].as_array() {
                episodes.extend(items.iter().cloned());
            }
        }
    }
    let mut entries = Vec::new();
    let mut seen = HashSet::new();
    for episode in episodes {
        let Some(ep_id) = episode["id"].as_u64().filter(|id| *id > 0) else {
            continue;
        };
        if !seen.insert(ep_id) {
            continue;
        }
        let index = entries.len();
        let duration = episode["duration"]
            .as_f64()
            .filter(|duration| *duration > 0.0)
            .map(|milliseconds| milliseconds / 1000.0);
        entries.push(PlaylistEntry {
            index: index + 1,
            id: ep_id.to_string(),
            title: ep_title(&episode, index),
            url: format!("https://www.bilibili.com/bangumi/play/ep{ep_id}"),
            duration,
        });
    }
    if entries.is_empty() {
        return Err(PlaylistError::new("playlist_empty"));
    }
    let focus = match target {
        BangumiTarget::Episode(ep_id) => seen.contains(&ep_id).then(|| ep_id.to_string()),
        BangumiTarget::Season(_) => watched
            .iter()
            .find_map(|ep_id| seen.contains(ep_id).then(|| ep_id.to_string())),
    };
    let total = entries.len();
    Ok(paginate(title, entries, total, focus, Vec::new(), 1, total))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_season_preview_with_duration_and_titles() -> Result<(), Box<dyn std::error::Error>> {
        let result: Value = serde_json::from_str(
            r#"{
                "title": "测试番剧",
                "episodes": [
                    {"id": 11, "title": "1", "long_title": "开始", "duration": 120000},
                    {"id": 12, "title": "2", "long_title": "", "duration": 90000},
                    {"id": 12, "title": "重复", "duration": 1},
                    {"id": 13, "long_title": "终章", "duration": 0}
                ]
            }"#,
        )?;
        let preview = parse_season(&result, BangumiTarget::Season(1), &[999, 12])?;
        assert_eq!(preview.title, "测试番剧");
        assert_eq!(preview.entries.len(), 3);
        assert_eq!(preview.entries[0].title, "1 开始");
        assert_eq!(preview.entries[0].duration, Some(120.0));
        assert_eq!(preview.entries[1].title, "2");
        assert_eq!(preview.entries[2].title, "终章");
        assert_eq!(preview.entries[2].duration, None);
        assert_eq!(preview.focus_id.as_deref(), Some("12"));
        let episode = parse_season(&result, BangumiTarget::Episode(11), &[])?;
        assert_eq!(episode.focus_id.as_deref(), Some("11"));
        let none = parse_season(&result, BangumiTarget::Season(1), &[])?;
        assert_eq!(none.focus_id, None);
        assert!(
            parse_season(
                &serde_json::json!({"episodes": []}),
                BangumiTarget::Season(1),
                &[]
            )
            .is_err()
        );
        Ok(())
    }

    #[test]
    fn includes_section_episodes_when_needed() -> Result<(), Box<dyn std::error::Error>> {
        let result: Value = serde_json::from_str(
            r#"{
                "title": "测试番剧",
                "episodes": [],
                "section": [
                    {"title": "PV", "episodes": [
                        {"id": 21, "title": "PV", "long_title": "预告", "duration": 99000}
                    ]}
                ]
            }"#,
        )?;
        let preview = parse_season(&result, BangumiTarget::Episode(21), &[])?;
        assert_eq!(preview.entries.len(), 1);
        assert_eq!(preview.entries[0].id, "21");
        assert_eq!(preview.focus_id.as_deref(), Some("21"));
        let season = parse_season(&result, BangumiTarget::Season(1), &[])?;
        assert_eq!(season.entries.len(), 1);
        let main: Value = serde_json::from_str(
            r#"{
                "episodes": [{"id": 11, "title": "1"}],
                "section": [{"episodes": [{"id": 21, "title": "PV"}]}]
            }"#,
        )?;
        let main_preview = parse_season(&main, BangumiTarget::Episode(11), &[])?;
        assert_eq!(main_preview.entries.len(), 1);
        Ok(())
    }
}
