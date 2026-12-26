use futures_util::future::{Either, select};
use std::{
    collections::VecDeque,
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tokio::{
    io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, BufReader},
    process::Command,
    sync::{mpsc, watch},
    time::timeout,
};
pub mod auth;
pub mod bilibili;
mod finished;
pub mod history;
pub mod managed;
pub mod media;
pub mod playlist;
mod proxy;
pub use proxy::{set_proxy, test_proxy};
pub mod release;
pub mod snapshot;
mod system_tools;
pub mod video;
use media::{Entry, Media};
use queue::JobState;
use url::Url;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Progress {
    pub percent: Option<u8>,
    pub speed: Option<u64>,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Waiting,
    Paused,
    Running(Option<Progress>),
    Done,
    Cancelled,
    Failed(Error),
}

impl State {
    pub fn is_queued(self) -> bool {
        matches!(self, Self::Waiting | Self::Paused)
    }

    pub fn is_active(self) -> bool {
        self.is_queued() || matches!(self, Self::Running(_))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum Error {
    Link,
    Folder,
    Launcher,
    Transfer,
    Queue,
    Auth,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Control {
    Run,
    Pause,
    Cancel,
}
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct JobData {
    pub title: String,
    pub media: Media,
    pub thumbnail: Option<String>,
    pub duration: Option<f64>,
}
#[derive(Clone)]
pub struct Job {
    rate: u32,
    pub directory: PathBuf,
    data: Arc<Mutex<JobData>>,
    resolution: Arc<OnceLock<(u32, u32)>>,
    logs: Arc<Mutex<VecDeque<String>>>,
    state: watch::Receiver<JobState>,
    control: watch::Sender<Control>,
}
impl Job {
    pub fn actual_resolution(&self) -> Option<(u32, u32)> {
        self.resolution.get().copied()
    }
    pub fn logs(&self) -> Vec<String> {
        self.logs
            .lock()
            .map(|lines| lines.iter().cloned().collect())
            .unwrap_or_default()
    }
    pub fn data(&self) -> JobData {
        self.data
            .lock()
            .map(|data| data.clone())
            .unwrap_or_else(|error| error.into_inner().clone())
    }
    pub fn update_media(&self, media: Media) {
        if let Ok(mut data) = self.data.lock() {
            data.media = media;
        }
    }
    pub fn update_preview(
        &self,
        title: Option<String>,
        thumbnail: Option<String>,
        duration: Option<f64>,
    ) {
        if let Ok(mut data) = self.data.lock() {
            if let Some(title) = title
                .map(|title| title.trim().chars().take(200).collect::<String>())
                .filter(|title| !title.is_empty())
            {
                data.title = title;
            }
            if let Some(thumbnail) = thumbnail {
                data.thumbnail = Some(thumbnail);
            }
            if let Some(duration) = duration.filter(|duration| *duration > 0.0) {
                data.duration = Some(duration);
            }
        }
    }
    pub fn subscribe(&self) -> StateUpdates {
        StateUpdates {
            state: self.state.clone(),
            control: self.control.subscribe(),
        }
    }
    pub fn state(&self) -> State {
        effective_state(&self.state, *self.control.borrow()).state
    }
    pub fn cancel(&self) {
        self.control.send_replace(Control::Cancel);
    }
    pub fn pause(&self, paused: bool) {
        self.control.send_if_modified(|v| {
            if *v == Control::Cancel {
                return false;
            }
            *v = if paused { Control::Pause } else { Control::Run };
            true
        });
    }
}
fn effective_state(rx: &watch::Receiver<JobState>, control: Control) -> JobState {
    // 先检查关闭，再取最终值。
    let closed = rx.has_changed().is_err();
    let mut current = *rx.borrow();
    if closed && current.state.is_active() {
        current.state = State::Cancelled;
    } else if current.state.is_queued() {
        current.state = match control {
            Control::Run => State::Waiting,
            Control::Pause => State::Paused,
            Control::Cancel => State::Cancelled,
        };
    }
    current
}

pub struct StateUpdates {
    state: watch::Receiver<JobState>,
    control: watch::Receiver<Control>,
}
impl StateUpdates {
    pub fn current(&mut self) -> State {
        self.state.borrow_and_update();
        effective_state(&self.state, *self.control.borrow_and_update()).state
    }
    pub async fn changed(&mut self) -> State {
        // 控制端释放后仍等队列发布终态。
        let control_closed = {
            let state = std::pin::pin!(self.state.changed());
            let control = std::pin::pin!(self.control.changed());
            matches!(select(state, control).await, Either::Right((Err(_), _)))
        };
        if control_closed {
            let _ = self.state.changed().await;
        }
        self.current()
    }
}
struct Request {
    url: Url,
    directory: PathBuf,
    rate: u32,
    data: Arc<Mutex<JobData>>,
    resolution: Arc<OnceLock<(u32, u32)>>,
    logs: Arc<Mutex<VecDeque<String>>>,
    state: watch::Sender<JobState>,
    control: watch::Receiver<Control>,
}
#[derive(Clone)]
pub struct Queue {
    sender: mpsc::UnboundedSender<Request>,
    paused: watch::Sender<bool>,
    order: Arc<Mutex<u64>>,
}
mod queue;
/// 使用与下载队列一致的输入规则校验链接。
pub fn parse_link(link: &str) -> Result<Url, Error> {
    let link = link.trim();
    let url = Url::parse(link).map_err(|_| Error::Link)?;
    if !matches!(url.scheme(), "http" | "https")
        || !url.username().is_empty()
        || url.password().is_some()
        || link.contains(char::is_whitespace)
    {
        return Err(Error::Link);
    }
    Ok(url)
}
pub(crate) async fn downloader(root: &std::path::Path) -> Result<Command, Error> {
    use release::Package;
    let executable = managed::launch_tool(root, Package::YtDlp, "yt-dlp")
        .await
        .ok_or(Error::Launcher)?;
    let mut cmd = downloader_command(&executable, root).await;
    if let Some(ffmpeg) = managed::launch_tool(root, Package::Ffmpeg, "ffmpeg").await {
        cmd.arg("--ffmpeg-location").arg(ffmpeg);
    }
    Ok(cmd)
}

async fn downloader_command(executable: &std::path::Path, _root: &std::path::Path) -> Command {
    let mut cmd = command(executable);
    #[cfg(target_os = "linux")]
    if let Some(directory) = auth::python_shim(executable, _root).await {
        let mut paths = directory.into_os_string();
        if let Some(existing) = std::env::var_os("PYTHONPATH")
            && !existing.is_empty()
        {
            paths.push(":");
            paths.push(existing);
        }
        cmd.env("PYTHONPATH", paths);
    }
    proxy::apply(&mut cmd, proxy::current());
    // Windows 管道默认按系统代码页输出，中文标题会让 UTF-8 解码失败或日志乱码。
    cmd.env("PYTHONUTF8", "1")
        .env("PYTHONIOENCODING", "utf-8")
        .arg("--encoding")
        .arg("utf-8");
    cmd
}

pub(crate) fn is_youtube(url: &Url) -> bool {
    matches!(url.host_str(), Some("youtu.be"))
        || url.domain().is_some_and(|host| {
            host == "youtube.com"
                || host.ends_with(".youtube.com")
                || host == "youtube-nocookie.com"
                || host.ends_with(".youtube-nocookie.com")
        })
}

/// 站点通用参数：禁用插件目录；YouTube 需要启用 Node.js 运行时完成签名解密。
pub(crate) fn apply_site_args(cmd: &mut Command, url: &Url) {
    cmd.arg("--no-plugin-dirs");
    if is_youtube(url) {
        cmd.args(["--js-runtimes", "node"]);
    }
}
fn command(name: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut cmd = Command::new(name);
    cmd.kill_on_drop(true)
        .stdin(Stdio::null())
        .stderr(Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(0x08000000);
    cmd
}
async fn probe_output(mut cmd: Command, limit: usize) -> Result<Vec<u8>, Error> {
    let mut child = cmd
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|_| Error::Launcher)?;
    let stdout = child.stdout.take().ok_or(Error::Launcher)?;
    timeout(Duration::from_secs(60), async {
        let mut output = Vec::new();
        stdout
            .take(limit as u64 + 1)
            .read_to_end(&mut output)
            .await
            .map_err(|_| Error::Transfer)?;
        let status = child.wait().await.map_err(|_| Error::Transfer)?;
        if output.len() > limit || !status.success() {
            return Err(Error::Transfer);
        }
        Ok(output)
    })
    .await
    .map_err(|_| Error::Transfer)?
}

async fn download(
    tools: &std::path::Path,
    auth_path: &std::path::Path,
    req: &Request,
    media: Media,
    slot: &mut Option<tokio::process::Child>,
) -> Result<(), Error> {
    let Request { url, directory, .. } = req;
    let rate = req.rate;
    tokio::fs::create_dir_all(directory)
        .await
        .map_err(|_| Error::Folder)?;
    let mut cmd = downloader(tools).await?;
    let auth = auth::load(auth_path).unwrap_or_default();
    let _cookie = auth::apply_cookie_args(&mut cmd, &auth, tools, url)
        .await
        .map_err(|_| Error::Auth)?;
    media.apply(&mut cmd);
    apply_site_args(&mut cmd, url);
    if !media.format.is_audio() {
        finished::configure(&mut cmd);
    }
    cmd.args([
        "--continue",
        "--ignore-config",
        "--no-playlist",
        "--playlist-end",
        "1",
        "--no-overwrites",
        "--newline",
        "--no-colors",
        "--socket-timeout",
        "20",
        "--retries",
        "10",
        "--fragment-retries",
        "10",
        "--extractor-retries",
        "3",
        "--progress-template",
        "download:QT:%(progress._percent_str)s|%(progress.speed)s",
        "-P",
    ])
    .arg(directory);
    if rate > 0 {
        cmd.args(["--limit-rate", &format!("{rate}M")]);
    }
    let child = slot.insert(
        cmd.args(["--", url.as_str()])
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| Error::Launcher)?,
    );
    let stdout = child.stdout.take().ok_or(Error::Launcher)?;
    let log_task = child.stderr.take().map(|stderr| {
        let logs = Arc::clone(&req.logs);
        tokio::spawn(async move {
            let mut reader = BufReader::new(stderr);
            let mut buffer = Vec::new();
            while let Ok(Some(line)) = next_line(&mut reader, &mut buffer).await {
                push_log(&logs, &line);
            }
        })
    });
    let mut reader = BufReader::new(stdout);
    let mut buffer = Vec::new();
    let mut output = finished::Output::default();
    while let Some(line) = next_line(&mut reader, &mut buffer)
        .await
        .map_err(|_| Error::Transfer)?
    {
        if let Some(value) = progress(&line) {
            req.publish(State::Running(Some(value)));
            continue;
        }
        if line.starts_with("[Merger] Merging formats") {
            req.publish(State::Running(None));
        }
        let internal = line.starts_with("QT_FILE:");
        output.observe(&line);
        if !internal {
            push_log(&req.logs, &line);
        }
    }
    let success = child.wait().await.is_ok_and(|s| s.success());
    if let Some(task) = log_task {
        let _ = task.await;
    }
    if !success {
        return Err(Error::Transfer);
    }
    // 在发布 Done 前写入实测值，探测仍可被暂停或取消。
    if !media.format.is_audio()
        && let Some(size) = output.measure(tools, directory).await
    {
        let _ = req.resolution.set(size);
    }
    Ok(())
}
const LOG_LIMIT: usize = 500;
const LOG_LINE_LIMIT: usize = 2000;

fn push_log(logs: &Mutex<VecDeque<String>>, line: &str) {
    if line.trim().is_empty() {
        return;
    }
    let line: String = line.chars().take(LOG_LINE_LIMIT).collect();
    if let Ok(mut lines) = logs.lock() {
        if lines.len() >= LOG_LIMIT {
            lines.pop_front();
        }
        lines.push_back(line);
    }
}

/// 按字节读取再宽松解码，避免非 UTF-8 输出中断下载。
async fn next_line<R: AsyncBufRead + Unpin>(
    reader: &mut R,
    buffer: &mut Vec<u8>,
) -> std::io::Result<Option<String>> {
    buffer.clear();
    if reader.read_until(b'\n', buffer).await? == 0 {
        return Ok(None);
    }
    while matches!(buffer.last(), Some(b'\n' | b'\r')) {
        buffer.pop();
    }
    Ok(Some(
        String::from_utf8_lossy(buffer.as_slice()).into_owned(),
    ))
}

fn progress(line: &str) -> Option<Progress> {
    let body = line.strip_prefix("QT:")?;
    let (percent_text, speed_text) = body.split_once('|').unwrap_or((body, ""));
    let percent = percent_text
        .trim()
        .strip_suffix('%')
        .and_then(|value| value.parse::<f32>().ok())
        .filter(|value| (0.0..=100.0).contains(value))
        .map(|value| value as u8);
    let speed = speed_text
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|value| value.is_finite() && *value >= 0.0)
        .map(|value| value as u64);
    (percent.is_some() || speed.is_some()).then_some(Progress { percent, speed })
}
pub const TOOLS: [&str; 3] = ["yt-dlp", "ffmpeg", "ffprobe"];
pub async fn versions() -> Vec<Option<String>> {
    let mut result = Vec::new();
    for tool in TOOLS {
        result.push(
            system_tools::resolve(tool)
                .await
                .map(|(_, version)| version),
        );
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_single_link() {
        for link in [
            "file:///tmp/a",
            "--help",
            "https://a:b@host",
            "https://host\nhttps://other",
        ] {
            assert_eq!(parse_link(link), Err(Error::Link));
        }
        assert!(parse_link(" https://example.org/v?id=1 ").is_ok());
    }
    #[test]
    fn decodes_process_lines_lossily() -> std::io::Result<()> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let bytes = b"QT: 12.0%|1\r\n\xd6\xd0\xce\xc4 title\nlast";
                let mut reader = BufReader::new(&bytes[..]);
                let mut buffer = Vec::new();
                assert_eq!(
                    next_line(&mut reader, &mut buffer).await?,
                    Some("QT: 12.0%|1".into())
                );
                let text = next_line(&mut reader, &mut buffer)
                    .await?
                    .unwrap_or_default();
                assert!(text.contains("title") && text.contains('\u{fffd}'));
                assert_eq!(
                    next_line(&mut reader, &mut buffer).await?,
                    Some("last".into())
                );
                assert_eq!(next_line(&mut reader, &mut buffer).await?, None);
                Ok(())
            })
    }
    #[test]
    fn keeps_recent_log_lines() {
        let logs = Mutex::new(VecDeque::new());
        for index in 0..LOG_LIMIT + 22 {
            push_log(&logs, &format!("line {index}"));
        }
        push_log(&logs, "   ");
        let lines = match logs.lock() {
            Ok(lines) => lines,
            Err(error) => error.into_inner(),
        };
        assert_eq!(lines.len(), LOG_LIMIT);
        assert_eq!(lines.front().map(String::as_str), Some("line 22"));
        let last = format!("line {}", LOG_LIMIT + 21);
        assert_eq!(lines.back().map(String::as_str), Some(last.as_str()));
    }
    #[test]
    fn downloader_forces_utf8_output() -> std::io::Result<()> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let tmp = tempfile::tempdir()?;
                let cmd = downloader_command(std::path::Path::new("yt-dlp"), tmp.path()).await;
                let env: Vec<_> = cmd
                    .as_std()
                    .get_envs()
                    .filter_map(|(key, value)| {
                        Some((key.to_str()?.to_owned(), value?.to_str()?.to_owned()))
                    })
                    .collect();
                assert!(env.contains(&("PYTHONUTF8".into(), "1".into())));
                assert!(env.contains(&("PYTHONIOENCODING".into(), "utf-8".into())));
                let args: Vec<_> = cmd
                    .as_std()
                    .get_args()
                    .filter_map(|arg| arg.to_str())
                    .collect();
                assert!(
                    args.windows(2)
                        .any(|pair| pair[0] == "--encoding" && pair[1] == "utf-8")
                );
                Ok(())
            })
    }
    #[test]
    fn reads_progress() {
        assert_eq!(
            progress("QT:  7.9%|1234.5"),
            Some(Progress {
                percent: Some(7),
                speed: Some(1234)
            })
        );
        assert_eq!(
            progress("QT:  7.9%|NA"),
            Some(Progress {
                percent: Some(7),
                speed: None
            })
        );
        assert_eq!(
            progress("QT: NA|524288.0"),
            Some(Progress {
                percent: None,
                speed: Some(524_288)
            })
        );
        for line in ["QT: NA|NA", "QT: NaN%|NaN", "QT: 120%|-1", "100%"] {
            assert_eq!(progress(line), None);
        }
    }
}
