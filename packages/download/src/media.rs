#[cfg(test)]
use super::command;
use super::{Error, parse_link};
use serde::Deserialize;
use std::{collections::HashSet, process::Stdio, time::Duration};
use tokio::{io::AsyncReadExt, process::Command, time::timeout};

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, Deserialize)]
pub struct Media {
    pub format: Format,
    pub height: Option<u16>,
    pub format_id: Option<String>,
    pub exact_height: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, Deserialize)]
pub enum Format {
    #[default]
    Mp4,
    Mkv,
    Mp3,
    M4a,
    Opus,
}

impl Format {
    pub fn is_audio(self) -> bool {
        matches!(self, Self::Mp3 | Self::M4a | Self::Opus)
    }

    pub fn ext(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mkv => "mkv",
            Self::Mp3 => "mp3",
            Self::M4a => "m4a",
            Self::Opus => "opus",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Mp4 => "MP4",
            Self::Mkv => "MKV",
            Self::Mp3 => "MP3",
            Self::M4a => "M4A",
            Self::Opus => "Opus",
        }
    }
}

impl Media {
    pub fn apply(&self, cmd: &mut Command) {
        if self.format.is_audio() {
            cmd.args(["-f", "ba/b", "-x", "--audio-format", self.format.ext()]);
            return;
        }
        let height = match (self.height, self.exact_height) {
            (Some(height), true) => format!("[height={height}]"),
            (Some(height), false) => format!("[height<={height}]"),
            (None, _) => String::new(),
        };
        // 最后允许高度未知的直链，但仍排除已知高度超过上限的格式。
        let fallback = match (self.height, self.exact_height) {
            (Some(height), false) => format!("/b[height<=?{height}]"),
            _ => String::new(),
        };
        let selector = if let Some(format_id) =
            self.format_id.as_deref().filter(|id| !id.is_empty())
        {
            format!("{format_id}+ba/{format_id}/bv{height}+ba/b{height}{fallback}")
        } else {
            match self.format {
                Format::Mp4 => format!(
                    "bv{height}[ext=mp4]+ba[ext=m4a]/b{height}[ext=mp4]/bv{height}+ba/b{height}{fallback}"
                ),
                _ => format!("bv{height}+ba/b{height}{fallback}"),
            }
        };
        let ext = self.format.ext();
        cmd.args([
            "-f",
            &selector,
            "--merge-output-format",
            ext,
            "--remux-video",
            ext,
        ]);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub title: String,
    pub url: String,
    pub thumbnail: Option<String>,
    pub duration: Option<f64>,
}

const MAX_ENTRIES: usize = 100;
const MAX_BYTES: usize = 1024 * 1024;

pub async fn preview(link: String, tools: &std::path::Path) -> Result<Vec<Entry>, Error> {
    let url = parse_link(&link)?;
    let mut cmd = super::downloader(tools).await?;
    super::apply_site_args(&mut cmd, &url);
    let mut child = cmd
        .args([
            "--ignore-config",
            "--flat-playlist",
            "--simulate",
            "--playlist-end",
            &MAX_ENTRIES.to_string(),
            "--print",
            "%(.{title,webpage_url,url,thumbnail,duration})j",
            "--",
            url.as_str(),
        ])
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| Error::Launcher)?;
    let stdout = child.stdout.take().ok_or(Error::Launcher)?;
    let mut output = Vec::new();
    timeout(Duration::from_secs(30), async {
        stdout
            .take(MAX_BYTES as u64 + 1)
            .read_to_end(&mut output)
            .await
            .map_err(|_| Error::Transfer)?;
        if output.len() > MAX_BYTES || !child.wait().await.is_ok_and(|s| s.success()) {
            return Err(Error::Transfer);
        }
        Ok(())
    })
    .await
    .map_err(|_| Error::Transfer)??;
    entries(&output)
}

