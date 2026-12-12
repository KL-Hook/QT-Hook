//! Explicit yt-dlp authentication preferences shared by preview and download.
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::Mutex,
};
use tauri::{AppHandle, Manager, Url, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use tempfile::NamedTempFile;

const SETTINGS_FILE: &str = "download-auth.json";
const MAX_FILE_SIZE: u64 = 16 * 1024 * 1024;

// The frontend may save the currently configured path or one returned by the native picker.
static PICKED_COOKIE_FILE: Mutex<Option<PathBuf>> = Mutex::new(None);
static PICKED_DOWNLOAD_DIRECTORY: Mutex<Option<PathBuf>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum CookieMode {
    #[default]
    Off,
    Browser,
    File,
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Browser {
    Brave,
    Chrome,
    Chromium,
    Edge,
    Firefox,
    Opera,
    Safari,
    Vivaldi,
    Whale,
}

impl Browser {
    fn as_str(self) -> &'static str {
        match self {
            Self::Brave => "brave",
            Self::Chrome => "chrome",
            Self::Chromium => "chromium",
            Self::Edge => "edge",
            Self::Firefox => "firefox",
            Self::Opera => "opera",
            Self::Safari => "safari",
            Self::Vivaldi => "vivaldi",
            Self::Whale => "whale",
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase")]
pub(crate) struct DownloadAuthSettings {
    mode: CookieMode,
    browser: Option<Browser>,
    profile: Option<String>,
    cookie_file: Option<PathBuf>,
    pub(super) download_directory: Option<PathBuf>,
}

impl DownloadAuthSettings {
    /// 是否配置了 Cookie；未配置时空间/列表的空结果更可能是匿名风控而不是真的没有内容。
    pub(super) fn is_configured(&self) -> bool {
        self.mode != CookieMode::Off
    }

    fn validate(mut self) -> Result<Self, &'static str> {
        match self.mode {
            CookieMode::Off => {
                self.browser = None;
                self.profile = None;
                self.cookie_file = None;
            }
            CookieMode::Browser => {
                let browser = self.browser.ok_or("download_auth_browser_required")?;
                self.profile = self
                    .profile
                    .as_deref()
                    .map(str::trim)
                    .filter(|profile| !profile.is_empty() && browser != Browser::Safari)
                    .map(validate_profile)
                    .transpose()?;
                self.cookie_file = None;
            }
            CookieMode::File => {
                let path = self
                    .cookie_file
                    .as_ref()
                    .ok_or("download_auth_file_required")?;
                if !path.is_absolute() {
                    return Err("download_auth_invalid_file");
                }
                self.browser = None;
                self.profile = None;
            }
        }

        Ok(self)
    }
}

fn validate_profile(profile: &str) -> Result<String, &'static str> {
    if profile.len() > 4096 || profile.contains("::") || profile.chars().any(char::is_control) {
        return Err("download_auth_invalid_profile");
    }
    Ok(profile.to_owned())
}

pub(super) fn settings_path(app: &AppHandle) -> Result<PathBuf, &'static str> {
    app.path()
        .app_local_data_dir()
        .map(|dir| dir.join(SETTINGS_FILE))
        .map_err(|_| "download_auth_storage")
}

pub(super) fn read_stored_settings(path: &Path) -> Result<DownloadAuthSettings, &'static str> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(DownloadAuthSettings::default());
        }
        Err(_) => return Err("download_auth_storage"),
    };
    serde_json::from_reader(file.take(1024 * 1024)).map_err(|_| "download_auth_storage")
}

pub(super) fn read_settings(path: &Path) -> Result<DownloadAuthSettings, &'static str> {
    read_stored_settings(path)?.validate()
}

pub(crate) fn load(app: &AppHandle) -> Result<DownloadAuthSettings, &'static str> {
    read_settings(&settings_path(app)?)
}

