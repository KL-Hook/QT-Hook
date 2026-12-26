use super::{MonitorView, Sampling};
use std::{
    io,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tauri::{AppHandle, Manager, State};
use tokio::{sync::Mutex, task::JoinHandle};

#[path = "remote_dashboard.rs"]
pub(crate) mod remote;

pub(crate) struct Local {
    config: Arc<Config>,
    task: Mutex<Option<JoinHandle<()>>>,
}

struct Config {
    path: PathBuf,
    writes: Mutex<()>,
}

fn load(path: &Path) -> io::Result<serde_json::Map<String, serde_json::Value>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(e),
    }
}

fn update(
    path: &Path,
    fields: impl IntoIterator<Item = (String, serde_json::Value)>,
) -> io::Result<()> {
    // 本地与远程使用同一文件；各自只替换自己负责的字段。
    let mut data = load(path)?;
    data.extend(fields);
    let mut file =
        tempfile::NamedTempFile::new_in(path.parent().ok_or(io::ErrorKind::InvalidInput)?)?;
    serde_json::to_writer_pretty(&mut file, &data)?;
    file.as_file().sync_all()?;
    file.persist(path)?;
    Ok(())
}

impl Config {
    async fn write(self: &Arc<Self>, fields: serde_json::Map<String, serde_json::Value>) -> bool {
        let config = self.clone();
        tokio::task::spawn_blocking(move || {
            let _write = config.writes.blocking_lock();
            update(&config.path, fields).is_ok()
        })
        .await
        .unwrap_or(false)
    }
}

fn start(app: AppHandle) -> io::Result<JoinHandle<()>> {
    #[cfg(unix)]
    let (listener, socket) = bind_local(
        &dirs::home_dir()
            .ok_or(io::ErrorKind::NotFound)?
            .join(".qt-hook-dev"),
    )?;
    #[cfg(windows)]
    let listener = windows_pipe::bind()?;
    Ok(tokio::spawn(async move {
        #[cfg(unix)]
        let _socket = socket;
        serve_local(listener, app).await;
    }))
}

pub(crate) fn setup(app: &tauri::App, path: PathBuf) {
    // 服务随 Tauri 应用启动，不依赖设置页或监控页是否挂载。
    let saved = load(&path).ok();
    let task = if saved
        .as_ref()
        .is_some_and(|data| data.get("local_enabled").and_then(|v| v.as_bool()) == Some(true))
    {
        tauri::async_runtime::block_on(async { start(app.handle().clone()).ok() })
    } else {
        None
    };
    let config = Arc::new(Config {
        path,
        writes: Mutex::new(()),
    });
    app.manage(Local {
        config: config.clone(),
        task: Mutex::new(task),
    });
    remote::setup(app, config, saved.unwrap_or_default());
}

#[tauri::command]
pub(crate) async fn local_dashboard(
    app: AppHandle,
    state: State<'_, Local>,
    enabled: Option<bool>,
) -> Result<bool, &'static str> {
    let mut task = state.task.lock().await;
    let Some(on) = enabled else {
        return Ok(task.is_some());
    };
    let new_task = if on && task.is_none() {
        Some(start(app).map_err(|_| "bind")?)
    } else {
        None
    };
    let saved = state
        .config
        .write(serde_json::Map::from_iter([(
            "local_enabled".into(),
            on.into(),
        )]))
        .await;
    if !saved {
        stop(new_task).await;
        return Err("save");
    }
    if let Some(handle) = new_task {
        *task = Some(handle);
    } else if !on {
        stop(task.take()).await;
    }
    Ok(on)
}

async fn stop(task: Option<JoinHandle<()>>) {
    if let Some(handle) = task {
        handle.abort();
        let _ = handle.await;
    }
}

pub(crate) fn shutdown(app: &AppHandle) {
    remote::shutdown(app);
    let local = app.state::<Local>();
    tauri::async_runtime::block_on(async {
        stop(local.task.lock().await.take()).await;
    });
}

fn shared_usage(state: &Sampling) -> Option<Arc<qt_hook_usage::Usage>> {
    state.usage_config.borrow().as_ref()?;
    let view = state.usage.lock().ok()?;
    if view.failed {
        return None;
    }
    view.data.clone()
}

impl MonitorView {
    #[cfg(any(unix, windows))]
    pub(super) fn samples(
        &self,
        window_ms: u64,
        after: u64,
        sequenced: bool,
    ) -> (bool, Option<String>, Vec<serde_json::Value>) {
        const HISTORY_WINDOW_MS: u64 = 30 * 60 * 1000;
        let window = window_ms.min(HISTORY_WINDOW_MS);
        let sample = |time, metrics| qt_hook_dashboard::payload::sample(&metrics, time);
        // 旧客户端从零游标请求全量；此时额外公布序号游标供新版协商。
        if !sequenced && after != 0 {
            let cutoff = chrono::Utc::now()
                .timestamp_millis()
                .saturating_sub(window as i64);
            let entries: Vec<_> = self.history.samples_since(cutoff).collect();
            let reset = !entries.iter().any(|(time, _)| *time == after as i64);
            let samples = entries
                .into_iter()
                .filter(|(time, _)| reset || *time > after as i64)
                .map(|(time, metrics)| sample(time, metrics))
                .collect();
            return (reset, None, samples);
        }
        let entries = self
            .history
            .window(std::time::Instant::now(), Duration::from_millis(window));
        // 每个进程使用不同的序号起点，防止重启前的游标命中新历史。
        let base = *self.cursor_base.get_or_init(|| {
            use ring::rand::{SecureRandom, SystemRandom};
            let mut bytes = [0; 8];
            SystemRandom::new()
                .fill(&mut bytes)
                .ok()
                .map(|()| u64::from_le_bytes(bytes) >> 1)
        });
        let Some(base) = base else {
            return (
                true,
                None,
                entries
                    .map(|(_, time, metrics)| sample(time, metrics))
                    .collect(),
            );
        };
        let reset = !entries
            .clone()
            .any(|(sequence, _, _)| base + sequence == after);
        let mut cursor = if reset { 0 } else { after };
        let samples = entries
            .filter_map(|(sequence, time, metrics)| {
                let next = base + sequence;
                if next <= cursor {
                    return None;
                }
                cursor = next;
                Some(sample(time, metrics))
            })
            .collect();
        (reset, Some(cursor.to_string()), samples)
    }
}