fn entries(output: &[u8]) -> Result<Vec<Entry>, Error> {
    #[derive(Deserialize)]
    struct Item {
        title: Option<String>,
        webpage_url: Option<String>,
        url: Option<String>,
        thumbnail: Option<String>,
        duration: Option<f64>,
    }

    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for item in serde_json::Deserializer::from_slice(output).into_iter::<Item>() {
        let item = item.map_err(|_| Error::Transfer)?;
        let Some(url) = [item.webpage_url, item.url]
            .into_iter()
            .flatten()
            .find_map(|link| parse_link(&link).ok())
        else {
            continue;
        };
        let url = url.to_string();
        if !seen.insert(url.clone()) {
            continue;
        }
        let title = item
            .title
            .filter(|title| !title.trim().is_empty())
            .unwrap_or_else(|| url.clone());
        result.push(Entry {
            title,
            url,
            thumbnail: item
                .thumbnail
                .filter(|url| url.starts_with("https://") || url.starts_with("http://")),
            duration: item.duration.filter(|duration| *duration > 0.0),
        });
        if result.len() == MAX_ENTRIES {
            break;
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(media: Media) -> Vec<String> {
        let mut cmd = command("yt-dlp");
        media.apply(&mut cmd);
        cmd.as_std()
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn builds_selectors_for_formats_and_height_limits() {
        assert_eq!(
            args(Media::default())[1],
            "bv[ext=mp4]+ba[ext=m4a]/b[ext=mp4]/bv+ba/b"
        );
        for (format, selector) in [
            (
                Format::Mp4,
                "bv[height<=720][ext=mp4]+ba[ext=m4a]/b[height<=720][ext=mp4]/bv[height<=720]+ba/b[height<=720]/b[height<=?720]",
            ),
            (
                Format::Mkv,
                "bv[height<=720]+ba/b[height<=720]/b[height<=?720]",
            ),
        ] {
            let media = Media {
                format,
                height: Some(720),
                format_id: None,
                exact_height: false,
            };
            let args = args(media);
            assert_eq!(args[0], "-f");
            assert_eq!(args[1], selector);
            assert!(args.contains(&format.ext().to_owned()));
        }
    }

    #[test]
    fn height_cap_keeps_fallback_for_unknown_height() {
        let media = Media {
            format: Format::Mp4,
            height: Some(1080),
            format_id: None,
            exact_height: false,
        };
        let selector = &args(media)[1];
        assert!(selector.contains("b[height<=1080]"));
        assert!(selector.ends_with("/b[height<=?1080]"));
    }

    #[test]
    fn extracts_audio_formats_without_video_options() {
        for (format, ext) in [
            (Format::Mp3, "mp3"),
            (Format::M4a, "m4a"),
            (Format::Opus, "opus"),
        ] {
            let media = Media {
                format,
                height: Some(1080),
                format_id: None,
                exact_height: false,
            };
            assert_eq!(args(media), ["-f", "ba/b", "-x", "--audio-format", ext]);
        }
    }

    #[test]
    fn uses_specific_format_id_for_bilibili_quality() {
        let media = Media {
            format: Format::Mp4,
            height: Some(1080),
            format_id: Some("30080".into()),
            exact_height: true,
        };
        assert_eq!(
            args(media),
            [
                "-f",
                "30080+ba/30080/bv[height=1080]+ba/b[height=1080]",
                "--merge-output-format",
                "mp4",
                "--remux-video",
                "mp4",
            ]
        );
        let exact = Media {
            format: Format::Mkv,
            height: Some(720),
            format_id: None,
            exact_height: true,
        };
        assert_eq!(args(exact)[1], "bv[height=720]+ba/b[height=720]");
    }

    #[test]
    fn filters_links_and_keeps_first_title() {
        let output = br#"
            {"title":"first","webpage_url":"https://EXAMPLE.org","url":"https://cdn.org/v"}
            {"title":"duplicate","url":"https://example.org/"}
            {"url":"https://user:pass@example.org/v"}
            {"url":"file:///tmp/v"}
            {"webpage_url":null,"url":"https://example.org/v"}
        "#;
        assert_eq!(
            entries(output),
            Ok(vec![
                Entry {
                    title: "first".into(),
                    url: "https://example.org/".into(),
                    thumbnail: None,
                    duration: None,
                },
                Entry {
                    title: "https://example.org/v".into(),
                    url: "https://example.org/v".into(),
                    thumbnail: None,
                    duration: None,
                },
            ])
        );
        assert_eq!(entries(b"{"), Err(Error::Transfer));
    }

    #[test]
    fn limits_preview_to_one_hundred_entries() {
        let output: String = (0..110)
            .map(|i| format!("{{\"url\":\"https://example.org/{i}\"}}\n"))
            .collect();
        assert_eq!(entries(output.as_bytes()).map(|v| v.len()), Ok(100));
    }
}