fn check_main_window(window: &WebviewWindow) -> Result<(), &'static str> {
    if window.label() != "main" {
        return Err("download_auth_unavailable");
    }
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct DetectedBrowser {
    browser: Browser,
    profiles: Vec<BrowserProfile>,
}

#[derive(Serialize)]
struct BrowserProfile {
    value: String,
    label: String,
}

fn cookie_database(browser: Browser, path: &Path) -> Option<PathBuf> {
    let names: &[&str] = if browser == Browser::Firefox {
        &["cookies.sqlite"]
    } else {
        &["Network/Cookies", "Cookies"]
    };
    names
        .iter()
        .map(|name| path.join(name))
        .find(|file| file.is_file())
}

fn browser_profiles(browser: Browser, root: &Path) -> Vec<BrowserProfile> {
    let mut profiles = Vec::new();
    let mut add = |path: &Path, label: Option<&str>| {
        if let Some(value) = path.to_str()
            && path.is_absolute()
            && validate_profile(value).is_ok()
            // yt-dlp expands environment variables in profile paths.
            && !value.contains('$')
            && (!cfg!(windows) || !value.contains('%'))
            && cookie_database(browser, path).is_some()
            // Compare as Path so the same profile is not duplicated when it is
            // found both via profiles.ini (mixed `/` separators) and a directory
            // scan (native `\` separators) on Windows.
            && !profiles
                .iter()
                .any(|profile: &BrowserProfile| Path::new(&profile.value) == Path::new(value))
        {
            let folder = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(value);
            let label = match label.filter(|name| !name.is_empty() && *name != folder) {
                Some(name) => format!("{name} ({folder})"),
                None => folder.to_owned(),
            };
            profiles.push(BrowserProfile {
                value: value.into(),
                label,
            });
        }
    };
    if browser == Browser::Firefox {
        if let Ok(file) = File::open(root.join("profiles.ini")) {
            let mut text = String::new();
            if file.take(256 * 1024).read_to_string(&mut text).is_ok() {
                for section in text
                    .split('[')
                    .filter(|section| section.starts_with("Profile"))
                {
                    let lines = || section.lines().map(str::trim);
                    let field = |key| lines().find_map(|line| line.strip_prefix(key));
                    if let Some(path) = field("Path=") {
                        let path = Path::new(path);
                        if field("IsRelative=") != Some("0") || path.is_absolute() {
                            add(&root.join(path), field("Name="));
                        }
                    }
                }
            }
        }
        for folder in [root.to_path_buf(), root.join("Profiles")] {
            if let Ok(entries) = fs::read_dir(folder) {
                for entry in entries.flatten().take(512) {
                    add(&entry.path(), None);
                }
            }
        }
    } else if browser != Browser::Safari {
        let preferences_name = |path: &Path| {
            let file = File::open(path.join("Preferences")).ok()?;
            let prefs: serde_json::Value =
                serde_json::from_reader(file.take(4 * 1024 * 1024)).ok()?;
            prefs["profile"]["name"].as_str().map(str::to_owned)
        };
        if cookie_database(browser, root).is_some() {
            add(root, preferences_name(root).as_deref());
        }
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten().take(512) {
                let path = entry.path();
                if cookie_database(browser, &path).is_some() {
                    add(&path, preferences_name(&path).as_deref());
                }
            }
        }
    }
    profiles.sort_by(|a, b| a.label.cmp(&b.label).then(a.value.cmp(&b.value)));
    profiles
}

#[cfg(target_os = "linux")]
fn linux_browser_executable(path: &Path, browser: Browser, snap_installed: bool) -> bool {
    use std::os::unix::fs::PermissionsExt;
    if !path
        .metadata()
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
    {
        return false;
    }
    if browser != Browser::Firefox || snap_installed {
        return true;
    }
    if fs::canonicalize(path).is_ok_and(|target| target.ends_with("bin/snap")) {
        return false;
    }
    let Ok(file) = File::open(path) else {
        return false;
    };
    let mut prefix = Vec::new();
    file.take(8192).read_to_end(&mut prefix).is_ok()
        && !(prefix.starts_with(b"#!")
            && prefix
                .windows(b"/snap/bin/firefox".len())
                .any(|bytes| bytes == b"/snap/bin/firefox"))
}

