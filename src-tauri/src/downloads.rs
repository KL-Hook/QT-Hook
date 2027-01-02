mod cover_cache;
mod download_retry;
mod download_store;
mod download_tasks;
mod link;
#[cfg(test)]
mod tests;
use download_tasks::{ProbeTrigger, Task};
use qt_hook_download::{
    Error, Queue, State,
    auth::{self, CookieIssue, Destination},
    history::{History, HistoryError},
    media::{Entry, Format, Media},
    playlist, video,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::{Emitter, Manager};
use tokio::sync::Semaphore;

// 原 use_downloads 的生命周期属于整个应用，不随 Leptos 路由销毁。
type Service = Arc<Mutex<Downloads>>;
pub(crate) struct Downloads {
    root: PathBuf,
    history: History,
    queue: Queue,
    paused: bool,
    tasks: Arc<Mutex<Vec<Task>>>,
    slots: Arc<Semaphore>,
    destination: Destination,
    protected: bool,
    write_failed: bool,
    saved: Vec<download_store::SavedTask>,
    revision: u64,
    view: Value,
    /// 最近一次认证/设置保存失败的具体原因码，供前端区分格式错误与存储失败。
    auth_error: Option<&'static str>,
}
#[derive(Deserialize)]
pub(crate) struct Item {
    url: String,
    title: String,
    duration: Option<f64>,
}
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub(crate) enum Action {
    Read,
    Add {
        items: Vec<Item>,
        format: Format,
        height: Option<u16>,
    },
    Options {
        folder: String,
        rate: u32,
        settings: auth::DownloadAuthSettings,
        pasted_cookie: Option<String>,
    },
    Pause {
        paused: bool,
    },
    ClearHistory,
    ReadOptions,
    PickFolder {
        folder: String,
    },
    Logs {
        id: u64,
    },
    Tasks {
        ids: Vec<u64>,
        operation: Operation,
    },
    Quality {
        id: u64,
        value: String,
    },
    Open {
        id: Option<u64>,
    },
}
#[derive(Deserialize, Clone, Copy)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Operation {
    Pause,
    Resume,
    Cancel,
    Remove,
    Retry,
    Probe,
}
impl Downloads {
    fn new(root: PathBuf) -> Self {
        let history = History::start(root.join("downloads.json"));
        let path = root.join("download-auth.json");
        let destination = auth::destination(&path)
            .ok()
            .flatten()
            .unwrap_or_else(|| Destination {
                folder: dirs::download_dir()
                    .or_else(|| dirs::home_dir().map(|p| p.join("Downloads")))
                    .unwrap_or_default()
                    .display()
                    .to_string(),
                rate: 0,
                prevent_sleep: false,
                notify_download: false,
            });
        let queue = Queue::start(history.clone(), root.join("tools"), path);
        queue.pause(true);
        let restored = download_store::restore(&root.join("download-tasks.json"), &queue);
        let protected = restored.is_err();
        let tasks = restored.unwrap_or_default();
        Self {
            root,
            history,
            queue,
            paused: true,
            saved: download_store::snapshot(&tasks),
            tasks: Arc::new(Mutex::new(tasks)),
            slots: Arc::new(Semaphore::new(3)),
            destination,
            protected,
            write_failed: false,
            revision: 0,
            view: Value::Null,
            auth_error: None,
        }
    }
    fn pause(&mut self, paused: bool) {
        self.queue.pause(paused);
        self.paused = paused;
    }
    fn apply(&mut self, request: Action) -> Result<(), Error> {
        let path = self.root.join("download-auth.json");
        self.auth_error = None;
        let mut probes: Vec<(u64, bool, ProbeTrigger)> = vec![];
        match request {
            Action::Read
            | Action::ReadOptions
            | Action::PickFolder { .. }
            | Action::Logs { .. } => (),
            Action::Open { .. } => return Err(Error::Folder),
            Action::ClearHistory => self.history.clear(),
            Action::Pause { paused } => self.pause(paused),
            Action::Options {
                folder,
                rate,
                settings,
                pasted_cookie,
            } => {
                let folder = folder.trim().to_owned();
                if !std::path::Path::new(&folder).is_absolute() {
                    return Err(Error::Folder);
                }
                let destination = Destination {
                    folder,
                    rate,
                    ..self.destination.clone()
                };
                let previous = auth::load(&path).map_err(|_| Error::Auth)?;
                let saved = auth::save_options_with_pasted_cookie(
                    &path,
                    &previous,
                    settings,
                    destination.clone(),
                    pasted_cookie.as_deref(),
                )
                .map_err(|reason| {
                    self.auth_error = Some(reason);
                    Error::Auth
                })?;
                self.destination = destination;
                if saved != previous {
                    download_tasks::invalidate_previews();
                    let refresh_browser_cookies = saved.mode == auth::CookieMode::Browser;
                    probes.extend(
                        self.tasks
                            .lock()
                            .map_err(|_| Error::Queue)?
                            .iter()
                            .filter(|t| !matches!(t.job.state(), State::Done | State::Cancelled))
                            .map(|t| (t.id, refresh_browser_cookies, ProbeTrigger::AuthChanged)),
                    );
                }
            }
            Action::Add {
                items,
                format,
                height,
            } => {
                let media = Media {
                    format,
                    height: height.filter(|_| !format.is_audio()),
                    ..Default::default()
                };
                if items.is_empty() {
                    return Err(Error::Link);
                }
                if !std::path::Path::new(&self.destination.folder).is_absolute() {
                    return Err(Error::Folder);
                }
                let entries = items
                    .into_iter()
                    .map(|item| Entry {
                        url: link::complete_video_link(item.url.trim().into()),
                        title: item.title,
                        thumbnail: None,
                        duration: item.duration,
                    })
                    .collect::<Vec<_>>();
                for entry in &entries {
                    qt_hook_download::parse_link(&entry.url)?;
                }
                let mut tasks = self.tasks.lock().map_err(|_| Error::Queue)?;
                for entry in entries {
                    let job = self.queue.add(
                        &entry,
                        self.destination.folder.clone().into(),
                        self.destination.rate,
                        media.clone(),
                    )?;
                    let task = Task::new(job, entry.url, &media);
                    probes.push((task.id, false, ProbeTrigger::Added));
                    tasks.push(task);
                }
            }
            Action::Quality { id, value } => {
                let mut tasks = self.tasks.lock().map_err(|_| Error::Queue)?;
                let task = tasks
                    .iter_mut()
                    .find(|t| t.id == id && t.can_change_resolution())
                    .ok_or(Error::Queue)?;
                task.set_resolution(&value);
            }
            Action::Tasks { ids, operation } => {
                let mut tasks = self.tasks.lock().map_err(|_| Error::Queue)?;
                for id in ids {
                    let Some(task) = tasks.iter_mut().find(|t| t.id == id) else {
                        continue;
                    };
                    let state = task.job.state();
                    match operation {
                        Operation::Pause | Operation::Resume if state.is_active() => {
                            task.job.pause(matches!(operation, Operation::Pause))
                        }
                        Operation::Cancel | Operation::Remove => {
                            task.cancel_probe();
                            if state.is_active() {
                                task.job.cancel()
                            }
                            if matches!(operation, Operation::Remove) {
                                tasks.retain(|t| t.id != id)
                            }
                        }
                        Operation::Retry => {
                            if download_retry::retry(
                                &mut tasks,
                                id,
                                &self.queue,
                                &self.destination.rate.to_string(),
                            )?
                            .is_some()
                            {
                                probes.push((id, true, ProbeTrigger::DownloadRetry))
                            }
                        }
                        Operation::Probe if !matches!(state, State::Done | State::Cancelled) => {
                            probes.push((id, true, ProbeTrigger::ManualProbe))
                        }
                        _ => (),
                    }
                }
            }
        }
        if probes.iter().any(|(_, force, _)| *force) {
            download_tasks::invalidate_previews();
        }
        if !probes.is_empty() {
            let auth = auth::load(&path).unwrap_or_default();
            for (id, force_cookie_refresh, trigger) in probes {
                download_tasks::spawn_preview(
                    &self.tasks,
                    id,
                    self.root.join("tools"),
                    auth.clone(),
                    self.slots.clone(),
                    force_cookie_refresh,
                    trigger,
                );
            }
        }
        Ok(())
    }
    // 在串行后台线程合并进度变化，写盘前释放任务列表锁；损坏的快照整个会话只读。
    fn sync(&mut self) -> bool {
        let (saved, rows, idle) = {
            let tasks = self.tasks.lock().unwrap_or_else(|e| e.into_inner());
            (
                download_store::snapshot(&tasks),
                tasks.iter().map(row).collect::<Vec<_>>(),
                !tasks
                    .iter()
                    .any(|t| matches!(t.job.state(), State::Waiting | State::Running(_))),
            )
        };
        if idle && !self.paused {
            self.pause(true)
        }
        if !self.protected && (saved != self.saved || self.write_failed) {
            self.write_failed =
                download_store::save(&self.root.join("download-tasks.json"), &saved).is_err();
            if !self.write_failed {
                self.saved = saved
            }
        }
        let history = self.history.snapshot();
        let failed = matches!(history, Err(HistoryError::Read | HistoryError::Write));
        let view = json!({"paused":self.paused,"tasks":rows,"history":history.unwrap_or_default(),"history_error":failed,"protected":self.protected,"write_error":self.write_failed,"folder":self.destination.folder,"rate":self.destination.rate});
        if self.view == view {
            return false;
        }
        self.view = view;
        self.revision += 1;
        true
    }
}
fn row(t: &Task) -> Value {
    let data = t.job.data();
    let (status, speed, error) = match t.job.state() {
        State::Waiting => ("waiting", None, None),
        State::Paused => ("paused", None, None),
        State::Running(_) if t.job.is_stopping() => ("stopping", None, None),
        State::Running(p) => ("running", p.and_then(|p| p.speed), None),
        State::Done => ("done", None, None),
        State::Cancelled => ("cancelled", None, None),
        State::Failed(e) => ("failed", None, Some(e)),
    };
    let choice = t
        .selected_format_id
        .as_ref()
        .map(|id| format!("id:{id}"))
        .or_else(|| t.selected_height.map(|h| format!("{h}p")))
        .unwrap_or_else(|| "auto".into());
    let cookie_issue = match t.cookie_issue {
        Some(CookieIssue::Decrypt) => Some("Decrypt"),
        Some(CookieIssue::Locked) => Some("Locked"),
        Some(CookieIssue::MissingProfile) => Some("MissingProfile"),
        Some(CookieIssue::Failed) => Some("Failed"),
        Some(CookieIssue::NotLoggedIn) => Some("NotLoggedIn"),
        Some(CookieIssue::PreviewOnly) => Some("PreviewOnly"),
        Some(CookieIssue::Restricted) => Some("Restricted"),
        Some(CookieIssue::LoginUnknown) => Some("LoginUnknown"),
        None => None,
    };
    let max_height = t.heights.iter().copied().max();
    json!({"id":t.id,"title":data.title,"format":t.format.label(),"quality":t.quality,"resolution":t.job.actual_resolution(),"duration":data.duration,"directory":t.job.directory,"created":t.created_at,"status":status,"speed":speed,"error":error,"percent":t.job.last_percent(),"preview":format!("{:?}",t.preview),"fallback":t.selection_fallback,"choice":choice,"automatic":t.automatic_format(),"formats":t.visible_formats(),"heights":t.heights,"max_height":max_height,"cookie_issue":cookie_issue,"editable":t.can_change_resolution(),"thumbnail":data.thumbnail.is_some(),"log_count":t.job.logs().len(),"diagnostic_revision":t.diagnostic_revision})
}

