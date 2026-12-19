use super::{monitor::Feed, usage::View};
use dioxus::prelude::*;
use futures_util::StreamExt;
use qt_hook_core::Language;
use qt_hook_dashboard::{Error, Saved, Session};
use serde::{Deserialize, Serialize};
use std::{path::Path, time::Duration};

#[derive(Clone, Copy, Default)]
struct Sources {
    running: bool,
    tracking: bool,
    interval_ms: u64,
}
use tokio::time::{Instant, sleep_until};

pub(super) enum Command {
    Sources(bool, bool, u64),
    Pair(String, String, String, u64),
    Configure(String, u64),
    Enable(bool),
    Unpair,
    Local(bool),
}
#[derive(Clone, Copy, Default)]
enum Phase {
    #[default]
    Off,
    Waiting,
    Connected,
    Paused,
    Retry,
}
#[derive(Clone, Default)]
pub(super) struct State {
    pub(super) url: String,
    pub(super) name: String,
    pub(super) interval: u64,
    pub(super) enabled: bool,
    pub(super) busy: bool,
    save_failed: bool,
    phase: Phase,
    pub(super) error: Option<Error>,
    pub(super) local_available: bool,
    pub(super) local_enabled: bool,
}

impl State {
    pub(super) fn paired(&self) -> bool {
        !self.url.is_empty()
    }

    pub(super) fn status(&self, language: Language) -> &'static str {
        match self.phase {
            Phase::Off if !self.paired() => language.text("未配对", "Not paired"),
            Phase::Off => language.text("已停止共享", "Sharing off"),
            Phase::Waiting => language.text("正在连接", "Connecting"),
            Phase::Connected => language.text("同步正常", "Connected"),
            Phase::Paused => {
                language.text("采集暂停，仍在共享", "Monitoring paused, still sharing")
            }
            Phase::Retry => language.text(
                "同步失败，将自动重试",
                "Sync failed, retrying automatically",
            ),
        }
    }

    pub(super) fn error_text(&self, language: Language) -> Option<&'static str> {
        if self.save_failed {
            return Some(language.text(
                "看板配置保存失败，重启后可能恢复旧设置。",
                "Dashboard settings not saved. Previous settings may return on restart.",
            ));
        }
        self.error.map(|error| match error {
            Error::Unauthorized => {
                language.text("配对已失效，请重新配对。", "Pairing expired. Pair again.")
            }
            Error::Origin => language.text(
                "请输入 HTTPS 站点根地址，本机可用 HTTP。",
                "Use an HTTPS origin. HTTP is allowed on loopback only.",
            ),
            Error::Input => language.text(
                "请检查设备名称、配对码和同步间隔。",
                "Check the name, pairing code and interval.",
            ),
            Error::Network => language.text(
                "无法连接看板，请稍后重试。",
                "Cannot reach the dashboard. Try again later.",
            ),
            _ => language.text(
                "请求被拒绝，请检查站点或配对码。",
                "Request rejected. Check the site or pairing code.",
            ),
        })
    }
}

fn local_available() -> bool {
    cfg!(all(debug_assertions, unix))
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Persisted {
    #[serde(default)]
    local_enabled: bool,
    #[serde(default)]
    sharing_enabled: bool,
    #[serde(default)]
    session: Option<Saved>,
}

fn load_dashboard(path: &Path) -> Persisted {
    std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice(&bytes).ok())
        .unwrap_or_default()
}