fn detect_browsers() -> Vec<DetectedBrowser> {
    #[cfg(target_os = "linux")]
    use Browser::*;
    // A named fn is higher-ranked (`for<'a> Fn(&'a str)`) on every platform,
    // unlike an un-annotated closure which only infers one concrete lifetime
    // and fails to satisfy `platform_browsers` on Windows/macOS.
    fn env_path(key: &str) -> Option<PathBuf> {
        std::env::var_os(key)
            .map(PathBuf::from)
            .filter(|path| path.is_absolute())
    }
    #[cfg(not(target_os = "linux"))]
    return platform_browsers(env_path);
    #[cfg(target_os = "linux")]
    {
        let Some(home) = env_path("HOME") else {
            return Vec::new();
        };
        let config = env_path("XDG_CONFIG_HOME").unwrap_or_else(|| home.join(".config"));
        let path = std::env::var_os("PATH").unwrap_or_default();
        let firefox_snap = [
            "/snap/firefox/current/meta/snap.yaml",
            "/var/lib/snapd/snap/firefox/current/meta/snap.yaml",
        ]
        .iter()
        .any(|path| Path::new(path).is_file());
        [
            (
                Brave,
                config.join("BraveSoftware/Brave-Browser"),
                &["brave-browser", "brave"][..],
            ),
            (
                Chrome,
                config.join("google-chrome"),
                &["google-chrome", "google-chrome-stable"],
            ),
            (
                Chromium,
                config.join("chromium"),
                &["chromium", "chromium-browser"],
            ),
            (
                Edge,
                config.join("microsoft-edge"),
                &["microsoft-edge", "microsoft-edge-stable"],
            ),
            (
                Firefox,
                home.join(".mozilla/firefox"),
                &["firefox", "firefox-esr"],
            ),
            (Opera, config.join("opera"), &["opera"]),
            (
                Vivaldi,
                config.join("vivaldi"),
                &["vivaldi", "vivaldi-stable"],
            ),
            (Whale, config.join("naver-whale"), &["naver-whale"]),
        ]
        .into_iter()
        .filter_map(|(browser, root, commands)| {
            let firefox_flatpak = browser == Firefox
                && [
                    home.join(
                        ".local/share/flatpak/app/org.mozilla.firefox/current/active/metadata",
                    ),
                    PathBuf::from(
                        "/var/lib/flatpak/app/org.mozilla.firefox/current/active/metadata",
                    ),
                ]
                .iter()
                .any(|path| path.is_file());
            let installed = firefox_flatpak
                || std::env::split_paths(&path)
                    .chain([PathBuf::from("/usr/bin"), PathBuf::from("/snap/bin")])
                    .filter(|dir| dir.is_absolute())
                    .any(|dir| {
                        commands.iter().any(|name| {
                            linux_browser_executable(&dir.join(name), browser, firefox_snap)
                        })
                    });
            if !installed {
                return None;
            }
            let mut profiles = browser_profiles(browser, &root);
            if browser == Firefox {
                for root in [
                    config.join("mozilla/firefox"),
                    home.join(".var/app/org.mozilla.firefox/config/mozilla/firefox"),
                    home.join(".var/app/org.mozilla.firefox/.mozilla/firefox"),
                    home.join("snap/firefox/common/.mozilla/firefox"),
                ] {
                    for profile in browser_profiles(browser, &root) {
                        if !profiles.iter().any(|entry| entry.value == profile.value) {
                            profiles.push(profile);
                        }
                    }
                }
            }
            (!profiles.is_empty()).then_some(DetectedBrowser { browser, profiles })
        })
        .collect()
    }
}

