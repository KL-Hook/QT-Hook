use qt_hook_core::Settings;
use qt_hook_monitor::{History, Metrics, Sampler};
use qt_hook_usage::{Action, Usage};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
    time::Duration,
};
use tauri::{App, AppHandle, Emitter, Manager, State};
use tokio::sync::{mpsc, oneshot, watch};

#[derive(serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub(crate) enum Edit {
    Tracking {
        options: Option<(bool, u8)>,
        before: BTreeSet<String>,
        after: BTreeSet<String>,
    },
    ClearHistory,
    Reload,
}
type Reply = oneshot::Sender<Result<Option<Settings>, &'static str>>;
type Request = (Edit, Reply);

#[tauri::command]
pub(crate) async fn edit_usage(
    state: State<'_, Sampling>,
    edit: Edit,
) -> Result<Option<Settings>, &'static str> {
    if !qt_hook_usage::SUPPORTED {
        return Err("unsupported");
    }
    let (tx, rx) = oneshot::channel();
    state.edits.try_send((edit, tx)).map_err(|_| "busy")?;
    rx.await.map_err(|_| "usage")?
}

#[derive(Clone, Copy)]
struct MonitorConfig {
    enabled: bool,
    background: bool,
    seconds: u8,
    visible: bool,
    hidden_to_tray: bool,
}

impl MonitorConfig {
    fn from_settings(settings: Settings, visible: bool) -> Self {
        Self {
            enabled: settings.monitor_enabled,
            background: settings.monitor_background,
            seconds: settings.monitor_seconds,
            visible,
            hidden_to_tray: false,
        }
    }

    fn period(self) -> Option<Duration> {
        (self.enabled && (self.background || (self.visible && !self.hidden_to_tray)))
            .then(|| Duration::from_secs(self.seconds.into()))
    }
}

pub(crate) mod dashboard;

#[derive(Default)]
struct MonitorView {
    cursor_base: std::sync::OnceLock<Option<u64>>,
    revision: u64,
    active: bool,
    waiting: bool,
    failed: bool,
    latest: Option<(i64, Metrics)>,
    history: History,
}

#[derive(Default)]
struct UsageView {
    revision: u64,
    active: bool,
    failed: bool,
    loaded: bool,
    data: Option<Arc<Usage>>,
}

pub(crate) struct Sampling {
    edits: mpsc::Sender<Request>,
    monitor_config: watch::Sender<MonitorConfig>,
    usage_config: watch::Sender<Option<u8>>,
    monitor: Arc<Mutex<MonitorView>>,
    usage: Arc<Mutex<UsageView>>,
}

pub(crate) fn setup(app: &App, settings: Settings, config: PathBuf, history: PathBuf) {
    let (monitor_config, monitor_rx) =
        watch::channel(MonitorConfig::from_settings(settings, false));
    let (usage_config, usage_rx) = watch::channel(usage_interval(settings));
    let monitor = Arc::new(Mutex::new(MonitorView::default()));
    let usage = Arc::new(Mutex::new(UsageView::default()));
    // 原版外壳持有的采样服务改由 Tauri setup 启动一次，页面只报告是否可见。
    let (edits, requests) = mpsc::channel(8);
    if app.manage(Sampling {
        edits,
        monitor_config,
        usage_config,
        monitor: monitor.clone(),
        usage: usage.clone(),
    }) {
        let handle = app.handle().clone();
        tauri::async_runtime::spawn(monitor_loop(
            move || {
                let _ = handle.emit("monitor-changed", ());
            },
            monitor,
            monitor_rx,
        ));
        tauri::async_runtime::spawn(usage_loop(
            app.handle().clone(),
            usage,
            usage_rx,
            requests,
            config,
            history,
        ));
    }
}

impl Sampling {
    #[cfg(desktop)]
    pub(crate) fn set_tray_hidden(&self, hidden: bool) {
        self.monitor_config.send_if_modified(|config| {
            let changed = config.hidden_to_tray != hidden;
            config.hidden_to_tray = hidden;
            changed
        });
    }

    pub(crate) fn configure(&self, settings: Settings) {
        self.monitor_config.send_modify(|config| {
            let hidden = config.hidden_to_tray;
            *config = MonitorConfig::from_settings(settings, config.visible);
            config.hidden_to_tray = hidden;
        });
        self.usage_config.send_if_modified(|interval| {
            let next = usage_interval(settings);
            if *interval == next {
                return false;
            }
            *interval = next;
            true
        });
    }
}

