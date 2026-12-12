// Keep the release helpers available while online operations are disabled.
#![allow(dead_code)]

use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{fs, io::Write, path::Path};

const MAX_CHECKSUM_BYTES: usize = 64 * 1024;
const MAX_ASSET_BYTES: u64 = 512 * 1024 * 1024;

fn download_progress(total: Option<u64>, mut notify: impl FnMut(Option<u8>)) -> impl FnMut(u64) {
    let total = total.filter(|&length| length > 0);
    if total.is_none() {
        notify(None);
    }
    let mut last = None;
    move |size| {
        if let Some(length) = total {
            let percent = (size.saturating_mul(100) / length).min(99) as u8;
            if last != Some(percent) {
                last = Some(percent);
                notify(last);
            }
        }
    }
}

pub(crate) async fn download_verified(
    client: &reqwest::Client,
    url: &str,
    directory: &Path,
    expected: &str,
    stage: &str,
    mut progress: impl FnMut(Option<u8>),
) -> Result<tempfile::TempPath, String> {
    if !valid_digest(expected) {
        return Err("Invalid pinned SHA-256".into());
    }
    fs::create_dir_all(directory).map_err(|e| e.to_string())?;
    let mut response = request(client.get(url), stage).await?;
    let total = response.content_length();
    if total.is_some_and(|size| size > MAX_ASSET_BYTES) {
        return Err("Release asset is too large".into());
    }
    let mut report = download_progress(total, &mut progress);
    let mut file = tempfile::NamedTempFile::new_in(directory).map_err(|e| e.to_string())?;
    let mut hash = Sha256::new();
    let mut size = 0u64;
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|e| format!("{stage}: {}", e.without_url()))?
    {
        size += chunk.len() as u64;
        if size > MAX_ASSET_BYTES {
            return Err("Release asset is too large".into());
        }
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        hash.update(&chunk);
        report(size);
    }
    drop(report);
    progress(Some(100));
    let actual = hex_digest(hash);
    if actual != expected.to_ascii_lowercase() {
        return Err(format!("{stage}: SHA-256 mismatch"));
    }
    Ok(file.into_temp_path())
}

pub(crate) fn atomic_commit(source: &Path, target: &Path) -> Result<(), String> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    #[cfg(windows)]
    {
        // Windows rename cannot overwrite an existing file. Swap via a backup so a
        // failed replacement never loses the previous version.
        let backup = target.with_extension("bak");
        let had_target = target.exists();
        if had_target {
            fs::rename(target, &backup).map_err(|e| e.to_string())?;
        }
        match fs::rename(source, target) {
            Ok(()) => {
                if had_target {
                    let _ = fs::remove_file(&backup);
                }
                Ok(())
            }
            Err(e) => {
                if had_target {
                    let _ = fs::rename(&backup, target);
                }
                Err(e.to_string())
            }
        }
    }
    #[cfg(not(windows))]
    fs::rename(source, target).map_err(|e| e.to_string())
}

#[derive(Deserialize)]
pub(crate) struct Release {
    pub(crate) tag_name: String,
    pub(crate) assets: Vec<Asset>,
}

#[derive(Deserialize)]
pub(crate) struct Asset {
    #[serde(default)]
    pub(crate) id: u64,
    pub(crate) name: String,
    pub(crate) size: u64,
    pub(crate) digest: Option<String>,
}

/// Fetch the latest GitHub release metadata for `repo`, e.g. `yt-dlp/yt-dlp`.
pub(crate) async fn latest(
    client: &reqwest::Client,
    repo: &str,
    stage: &str,
) -> Result<Release, String> {
    let response = request(
        client.get(format!(
            "https://api.github.com/repos/{repo}/releases/latest"
        )),
        stage,
    )
    .await?;
    let body = response.bytes().await.map_err(|error| error.to_string())?;
    serde_json::from_slice(&body).map_err(|error| error.to_string())
}

pub(crate) async fn request(
    request: reqwest::RequestBuilder,
    stage: &str,
) -> Result<reqwest::Response, String> {
    request
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|error| format!("{stage}: {}", error.without_url()))
}

/// Online installs and update checks stay disabled until releases can be authenticated
/// with an independent trust root. GitHub asset digests and same-origin checksum files
/// only check integrity; neither can authorize an executable or an update.
pub(crate) fn reject_unsigned_online_operation<T>() -> Result<T, String> {
    Err("dependency_signature_verification_unavailable".into())
}

/// Validate the digest used as a directory name by existing managed FFmpeg installs.
/// This checks the name only, not the authenticity of the binaries.
pub(crate) fn valid_digest(value: &str) -> bool {
    value.len() == 64 && value.bytes().all(|byte| byte.is_ascii_hexdigit())
}

/// yt-dlp uses dotted numeric versions such as `2026.12.06`.
pub(crate) fn valid_version_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 32
        && tag
            .split('.')
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
}