#[cfg(not(target_os = "linux"))]
fn platform_browsers(env_path: impl Fn(&str) -> Option<PathBuf>) -> Vec<DetectedBrowser> {
    use Browser::*;
    let rows = if cfg!(target_os = "macos") {
        let Some(home) = env_path("HOME") else {
            return Vec::new();
        };
        let support = home.join("Library/Application Support");
        [
            (Brave, "BraveSoftware/Brave-Browser", "Brave Browser"),
            (Chrome, "Google/Chrome", "Google Chrome"),
            (Chromium, "Chromium", "Chromium"),
            (Edge, "Microsoft Edge", "Microsoft Edge"),
            (Firefox, "Firefox", "Firefox"),
            (Opera, "com.operasoftware.Opera", "Opera"),
            (Safari, "Safari", "Safari"),
            (Vivaldi, "Vivaldi", "Vivaldi"),
            (Whale, "Naver/Whale", "Whale"),
        ]
        .into_iter()
        .map(|(browser, root, app)| {
            let bundle = format!("{app}.app");
            let installed = [
                PathBuf::from("/Applications"),
                home.join("Applications"),
                PathBuf::from("/System/Applications"),
            ]
            .iter()
            .any(|dir| dir.join(&bundle).is_dir());
            (browser, support.join(root), installed)
        })
        .collect::<Vec<_>>()
    } else if cfg!(windows) {
        let (Some(local), Some(roaming)) = (env_path("LOCALAPPDATA"), env_path("APPDATA")) else {
            return Vec::new();
        };
        [
            (
                Brave,
                "BraveSoftware/Brave-Browser/User Data",
                "BraveSoftware/Brave-Browser/Application/brave.exe",
            ),
            (
                Chrome,
                "Google/Chrome/User Data",
                "Google/Chrome/Application/chrome.exe",
            ),
            (
                Chromium,
                "Chromium/User Data",
                "Chromium/Application/chrome.exe",
            ),
            (
                Edge,
                "Microsoft/Edge/User Data",
                "Microsoft/Edge/Application/msedge.exe",
            ),
            (Firefox, "Mozilla/Firefox", "Mozilla Firefox/firefox.exe"),
            (
                Opera,
                "Opera Software/Opera Stable",
                "Programs/Opera/launcher.exe",
            ),
            (
                Vivaldi,
                "Vivaldi/User Data",
                "Vivaldi/Application/vivaldi.exe",
            ),
            (
                Whale,
                "Naver/Naver Whale/User Data",
                "Naver/Naver Whale/Application/whale.exe",
            ),
        ]
        .into_iter()
        .map(|(browser, root, executable)| {
            let installed = [
                env_path("ProgramFiles"),
                env_path("ProgramFiles(x86)"),
                Some(local.clone()),
            ]
            .into_iter()
            .flatten()
            .any(|dir| dir.join(executable).is_file());
            let base = if matches!(browser, Firefox | Opera) {
                &roaming
            } else {
                &local
            };
            (browser, base.join(root), installed)
        })
        .collect()
    } else {
        Vec::new()
    };
    rows.into_iter()
        .filter_map(|(browser, root, installed)| {
            let profiles = browser_profiles(browser, &root);
            (installed && (browser == Safari || !profiles.is_empty()))
                .then_some(DetectedBrowser { browser, profiles })
        })
        .collect()
}