fn usage_interval(settings: Settings) -> Option<u8> {
    (qt_hook_usage::SUPPORTED && settings.usage_enabled).then_some(settings.usage_minutes)
}

#[tauri::command]
pub(crate) fn monitor_visibility(state: State<'_, Sampling>, visible: bool) {
    state
        .monitor_config
        .send_modify(|config| config.visible = visible);
}

fn metrics_json(metrics: Metrics) -> Value {
    json!({"cpu": metrics.cpu, "memory": metrics.memory, "disk": metrics.disk,
           "io": metrics.io, "network": metrics.network})
}

#[tauri::command]
pub(crate) fn monitor_snapshot(
    state: State<'_, Sampling>,
    minutes: u8,
) -> Result<Value, &'static str> {
    if ![1, 5, 15, 30].contains(&minutes) {
        return Err("range");
    }
    let view = state.monitor.lock().map_err(|_| "monitor")?;
    let span = Duration::from_secs(u64::from(minutes) * 60);
    let history = view
        .history
        .recent(span)
        .map(|(age, point)| json!({"age_ms": age.as_millis(), "metrics": point.map(metrics_json)}))
        .collect::<Vec<_>>();
    Ok(
        json!({"revision": view.revision, "active": view.active, "waiting": view.waiting,
        "failed": view.failed, "latest_ms": view.history.latest_ms(), "latest": view.latest.map(|(time, metrics)| json!({"time": time, "metrics": metrics_json(metrics)})),
        "history": history}),
    )
}

