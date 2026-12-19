use anyhow::{Context, Result};
use qt_hook_core::{Settings, WindowSize, proxy::Proxy};
use std::{
    fs::{self, File, TryLockError},
    path::{Path, PathBuf},
    sync::Mutex,
};

const APP_DIR: &str = "qt-hook-desktop";

#[derive(Clone)]
pub struct Runtime {
    pub webview: PathBuf,
    pub activation: PathBuf,
    pub destination: Option<qt_hook_download::auth::Destination>,
    pub settings: Settings,
    pub config: PathBuf,
    pub config_error: bool,
    pub window_path: PathBuf,
}

impl Runtime {
    pub fn initial_size(&self) -> WindowSize {
        if self.settings.remember_window_size {
            WindowSize::load(&self.window_path).unwrap_or_default()
        } else {
            WindowSize::default()
        }
    }
}

fn acquire(data: &Path, activation: &Path) -> Result<Option<File>> {
    let lock = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(data.join("instance.lock"))?;
    match lock.try_lock() {
        Ok(()) => Ok(Some(lock)),
        Err(TryLockError::WouldBlock) => {
            File::options().create(true).append(true).open(activation)?;
            Ok(None)
        }
        Err(TryLockError::Error(e)) => Err(e.into()),
    }
}

// 桌面启动器不一定导出代理环境变量，自动模式下读取 GNOME 系统代理。
#[cfg(target_os = "linux")]
fn desktop_proxy() -> Option<Proxy> {
    use gio::prelude::*;
    let schemas = gio::SettingsSchemaSource::default()?;
    let settings = |id: &str| {
        schemas
            .lookup(id, true)
            .map(|schema| gio::Settings::new_full(&schema, None::<&gio::SettingsBackend>, None))
    };
    let root = settings("org.gnome.system.proxy")?;
    if root.string("mode").as_str() != "manual" {
        return None;
    }
    let http = settings("org.gnome.system.proxy.http")?;
    let https = settings("org.gnome.system.proxy.https")?;
    if http.boolean("use-authentication") {
        return None;
    }
    for entry in [https, http] {
        let host = entry.string("host");
        let port = entry.int("port");
        if host.is_empty() || !(1..=65535).contains(&port) {
            continue;
        }
        if let Ok(proxy) = Proxy::manual(&format!("http://{host}:{port}")) {
            return Some(proxy);
        }
    }
    None
}

pub(crate) fn effective_proxy(proxy: Proxy) -> Proxy {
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
        .any(|key| std::env::var_os(key).is_some_and(|value| !value.is_empty()))
        && let Some(proxy) = desktop_proxy()
    {
        return proxy;
    }
    proxy
}

pub fn start() -> Result<Option<(File, Runtime)>> {
    let data = dirs::data_local_dir()
        .context("无法定位数据目录")?
        .join(APP_DIR);
    let config = dirs::config_dir()
        .context("无法定位配置目录")?
        .join(APP_DIR);
    fs::create_dir_all(&data).context("创建数据目录失败")?;
    let activation = data.join("activate");
    let Some(lock) = acquire(&data, &activation).context("单实例检查失败")? else {
        return Ok(None);
    };
    let logs = data.join("logs");
    fs::create_dir_all(&logs).context("创建日志目录失败")?;
    let file = File::options()
        .create(true)
        .append(true)
        .open(logs.join("desktop.log"))
        .context("打开日志失败")?;
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(tracing::Level::INFO)
        .with_writer(Mutex::new(file))
        .try_init()
        .map_err(|e| anyhow::anyhow!("初始化日志失败: {e}"))?;
    tracing::info!(version = env!("CARGO_PKG_VERSION"), "应用启动");
    fs::create_dir_all(&config).context("创建配置目录失败")?;
    let loaded = Settings::load(&config.join("settings.json"));
    let destination = qt_hook_download::auth::destination(&data.join("download-auth.json"));
    let config_error = loaded.is_err() || destination.is_err();
    let destination = destination.unwrap_or_default();
    let mut settings = loaded.unwrap_or_else(|_| {
        tracing::warn!("配置不可用，保留原文件并使用默认值");
        Settings::default()
    });
    if let Some(d) = &destination {
        settings.prevent_sleep = d.prevent_sleep;
        settings.notify_download = d.notify_download;
    }
    qt_hook_download::set_proxy(effective_proxy(settings.proxy));
    let webview = data.join("webview");
    fs::create_dir_all(&webview).context("创建 WebView 目录失败")?;
    Ok(Some((
        lock,
        Runtime {
            webview,
            activation,
            settings,
            destination,
            config_error,
            window_path: data.join("window.json"),
            config: config.join("settings.json"),
        },
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_restore_respects_preference() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let mut runtime = Runtime {
            webview: PathBuf::new(),
            activation: PathBuf::new(),
            config: PathBuf::new(),
            destination: None,
            config_error: false,
            settings: Settings::default(),
            window_path: dir.path().join("window.json"),
        };
        assert_eq!(runtime.initial_size(), WindowSize::default());
        WindowSize::MIN.save(&runtime.window_path)?;
        assert_eq!(runtime.initial_size(), WindowSize::default());
        runtime.settings.remember_window_size = true;
        assert_eq!(runtime.initial_size(), WindowSize::MIN);
        runtime.settings.remember_window_size = false;
        assert_eq!(runtime.initial_size(), WindowSize::default());
        Ok(())
    }

    #[test]
    fn second_launch_requests_activation_until_lock_released() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let data = dir.path();
        let marker = data.join("activate");
        let first = acquire(data, &marker)?.context("missing lock")?;
        assert!(!marker.exists());
        assert!(acquire(data, &marker)?.is_none());
        assert!(marker.exists());
        drop(first);
        assert!(acquire(data, &marker)?.is_some());
        Ok(())
    }
}