fn persist_dashboard(path: &Path, data: &Persisted) -> std::io::Result<()> {
    let dir = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    // 同目录写完再替换，避免失败时截断旧配置。
    let mut file = tempfile::NamedTempFile::new_in(dir)?;
    serde_json::to_writer_pretty(&mut file, data)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

async fn save_dashboard(path: &Path, status: &mut State, session: Option<&Session>) {
    let data = Persisted {
        local_enabled: status.local_enabled,
        sharing_enabled: status.enabled,
        session: session.map(Session::saved),
    };
    let path = path.to_owned();
    status.save_failed = !matches!(
        tokio::task::spawn_blocking(move || persist_dashboard(&path, &data)).await,
        Ok(Ok(()))
    );
    if status.save_failed {
        tracing::warn!("看板配置保存失败");
    }
}

async fn stop_sharing(
    path: &Path,
    status: &mut State,
    session: &mut Option<Session>,
    error: Error,
) {
    // 403 仅停止共享，401 才清除配对。
    if error == Error::Unauthorized {
        *session = None;
        *status = State {
            local_available: status.local_available,
            local_enabled: status.local_enabled,
            ..State::default()
        };
    }
    status.enabled = false;
    status.error = Some(error);
    save_dashboard(path, status, session.as_ref()).await;
}

pub(super) fn use_dashboard(interval: Option<u8>, usage: bool) {
    let feed = use_context::<Signal<Feed>>();
    let apps = use_context::<Signal<View>>();
    let mut state = use_context_provider(|| Signal::new(State::default()));
    let path = use_context::<crate::runtime::Runtime>()
        .webview
        .with_file_name("dashboard.json");
    let saved = use_hook({
        let path = path.clone();
        move || load_dashboard(&path)
    });
    let mut sources = use_signal(Sources::default);
    let worker = use_coroutine(move |mut rx: UnboundedReceiver<Command>| {
        let path = path.clone();
        let saved = saved.clone();
        async move {
            let mut session = saved.session.and_then(|saved| Session::restore(saved).ok());
            let mut status = State {
                local_available: local_available(),
                ..State::default()
            };
            if let Some(restored) = &session {
                status.url = restored.url().to_owned();
                status.name = restored.name().to_owned();
                status.interval = restored.interval();
                status.enabled = saved.sharing_enabled;
            }
            let mut full = true;
            let mut deadline = Instant::now();
            let mut local = None;
            if saved.local_enabled && status.local_available {
                status.local_enabled = set_local(&mut local, true, feed, apps, sources).await;
            }
            status.phase = if status.enabled {
                Phase::Waiting
            } else {
                Phase::Off
            };
            state.set(status.clone());
            loop {
                // 配置变更优先于在途上报，停止共享无需等到请求超时。
                let Sources {
                    running: active,
                    tracking: track,
                    ..
                } = *sources.peek();
                let command = if let Some(s) = session.as_mut().filter(|_| status.enabled) {
                    tokio::select! {
                        biased;
                        command=rx.next()=>command,
                        result=async {
                            sleep_until(deadline).await;
                            let point=active.then(||feed.peek().latest).flatten();
                            if active && point.is_none(){return None;}
                            let data=(track && !apps.peek().failed).then(||apps.peek().data.clone());
                            Some(s.report(point,data,full).await)
                        }=>{
                            let Some(result)=result else {
                                deadline=Instant::now()+Duration::from_millis(250);
                                continue;
                            };
                            full=result.is_err();
                            deadline=Instant::now()+Duration::from_secs(status.interval);
                            status.phase=match result {
                                Ok(()) if active=>Phase::Connected,
                                Ok(())=>Phase::Paused,
                                Err(error @ (Error::Unauthorized | Error::Forbidden)) => {
                                    stop_sharing(&path, &mut status, &mut session, error).await;
                                    Phase::Off
                                }
                                Err(_)=>Phase::Retry,
                            };
                            state.set(status.clone());
                            continue;
                        }
                    }
                } else {
                    rx.next().await
                };
                let Some(command) = command else { break };
                if let Some(s) = &mut session {
                    s.cancel_uploads();
                }
                let settings_changed = !matches!(command, Command::Sources(..));
                if settings_changed {
                    status.error = None;
                    state.write().busy = true;
                }
                match command {
                    Command::Sources(on, enabled, ms) => {
                        sources.set(Sources {
                            running: on,
                            tracking: enabled,
                            interval_ms: ms,
                        });
                    }
                    Command::Pair(url, name, code, n) if session.is_none() => {
                        match Session::pair(&url, &name, &code, n).await {
                            Ok(s) => {
                                status.url = s.url().to_owned();
                                status.name = s.name().to_owned();
                                status.interval = n;
                                status.enabled = true;
                                session = Some(s);
                            }
                            Err(Error::Unauthorized) => status.error = Some(Error::Rejected),
                            Err(e) => status.error = Some(e),
                        }
                    }
                    Command::Pair(..) => {}
                    Command::Configure(name, n) => {
                        if let Some(s) = &mut session {
                            match s.configure(&name, n) {
                                Ok(()) => {
                                    status.name = s.name().to_owned();
                                    status.interval = n;
                                }
                                Err(e) => status.error = Some(e),
                            }
                        }
                    }
                    Command::Enable(on) => status.enabled = on && session.is_some(),
                    Command::Unpair => {
                        if let Some(s) = &session {
                            status.enabled = false;
                            match s.unpair().await {
                                Ok(()) => {
                                    session = None;
                                    status = State {
                                        local_available: status.local_available,
                                        local_enabled: status.local_enabled,
                                        ..State::default()
                                    };
                                }
                                Err(e) => status.error = Some(e),
                            }
                        }
                    }
                    Command::Local(on) => {
                        status.local_enabled = set_local(&mut local, on, feed, apps, sources).await;
                    }
                }
                full = true;
                deadline = Instant::now();
                status.phase = if status.enabled {
                    Phase::Waiting
                } else {
                    Phase::Off
                };
                if settings_changed {
                    save_dashboard(&path, &mut status, session.as_ref()).await;
                }
                state.set(status.clone());
            }
            if let Some(task) = local.take() {
                task.cancel();
            }
        }
    });
    use_effect(use_reactive((&interval, &usage), move |(n, on)| {
        worker.send(Command::Sources(
            n.is_some(),
            on,
            n.map_or(0, |seconds| u64::from(seconds) * 1000),
        ))
    }));
}

async fn set_local(
    slot: &mut Option<dioxus::core::Task>,
    enabled: bool,
    feed: Signal<Feed>,
    apps: Signal<View>,
    sources: Signal<Sources>,
) -> bool {
    #[cfg(all(debug_assertions, unix))]
    {
        if !enabled {
            if let Some(task) = slot.take() {
                task.cancel();
            }
            return false;
        }
        if slot.is_some() {
            return true;
        }
        let Some(dir) = dirs::home_dir().map(|home| home.join(".qt-hook-dev")) else {
            return false;
        };
        let Ok((listener, socket)) = bind_local(&dir) else {
            return false;
        };
        *slot = Some(spawn(async move {
            let _socket = socket;
            serve_local(listener, feed, apps, sources).await;
        }));
        true
    }
    #[cfg(not(all(debug_assertions, unix)))]
    {
        let _ = (slot, enabled, feed, apps, sources);
        false
    }
}

#[cfg(all(debug_assertions, unix))]
struct LocalSocket(std::path::PathBuf, std::fs::Metadata);

#[cfg(all(debug_assertions, unix))]
impl Drop for LocalSocket {
    fn drop(&mut self) {
        use std::os::unix::fs::MetadataExt;
        if std::fs::symlink_metadata(&self.0)
            .is_ok_and(|meta| meta.dev() == self.1.dev() && meta.ino() == self.1.ino())
        {
            let _ = std::fs::remove_file(&self.0);
        }
    }
}

#[cfg(all(debug_assertions, unix))]
fn bind_local(dir: &std::path::Path) -> std::io::Result<(tokio::net::UnixListener, LocalSocket)> {
    use std::os::unix::fs::{DirBuilderExt, FileTypeExt};
    std::fs::DirBuilder::new()
        .mode(0o700)
        .recursive(true)
        .create(dir)?;
    let path = dir.join("monitor-window.sock");
    if std::fs::symlink_metadata(&path).is_ok_and(|meta| meta.file_type().is_socket())
        && std::os::unix::net::UnixStream::connect(&path)
            .is_err_and(|error| error.kind() == std::io::ErrorKind::ConnectionRefused)
    {
        std::fs::remove_file(&path)?;
    }
    let listener = tokio::net::UnixListener::bind(&path)?;
    let metadata = std::fs::symlink_metadata(&path)?;
    Ok((listener, LocalSocket(path, metadata)))
}

#[cfg(all(debug_assertions, unix))]
enum LocalRequest {
    Window(u64, u64),
    Icon(String),
}

#[cfg(all(debug_assertions, unix))]
async fn read_request(stream: &mut tokio::net::UnixStream) -> std::io::Result<LocalRequest> {
    use tokio::io::AsyncReadExt;
    let window = stream.read_u64_le().await?;
    let after = stream.read_u64_le().await?;
    if window != u64::MAX {
        return Ok(LocalRequest::Window(window, after));
    }
    if after != 0 {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    let mut hash = [0; 64];
    stream.read_exact(&mut hash).await?;
    if !hash.iter().all(|b| matches!(b,b'0'..=b'9'|b'a'..=b'f')) {
        return Err(std::io::ErrorKind::InvalidInput.into());
    }
    Ok(LocalRequest::Icon(
        String::from_utf8_lossy(&hash).into_owned(),
    ))
}

#[cfg(all(debug_assertions, unix))]
async fn serve_local(
    listener: tokio::net::UnixListener,
    feed: Signal<Feed>,
    apps: Signal<View>,
    sources: Signal<Sources>,
) {
    use tokio::{io::AsyncWriteExt, time::timeout};
    loop {
        let Ok((mut stream, _)) = listener.accept().await else {
            tokio::time::sleep(Duration::from_millis(200)).await;
            continue;
        };
        let Ok(Ok(request)) = timeout(Duration::from_secs(1), read_request(&mut stream)).await
        else {
            continue;
        };
        let Sources {
            running,
            tracking,
            interval_ms: interval,
        } = *sources.peek();
        let sharing = tracking && !apps.peek().failed;
        let usage = sharing.then(|| apps.peek().data.clone());
        let (window, after) = match request {
            LocalRequest::Window(window, after) => (window, after),
            LocalRequest::Icon(hash) => {
                let Some(usage) = usage else { continue };
                if let Ok(Some(bytes)) = tokio::task::spawn_blocking(move || {
                    qt_hook_dashboard::payload::icon(&usage, &hash)
                })
                .await
                    && sources.peek().tracking
                    && !apps.peek().failed
                {
                    let _ = timeout(Duration::from_secs(5), stream.write_all(&bytes)).await;
                }
                continue;
            }
        };
        let samples = {
            let now = chrono::Utc::now().timestamp_millis();
            let feed_state = feed.peek();
            feed_state.samples(window, after, now)
        };
        let body = tokio::task::spawn_blocking(move || {
            let (reset, samples) = samples;
            let mut body = serde_json::Map::new();
            if after == 0 {
                body.insert("device".into(), qt_hook_dashboard::payload::device(""));
            }
            body.insert("running".into(), serde_json::json!(running));
            body.insert("reset".into(), serde_json::json!(reset));
            body.insert("intervalMs".into(), serde_json::json!(interval));
            body.insert("samples".into(), serde_json::Value::Array(samples));
            if let Some(data) = usage {
                body.insert("apps".into(), qt_hook_dashboard::payload::apps(&data));
            }
            serde_json::to_vec(&serde_json::Value::Object(body))
        })
        .await;
        if let Ok(Ok(body)) = body
            && (!sharing || (sources.peek().tracking && !apps.peek().failed))
        {
            let _ = timeout(Duration::from_secs(5), stream.write_all(&body)).await;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(all(debug_assertions, unix))]
    #[tokio::test(flavor = "current_thread")]
    async fn local_icon_protocol() -> std::io::Result<()> {
        use tokio::{io::AsyncWriteExt, net::UnixStream};
        for (window, after, hash) in [
            (5000, 7, ""),
            (u64::MAX, 0, "ab"),
            (u64::MAX, 1, "ab"),
            (u64::MAX, 0, "AF"),
            (u64::MAX, 0, "0"),
        ] {
            let (mut client, mut server) = UnixStream::pair()?;
            client.write_u64_le(window).await?;
            client.write_u64_le(after).await?;
            client.write_all(hash.repeat(32).as_bytes()).await?;
            client.shutdown().await?;
            match read_request(&mut server).await {
                Ok(LocalRequest::Window(w, a)) => assert_eq!((w, a), (5000, 7)),
                Ok(LocalRequest::Icon(h)) => {
                    assert_eq!(after, 0);
                    assert_eq!(h, "ab".repeat(32));
                }
                Err(_) => assert!(after == 1 || matches!(hash, "AF" | "0")),
            }
        }
        Ok(())
    }

    #[tokio::test(flavor = "current_thread")]
    async fn forbidden_retains_pairing_and_disables_sharing() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("dashboard.json");
        let saved = serde_json::from_value(serde_json::json!({
            "url":"https://example.invalid", "device":{"name":"mock"},
            "id":"mock-id", "token":"mock-token", "interval":5
        }))?;
        let mut session =
            Some(Session::restore(saved).map_err(|_| std::io::ErrorKind::InvalidData)?);
        let mut status = State {
            enabled: true,
            local_enabled: true,
            ..State::default()
        };
        save_dashboard(&path, &mut status, session.as_ref()).await;
        assert!(load_dashboard(&path).sharing_enabled);
        stop_sharing(&path, &mut status, &mut session, Error::Forbidden).await;
        let config = load_dashboard(&path);
        assert!(!status.enabled && !config.sharing_enabled);
        assert!(config.local_enabled && config.session.is_some());
        assert_eq!(status.error, Some(Error::Forbidden));
        stop_sharing(&path, &mut status, &mut session, Error::Unauthorized).await;
        assert!(load_dashboard(&path).session.is_none());
        assert!(!status.save_failed);
        save_dashboard(dir.path(), &mut status, None).await;
        assert!(status.save_failed);
        assert!(load_dashboard(&path).local_enabled);
        Ok(())
    }
}
