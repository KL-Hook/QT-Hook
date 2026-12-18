//! 下载页共用的小型 UI 辅助函数。
use dioxus::prelude::*;
use qt_hook_core::Language;
use qt_hook_download::{Error, State};

pub(crate) const FILE: &str = "M5 2h9l5 5v15H5zM14 2v6h5M10 11l5 3-5 3z";

pub(crate) fn icon(d: &'static str) -> Element {
    rsx! { svg { width:16,height:16,view_box:"0 0 24 24",fill:"none",stroke:"currentColor",stroke_width:"1.8",stroke_linejoin:"round",stroke_linecap:"round","aria-hidden":"true",path {d} } }
}

pub(crate) fn error_text(lang: Language, e: Error) -> &'static str {
    match e {
        Error::Link => lang.text(
            "请输入一个有效的 HTTP 或 HTTPS 链接。",
            "Enter one valid HTTP or HTTPS link.",
        ),
        Error::Folder => lang.text("请使用可写的绝对路径。", "Use a writable absolute path."),
        Error::Launcher => lang.text(
            "无法启动 yt-dlp，请检查依赖。",
            "Cannot start yt-dlp. Check dependencies.",
        ),
        Error::Transfer => lang.text(
            "下载失败，请检查链接、目录权限和依赖。",
            "Download failed. Check the link, folder permissions and dependencies.",
        ),
        Error::Queue => lang.text(
            "队列不可用，请重启应用。",
            "Queue unavailable. Restart the app.",
        ),
        Error::Auth => lang.text(
            "请检查下载设置中的 Cookie 配置。",
            "Check the cookie settings in download options.",
        ),
    }
}

#[derive(Default)]
pub(super) struct Batch {
    added: std::collections::HashSet<String>,
}

impl Batch {
    pub(super) fn added_indices(
        &self,
        preview: &qt_hook_download::playlist::PlaylistPreview,
    ) -> std::collections::BTreeSet<usize> {
        if self.added.is_empty() {
            return Default::default();
        }
        preview
            .entries
            .iter()
            .filter(|e| self.added.contains(&e.identity()))
            .map(|e| e.index)
            .collect()
    }

    pub(super) fn submit(
        &mut self,
        preview: &qt_hook_download::playlist::PlaylistPreview,
        selected: &mut std::collections::BTreeSet<usize>,
        mut enqueue: impl FnMut(qt_hook_download::media::Entry) -> Option<Error>,
    ) -> Result<(), Error> {
        for entry in &preview.entries {
            if !selected.contains(&entry.index) {
                continue;
            }
            let key = entry.identity();
            if !self.added.contains(&key) {
                if let Some(error) = enqueue(qt_hook_download::media::Entry {
                    title: entry.title.clone(),
                    url: entry.url.clone(),
                    thumbnail: None,
                    duration: entry.duration,
                }) {
                    return Err(error);
                }
                // 只记录本次弹窗内已成功入队的地址。
                self.added.insert(key);
            }
            selected.remove(&entry.index);
        }
        Ok(())
    }
}

pub(crate) fn quality_label(lang: Language, height: u16) -> String {
    match height {
        4320 => lang.text("8K 超高清", "8K Ultra HD").to_owned(),
        2160 => lang.text("4K 超高清", "4K Ultra HD").to_owned(),
        1440 => lang.text("2K 超清", "2K QHD").to_owned(),
        1080 => lang.text("全高清 1080p", "Full HD 1080p").to_owned(),
        720 => lang.text("高清 720p", "HD 720p").to_owned(),
        480 => lang.text("标清 480p", "SD 480p").to_owned(),
        360 => lang.text("低清 360p", "Low 360p").to_owned(),
        _ => format!("{height}p"),
    }
}

pub(crate) fn group(state: State) -> usize {
    match state {
        State::Waiting | State::Paused => 1,
        State::Running(_) => 2,
        State::Done => 3,
        State::Failed(_) => 4,
        State::Cancelled => 5,
    }
}

/// 用系统文件管理器直接打开下载目录。
pub(crate) async fn open_folder(path: String, lang: Language) {
    if launch(path).await.is_err() {
        let message = lang.text(
            "无法创建或打开下载目录，请检查权限和文件管理器。",
            "Cannot create or open folder. Check permissions and file manager.",
        );
        document::eval(&format!("alert('{message}')"));
    }
}
async fn launch(path: String) -> std::io::Result<()> {
    if path.is_empty() {
        return Err(std::io::Error::other("empty directory"));
    }
    tokio::fs::create_dir_all(&path).await?;
    let program = if cfg!(target_os = "windows") {
        "explorer"
    } else if cfg!(target_os = "macos") {
        "open"
    } else {
        "xdg-open"
    };
    let mut command = tokio::process::Command::new(program);
    command
        .arg(&path)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null());
    if !command.status().await?.success() {
        return Err(std::io::Error::other("folder launcher failed"));
    }
    Ok(())
}
