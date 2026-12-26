use qt_hook_core::{Settings, WindowSize, proxy::Proxy};
use std::{
    fs,
    path::PathBuf,
    sync::{Arc, Mutex},
};
use tauri::{Manager, State, WebviewWindow};

// 沿用旧版目录，不让 Tauri 的应用标识改变用户数据位置。
struct Store {
    config: PathBuf,
    data: PathBuf,
    current: Settings,
    protected: bool,
}
pub(crate) struct Preferences(Arc<Mutex<Store>>);
use std::collections::BTreeSet;

impl Preferences {
    #[cfg(desktop)]
    pub(crate) fn current(&self) -> Option<Settings> {
        self.0.lock().ok().map(|store| store.current)
    }

    pub(crate) fn tracking(
        &self,
        app: &tauri::AppHandle,
        options: Option<(bool, u8)>,
        before: BTreeSet<String>,
        after: BTreeSet<String>,
    ) -> Result<(Settings, BTreeSet<String>), &'static str> {
        let mut store = self.0.lock().map_err(|_| "save")?;
        let items = store.tracking(options, before, after)?;
        app.state::<crate::sampling::Sampling>()
            .configure(store.current);
        Ok((store.current, items))
    }
}
impl Store {
    fn tracking(
        &mut self,
        options: Option<(bool, u8)>,
        before: BTreeSet<String>,
        after: BTreeSet<String>,
    ) -> Result<BTreeSet<String>, &'static str> {
        let mut next = self.current;
        if let Some((enabled, minutes)) = options {
            next.usage_enabled = enabled;
            next.usage_minutes = minutes;
        }
        let legacy =
            qt_hook_usage::Store::load(&self.data.join("app-usage.json")).map_err(|_| "history")?;
        // 旧版排除项可能仍在历史中；只合并草稿增删，保留其他写入者的新项。
        let mut items = Settings::exclusions(&self.config)
            .map_err(|_| "load")?
            .unwrap_or(legacy.excluded);
        for item in before.difference(&after) {
            items.remove(item);
        }
        for item in after.difference(&before) {
            let item = item.trim();
            if !item.is_empty()
                && !items
                    .iter()
                    .any(|s| s.to_lowercase() == item.to_lowercase())
            {
                items.insert(item.to_owned());
            }
        }
        self.persist(next, Some(&items))?;
        Ok(items)
    }
    fn open(config: PathBuf, data: PathBuf) -> Self {
        let loaded = fs::create_dir_all(&config)
            .map_err(qt_hook_core::CoreError::from)
            .and_then(|_| Settings::load(&config.join("settings.json")));
        Self {
            config: config.join("settings.json"),
            data,
            protected: loaded.is_err(),
            current: loaded.unwrap_or_default(),
        }
    }
    fn save(&mut self, next: Settings) -> Result<(), &'static str> {
        self.persist(next, None)
    }
    fn persist(
        &mut self,
        next: Settings,
        items: Option<&BTreeSet<String>>,
    ) -> Result<(), &'static str> {
        if self.protected
            || !Settings::INTERVALS.contains(&next.monitor_seconds)
            || !Settings::USAGE_INTERVALS.contains(&next.usage_minutes)
        {
            return Err("protected");
        }
        if Settings::load(&self.config).ok() != Some(self.current) {
            return Err("changed");
        }
        next.save_with_exclusions(&self.config, items)
            .map_err(|_| "save")?;
        self.current = next;
        Ok(())
    }
}