/// Release tags such as `autobuild-2026-12-06-08-05` or `v8.0`.
pub(crate) fn valid_release_tag(tag: &str) -> bool {
    !tag.is_empty()
        && tag.len() <= 96
        && !tag.starts_with('.')
        && tag
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'-' | b'_'))
}

/// Extract the lowercase SHA-256 digest GitHub attaches to a release asset.
pub(crate) fn asset_digest(asset: &Asset) -> Option<String> {
    asset
        .digest
        .as_deref()?
        .strip_prefix("sha256:")
        .filter(|digest| valid_digest(digest))
        .map(str::to_ascii_lowercase)
}

pub(crate) fn hex_digest(hash: Sha256) -> String {
    hash.finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

/// Pick `name` from a `SHA256SUMS` style file; the line must contain only digest and file.
pub(crate) fn parse_checksum(text: &str, name: &str) -> Option<String> {
    text.lines().find_map(|line| {
        let mut fields = line.split_whitespace();
        let digest = fields.next()?;
        let file = fields.next()?.trim_start_matches('*');
        (file == name && fields.next().is_none() && valid_digest(digest))
            .then(|| digest.to_ascii_lowercase())
    })
}

pub(crate) fn page_tag(url: &str, releases: &str, valid: fn(&str) -> bool) -> Option<String> {
    url.strip_prefix(&format!("{releases}/tag/"))
        .filter(|tag| valid(tag))
        .map(str::to_owned)
}

/// Resolve the release behind `<releases>/latest` and read one checksum from its checksum file.
pub(crate) async fn release_checksum(
    client: &reqwest::Client,
    releases: &str,
    checksum_file: &str,
    name: &str,
    valid_tag: fn(&str) -> bool,
) -> Result<(String, Option<String>), String> {
    let latest = request(
        client.get(format!("{releases}/latest")),
        "GitHub release page",
    )
    .await?;
    // Pin the checksum request to the resolved tag in case `latest` moves between requests.
    let tag = page_tag(latest.url().as_str(), releases, valid_tag)
        .ok_or("Invalid GitHub release page redirect")?;
    let mut response = request(
        client.get(format!("{releases}/download/{tag}/{checksum_file}")),
        "GitHub release checksums",
    )
    .await?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|error| format!("GitHub release checksums: {}", error.without_url()))?
    {
        if bytes.len() + chunk.len() > MAX_CHECKSUM_BYTES {
            return Err("GitHub release checksum file is too large".into());
        }
        bytes.extend_from_slice(&chunk);
    }
    let text = std::str::from_utf8(&bytes).map_err(|error| error.to_string())?;
    Ok((tag, parse_checksum(text, name)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_length_is_reported_once() {
        for total in [None, Some(0)] {
            let mut events = Vec::new();
            [1, 20, 1000]
                .into_iter()
                .for_each(download_progress(total, |event| events.push(event)));
            assert_eq!(events, [None]);
        }
    }

    #[test]
    fn chunk_progress_deduplicates_and_reserves_completion_for_eof() {
        let mut events = Vec::new();
        [1, 2, 10, 19, 990, 1000, 1001]
            .into_iter()
            .for_each(download_progress(Some(1000), |event| events.push(event)));
        assert_eq!(events, [Some(0), Some(1), Some(99)]);
    }

    #[test]
    fn unsigned_online_operation_reports_signature_unavailable() {
        assert_eq!(
            reject_unsigned_online_operation::<()>(),
            Err("dependency_signature_verification_unavailable".into())
        );
    }

    #[test]
    fn validates_managed_directory_digest() {
        assert!(valid_digest(&"aB".repeat(32)));
        assert!(!valid_digest(&"g".repeat(64)));
        assert!(!valid_digest(&"a".repeat(63)));
    }

    #[test]
    fn validates_release_tags() {
        assert!(valid_version_tag("2026.12.06"));
        assert!(!valid_version_tag("1.x"));
        assert!(!valid_version_tag(""));
        assert!(valid_release_tag("autobuild-2026-12-06-08-05"));
        assert!(valid_release_tag("v8.0"));
        assert!(!valid_release_tag(".hidden"));
        assert!(!valid_release_tag("bad tag"));
    }

    #[test]
    fn accepts_only_the_expected_asset_checksum() {
        let hash = "A".repeat(64);
        let text = format!("{hash}  wrong.tar.xz\ninvalid  ffmpeg.tar.xz\n{hash} *ffmpeg.tar.xz\n");
        assert_eq!(
            parse_checksum(&text, "ffmpeg.tar.xz"),
            Some(hash.to_ascii_lowercase())
        );
        assert_eq!(parse_checksum(&text, "missing.tar.xz"), None);
    }

    #[test]
    fn resolves_a_pinned_tag_from_the_release_redirect() {
        let releases = "https://github.com/example/repo/releases";
        assert_eq!(
            page_tag(&format!("{releases}/tag/v8.0"), releases, valid_release_tag),
            Some("v8.0".to_owned())
        );
        assert_eq!(
            page_tag(
                &format!("{releases}/tag/bad tag"),
                releases,
                valid_release_tag
            ),
            None
        );
    }
}
