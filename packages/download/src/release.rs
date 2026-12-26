use serde::Deserialize;
use std::{env::consts, path::Path, process::Stdio};
use tokio::{
    fs::File,
    io::{AsyncReadExt, AsyncWrite, AsyncWriteExt},
};

const METADATA_LIMIT: u64 = 2 * 1024 * 1024;
const DOWNLOAD_LIMIT: u64 = 512 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Package {
    YtDlp,
    Ffmpeg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Issue {
    Unsupported,
    Network,
    Restricted,
    InvalidMetadata,
    Proxy,
    Timeout,
    Curl,
    Integrity,
    Archive,
    Version,
    Storage,
}

#[derive(Clone, Debug)]
pub struct Release {
    pub package: Package,
    pub version: String,
    pub digest: String,
    size: Option<u64>,
    api_url: Option<String>,
    url: String,
}

impl Package {
    fn repo(self) -> &'static str {
        match self {
            Self::YtDlp => "yt-dlp/yt-dlp",
            Self::Ffmpeg => "FFmpeg-Builds/FFmpeg-Builds",
        }
    }

    fn asset(self, os: &str, arch: &str) -> Result<&'static str, Issue> {
        Ok(match (self, os, arch) {
            (Self::YtDlp, "linux", "x86_64") => "yt-dlp_linux",
            (Self::YtDlp, "linux", "aarch64") => "yt-dlp_linux_aarch64",
            (Self::YtDlp, "macos", "x86_64" | "aarch64") => "yt-dlp_macos",
            (Self::YtDlp, "windows", "x86_64") => "yt-dlp.exe",
            (Self::YtDlp, "windows", "aarch64") => "yt-dlp_arm64.exe",
            (Self::Ffmpeg, "linux", "x86_64") => "ffmpeg-master-latest-linux64-gpl.tar.xz",
            (Self::Ffmpeg, "linux", "aarch64") => "ffmpeg-master-latest-linuxarm64-gpl.tar.xz",
            (Self::Ffmpeg, "windows", "x86_64") => "ffmpeg-master-latest-win64-gpl.zip",
            (Self::Ffmpeg, "windows", "aarch64") => "ffmpeg-master-latest-winarm64-gpl.zip",
            _ => return Err(Issue::Unsupported),
        })
    }
}

#[derive(Deserialize)]
struct Metadata {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    id: Option<u64>,
    size: Option<u64>,
    name: String,
    digest: Option<String>,
    updated_at: Option<String>,
}