pub fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let root = "qt-hook-desktop";
    let data = dirs::data_local_dir().ok_or("data")?.join(root);
    let config = dirs::config_dir().ok_or("config")?.join(root);
    fs::create_dir_all(&data)?;
    let path = data.join("window.json");
    app.manage(crate::dependencies::Tools::new(data.join("tools")));
    crate::downloads::setup(app, data.clone());
    let store = Store::open(config, data);
    let settings = store.current;
    let window = app.get_webview_window("main").ok_or("main")?;
    if settings.remember_window_size
        && let Ok(size) = WindowSize::load(&path)
    {
        window.set_size(tauri::LogicalSize::new(size.width, size.height))?;
    }
    if settings.always_on_top {
        window.set_always_on_top(true)?;
    }
    if settings.start_minimized {
        window.minimize()?;
    }
    qt_hook_download::set_proxy(effective_proxy(settings.proxy));
    crate::sampling::setup(
        app,
        settings,
        store.config.clone(),
        store.data.join("app-usage.json"),
    );
    crate::sampling::dashboard::setup(app, store.data.join("dashboard.json"));
    app.manage(Preferences(Arc::new(Mutex::new(store))));
    #[cfg(desktop)]
    crate::tray::setup(app);
    Ok(())
}

// 只记录普通窗口的逻辑尺寸；托盘退出时不覆盖隐藏前保存的尺寸。
pub(crate) fn remember_window(window: &WebviewWindow) {
    if !matches!(window.is_visible(), Ok(true))
        || !matches!(window.is_maximized(), Ok(false))
        || !matches!(window.is_minimized(), Ok(false))
        || !matches!(window.is_fullscreen(), Ok(false))
    {
        return;
    }
    let state = window.state::<Preferences>();
    let path = state.0.lock().ok().and_then(|s| {
        (!s.protected && s.current.remember_window_size).then(|| s.data.join("window.json"))
    });
    if let (Some(path), Ok(size), Ok(scale)) = (path, window.inner_size(), window.scale_factor()) {
        let size = size.to_logical::<u32>(scale);
        if (WindowSize {
            width: size.width,
            height: size.height,
        })
        .save(&path)
        .is_err()
        {
            eprintln!("无法保存窗口大小");
        }
    }
}

#[tauri::command]
pub fn tray_active(app: tauri::AppHandle) -> bool {
    #[cfg(desktop)]
    return crate::tray::active(&app);
    #[cfg(not(desktop))]
    {
        let _ = app;
        false
    }
}
#[tauri::command]
pub fn load_settings(state: State<'_, Preferences>) -> Result<serde_json::Value, &'static str> {
    let s = state.0.lock().map_err(|_| "load")?;
    Ok(
        serde_json::json!({"settings":s.current,"defaults":Settings::default(),"config":s.config.to_string_lossy(),"data":s.data.to_string_lossy(),"protected":s.protected,"platform":format!("{} · {}",std::env::consts::OS,std::env::consts::ARCH)}),
    )
}
#[tauri::command]
pub async fn save_settings(
    state: State<'_, Preferences>,
    window: WebviewWindow,
    settings: Settings,
) -> Result<Settings, &'static str> {
    let shared = state.0.clone();
    let old = shared.lock().map_err(|_| "load")?.current;
    if old.always_on_top != settings.always_on_top {
        window
            .set_always_on_top(settings.always_on_top)
            .map_err(|_| "window")?;
    }
    let app = window.app_handle().clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let mut s = shared.lock().map_err(|_| "save")?;
        if s.current != old {
            return Err("changed");
        }
        s.save(settings)?;
        app.state::<crate::sampling::Sampling>().configure(settings);
        Ok(())
    })
    .await
    .map_err(|_| "save")?;
    if let Err(e) = result {
        if old.always_on_top != settings.always_on_top {
            let _ = window.set_always_on_top(old.always_on_top);
        }
        return Err(e);
    }
    qt_hook_download::set_proxy(effective_proxy(settings.proxy));
    #[cfg(desktop)]
    if old.show_tray != settings.show_tray || old.language != settings.language {
        crate::tray::refresh(window.app_handle());
    }
    Ok(settings)
}
#[tauri::command]
pub async fn test_proxy(proxy: Proxy) -> Result<u64, &'static str> {
    let start = std::time::Instant::now();
    qt_hook_download::test_proxy(effective_proxy(proxy))
        .await
        .map_err(|_| "proxy")?;
    Ok(start.elapsed().as_millis() as u64)
}
// 保留原启动器的代理优先级：手动选择、进程环境、GNOME 桌面设置。
fn effective_proxy(proxy: Proxy) -> Proxy {
    #[cfg(target_os = "linux")]
    if proxy == Proxy::Auto
        && ![
            "HTTPS_PROXY",
            "https_proxy",
            "HTTP_PROXY",
            "http_proxy",
            "ALL_PROXY",
            "all_proxy",
        ]
        .iter()
        .any(|key| std::env::var_os(key).is_some_and(|v| !v.is_empty()))
        && let Some(system) = desktop_proxy()
    {
        return system;
    }
    proxy
}

