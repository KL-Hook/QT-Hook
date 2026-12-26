use crate::proxy::Proxy;
use semver::Version;
use serde::Deserialize;
use std::{cmp::Ordering, time::Duration};

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
const FEED: &str = "https://api.github.com/repos/KL-Hook/QT-Hook/releases";
const PAGE_SIZE: usize = 100;
// The shared repository also publishes incompatible Tauri builds.
const PREFIX: &str = "dioxus-v";
const LIMIT: usize = 4 * 1024 * 1024;

mod package;
pub use package::{Package, PackageError, configured, download};

#[derive(Clone, Debug)]
pub struct Release {
    pub version: Version,
    pub notes: String,
    pub comparison: Ordering,
}

impl Release {
    pub fn page(&self) -> String {
        format!(
            "https://github.com/KL-Hook/QT-Hook/releases/tag/{PREFIX}{}",
            self.version
        )
    }
}

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("release request failed")]
    Network(#[from] reqwest::Error),
    #[error("invalid release data")]
    Invalid,
}

fn next_page(link: Option<&str>) -> Result<Option<&str>, UpdateError> {
    let Some(link) = link else { return Ok(None) };
    for part in link.split(',') {
        let mut fields = part.trim().split(';');
        let target = fields.next().unwrap_or_default().trim();
        if !fields.any(|field| field.trim() == "rel=\"next\"") {
            continue;
        }
        // 明确声明了下一页时，不能把无效链接当成末页。
        let url = target
            .strip_prefix('<')
            .and_then(|s| s.strip_suffix('>'))
            .ok_or(UpdateError::Invalid)?;
        let (base, query) = url.split_once('?').ok_or(UpdateError::Invalid)?;
        if base != FEED && base != "https://api.github.com/repositories/1492272583/releases" {
            return Err(UpdateError::Invalid);
        }
        let mut page = None;
        let mut size = None;
        for (key, value) in url::form_urlencoded::parse(query.as_bytes()) {
            match key.as_ref() {
                "page" if page.is_none() => {
                    page = Some(value.parse::<usize>().map_err(|_| UpdateError::Invalid)?)
                }
                "per_page" if size.is_none() => {
                    size = Some(value.parse::<usize>().map_err(|_| UpdateError::Invalid)?)
                }
                "page" | "per_page" => return Err(UpdateError::Invalid),
                _ => {}
            }
        }
        if size != Some(PAGE_SIZE) || page.unwrap_or_default() <= 1 {
            return Err(UpdateError::Invalid);
        }
        return Ok(Some(url));
    }
    Ok(None)
}

fn initial_page() -> String {
    format!("{FEED}?per_page={PAGE_SIZE}")
}

#[derive(Deserialize)]
struct Entry {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    body: Option<String>,
}

fn latest(
    bytes: &[u8],
    current: &str,
    mut best: Option<Release>,
) -> Result<Option<Release>, UpdateError> {
    let local = Version::parse(current).map_err(|_| UpdateError::Invalid)?;
    let entries: Vec<Entry> = serde_json::from_slice(bytes).map_err(|_| UpdateError::Invalid)?;
    for entry in entries {
        let Some(tag) = entry.tag_name.strip_prefix(PREFIX) else {
            continue;
        };
        if entry.draft || entry.prerelease {
            continue;
        }
        let version = Version::parse(tag).map_err(|_| UpdateError::Invalid)?;
        if !version.pre.is_empty()
            || best
                .as_ref()
                .is_some_and(|r| !version.cmp_precedence(&r.version).is_gt())
        {
            continue;
        }
        best = Some(Release {
            comparison: version.cmp_precedence(&local),
            version,
            notes: entry.body.unwrap_or_default().chars().take(1500).collect(),
        });
    }
    Ok(best)
}

fn client(proxy: Proxy, timeout: Duration) -> Result<reqwest::Client, reqwest::Error> {
    let mut builder = reqwest::Client::builder()
        .user_agent(concat!("QT-Hook/", env!("CARGO_PKG_VERSION")))
        .https_only(true)
        .connect_timeout(Duration::from_secs(15))
        .read_timeout(Duration::from_secs(30))
        .timeout(timeout);
    if proxy == Proxy::Direct {
        builder = builder.no_proxy();
    } else if let Some(address) = proxy.address() {
        builder = builder.proxy(reqwest::Proxy::all(address)?);
    }
    builder.build()
}

