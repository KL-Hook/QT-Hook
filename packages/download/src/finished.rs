use crate::{command, managed, release::Package};
use std::{
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::{process::Command, time::timeout};

pub(super) fn configure(cmd: &mut Command) {
    // --print 默认静默；保持进度走 stdout，路径用 JSON 避免换行歧义。
    cmd.args([
        "--print",
        "after_move:QT_FILE:%(filepath)j",
        "--no-simulate",
        "--no-quiet",
        "--progress",
    ]);
}

#[derive(Default)]
pub(super) struct Output {
    seen: bool,
    path: Option<PathBuf>,
}

impl Output {
    pub(super) fn observe(&mut self, line: &str) {
        if let Some(json) = line.strip_prefix("QT_FILE:") {
            // 多个成品无法唯一对应任务。
            self.path = if self.seen {
                None
            } else {
                serde_json::from_str(json).ok()
            };
            self.seen = true;
        }
    }

    pub(super) async fn measure(self, tools: &Path, directory: &Path) -> Option<(u32, u32)> {
        let path = self.path?;
        if !path.is_absolute() || path.parent() != Some(directory) {
            return None;
        }
        timeout(Duration::from_secs(5), async {
            if !tokio::fs::symlink_metadata(&path).await.ok()?.is_file() {
                return None;
            }
            let mut probe = PathBuf::from(format!("ffprobe{}", std::env::consts::EXE_SUFFIX));
            if managed::selected_source(tools, Package::Ffmpeg) == managed::Source::Managed
                && let Ok(Some(tool)) = managed::current_launch(tools, Package::Ffmpeg).await
            {
                probe = tool.dir.join(probe);
            }
            // 大写 V 排除封面和缩略图。
            let result = command(probe)
                .args([
                    "-v",
                    "error",
                    "-protocol_whitelist",
                    "file",
                    "-select_streams",
                    "V:0",
                    "-show_entries",
                    "stream=width,height",
                    "-of",
                    "json",
                    "-i",
                ])
                .arg(path)
                .output()
                .await
                .ok()?;
            if !result.status.success() {
                return None;
            }
            dimensions(&result.stdout)
        })
        .await
        .ok()?
    }
}

fn dimensions(bytes: &[u8]) -> Option<(u32, u32)> {
    #[derive(serde::Deserialize)]
    struct Video {
        width: u32,
        height: u32,
    }
    #[derive(serde::Deserialize)]
    struct Report {
        streams: [Video; 1],
    }
    let [video] = serde_json::from_slice::<Report>(bytes).ok()?.streams;
    (video.width > 0 && video.height > 0).then_some((video.width, video.height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_download_progress() {
        let mut cmd = command("yt-dlp");
        configure(&mut cmd);
        let args: Vec<_> = cmd.as_std().get_args().collect();
        for flag in [
            "--no-simulate",
            "--no-quiet",
            "--progress",
            "after_move:QT_FILE:%(filepath)j",
        ] {
            assert!(args.contains(&std::ffi::OsStr::new(flag)));
        }
    }

    #[test]
    fn only_one_after_move_path() {
        let mut output = Output::default();
        output.observe("QT: 22%|123");
        output.observe("[download] Destination: other.mp4");
        assert!(output.path.is_none());
        output.observe(r#"QT_FILE:"/video/测试 A\nB.mp4""#);
        assert_eq!(
            output.path.as_deref(),
            Some(Path::new("/video/测试 A\nB.mp4"))
        );
        output.observe(r#"QT_FILE:"/video/other.mp4""#);
        assert!(output.path.is_none());
    }

    #[test]
    fn requires_one_valid_video_size() {
        assert_eq!(
            dimensions(br#"{"streams":[{"width":1080,"height":1920}]}"#),
            Some((1080, 1920))
        );
        for json in [
            "invalid",
            r#"{"streams":[]}"#,
            r#"{"streams":[{"width":0,"height":720}]}"#,
            r#"{"streams":[{"width":1280}]}"#,
            r#"{"streams":[{"width":1,"height":2},{"width":3,"height":4}]}"#,
        ] {
            assert_eq!(dimensions(json.as_bytes()), None);
        }
    }
}