#[cfg(target_os = "linux")]
fn desktop_proxy() -> Option<Proxy> {
    use gio::prelude::*;
    let schemas = gio::SettingsSchemaSource::default()?;
    let settings = |id: &str| {
        schemas
            .lookup(id, true)
            .map(|schema| gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None))
    };
    if settings("org.gnome.system.proxy")?.string("mode") != "manual" {
        return None;
    }
    let http = settings("org.gnome.system.proxy.http")?;
    if http.boolean("use-authentication") {
        return None;
    }
    for source in [settings("org.gnome.system.proxy.https")?, http] {
        let host = source.string("host");
        let port = source.int("port");
        if !host.is_empty()
            && (1..=65535).contains(&port)
            && let Ok(p) = Proxy::manual(&format!("http://{host}:{port}"))
        {
            return Some(p);
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tracking_merges_drafts_and_rejects_broken_history() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = tempfile::tempdir()?;
        let path = dir.path();
        let history = path.join("app-usage.json");
        let raw = r#"{"excluded":["legacy","external"],"days":{},"names":{}}"#;
        fs::write(&history, raw)?;
        let mut store = Store::open(path.into(), path.into());
        let items = store.tracking(
            Some((true, 5)),
            BTreeSet::from(["legacy".into()]),
            BTreeSet::from([" External ".into(), "editor".into()]),
        )?;
        assert_eq!(items, BTreeSet::from(["external".into(), "editor".into()]));
        assert_eq!(fs::read_to_string(&history)?, raw);
        assert_eq!(Settings::exclusions(&store.config)?, Some(items.clone()));
        store.tracking(None, items, BTreeSet::new())?;
        assert_eq!(Settings::exclusions(&store.config)?, Some(BTreeSet::new()));
        let saved = fs::read(&store.config)?;
        fs::write(&history, "{")?;
        assert!(
            store
                .tracking(Some((false, 1)), BTreeSet::new(), BTreeSet::new())
                .is_err()
        );
        assert!(store.current.usage_enabled);
        assert_eq!(fs::read(&store.config)?, saved);
        Ok(())
    }
    #[test]
    fn protects_broken_settings() -> std::io::Result<()> {
        let d = tempfile::tempdir()?;
        let p = d.path().join("settings.json");
        fs::write(&p, "{")?;
        let mut store = Store::open(d.path().into(), d.path().into());
        assert!(store.save(Settings::default()).is_err());
        assert_eq!(fs::read_to_string(p)?, "{");
        Ok(())
    }
    #[test]
    fn preserves_exclusions_and_detects_changes() -> Result<(), Box<dyn std::error::Error>> {
        let d = tempfile::tempdir()?;
        let p = d.path().join("settings.json");
        fs::write(&p, r#"{"theme":"dark","usage_excluded":["demo"]}"#)?;
        let mut s = Store::open(d.path().into(), d.path().into());
        assert_eq!(s.current.theme, qt_hook_core::Theme::Dark);
        s.save(Settings::default())?;
        assert!(Settings::exclusions(&p)?.is_some_and(|set| set.contains("demo")));
        fs::write(&p, r#"{"theme":"light"}"#)?;
        assert!(s.save(Settings::default()).is_err());
        Ok(())
    }
}
