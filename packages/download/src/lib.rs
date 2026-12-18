use futures_util::future::{Either, select};
use std::{
    path::PathBuf,
    process::Stdio,
    sync::{Arc, Mutex, OnceLock},
    time::Duration,
};
use tokio::{
    io::{AsyncBufReadExt, BufReader},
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
pub mod video;
use history::{History, Record};
use media::{Entry, Media};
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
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
#[derive(Clone)]
pub struct JobData {
    pub title: String,
    pub media: Media,
    pub thumbnail: Option<String>,
    pub duration: Option<f64>,
}
#[derive(Clone)]
pub struct Job {
    pub directory: PathBuf,
    data: Arc<Mutex<JobData>>,
    resolution: Arc<OnceLock<(u32, u32)>>,
    state: watch::Receiver<State>,
    control: watch::Sender<Control>,
}
impl Job {
    pub fn actual_resolution(&self) -> Option<(u32, u32)> {
        self.resolution.get().copied()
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
        effective_state(&self.state, *self.control.borrow())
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
fn effective_state(rx: &watch::Receiver<State>, control: Control) -> State {
    // 先检查关闭，再取最终值。
    let closed = rx.has_changed().is_err();
    let state = *rx.borrow();
    if closed && state.is_active() {
        return State::Cancelled;
    }
    if !state.is_queued() {
        return state;
    }
    match control {
        Control::Run => State::Waiting,
        Control::Pause => State::Paused,
        Control::Cancel => State::Cancelled,
    }
}

pub struct StateUpdates {
    state: watch::Receiver<State>,
    control: watch::Receiver<Control>,
}
impl StateUpdates {
    pub fn current(&mut self) -> State {
        self.state.borrow_and_update();
        effective_state(&self.state, *self.control.borrow_and_update())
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
    state: watch::Sender<State>,
    control: watch::Receiver<Control>,
}
#[derive(Clone)]
pub struct Queue {
    sender: mpsc::UnboundedSender<Request>,
    paused: watch::Sender<bool>,
}
impl Queue {
    pub fn start(history: History, tools: PathBuf, auth_path: PathBuf) -> Self {
        let (sender, mut incoming) = mpsc::unbounded_channel::<Request>();
        let (paused, mut gate) = watch::channel(false);
        let weak = sender.downgrade();
        tokio::spawn(async move {
            while let Some(mut req) = incoming.recv().await {
                // 让子进程句柄活过 select，暂停或取消后先回收再取下一项。
                let mut child = None;
                let result = {
                    let work = async {
                        gate.wait_for(|p| !*p).await.map_err(|_| Error::Queue)?;
                        req.state.send_replace(State::Running(Some(Progress {
                            percent: Some(0),
                            speed: None,
                        })));
                        let media = req
                            .data
                            .lock()
                            .map(|data| data.media.clone())
                            .unwrap_or_else(|error| error.into_inner().media.clone());
                        download(&tools, &auth_path, &req, media, &mut child).await
                    };
                    let mut control = req.control.clone();
                    let stop = control.wait_for(|c| *c != Control::Run);
                    match select(Box::pin(stop), Box::pin(work)).await {
                        Either::Left((Ok(c), _)) if *c == Control::Pause => State::Paused,
                        Either::Left(_) => State::Cancelled,
                        Either::Right((Ok(()), _)) => State::Done,
                        Either::Right((Err(e), _)) => State::Failed(e),
                    }
                };
                if let Some(mut child) = child
                    && child.id().is_some()
                {
                    let _ = child.kill().await;
                }
                req.state.send_replace(result);
                if result == State::Paused {
                    let back = weak.clone();
                    tokio::spawn(async move {
                        let resume = req
                            .control
                            .wait_for(|c| *c != Control::Pause)
                            .await
                            .is_ok_and(|v| *v == Control::Run);
                        if resume && let Some(tx) = back.upgrade() {
                            req.state.send_replace(State::Waiting);
                            let _ = tx.send(req);
                        } else {
                            req.state.send_replace(State::Cancelled);
                        }
                    });
                } else if result != State::Cancelled {
                    history.record(Record {
                        title: req
                            .data
                            .lock()
                            .map(|data| data.title.clone())
                            .unwrap_or_default(),
                        directory: req.directory,
                        timestamp: std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap_or_default()
                            .as_secs() as i64,
                        success: result == State::Done,
                    });
                }
            }
        });
        Self { sender, paused }
    }
    pub fn pause(&self, value: bool) {
        self.paused.send_replace(value);
    }
    pub fn add(
        &self,
        entry: &Entry,
        directory: PathBuf,
        rate: u32,
        media: Media,
    ) -> Result<Job, Error> {
        let url = parse_link(&entry.url)?;
        if !directory.is_absolute() {
            return Err(Error::Folder);
        }
        let (state, rx) = watch::channel(State::Waiting);
        let (control, stop) = watch::channel(Control::Run);
        let title = if entry.title.is_empty() || entry.title.contains("://") {
            url.host_str().ok_or(Error::Link)?.to_owned()
        } else {
            entry.title.chars().take(200).collect()
        };
        let job = Job {
            directory: directory.clone(),
            data: Arc::new(Mutex::new(JobData {
                media: media.clone(),
                title: title.clone(),
                thumbnail: entry.thumbnail.clone(),
                duration: entry.duration,
            })),
            resolution: Arc::default(),
            state: rx,
            control,
        };
        let data = Arc::clone(&job.data);
        self.sender
            .send(Request {
                url,
                directory,
                rate,
                data,
                state,
                resolution: Arc::clone(&job.resolution),
                control: stop,
            })
            .map_err(|_| Error::Queue)?;
        Ok(job)
    }
}
pub(crate) fn parse_link(link: &str) -> Result<Url, Error> {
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
pub(crate) async fn downloader(root: &std::path::Path) -> Command {
    use managed::Source;
    use release::Package;
    let executable = match managed::selected_source(root, Package::YtDlp) {
        Source::System => managed::system_tool(Package::YtDlp)
            .await
            .unwrap_or_else(|| PathBuf::from("yt-dlp")),
        Source::Managed => match managed::current_launch(root, Package::YtDlp).await {
            Ok(Some(tool)) => tool
                .dir
                .join(format!("yt-dlp{}", std::env::consts::EXE_SUFFIX)),
            _ => PathBuf::from("yt-dlp"),
        },
    };
    let mut cmd = command(&executable);
    #[cfg(target_os = "linux")]
    if let Some(directory) = auth::python_shim(&executable, root).await {
        let mut paths = directory.into_os_string();
        if let Some(existing) = std::env::var_os("PYTHONPATH")
            && !existing.is_empty()
        {
            paths.push(":");
            paths.push(existing);
        }
        cmd.env("PYTHONPATH", paths);
    }
    if managed::selected_source(root, Package::Ffmpeg) == Source::Managed
        && let Ok(Some(ffmpeg)) = managed::current_launch(root, Package::Ffmpeg).await
    {
        cmd.arg("--ffmpeg-location").arg(ffmpeg.dir);
    }
    proxy::apply(&mut cmd, proxy::current());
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
async fn download(
    tools: &std::path::Path,
    auth_path: &std::path::Path,
    req: &Request,
    media: Media,
    slot: &mut Option<tokio::process::Child>,
) -> Result<(), Error> {
    let Request {
        url,
        directory,
        state,
        ..
    } = req;
    let rate = req.rate;
    tokio::fs::create_dir_all(directory)
        .await
        .map_err(|_| Error::Folder)?;
    let mut cmd = downloader(tools).await;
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
            .spawn()
            .map_err(|_| Error::Launcher)?,
    );
    let mut lines = BufReader::new(child.stdout.take().ok_or(Error::Launcher)?).lines();
    let mut output = finished::Output::default();
    while let Some(line) = lines.next_line().await.map_err(|_| Error::Transfer)? {
        if let Some(value) = progress(&line) {
            state.send_replace(State::Running(Some(value)));
        } else if line.starts_with("[Merger] Merging formats") {
            state.send_replace(State::Running(None));
        } else {
            output.observe(&line);
        }
    }
    if !child.wait().await.is_ok_and(|s| s.success()) {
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
        let mut cmd = command(tool);
        cmd.arg(if tool == "yt-dlp" {
            "--version"
        } else {
            "-version"
        });
        let output = timeout(Duration::from_secs(5), cmd.output())
            .await
            .ok()
            .and_then(Result::ok);
        result.push(output.filter(|o| o.status.success()).and_then(|o| {
            let text = String::from_utf8_lossy(&o.stdout);
            text.split_whitespace()
                .nth(if tool == "yt-dlp" { 0 } else { 2 })
                .map(String::from)
        }));
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn closed_state_preserves_terminal_value() {
        let (tx, rx) = watch::channel(State::Waiting);
        tx.send_replace(State::Done);
        drop(tx);
        assert_eq!(effective_state(&rx, Control::Run), State::Done);
        let (tx, rx) = watch::channel(State::Running(None));
        drop(tx);
        assert_eq!(effective_state(&rx, Control::Run), State::Cancelled);
    }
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
    #[test]
    fn paused_queue_skips_cancelled() -> std::io::Result<()> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()?
            .block_on(async {
                let tmp = tempfile::tempdir()?;
                let q = Queue::start(
                    History::start(tmp.path().join("history.json")),
                    tmp.path().join("tools"),
                    tmp.path().join("download-auth.json"),
                );
                q.pause(true);
                let job = q
                    .add(
                        &Entry {
                            title: String::new(),
                            url: "https://example.org".into(),
                            thumbnail: None,
                            duration: None,
                        },
                        tmp.path().into(),
                        0,
                        Media::default(),
                    )
                    .map_err(|_| std::io::Error::other("enqueue"))?;
                tokio::task::yield_now().await;
                assert_eq!(job.state(), State::Waiting);
                job.pause(true);
                tokio::task::yield_now().await;
                assert_eq!(job.state(), State::Paused);
                job.pause(false);
                assert_eq!(job.state(), State::Waiting);
                job.cancel();
                tokio::task::yield_now().await;
                assert_eq!(job.state(), State::Cancelled);
                Ok(())
            })
    }
}