fn parse(package: Package, name: &str, data: &[u8]) -> Result<Release, Issue> {
    let metadata: Metadata = serde_json::from_slice(data).map_err(|_| Issue::InvalidMetadata)?;
    let tag = metadata.tag_name;
    let autobuild = package == Package::Ffmpeg
        && tag.strip_prefix("autobuild-").is_some_and(|date| {
            date.len() == 16
                && date.bytes().zip(b"0000-00-00-00-00").all(|(b, &mask)| {
                    if mask == b'0' {
                        b.is_ascii_digit()
                    } else {
                        b == mask
                    }
                })
        });
    let asset = metadata
        .assets
        .into_iter()
        .find(|asset| {
            if !autobuild {
                return asset.name == name;
            }
            // 上游的 autobuild 使用提交号命名；同一发布还包含多个稳定分支，不应误选。
            name.strip_prefix("ffmpeg-master-latest-")
                .is_some_and(|suffix| {
                    asset
                        .name
                        .strip_prefix("ffmpeg-N-")
                        .and_then(|value| value.strip_suffix(suffix))
                        .and_then(|prefix| prefix.strip_suffix('-'))
                        .and_then(|prefix| prefix.split_once("-g"))
                        .is_some_and(|(build, commit)| {
                            !build.is_empty()
                                && build.bytes().all(|b| b.is_ascii_digit())
                                && !commit.is_empty()
                                && commit.bytes().all(|b| b.is_ascii_hexdigit())
                        })
                })
        })
        .ok_or(Issue::InvalidMetadata)?;
    let digest = asset
        .digest
        .as_deref()
        .and_then(|value| value.strip_prefix("sha256:"))
        .filter(|hex| hex.len() == 64 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .ok_or(Issue::Integrity)?
        .to_ascii_lowercase();
    let version = match package {
        Package::YtDlp => {
            if tag.len() > 64
                || !tag
                    .split('.')
                    .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
            {
                return Err(Issue::Version);
            }
            tag.clone()
        }
        Package::Ffmpeg if tag == "latest" || autobuild => asset
            .updated_at
            .filter(|date| {
                date.len() == 20
                    && date.bytes().zip(b"0000-00-00T00:00:00Z").all(|(b, &c)| {
                        if c == b'0' {
                            b.is_ascii_digit()
                        } else {
                            b == c
                        }
                    })
            })
            .ok_or(Issue::Version)?,
        Package::Ffmpeg => return Err(Issue::Version),
    };
    let repo = package.repo();
    Ok(Release {
        size: asset.size.filter(|&n| n > 0 && n <= DOWNLOAD_LIMIT),
        package,
        version,
        digest,
        api_url: asset
            .id
            .map(|id| format!("https://api.github.com/repos/{repo}/releases/assets/{id}")),
        url: format!(
            "https://github.com/{repo}/releases/download/{tag}/{}",
            asset.name
        ),
    })
}

async fn fetch(
    url: &str,
    limit: u64,
    seconds: &str,
    output: &mut (impl AsyncWrite + Unpin),
    mut report: impl FnMut(u64),
) -> Result<(), Issue> {
    let mut child = crate::proxy::curl(crate::proxy::current())
        .args([
            "--fail",
            "--silent",
            "--location",
            "--max-redirs",
            "5",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--header",
            if url.contains("/releases/assets/") {
                "Accept: application/octet-stream"
            } else {
                "Accept: */*"
            },
            "--connect-timeout",
            "20",
            "--speed-limit",
            "1",
            "--speed-time",
            "60",
            "--max-time",
            seconds,
            "--max-filesize",
            &limit.to_string(),
            "--url",
            url,
        ])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| Issue::Curl)?;
    let mut stdout = child.stdout.take().ok_or(Issue::Network)?;
    // 旧版 curl 仅在已知 Content-Length 时执行大小限制。
    let mut remaining = limit;
    let mut buffer = vec![0; 64 * 1024];
    loop {
        let count = stdout.read(&mut buffer).await.map_err(|_| Issue::Network)?;
        if count == 0 {
            break;
        }
        remaining = remaining
            .checked_sub(count as u64)
            .ok_or(Issue::Integrity)?;
        output
            .write_all(&buffer[..count])
            .await
            .map_err(|_| Issue::Storage)?;
        report(limit - remaining);
    }
    let status = child.wait().await.map_err(|_| Issue::Network)?;
    if status.code() == Some(63) {
        return Err(Issue::Integrity);
    }
    if !status.success() || remaining == limit {
        return Err(match status.code() {
            Some(5 | 97) => Issue::Proxy,
            Some(28) => Issue::Timeout,
            _ => Issue::Network,
        });
    }
    output.flush().await.map_err(|_| Issue::Storage)
}

pub async fn latest(p: Package) -> Result<Release, Issue> {
    let name = p.asset(consts::OS, consts::ARCH)?;
    let url = format!("https://api.github.com/repos/{}/releases/latest", p.repo());
    // 原生请求优先；桌面环境缺少 curl 时也能查询版本。
    let proxy = crate::proxy::current();
    if let Ok(client) = crate::proxy::http_client(proxy, std::time::Duration::from_secs(15))
        && let Ok(mut response) = client.get(&url).send().await
    {
        match response.status().as_u16() {
            403 | 429 => return Err(Issue::Restricted),
            407 => return Err(Issue::Proxy),
            200 if response.url().scheme() == "https" => {
                let mut data = Vec::new();
                loop {
                    match response.chunk().await {
                        Ok(Some(chunk)) => {
                            if data.len() + chunk.len() > METADATA_LIMIT as usize {
                                return Err(Issue::Integrity);
                            }
                            data.extend_from_slice(&chunk);
                        }
                        Ok(None) => return parse(p, name, &data),
                        Err(_) => break,
                    }
                }
            }
            _ => {}
        }
    }
    // 传输失败时沿用同一代理配置，通过系统 curl 重试。
    let mut data = Vec::new();
    fetch(&url, METADATA_LIMIT, "30", &mut data, |_| {}).await?;
    parse(p, name, &data)
}