#[cfg(unix)]
struct LocalSocket(std::path::PathBuf, std::fs::Metadata);

#[cfg(unix)]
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

#[cfg(unix)]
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

#[cfg(windows)]
#[path = "windows_pipe.rs"]
mod windows_pipe;

#[cfg(any(unix, windows))]
enum LocalRequest {
    Window(u64, u64),
    Icon(String),
}

#[cfg(any(unix, windows))]
async fn read_request(
    stream: &mut (impl tokio::io::AsyncRead + Unpin),
) -> std::io::Result<LocalRequest> {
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

#[cfg(any(unix, windows))]
async fn serve_local(
    #[cfg(unix)] listener: tokio::net::UnixListener,
    #[cfg(windows)] mut listener: windows_pipe::Listener,
    app: AppHandle,
) {
    use tokio::time::timeout;
    loop {
        #[cfg(unix)]
        let connection = listener.accept().await.map(|(stream, _)| stream);
        #[cfg(windows)]
        let connection = windows_pipe::accept(&mut listener).await;
        let Ok(mut stream) = connection else {
            tokio::time::sleep(Duration::from_millis(200)).await;
            continue;
        };
        let Ok(Ok(request)) = timeout(Duration::from_secs(1), read_request(&mut stream)).await
        else {
            continue;
        };
        let state = app.state::<Sampling>();
        let period = state.monitor_config.borrow().period();
        let running = period.is_some();
        let interval = period.map_or(0, |period| period.as_millis() as u64);
        let usage = shared_usage(&state);
        let sharing = usage.is_some();
        let (window, after) = match request {
            LocalRequest::Window(window, after) => (window, after),
            LocalRequest::Icon(hash) => {
                let Some(usage) = usage else { continue };
                if let Ok(Some(bytes)) = tokio::task::spawn_blocking(move || {
                    qt_hook_dashboard::payload::icon(&usage, &hash)
                })
                .await
                    && shared_usage(&state).is_some()
                {
                    let _ =
                        timeout(Duration::from_secs(5), write_response(&mut stream, &bytes)).await;
                }
                continue;
            }
        };
        let sequenced = window & (1 << 63) != 0;
        let Ok((reset, cursor, samples)) = state
            .monitor
            .lock()
            .map(|feed| feed.samples(window & !(1 << 63), after, sequenced))
        else {
            continue;
        };
        let body = tokio::task::spawn_blocking(move || {
            let mut body = serde_json::Map::new();
            if reset {
                body.insert("device".into(), qt_hook_dashboard::payload::device(""));
            }
            body.insert("running".into(), serde_json::json!(running));
            body.insert("reset".into(), serde_json::json!(reset));
            body.insert("intervalMs".into(), serde_json::json!(interval));
            if let Some(cursor) = cursor {
                body.insert("cursor".into(), serde_json::Value::String(cursor));
            }
            body.insert("samples".into(), serde_json::Value::Array(samples));
            if let Some(data) = usage {
                body.insert("apps".into(), qt_hook_dashboard::payload::apps(&data));
            }
            serde_json::to_vec(&serde_json::Value::Object(body))
        })
        .await;
        if let Ok(Ok(body)) = body
            && (!sharing || shared_usage(&state).is_some())
        {
            let _ = timeout(Duration::from_secs(5), write_response(&mut stream, &body)).await;
        }
    }
}

#[cfg(any(unix, windows))]
async fn write_response(
    stream: &mut (impl tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin),
    body: &[u8],
) -> std::io::Result<()> {
    use tokio::io::AsyncWriteExt;
    #[cfg(windows)]
    stream.write_u32_le(body.len() as u32).await?;
    stream.write_all(body).await?;
    #[cfg(windows)]
    {
        // 客户端读完完整帧后关闭，避免提前释放管道丢失缓冲数据。
        use tokio::io::AsyncReadExt;
        let _ = stream.read_u8().await;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preserve_dashboard_settings() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("dashboard.json");
        std::fs::write(
            &path,
            br#"{"sharing_enabled":true,"session":{"interval":5}}"#,
        )?;
        update(&path, [("local_enabled".into(), true.into())])?;
        let data = load(&path)?;
        assert_eq!(data["session"]["interval"], 5);
        assert_eq!(data["sharing_enabled"], true);
        assert_eq!(data["local_enabled"], true);
        std::fs::write(&path, b"{")?;
        assert!(update(&path, [("local_enabled".into(), false.into())]).is_err());
        assert_eq!(std::fs::read(&path)?, b"{");
        Ok(())
    }

    #[cfg(any(unix, windows))]
    #[tokio::test(flavor = "current_thread")]
    async fn local_icon_protocol() -> std::io::Result<()> {
        use tokio::io::AsyncWriteExt;
        for (window, after, hash) in [
            (5000, 7, ""),
            (u64::MAX, 0, "ab"),
            (u64::MAX, 1, "ab"),
            (u64::MAX, 0, "AF"),
            (u64::MAX, 0, "0"),
        ] {
            let (mut client, mut server) = tokio::io::duplex(128);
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
}