pub fn setup(app: &tauri::App, root: PathBuf) {
    let service = Arc::new(Mutex::new(tauri::async_runtime::block_on(async {
        Downloads::new(root)
    })));
    app.manage(service.clone());
    let handle = app.handle().clone();
    tauri::async_runtime::spawn(async move {
        loop {
            tokio::time::sleep(Duration::from_millis(500)).await;
            let state = service.clone();
            if let Ok(Some(rev)) = tokio::task::spawn_blocking(move || {
                let mut d = state.lock().ok()?;
                d.sync().then_some(d.revision)
            })
            .await
            {
                let _ = handle.emit("downloads-changed", rev);
            }
        }
    });
    app.manage(ExitPending::default());
}

#[derive(Default)]
struct ExitPending(std::sync::atomic::AtomicBool);

pub(crate) fn request_exit(app: &tauri::AppHandle) {
    if app
        .state::<ExitPending>()
        .0
        .swap(true, std::sync::atomic::Ordering::Relaxed)
    {
        return;
    }
    let state = app.state::<Service>().inner().clone();
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        // 真正退出时才暂停下载；隐藏窗口不影响队列。
        let _ = tokio::time::timeout(Duration::from_secs(15), async {
            loop {
                let state = state.clone();
                let stopped = tokio::task::spawn_blocking(move || {
                    let Ok(mut d) = state.lock() else { return true };
                    d.pause(true);
                    let running = d.tasks.lock().is_ok_and(|tasks| {
                        tasks
                            .iter()
                            .any(|t| matches!(t.job.state(), State::Running(_)))
                    });
                    if !running {
                        d.sync();
                    }
                    !running
                })
                .await
                .unwrap_or(true);
                if stopped {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(50)).await;
            }
        })
        .await;
        app.exit(0);
    });
}
#[tauri::command]
pub(crate) async fn download_action(
    app: tauri::AppHandle,
    state: tauri::State<'_, Service>,
    request: Action,
) -> Result<Value, String> {
    use tauri_plugin_opener::OpenerExt;
    if let Action::PickFolder { folder } = request {
        let mut picker = rfd::AsyncFileDialog::new();
        if PathBuf::from(&folder).is_dir() {
            picker = picker.set_directory(folder);
        }
        return Ok(json!(
            picker
                .pick_folder()
                .await
                .and_then(|dir| { dir.path().to_str().map(str::to_owned) })
        ));
    }
    let service = state.inner().clone();
    tokio::task::spawn_blocking(move || {
        let mut d = service.lock().map_err(|_| Error::Queue)?;
        if let Action::Logs { id } = request {
            let tasks = d.tasks.lock().map_err(|_| Error::Queue)?;
            let t = tasks.iter().find(|t| t.id == id).ok_or(Error::Queue)?;
            let lines = t.job.logs();
            let total = lines.len();
            // 只输出结构化阶段，不传出原生输出里的链接、路径、请求或凭据。
            let events = lines
                .iter()
                .skip(total.saturating_sub(120))
                .filter_map(|line| {
                    if line.starts_with("[Merger]") || line.starts_with("[ffmpeg]") {
                        Some("merge")
                    } else if line.starts_with("[ExtractAudio]") {
                        Some("audio")
                    } else if line.starts_with("[download]") {
                        Some("transfer")
                    } else if line.starts_with("ERROR:") {
                        Some("error")
                    } else if line.starts_with("WARNING:") {
                        Some("warning")
                    } else if line.starts_with("[info]") {
                        Some("info")
                    } else {
                        None
                    }
                })
                .map(|kind| json!({"kind": kind}))
                .collect::<Vec<_>>();
            return Ok(json!({"total": total, "limit": 120, "events": events, "diagnostics": t.diagnostics, "diagnostics_limit": download_tasks::DIAGNOSTICS_LIMIT}));
        }
        if matches!(request, Action::ReadOptions) {
            let settings =
                auth::load(&d.root.join("download-auth.json")).map_err(|_| Error::Auth)?;
            let browsers = auth::detect_browsers()
                .into_iter()
                .map(|b| json!({"id":b.browser,"label":b.browser.label(),"profiles":b.profiles}))
                .collect::<Vec<_>>();
            return Ok(json!({"settings":settings,"browsers":browsers}));
        }
        if let Action::Open { id } = request {
            let folder = if let Some(id) = id {
                d.tasks
                    .lock()
                    .map_err(|_| Error::Queue)?
                    .iter()
                    .find(|t| t.id == id)
                    .ok_or(Error::Folder)?
                    .job
                    .directory
                    .clone()
            } else {
                let folder = PathBuf::from(&d.destination.folder);
                if !folder.is_absolute() {
                    return Err(Error::Folder);
                }
                std::fs::create_dir_all(&folder).map_err(|_| Error::Folder)?;
                folder
            };
            if !folder.is_dir() {
                return Err(Error::Folder);
            }
            app.opener()
                .open_path(folder.to_string_lossy(), None::<&str>)
                .map_err(|_| Error::Folder)?;
        } else {
            d.apply(request)?;
        }
        if d.sync() {
            let _ = app.emit("downloads-changed", d.revision);
        }
        Ok(json!({"revision":d.revision,"data":d.view}))
    })
    .await
    .map_err(|_| "Queue".to_owned())?
    .map_err(|error| match error {
        Error::Auth => state
            .inner()
            .lock()
            .ok()
            .and_then(|d| d.auth_error)
            .unwrap_or("Auth")
            .to_owned(),
        other => format!("{other:?}"),
    })
}
#[tauri::command]
pub(crate) async fn download_playlist(
    state: tauri::State<'_, Service>,
    url: String,
    start: usize,
) -> Result<Value, Error> {
    let url = link::complete_video_link(url);
    qt_hook_download::parse_link(&url)?;
    let single = || json!({"single":true,"entries":[{"url":url,"title":""}]});
    if !playlist::is_list_candidate(&url) {
        return Ok(single());
    }
    let root = state.lock().map_err(|_| Error::Queue)?.root.clone();
    let auth = auth::load(&root.join("download-auth.json")).unwrap_or_default();
    let limit = if start == 1 {
        playlist::FIRST_PAGE
    } else {
        playlist::NEXT_PAGE
    };
    let required = playlist::requires_playlist(&url) || start > 1;
    match playlist::preview(url.clone(), start, limit, root.join("tools"), auth).await {
        Ok(p) => {
            let entries=p.entries.iter().map(|entry|json!({"index":entry.index,"id":entry.id,"title":entry.title,"url":entry.url,"duration":entry.duration,"identity":entry.identity()})).collect::<Vec<_>>();
            Ok(
                json!({"single":!required&&entries.len()==1&&!p.truncated,"title":p.title,"entries":entries,"next":p.next_start.filter(|&cursor|cursor>start),"focus":p.focus_id,"first":playlist::is_youtube_video_list(&url),"season":url.contains("/bangumi/play/ss")}),
            )
        }
        Err(_) if !required => Ok(single()),
        Err(e) if e.code == "playlist_empty_anonymous" => Err(Error::Auth),
        Err(_) => Err(Error::Link),
    }
}
#[tauri::command]
pub(crate) async fn download_cover(
    state: tauri::State<'_, Service>,
    id: u64,
) -> Result<Option<String>, Error> {
    let (url, thumb) = {
        let d = state.lock().map_err(|_| Error::Queue)?;
        let tasks = d.tasks.lock().map_err(|_| Error::Queue)?;
        let t = tasks.iter().find(|t| t.id == id).ok_or(Error::Queue)?;
        (t.url.clone(), t.job.data().thumbnail)
    };
    let resized = thumb.as_deref().and_then(video::bilibili_task_thumbnail);
    Ok(cover_cache::load_cover(&url, thumb.as_deref(), resized.as_deref()).await)
}