impl Release {
    fn percent(&self, written: u64) -> Option<u8> {
        self.size.map(|size| {
            // 实际字节数与元数据不一致时维持确定进度，避免进度条退回未知动画。
            u8::try_from(written.min(size) * 100 / size).unwrap_or(100)
        })
    }

    pub async fn download(
        &self,
        target: &Path,
        mut report: impl FnMut(Option<u8>),
    ) -> Result<(), Issue> {
        let api = self.api_url.as_deref().unwrap_or(&self.url);
        for (url, delay) in [(api, 0), (self.url.as_str(), 500), (api, 1000)] {
            if delay > 0 {
                tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
            }
            // 每次重新截断文件，避免把重试响应追加到残缺的安装包。
            let mut file = File::create(target).await.map_err(|_| Issue::Storage)?;
            let mut last = self.percent(0);
            report(last);
            // 慢速网络下只限制连接和停滞时间，不限制持续传输的总时长。
            let result = fetch(url, DOWNLOAD_LIMIT, "0", &mut file, |written| {
                let next = self.percent(written);
                if next != last {
                    report(next);
                    last = next;
                }
            })
            .await;
            if !matches!(result, Err(Issue::Network | Issue::Timeout)) {
                return result;
            }
        }
        Err(Issue::Network)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    #[ignore = "需要访问 GitHub"]
    fn live_release_checks() -> Result<(), String> {
        let rt = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(|e| e.to_string())?;
        for package in [Package::YtDlp, Package::Ffmpeg] {
            let release = rt
                .block_on(latest(package))
                .map_err(|e| format!("{package:?}: {e:?}"))?;
            println!("{package:?}: {}", release.version);
        }
        Ok(())
    }

    fn metadata(tag: &str, name: &str, digest: &str) -> Vec<u8> {
        json!({
            "tag_name": tag,
            "assets": [
                {"name": "other", "digest": null},
                {
                    "name": name,
                    "digest": digest,
                    "updated_at": "2026-05-01T12:34:56Z",
                    "browser_download_url": "https://example.org/untrusted"
                }
            ]
        })
        .to_string()
        .into_bytes()
    }

    #[test]
    fn progress_uses_selected_asset_size() -> Result<(), Issue> {
        let name = "yt-dlp_linux";
        let data = metadata("2026.05.01", name, &format!("sha256:{}", "ab".repeat(32)));
        let read = |bytes: &[u8]| parse(Package::YtDlp, name, bytes);
        assert_eq!(read(&data)?.percent(1), None);
        let mut json: serde_json::Value =
            serde_json::from_slice(&data).map_err(|_| Issue::Network)?;
        json["assets"][1]["id"] = json!(123);
        json["assets"][1]["size"] = json!(400);
        assert_eq!(
            read(json.to_string().as_bytes())?.api_url.as_deref(),
            Some("https://api.github.com/repos/yt-dlp/yt-dlp/releases/assets/123")
        );
        let release = read(json.to_string().as_bytes())?;
        assert_eq!(
            [0, 99, 200, 400, 401].map(|n| release.percent(n)),
            [Some(0), Some(24), Some(50), Some(100), Some(100)]
        );
        Ok(())
    }

    #[test]
    fn selects_platform_assets() {
        assert_eq!(Package::YtDlp.asset("macos", "aarch64"), Ok("yt-dlp_macos"));
        assert_eq!(Package::YtDlp.asset("windows", "x86_64"), Ok("yt-dlp.exe"));
        assert_eq!(
            Package::Ffmpeg.asset("linux", "aarch64"),
            Ok("ffmpeg-master-latest-linuxarm64-gpl.tar.xz")
        );
        assert_eq!(
            Package::Ffmpeg.asset("macos", "x86_64"),
            Err(Issue::Unsupported)
        );
        assert_eq!(
            Package::YtDlp.asset("linux", "x86"),
            Err(Issue::Unsupported)
        );
    }

    #[test]
    fn pins_download_url_and_normalizes_digest() -> Result<(), Issue> {
        let name = "yt-dlp_linux";
        let data = metadata("2026.05.01", name, &format!("sha256:{}", "AB".repeat(32)));
        let release = parse(Package::YtDlp, name, &data)?;
        assert_eq!(release.version, "2026.05.01");
        assert_eq!(release.digest, "ab".repeat(32));
        assert_eq!(
            release.url,
            "https://github.com/yt-dlp/yt-dlp/releases/download/2026.05.01/yt-dlp_linux"
        );
        Ok(())
    }

    #[test]
    fn uses_asset_timestamp_but_downloads_from_latest_tag() -> Result<(), Issue> {
        let name = Package::Ffmpeg.asset("windows", "aarch64")?;
        let data = metadata("latest", name, &format!("sha256:{}", "0".repeat(64)));
        let release = parse(Package::Ffmpeg, name, &data)?;
        assert_eq!(release.version, "2026-05-01T12:34:56Z");
        assert_eq!(
            release.url,
            "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-winarm64-gpl.zip"
        );
        Ok(())
    }

    #[test]
    fn picks_master_archive_from_autobuild() -> Result<(), Issue> {
        let mut value = json!({"tag_name":"autobuild-2026-12-26-12-40", "assets":[]});
        for name in [
            "ffmpeg-n9.1-63-g97bfcd7fe3-linux64-gpl-9.1.tar.xz",
            "ffmpeg-N-130956-g65a7c554fe-linuxarm64-gpl.tar.xz",
            "ffmpeg-N-130956-g65a7c554fe-linux64-gpl.tar.xz",
        ] {
            value["assets"].as_array_mut().ok_or(Issue::InvalidMetadata)?.push(json!({"name": name, "updated_at":"2026-12-26T12:41:30Z", "digest":format!("sha256:{}","a".repeat(64))}));
        }
        let release = parse(
            Package::Ffmpeg,
            Package::Ffmpeg.asset("linux", "x86_64")?,
            value.to_string().as_bytes(),
        )?;
        assert_eq!(release.version, "2026-12-26T12:41:30Z");
        assert!(release.url.ends_with(
            "/autobuild-2026-12-26-12-40/ffmpeg-N-130956-g65a7c554fe-linux64-gpl.tar.xz"
        ));
        Ok(())
    }

    #[test]
    fn rejects_invalid_metadata() {
        let name = "yt-dlp_linux";
        let hex = "a".repeat(64);
        for digest in [
            format!("sha512:{hex}"),
            format!("sha256:{hex}0"),
            format!("sha256:{}", "g".repeat(64)),
            "sha256:abc".into(),
        ] {
            let data = metadata("2026.05.01", name, &digest);
            assert_eq!(
                parse(Package::YtDlp, name, &data).err(),
                Some(Issue::Integrity)
            );
        }
        let data = metadata("../other", name, &format!("sha256:{hex}"));
        assert_eq!(
            parse(Package::YtDlp, name, &data).err(),
            Some(Issue::Version)
        );
        assert_eq!(
            parse(Package::YtDlp, "other", &data).err(),
            Some(Issue::Integrity)
        );
        assert_eq!(
            parse(Package::YtDlp, "missing", &data).err(),
            Some(Issue::InvalidMetadata)
        );
    }
}
