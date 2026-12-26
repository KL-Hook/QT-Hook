use super::{Config, Sampling, shared_usage};
use qt_hook_dashboard::{Error, Saved, Session};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::{sync::Arc, time::Duration};
use tauri::async_runtime::JoinHandle;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::{
    sync::{mpsc, oneshot, watch},
    time::{Instant, sleep_until},
};

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Phase {
    Off,
    Waiting,
    Connected,
    Paused,
    Retry,
}

#[derive(Clone, Serialize)]
pub(crate) struct Status {
    url: String,
    interval: u64,
    enabled: bool,
    busy: bool,
    phase: Phase,
    error: Option<&'static str>,
    save_failed: bool,
}

#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Edit {
    Save {
        enabled: bool,
        interval: u64,
        url: String,
        code: String,
    },
    Unpair,
}

type Request = (Edit, oneshot::Sender<Status>);

pub(crate) struct Remote {
    tx: mpsc::Sender<Request>,
    status: watch::Receiver<Status>,
    worker: JoinHandle<()>,
}

pub(super) fn setup(app: &tauri::App, config: Arc<Config>, mut saved: Map<String, Value>) {
    let session = saved
        .remove("session")
        .and_then(|value| serde_json::from_value::<Saved>(value).ok())
        .and_then(|saved| Session::restore(saved).ok());
    let enabled = session.is_some() && saved.get("sharing_enabled").is_some_and(|v| v == true);
    let status = Status {
        url: session
            .as_ref()
            .map_or_else(String::new, |s| s.url().to_owned()),
        interval: session.as_ref().map_or(5, Session::interval),
        enabled,
        busy: false,
        error: None,
        save_failed: false,
        phase: if enabled { Phase::Waiting } else { Phase::Off },
    };
    let (publish, state) = watch::channel(status.clone());
    let (tx, rx) = mpsc::channel(4);
    let worker = tauri::async_runtime::spawn(run(
        app.handle().clone(),
        config,
        rx,
        publish,
        session,
        status,
    ));
    app.manage(Remote {
        tx,
        status: state,
        worker,
    });
}

pub(super) fn shutdown(app: &AppHandle) {
    app.state::<Remote>().worker.abort();
}

#[tauri::command]
pub(crate) async fn remote_dashboard(
    state: State<'_, Remote>,
    edit: Option<Edit>,
) -> Result<Status, &'static str> {
    let Some(edit) = edit else {
        return Ok(state.status.borrow().clone());
    };
    let (reply, result) = oneshot::channel();
    state.tx.try_send((edit, reply)).map_err(|_| "busy")?;
    result.await.map_err(|_| "dashboard")
}

fn error(error: Error) -> &'static str {
    match error {
        Error::Origin => "origin",
        Error::Input => "input",
        Error::Network => "network",
        Error::Unauthorized => "expired",
        _ => "rejected",
    }
}

fn publish(app: &AppHandle, tx: &watch::Sender<Status>, status: &Status) {
    // 事件只通知刷新；设备令牌和配对码从不进入状态快照。
    tx.send_replace(status.clone());
    let _ = app.emit("dashboard-changed", ());
}

async fn persist(config: &Arc<Config>, status: &mut Status, session: Option<&Session>) {
    let mut fields = Map::new();
    fields.insert("sharing_enabled".into(), status.enabled.into());
    let result = serde_json::to_value(session.map(Session::saved));
    status.save_failed = if let Ok(value) = result {
        fields.insert("session".into(), value);
        !config.write(fields).await
    } else {
        true
    };
}

async fn run(
    app: AppHandle,
    config: Arc<Config>,
    mut rx: mpsc::Receiver<Request>,
    tx: watch::Sender<Status>,
    mut session: Option<Session>,
    mut status: Status,
) {
    let sampling = app.state::<Sampling>();
    let mut monitor = sampling.monitor_config.subscribe();
    let mut usage = sampling.usage_config.subscribe();
    let mut full = true;
    let mut deadline = Instant::now();
    loop {
        let period = monitor.borrow_and_update().period();
        let tracking = usage.borrow_and_update().is_some();
        let command = if let Some(s) = session.as_mut().filter(|_| status.enabled) {
            // 停止共享或修改采样源时，优先放弃在途上报和图标补传。
            tokio::select! {
                biased;
                command = rx.recv() => command,
                () = async { let _ = monitor.wait_for(|next| next.period() != period).await; } => {
                    s.cancel_uploads(); full = true; deadline = Instant::now(); continue;
                }
                () = async { let _ = usage.wait_for(|next| next.is_some() != tracking).await; } => {
                    s.cancel_uploads(); full = true; deadline = Instant::now(); continue;
                }
                result = async {
                    sleep_until(deadline).await;
                    let point = if period.is_some() {
                        let point = sampling.monitor.lock().ok().and_then(|view| view.latest)?;
                        Some(point)
                    } else { None };
                    let data = shared_usage(&sampling).map(|data| (*data).clone());
                    Some(s.report(point, data, full).await)
                } => {
                    let Some(result) = result else {
                        deadline = Instant::now() + Duration::from_millis(250);
                        continue;
                    };
                    full = result.is_err();
                    deadline = Instant::now() + Duration::from_secs(status.interval);
                    status.phase = match result {
                        Ok(()) if period.is_some() => Phase::Connected,
                        Ok(()) => Phase::Paused,
                        Err(e @ (Error::Unauthorized | Error::Forbidden)) => {
                            if e == Error::Unauthorized { session = None; status.url.clear(); status.interval = 5; }
                            status.enabled = false;
                            status.error = Some(error(e));
                            persist(&config, &mut status, session.as_ref()).await;
                            Phase::Off
                        }
                        Err(_) => Phase::Retry,
                    };
                    publish(&app, &tx, &status);
                    continue;
                }
            }
        } else {
            rx.recv().await
        };
        let Some((edit, reply)) = command else {
            break;
        };
        if let Some(s) = &mut session {
            s.cancel_uploads();
        }
        status.busy = true;
        status.error = None;
        publish(&app, &tx, &status);
        let mut changed = false;
        match edit {
            Edit::Save {
                enabled,
                interval,
                url,
                code,
            } => {
                if let Some(s) = &mut session {
                    match s.configure("", interval) {
                        Ok(()) => {
                            status.interval = interval;
                            status.enabled = enabled;
                            changed = true;
                        }
                        Err(e) => status.error = Some(error(e)),
                    }
                } else if enabled {
                    match Session::pair(&url, "", &code, interval).await {
                        Ok(s) => {
                            status.url = s.url().to_owned();
                            status.interval = s.interval();
                            status.enabled = true;
                            session = Some(s);
                            changed = true;
                        }
                        Err(e) => {
                            status.error = Some(if e == Error::Unauthorized {
                                "rejected"
                            } else {
                                error(e)
                            })
                        }
                    }
                }
            }
            Edit::Unpair => {
                if let Some(s) = &session {
                    status.enabled = false;
                    changed = true;
                    match s.unpair().await {
                        Ok(()) => {
                            session = None;
                            status.url.clear();
                            status.interval = 5;
                        }
                        Err(e) => status.error = Some(error(e)),
                    }
                }
            }
        }
        if changed || status.save_failed {
            persist(&config, &mut status, session.as_ref()).await;
        }
        status.busy = false;
        status.phase = if status.enabled {
            Phase::Waiting
        } else {
            Phase::Off
        };
        full = true;
        deadline = Instant::now();
        publish(&app, &tx, &status);
        let _ = reply.send(status.clone());
    }
}
