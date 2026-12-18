//! B 站接口请求、错误码映射与观看记录。
use crate::playlist::PlaylistError;
use reqwest::Client;
use serde_json::Value;
use std::collections::HashSet;
#[cfg(test)]
use url::Url;

#[cfg(test)]
pub(super) fn label(url: &str) -> String {
    match Url::parse(url) {
        Ok(url) => format!("{}{}", url.host_str().unwrap_or_default(), url.path()),
        Err(_) => "bilibili-api".into(),
    }
}

pub(super) async fn get(
    client: &Client,
    url: &str,
    referer: &str,
    cookie: Option<&str>,
) -> Result<Value, PlaylistError> {
    let mut request = client.get(url).header("Referer", referer);
    if let Some(cookie) = cookie {
        request = request.header("Cookie", cookie);
    }
    let mut response = None;
    for attempt in 0..3 {
        let current = request
            .try_clone()
            .ok_or_else(|| PlaylistError::new("playlist_unavailable"))?
            .send()
            .await
            .map_err(|_| PlaylistError::new("playlist_unavailable"))?;
        if current.status().as_u16() == 412 && attempt < 2 {
            tokio::time::sleep(std::time::Duration::from_millis(700 * (attempt + 1))).await;
            continue;
        }
        response = Some(current);
        break;
    }
    let response = response.ok_or_else(|| PlaylistError::new("playlist_unavailable"))?;
    if response.status().as_u16() == 412 {
        return Err(PlaylistError::new("playlist_empty_anonymous"));
    }
    if !response.status().is_success() {
        return Err(PlaylistError::new("playlist_unavailable"));
    }
    response
        .json::<Value>()
        .await
        .map_err(|_| PlaylistError::new("playlist_unavailable"))
}

pub(super) async fn api(
    client: &Client,
    url: &str,
    referer: &str,
    cookie: Option<&str>,
) -> Result<Value, PlaylistError> {
    let value = get(client, url, referer, cookie).await?;
    match value["code"].as_i64().unwrap_or(-1) {
        0 => Ok(value["data"].clone()),
        -352 | -401 | -403 => Err(PlaylistError::new("playlist_empty_anonymous")),
        _ => Err(PlaylistError::new("playlist_unavailable")),
    }
}

/// PGC（番剧）接口的数据在 `result` 字段。
pub(super) async fn pgc(
    client: &Client,
    url: &str,
    referer: &str,
    cookie: Option<&str>,
) -> Result<Value, PlaylistError> {
    let value = get(client, url, referer, cookie).await?;
    match value["code"].as_i64().unwrap_or(-1) {
        0 => Ok(value["result"].clone()),
        -352 | -401 | -403 => Err(PlaylistError::new("playlist_empty_anonymous")),
        _ => Err(PlaylistError::new("playlist_unavailable")),
    }
}

pub(super) fn parse_history_page(data: &Value) -> (Vec<u64>, u64, u64) {
    let episodes = data["list"]
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| item["history"]["epid"].as_u64())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let max = data["cursor"]["max"].as_u64().unwrap_or(0);
    let view_at = data["cursor"]["view_at"].as_u64().unwrap_or(0);
    (episodes, max, view_at)
}

/// 读取最近观看过的番剧集 ID（最多 3 页），用于整季列表定位当前集。
pub(super) async fn watched_episodes(client: &Client, cookie: &str) -> Option<Vec<u64>> {
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    let (mut max, mut view_at) = (0u64, 0u64);
    for _ in 0..3 {
        let url = format!(
            "https://api.bilibili.com/x/web-interface/history/cursor?ps=30&business=pgc&max={max}&view_at={view_at}"
        );
        let data = api(
            client,
            &url,
            "https://www.bilibili.com/account/history",
            Some(cookie),
        )
        .await
        .ok()?;
        let (episodes, next_max, next_view_at) = parse_history_page(&data);
        for episode in episodes {
            if seen.insert(episode) {
                result.push(episode);
            }
        }
        if next_max == max && next_view_at == view_at {
            break;
        }
        (max, view_at) = (next_max, next_view_at);
    }
    (!result.is_empty()).then_some(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_history_cursor_and_epid() -> Result<(), Box<dyn std::error::Error>> {
        let data: Value = serde_json::from_str(
            r#"{
                "list": [
                    {"history": {"epid": 3854823, "business": "pgc"}, "title": "第199话"},
                    {"history": {"oid": 123, "business": "pgc"}},
                    {"history": {"business": "archive", "business_id": 2002}},
                    {"title": "缺少 history 字段"}
                ],
                "cursor": {"max": 4242, "view_at": 1700000000, "business": "pgc", "ps": 30}
            }"#,
        )?;
        let (episodes, max, view_at) = parse_history_page(&data);
        assert_eq!(episodes, vec![3854823]);
        assert_eq!(max, 4242);
        assert_eq!(view_at, 1700000000);
        let (empty, _, _) = parse_history_page(&serde_json::json!({}));
        assert!(empty.is_empty());
        Ok(())
    }

    #[test]
    fn redacts_query_in_labels() {
        assert_eq!(
            label("https://api.bilibili.com/x/web-interface/view?bvid=BV1&token=secret"),
            "api.bilibili.com/x/web-interface/view"
        );
        assert_eq!(label("not a url"), "bilibili-api");
    }
}