#[tauri::command]
pub(crate) fn usage_sampling_status(state: State<'_, Sampling>) -> Result<Value, &'static str> {
    let view = state.usage.lock().map_err(|_| "usage")?;
    Ok(
        json!({"revision": view.revision, "supported": qt_hook_usage::SUPPORTED,
        "loaded": view.loaded, "active": view.active, "failed": view.failed,
        "running": view.data.as_ref().map_or(0, |data| data.running.len())}),
    )
}

#[tauri::command]
pub(crate) fn usage_report(state: State<'_, Sampling>, days: u8) -> Result<Value, &'static str> {
    if ![1, 7, 30].contains(&days) {
        return Err("range");
    }
    let (data, failed) = {
        let view = state.usage.lock().map_err(|_| "usage")?;
        (view.data.clone(), view.failed)
    };
    // 复用旧版的本地日界、排除规则和排序；不在 IPC 里读写历史文件。
    let report = data.map(|data| {
        let report = data.report(chrono::Local::now().date_naive(), days);
        let apps: Vec<_> = report.apps.into_iter().map(|app| {
            json!({"id":app.id,"name":app.name,"seconds":app.seconds,"active":app.active})
        }).collect();
        json!({"apps":apps,"daily":report.daily,"excluded":data.store.excluded})
    });
    Ok(json!({"supported":qt_hook_usage::SUPPORTED,"failed":failed,"report":report}))
}

#[tauri::command]
pub(crate) async fn usage_icon(
    state: State<'_, Sampling>,
    id: String,
) -> Result<Option<String>, &'static str> {
    let known = {
        let view = state.usage.lock().map_err(|_| "usage")?;
        view.data.as_ref().is_some_and(|data| {
            data.running.contains_key(&id)
                || data.store.names.contains_key(&id)
                || data.store.days.values().any(|day| day.contains_key(&id))
        })
    };
    if !known {
        return Ok(None);
    }
    // 平台图标查找可能访问磁盘，不阻塞 IPC 或统计采样。
    tauri::async_runtime::spawn_blocking(move || qt_hook_usage::icon_url(&id))
        .await
        .map_err(|_| "icon")
}

async fn monitor_loop(
    notify: impl Fn(),
    view: Arc<Mutex<MonitorView>>,
    mut rx: watch::Receiver<MonitorConfig>,
) {
    loop {
        let period = rx.borrow_and_update().period();
        {
            let Ok(mut state) = view.lock() else { return };
            state.active = period.is_some();
            state.waiting = state.active;
            state.latest = None;
            state.failed = false;
            state.revision += 1;
        }
        notify();
        let mut sampler = None;
        if let Some(period) = period {
            loop {
                let result = tauri::async_runtime::spawn_blocking(move || {
                    let mut source = sampler.or_else(|| Sampler::new().ok())?;
                    let point = source.sample();
                    Some((source, point))
                })
                .await;
                if rx.borrow().period() != Some(period) {
                    break;
                }
                let changed = if let Ok(Some((source, point))) = result {
                    sampler = Some(source);
                    if let Some((at, metrics)) = point {
                        let ms = chrono::Utc::now().timestamp_millis();
                        let Ok(mut state) = view.lock() else { return };
                        state.failed = false;
                        state.waiting = false;
                        state.latest = Some((ms, metrics));
                        state.history.push(at, metrics, ms, period);
                        state.revision += 1;
                        true
                    } else {
                        false
                    }
                } else {
                    sampler = None;
                    let Ok(mut state) = view.lock() else { return };
                    state.latest = None;
                    state.failed = true;
                    state.waiting = true;
                    state.revision += 1;
                    true
                };
                if changed {
                    notify();
                }
                tokio::select! {
                    result = rx.wait_for(|config| config.period() != Some(period)) => {
                        if result.is_err() { return; }
                        break;
                    }
                    () = tokio::time::sleep(period) => {}
                }
            }
        } else if rx
            .wait_for(|config| config.period().is_some())
            .await
            .is_err()
        {
            return;
        }
    }
}

fn load_usage(config: &Path, history: &Path) -> Result<Usage, ()> {
    let mut usage = Usage::default()
        .applied(history, Action::Load, 0)
        .map_err(|_| ())?;
    if let Some(items) = Settings::exclusions(config).map_err(|_| ())? {
        usage.store.excluded = items;
    }
    Ok(usage)
}

async fn usage_loop(
    app: AppHandle,
    view: Arc<Mutex<UsageView>>,
    mut rx: watch::Receiver<Option<u8>>,
    mut requests: mpsc::Receiver<Request>,
    config: PathBuf,
    history: PathBuf,
) {
    let file = history.clone();
    let config_path = config.clone();
    let mut data = tauri::async_runtime::spawn_blocking(move || load_usage(&config_path, &file))
        .await
        .ok()
        .and_then(Result::ok);
    let mut interval = *rx.borrow_and_update();
    let mut deadline = tokio::time::Instant::now();
    let mut failed = data.is_none();
    let mut reply: Option<(Reply, Option<Settings>)> = None;
    loop {
        {
            let Ok(mut state) = view.lock() else { return };
            state.loaded = data.is_some();
            state.active = interval.is_some() && state.loaded;
            state.failed = failed;
            state.data = data.as_ref().map(|usage| Arc::new(usage.clone()));
            state.revision += 1;
        }
        let _ = app.emit("usage-changed", ());
        if let Some((tx, saved)) = reply.take() {
            let _ = tx.send(Ok(saved));
        }
        // 暂停时仍处理编辑；编辑与采样共用一个写入者，不重置采样截止时间。
        tokio::select! {
            biased;
            changed = rx.changed() => {
                if changed.is_err(){return;}
                interval = *rx.borrow_and_update();
                if let Some(usage)=data.as_mut(){usage.pause();failed=false;}
                deadline=tokio::time::Instant::now();
            }
            () = tokio::time::sleep_until(deadline), if interval.is_some() && data.is_some() => {
                let (Some(minutes),Some(usage))=(interval,data.as_mut()) else {continue};
                deadline=tokio::time::Instant::now()+Duration::from_secs(u64::from(minutes)*60);
                let current=usage.clone();
                let file=history.clone();
                failed=if let Ok(Ok(next))=tauri::async_runtime::spawn_blocking(move || current.applied(&file,Action::Tick,minutes)).await {
                    *usage=next;false
                } else {usage.pause();true};
            }
            request=requests.recv()=>{
                let Some((edit,tx))=request else{return};
                let current = data.clone();
                let file=history.clone();
                let config=config.clone();
                let handle=app.clone();
                let reloading=matches!(edit,Edit::Reload);
                let result=tauri::async_runtime::spawn_blocking(move || {
                    match edit {
                        // 重试只读盘；读取全部成功后才替换快照，启动失败时也能重试。
                        Edit::Reload=>Ok((load_usage(&config,&file).map_err(|_|"history")?,None)),
                        Edit::ClearHistory=>{
                            let next=current.ok_or("history")?.applied(&file,Action::ClearHistory,0).map_err(|_|"history")?;
                            Ok((next,None))
                        }
                        Edit::Tracking{options,before,after}=>{
                            let mut next=current.ok_or("history")?;
                            let (settings,items)=handle.state::<crate::settings::Preferences>().tracking(&handle,options,before,after)?;
                            next.store.excluded=items;
                            next.running.retain(|id,name|!next.store.is_excluded(id,name));
                            Ok((next,Some(settings)))
                        }
                    }
                }).await.map_err(|_|"save").and_then(|r|r);
                match result {
                    Ok((next,saved))=>{
                        data=Some(next);
                        if reloading {failed=false;deadline=tokio::time::Instant::now();}
                        reply=Some((tx,saved));
                    }
                    Err(e)=>{let _=tx.send(Err(e));}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_visibility_only_matters_in_foreground_mode() {
        let mut config = MonitorConfig::from_settings(
            Settings {
                monitor_enabled: true,
                monitor_background: false,
                monitor_seconds: 2,
                ..Settings::default()
            },
            false,
        );
        assert_eq!(config.period(), None);
        config.visible = true;
        assert_eq!(config.period(), Some(Duration::from_secs(2)));
        config.hidden_to_tray = true;
        assert_eq!(config.period(), None);
        config.background = true;
        assert_eq!(config.period(), Some(Duration::from_secs(2)));
        config.visible = false;
        assert_eq!(config.period(), Some(Duration::from_secs(2)));
        config.enabled = false;
        assert_eq!(config.period(), None);
    }

    #[cfg(target_os = "linux")]
    #[tokio::test]
    async fn background_worker_keeps_sampling_across_route_changes()
    -> Result<(), Box<dyn std::error::Error>> {
        let config = MonitorConfig::from_settings(
            Settings {
                monitor_enabled: true,
                monitor_background: true,
                monitor_seconds: 1,
                ..Settings::default()
            },
            false,
        );
        let view = Arc::new(Mutex::new(MonitorView::default()));
        let (tx, rx) = watch::channel(config);
        let updated = Arc::new(tokio::sync::Notify::new());
        let notify = updated.clone();
        let worker = tokio::spawn(monitor_loop(move || notify.notify_one(), view.clone(), rx));
        let result = tokio::time::timeout(Duration::from_secs(12), async {
            loop {
                updated.notified().await;
                if view.lock().is_ok_and(|state| state.latest.is_some()) {
                    break;
                }
            }
            let first = view.lock().map_err(|_| "monitor")?.revision;
            tx.send_modify(|config| config.visible = true);
            tx.send_modify(|config| config.visible = false);
            updated.notified().await;
            {
                let state = view.lock().map_err(|_| "monitor")?;
                assert!(state.active && state.latest.is_some());
                assert_eq!(state.revision, first + 1);
                assert!(state.history.recent(Duration::from_secs(60)).count() >= 2);
            }
            tx.send_modify(|config| config.background = false);
            updated.notified().await;
            let state = view.lock().map_err(|_| "monitor")?;
            assert!(!state.active && state.latest.is_none());
            assert!(state.history.recent(Duration::from_secs(60)).count() >= 2);
            Ok::<_, &'static str>(())
        })
        .await;
        drop(tx);
        worker.await?;
        result??;
        Ok(())
    }

    #[test]
    fn loads_existing_usage_and_prefers_config_exclusions_without_writing() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let config = dir.path().join("settings.json");
        let history = dir.path().join("app-usage.json");
        let raw = r#"{"excluded":["legacy"],"days":{},"names":{}}"#;
        std::fs::write(&history, raw)?;
        assert!(
            load_usage(&config, &history).is_ok_and(|data| data.store.excluded.contains("legacy"))
        );
        std::fs::write(&config, r#"{"usage_excluded":[]}"#)?;
        assert!(load_usage(&config, &history).is_ok_and(|data| data.store.excluded.is_empty()));
        assert_eq!(std::fs::read_to_string(&history)?, raw);
        std::fs::write(&history, "{")?;
        assert!(load_usage(&config, &history).is_err());
        assert_eq!(std::fs::read_to_string(&history)?, "{");
        Ok(())
    }
}