fn browser_selector(
    settings: &DownloadAuthSettings,
    detected: &[DetectedBrowser],
) -> Result<String, &'static str> {
    let browser = settings.browser.ok_or("download_auth_browser_required")?;
    let entry = detected
        .iter()
        .find(|entry| entry.browser == browser)
        .ok_or("download_auth_browser_unavailable")?;
    if browser == Browser::Safari {
        return Ok(browser.as_str().into());
    }
    let profile = if let Some(value) = &settings.profile {
        let mut matches = entry.profiles.iter().filter(|profile| {
            profile.value == *value
                || Path::new(&profile.value)
                    .file_name()
                    .and_then(|name| name.to_str())
                    == Some(value.as_str())
        });
        matches.next().filter(|_| matches.next().is_none())
    } else {
        entry
            .profiles
            .iter()
            .filter_map(|profile| {
                let database = cookie_database(browser, Path::new(&profile.value))?;
                let modified = database
                    .metadata()
                    .ok()
                    .and_then(|meta| meta.modified().ok());
                Some((modified, profile))
            })
            .max_by_key(|(modified, _)| *modified)
            .map(|(_, profile)| profile)
    }
    .ok_or("download_auth_invalid_profile")?;
    Ok(format!("{}:{}", browser.as_str(), profile.value))
}

#[tauri::command]
pub(crate) async fn detect_download_browsers(
    window: WebviewWindow,
) -> Result<Vec<DetectedBrowser>, &'static str> {
    check_main_window(&window)?;
    tauri::async_runtime::spawn_blocking(detect_browsers)
        .await
        .map_err(|_| "download_auth_unavailable")
}

#[tauri::command]
pub(crate) fn get_download_auth_settings(
    window: WebviewWindow,
) -> Result<DownloadAuthSettings, &'static str> {
    check_main_window(&window)?;
    load(window.app_handle())
}

#[tauri::command]
pub(crate) fn reset_download_auth_settings(
    window: WebviewWindow,
) -> Result<DownloadAuthSettings, &'static str> {
    check_main_window(&window)?;
    remove_settings(&settings_path(window.app_handle())?)?;
    Ok(DownloadAuthSettings::default())
}

/// Drop the stored file so a corrupt configuration can be replaced without editing it by hand.
fn remove_settings(path: &Path) -> Result<(), &'static str> {
    match fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(_) => Err("download_auth_storage"),
    }
}

#[tauri::command]
pub(crate) async fn pick_download_cookie_file(
    window: WebviewWindow,
) -> Result<Option<String>, &'static str> {
    check_main_window(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let dialog = window
            .dialog()
            .file()
            .add_filter("Netscape cookies", &["txt", "cookies"])
            .add_filter("All files", &["*"]);
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        let dialog = dialog.set_parent(&window);
        let Some(file) = dialog.blocking_pick_file() else {
            return Ok(None);
        };
        let path = file
            .into_path()
            .map_err(|_| "download_auth_invalid_file")?
            .canonicalize()
            .map_err(|_| "download_auth_invalid_file")?;
        let display_path = path
            .to_str()
            .ok_or("download_auth_invalid_file")?
            .to_owned();
        open_cookie_file(&path)?;
        *PICKED_COOKIE_FILE
            .lock()
            .map_err(|_| "download_auth_unavailable")? = Some(path);
        Ok(Some(display_path))
    })
    .await
    .map_err(|_| "download_auth_unavailable")?
}

#[tauri::command]
pub(crate) async fn pick_download_directory(
    window: WebviewWindow,
) -> Result<Option<String>, &'static str> {
    check_main_window(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let mut dialog = window.dialog().file();
        let current = super::download_desktop::download_directory(&window, false).ok();
        if let Some(path) = current.filter(|path| path.is_dir()) {
            dialog = dialog.set_directory(path);
        }
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        let dialog = dialog.set_parent(&window);
        let Some(folder) = dialog.blocking_pick_folder() else {
            return Ok(None);
        };
        let path = folder
            .into_path()
            .map_err(|_| "download_directory_unavailable")?;
        let path = path
            .canonicalize()
            .map_err(|_| "download_directory_unavailable")?;
        let display = path
            .to_str()
            .filter(|_| path.is_dir())
            .ok_or("download_directory_unavailable")?
            .to_owned();
        *PICKED_DOWNLOAD_DIRECTORY
            .lock()
            .map_err(|_| "download_directory_unavailable")? = Some(path);
        Ok(Some(display))
    })
    .await
    .map_err(|_| "download_directory_unavailable")?
}