pub async fn check(proxy: Proxy) -> Result<Option<Release>, UpdateError> {
    let client = client(proxy, Duration::from_secs(15))?;
    let mut url = initial_page();
    let mut seen = std::collections::HashSet::new();
    let mut best = None;
    let mut total = 0usize;
    loop {
        if !seen.insert(url.clone()) || seen.len() > 20 {
            return Err(UpdateError::Invalid);
        }
        let mut response = client.get(&url).send().await?.error_for_status()?;
        let next = next_page(
            response
                .headers()
                .get(reqwest::header::LINK)
                .map(|v| v.to_str().map_err(|_| UpdateError::Invalid))
                .transpose()?,
        )?
        .map(str::to_owned);
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await? {
            total += chunk.len();
            if total > LIMIT {
                return Err(UpdateError::Invalid);
            }
            bytes.extend_from_slice(&chunk);
        }
        best = latest(&bytes, CURRENT, best)?;
        let Some(next) = next else { break };
        url = next;
    }
    Ok(best)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paginates_past_first_hundred_and_rejects_foreign_links() -> Result<(), UpdateError> {
        assert_eq!(
            initial_page(),
            "https://api.github.com/repos/KL-Hook/QT-Hook/releases?per_page=100"
        );
        assert_eq!(
            next_page(Some(
                "<https://api.github.com/repos/KL-Hook/QT-Hook/releases?per_page=100&page=2>; rel=\"next\", <https://api.github.com/repos/KL-Hook/QT-Hook/releases?per_page=100&page=3>; rel=\"last\""
            ))?,
            Some("https://api.github.com/repos/KL-Hook/QT-Hook/releases?per_page=100&page=2")
        );
        assert!(
            next_page(Some(
                "<https://attacker.example/?per_page=100&page=2>; rel=\"next\""
            ))
            .is_err()
        );
        let numeric = "https://api.github.com/repositories/1492272583/releases?per_page=100&page=2";
        assert_eq!(
            next_page(Some(&format!("<{numeric}>; rel=\"next\"")))?,
            Some(numeric)
        );
        assert_eq!(next_page(None)?, None);
        Ok(())
    }

    #[test]
    fn distinguishes_last_page_from_broken_pagination() -> Result<(), UpdateError> {
        assert_eq!(
            next_page(Some(&format!("<{FEED}?page=1&per_page=100>; rel=\"prev\"")))?,
            None
        );
        for query in [
            "page=2",
            "page=1&per_page=100",
            "page=2&page=3&per_page=100",
        ] {
            assert!(next_page(Some(&format!("<{FEED}?{query}>; rel=\"next\""))).is_err());
        }
        Ok(())
    }

    #[test]
    fn ignores_legacy_and_unpublished_versions() -> Result<(), UpdateError> {
        let data = br#"[
            {"tag_name":"v8.0.0","draft":false,"prerelease":false},
            {"tag_name":"dioxus-v2.0.0","draft":true,"prerelease":false},
            {"tag_name":"dioxus-v1.0.0","draft":false,"prerelease":true},
            {"tag_name":"dioxus-v3.0.0-beta.1","draft":false,"prerelease":false}
        ]"#;
        assert!(latest(data, CURRENT, None)?.is_none());
        Ok(())
    }

    #[test]
    fn compares_stable_versions_and_build_metadata() -> Result<(), UpdateError> {
        let data = br#"[
            {"tag_name":"dioxus-v0.10.0","draft":false,"prerelease":false,"html_url":"https://example.org"},
            {"tag_name":"dioxus-v0.9.0","draft":false,"prerelease":false}
        ]"#;
        for (current, order) in [
            ("0.9.0", Ordering::Greater),
            ("0.10.0+linux", Ordering::Equal),
            ("1.0.0", Ordering::Less),
        ] {
            let prior = latest(
                br#"[{"tag_name":"dioxus-v0.8.0","draft":false,"prerelease":false}]"#,
                current,
                None,
            )?;
            let release = latest(data, current, prior)?.ok_or(UpdateError::Invalid)?;
            assert_eq!(release.comparison, order);
            assert_eq!(
                release.page(),
                "https://github.com/KL-Hook/QT-Hook/releases/tag/dioxus-v0.10.0"
            );
        }
        Ok(())
    }

    #[test]
    fn rejects_invalid_data() {
        assert!(latest(b"{}", CURRENT, None).is_err());
        assert!(
            latest(
                br#"[{"tag_name":"dioxus-v../bad","draft":false,"prerelease":false}]"#,
                CURRENT,
                None
            )
            .is_err()
        );
    }
}