#[tauri::command]
pub(crate) async fn save_download_auth_settings(
    window: WebviewWindow,
    settings: DownloadAuthSettings,
) -> Result<DownloadAuthSettings, &'static str> {
    check_main_window(&window)?;
    let settings = settings.validate()?;
    let path = settings_path(window.app_handle())?;
    tauri::async_runtime::spawn_blocking(move || save_settings(&path, settings))
        .await
        .map_err(|_| "download_auth_unavailable")?
}

fn save_settings(
    path: &Path,
    mut settings: DownloadAuthSettings,
) -> Result<DownloadAuthSettings, &'static str> {
    if settings.mode == CookieMode::Browser {
        let selector = browser_selector(&settings, &detect_browsers())?;
        if settings.profile.is_some() {
            settings.profile = selector
                .split_once(':')
                .map(|(_, profile)| profile.to_owned());
        }
    }
    let mut picked = PICKED_COOKIE_FILE
        .lock()
        .map_err(|_| "download_auth_unavailable")?;
    let mut picked_directory = PICKED_DOWNLOAD_DIRECTORY
        .lock()
        .map_err(|_| "download_directory_unavailable")?;
    let stored = read_stored_settings(path)?;
    validate_download_directory(
        settings.download_directory.as_deref(),
        stored.download_directory.as_deref(),
        picked_directory.as_deref(),
    )?;
    if let Some(cookie_file) = &settings.cookie_file {
        if picked.as_ref() != Some(cookie_file) && stored.cookie_file.as_ref() != Some(cookie_file)
        {
            return Err("download_auth_file_not_selected");
        }
        open_cookie_file(cookie_file)?;
    }
    let storage_error = |_| "download_auth_storage";
    let directory = path.parent().ok_or("download_auth_storage")?;
    fs::create_dir_all(directory).map_err(storage_error)?;
    let mut file = NamedTempFile::new_in(directory).map_err(storage_error)?;
    serde_json::to_writer_pretty(&mut file, &settings).map_err(|_| "download_auth_storage")?;
    file.as_file().sync_all().map_err(storage_error)?;
    file.persist(path).map_err(|_| "download_auth_storage")?;
    *picked = None;
    *picked_directory = None;
    Ok(settings)
}

fn validate_download_directory(
    requested: Option<&Path>,
    saved: Option<&Path>,
    picked: Option<&Path>,
) -> Result<(), &'static str> {
    let Some(path) = requested else {
        return Ok(());
    };
    if !path.is_absolute() {
        return Err("download_directory_unavailable");
    }
    if requested != saved
        && (requested != picked
            || !path.is_dir()
            || !path.canonicalize().is_ok_and(|current| current == path))
    {
        return Err("download_directory_unavailable");
    }
    Ok(())
}

fn open_cookie_file(path: &Path) -> Result<BufReader<File>, &'static str> {
    const INVALID: &str = "download_auth_invalid_file";
    let metadata = fs::symlink_metadata(path).map_err(|_| INVALID)?;
    if !metadata.is_file() || metadata.len() > MAX_FILE_SIZE {
        return Err(INVALID);
    }
    let mut file = BufReader::new(File::open(path).map_err(|_| INVALID)?);
    let mut header = Vec::new();
    file.by_ref()
        .take(256)
        .read_until(b'\n', &mut header)
        .map_err(|_| INVALID)?;
    if !header.ends_with(b"\n")
        || ![
            b"# Netscape HTTP Cookie File".as_slice(),
            b"# HTTP Cookie File".as_slice(),
        ]
        .iter()
        .any(|prefix| header.starts_with(prefix))
    {
        return Err(INVALID);
    }
    // The caller can copy the file after validation without reopening the original path.
    file.seek_relative(-(header.len() as i64))
        .map_err(|_| INVALID)?;
    Ok(file)
}

/// Call before appending `--` and the media URL. Keep the returned file alive until the child exits.
pub(crate) fn apply_cookie_args(
    command: &mut Command,
    settings: &DownloadAuthSettings,
    url: &Url,
) -> Result<Option<NamedTempFile>, &'static str> {
    if settings.mode == CookieMode::Off
        || !matches!(url.scheme(), "http" | "https")
        || url.host().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
    {
        return Ok(None);
    }
    match settings.mode {
        CookieMode::Off => Ok(None),
        CookieMode::Browser => {
            let selector = browser_selector(settings, &detect_browsers())?;
            command.args(["--cookies-from-browser", &selector]);
            Ok(None)
        }
        CookieMode::File => {
            let path = settings
                .cookie_file
                .as_ref()
                .ok_or("download_auth_file_required")?;
            let file = open_cookie_file(path)?;
            // yt-dlp writes the session cookie jar back to --cookies on exit.
            let mut copy = NamedTempFile::new().map_err(|_| "download_auth_storage")?;
            let bytes = io::copy(&mut file.take(MAX_FILE_SIZE + 1), &mut copy)
                .map_err(|_| "download_auth_invalid_file")?;
            if bytes > MAX_FILE_SIZE {
                return Err("download_auth_invalid_file");
            }
            copy.flush().map_err(|_| "download_auth_storage")?;
            command.arg("--cookies").arg(copy.path());
            Ok(Some(copy))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn download_directory_requires_an_existing_picker_selection_or_saved_path() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().canonicalize().unwrap();
        let other = dir.join("other");
        fs::create_dir(&other).unwrap();
        assert!(validate_download_directory(Some(&dir), None, Some(&dir)).is_ok());
        assert!(validate_download_directory(Some(&dir), Some(&dir), None).is_ok());
        assert!(validate_download_directory(Some(&other), None, Some(&dir)).is_err());
        assert!(validate_download_directory(Some(Path::new("relative")), None, None).is_err());
        let missing = dir.join("missing");
        assert!(validate_download_directory(Some(&missing), None, Some(&missing)).is_err());
    }

    #[test]
    fn persists_download_destination_and_supports_reset() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("download-auth.json");
        let output = root.path().canonicalize().unwrap();
        // Seed an existing selection so this test does not share the native picker lock state.
        fs::write(
            &path,
            serde_json::to_vec(&DownloadAuthSettings {
                download_directory: Some(output.clone()),
                ..Default::default()
            })
            .unwrap(),
        )
        .unwrap();
        save_settings(&path, read_settings(&path).unwrap()).unwrap();
        assert_eq!(
            read_settings(&path).unwrap().download_directory,
            Some(output)
        );
        save_settings(&path, DownloadAuthSettings::default()).unwrap();
        assert!(read_settings(&path).unwrap().download_directory.is_none());
    }

    #[test]
    fn legacy_skip_rules_are_ignored_and_off_adds_no_arguments() {
        let settings: DownloadAuthSettings =
            serde_json::from_str(r#"{"skipSites":["old.example"]}"#).unwrap();
        assert!(
            serde_json::to_value(&settings)
                .unwrap()
                .get("skipSites")
                .is_none()
        );
        let mut command = Command::new("yt-dlp");
        let url = Url::parse("https://example.com/video").unwrap();
        assert!(
            apply_cookie_args(&mut command, &settings, &url)
                .unwrap()
                .is_none()
        );
        assert_eq!(command.get_args().len(), 0);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn firefox_snap_launcher_requires_snap_installation() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("firefox");
        fs::write(&path, b"#!/bin/sh\nexec /snap/bin/firefox \"$@\"\n").unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        assert!(!linux_browser_executable(&path, Browser::Firefox, false));
        assert!(linux_browser_executable(&path, Browser::Firefox, true));
    }

    #[test]
    fn firefox_profiles_resolve_relative_and_external_paths() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().join("firefox");
        let relative = root.join("Profiles/abc.default-release");
        let external = dir.path().join("external profile");
        for path in [&relative, &external] {
            fs::create_dir_all(path).unwrap();
            fs::write(path.join("cookies.sqlite"), []).unwrap();
        }
        fs::write(root.join("profiles.ini"), format!(
            "[Profile0]\nName=Default\nIsRelative=1\nPath=Profiles/abc.default-release\n[Profile1]\nName=Work\nIsRelative=0\nPath={}\n[Profile2]\nName=Deleted\nIsRelative=1\nPath=Profiles/stale\n",
            external.display()
        )).unwrap();
        let profiles = browser_profiles(Browser::Firefox, &root);
        assert_eq!(profiles.len(), 2);
        assert_eq!(profiles[0].value, relative.to_str().unwrap());
        assert_eq!(profiles[1].value, external.to_str().unwrap());
    }

    #[test]
    fn browser_selector_resolves_real_profiles_and_rejects_stale_ones() {
        let dir = tempfile::tempdir().unwrap();
        let profile = dir.path().join("Profile 1");
        fs::create_dir_all(profile.join("Network")).unwrap();
        fs::write(profile.join("Network/Cookies"), []).unwrap();
        fs::write(
            profile.join("Preferences"),
            r#"{"profile":{"name":"Work"}}"#,
        )
        .unwrap();
        fs::create_dir(dir.path().join("Empty Profile")).unwrap();
        fs::write(dir.path().join("Empty Profile/Preferences"), "{}").unwrap();
        let profiles = browser_profiles(Browser::Chrome, dir.path());
        assert_eq!(profiles.len(), 1);
        assert_eq!(profiles[0].label, "Work (Profile 1)");
        let detected = [DetectedBrowser {
            browser: Browser::Chrome,
            profiles,
        }];
        let mut settings = DownloadAuthSettings {
            mode: CookieMode::Browser,
            browser: Some(Browser::Chrome),
            profile: Some("Profile 1".into()),
            ..Default::default()
        };
        let expected = format!("chrome:{}", profile.display());
        assert_eq!(browser_selector(&settings, &detected).unwrap(), expected);
        settings.profile = None;
        assert_eq!(browser_selector(&settings, &detected).unwrap(), expected);
        settings.profile = Some("Old profile".into());
        assert_eq!(
            browser_selector(&settings, &detected),
            Err("download_auth_invalid_profile")
        );
        settings.browser = Some(Browser::Firefox);
        assert_eq!(
            browser_selector(&settings, &detected),
            Err("download_auth_browser_unavailable")
        );
    }

    #[test]
    fn corrupt_settings_can_be_discarded() {
        let root = tempfile::tempdir().unwrap();
        let path = root.path().join("download-auth.json");
        fs::write(&path, b"{not json").unwrap();
        assert_eq!(read_settings(&path).unwrap_err(), "download_auth_storage");
        remove_settings(&path).unwrap();
        assert_eq!(read_settings(&path).unwrap().mode, CookieMode::Off);
        remove_settings(&path).unwrap();
    }

    #[test]
    fn file_mode_passes_a_private_copy_of_the_selected_file() {
        let mut source = NamedTempFile::new().unwrap();
        assert!(open_cookie_file(source.path()).is_err());
        let sample = b"# Netscape HTTP Cookie File\r\n# Synthetic fixture\r\n";
        source.write_all(sample).unwrap();
        let settings = DownloadAuthSettings {
            mode: CookieMode::File,
            cookie_file: Some(source.path().to_owned()),
            ..Default::default()
        }
        .validate()
        .unwrap();
        let mut command = Command::new("yt-dlp");
        let url = Url::parse("https://example.com/video").unwrap();
        let copy = apply_cookie_args(&mut command, &settings, &url)
            .unwrap()
            .unwrap();
        assert_ne!(copy.path(), source.path());
        assert_eq!(fs::read(copy.path()).unwrap(), sample);
        assert_eq!(
            command.get_args().collect::<Vec<_>>(),
            [OsStr::new("--cookies"), copy.path().as_os_str()]
        );
    }
}
