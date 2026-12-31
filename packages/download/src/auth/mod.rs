//! 下载认证设置（Cookie 来源、浏览器/文件模式与持久化）。
mod browser;
mod cookies;
mod jar;
#[cfg(target_os = "linux")]
mod native_cookie;
#[cfg(target_os = "windows")]
mod native_cookie_windows;

pub use browser::{BrowserProfile, DetectedBrowser, detect_browsers};
pub use cookies::apply_cookie_args;
pub use jar::{
    CookieIssue, bilibili_cookie_header, bilibili_cookie_header_with_issue,
    bilibili_cookie_header_with_issue_force, refresh_bilibili_cookie,
    refresh_bilibili_cookie_with_issue,
};

use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
};
use tempfile::NamedTempFile;

const MAX_SETTINGS_BYTES: u64 = 1024 * 1024;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CookieMode {
    #[default]
    Off,
    Browser,
    File,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Browser {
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
    pub fn as_str(self) -> &'static str {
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

    pub fn label(self) -> &'static str {
        match self {
            Self::Brave => "Brave",
            Self::Chrome => "Chrome",
            Self::Chromium => "Chromium",
            Self::Edge => "Edge",
            Self::Firefox => "Firefox",
            Self::Opera => "Opera",
            Self::Safari => "Safari",
            Self::Vivaldi => "Vivaldi",
            Self::Whale => "Whale",
        }
    }
}

impl std::str::FromStr for Browser {
    type Err = ();

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Ok(match value.to_ascii_lowercase().as_str() {
            "brave" => Self::Brave,
            "chrome" => Self::Chrome,
            "chromium" => Self::Chromium,
            "edge" => Self::Edge,
            "firefox" => Self::Firefox,
            "opera" => Self::Opera,
            "safari" => Self::Safari,
            "vivaldi" => Self::Vivaldi,
            "whale" => Self::Whale,
            _ => return Err(()),
        })
    }
}

const DEFAULT_COOKIE_TTL_MINUTES: u32 = 7 * 24 * 60;
const MAX_COOKIE_TTL_MINUTES: u32 = 30 * 24 * 60;

fn default_cookie_ttl_minutes() -> u32 {
    DEFAULT_COOKIE_TTL_MINUTES
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct DownloadAuthSettings {
    pub mode: CookieMode,
    pub browser: Option<Browser>,
    pub profile: Option<String>,
    pub cookie_file: Option<PathBuf>,
    #[serde(default = "default_cookie_ttl_minutes")]
    pub cookie_ttl_minutes: u32,
}

impl Default for DownloadAuthSettings {
    fn default() -> Self {
        Self {
            mode: CookieMode::default(),
            browser: None,
            profile: None,
            cookie_file: None,
            cookie_ttl_minutes: DEFAULT_COOKIE_TTL_MINUTES,
        }
    }
}

impl DownloadAuthSettings {
    pub fn is_configured(&self) -> bool {
        self.mode != CookieMode::Off
    }

    pub fn cookie_ttl(&self) -> std::time::Duration {
        std::time::Duration::from_secs(
            u64::from(self.cookie_ttl_minutes.clamp(1, MAX_COOKIE_TTL_MINUTES)) * 60,
        )
    }

    pub fn validate(mut self) -> Result<Self, &'static str> {
        if !(1..=MAX_COOKIE_TTL_MINUTES).contains(&self.cookie_ttl_minutes) {
            self.cookie_ttl_minutes = DEFAULT_COOKIE_TTL_MINUTES;
        }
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

pub(crate) fn validate_profile(profile: &str) -> Result<String, &'static str> {
    if profile.len() > 4096 || profile.contains("::") || profile.chars().any(char::is_control) {
        return Err("download_auth_invalid_profile");
    }
    Ok(profile.to_owned())
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Destination {
    pub folder: String,
    pub rate: u32,
    pub prevent_sleep: bool,
    pub notify_download: bool,
}

#[derive(Default, Serialize, Deserialize)]
struct Stored {
    #[serde(flatten)]
    auth: DownloadAuthSettings,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "read_destination"
    )]
    destination: Option<Destination>,
}

fn read_destination<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Destination>, D::Error> {
    Destination::deserialize(d).map(Some)
}

const STORAGE: &str = "download_auth_storage";

fn read_stored(path: &Path) -> Result<Stored, &'static str> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            return Ok(Stored::default());
        }
        Err(_) => return Err(STORAGE),
    };
    let mut bytes = Vec::new();
    file.take(MAX_SETTINGS_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| STORAGE)?;
    if bytes.len() as u64 > MAX_SETTINGS_BYTES {
        return Err(STORAGE);
    }
    let mut stored: Stored = serde_json::from_slice(&bytes).map_err(|_| STORAGE)?;
    stored.auth = stored.auth.validate()?;
    if stored
        .destination
        .as_ref()
        .is_some_and(|d| !Path::new(&d.folder).is_absolute())
    {
        return Err(STORAGE);
    }
    Ok(stored)
}

pub fn load(path: &Path) -> Result<DownloadAuthSettings, &'static str> {
    Ok(read_stored(path)?.auth)
}

pub fn destination(path: &Path) -> Result<Option<Destination>, &'static str> {
    Ok(read_stored(path)?.destination)
}

pub fn save(
    path: &Path,
    settings: DownloadAuthSettings,
) -> Result<DownloadAuthSettings, &'static str> {
    save_options(path, settings, None)
}

pub fn save_options_with_pasted_cookie(
    path: &Path,
    previous: &DownloadAuthSettings,
    mut settings: DownloadAuthSettings,
    destination: Destination,
    pasted_cookie: Option<&str>,
) -> Result<DownloadAuthSettings, &'static str> {
    let directory = path.parent().ok_or(STORAGE)?.join("imported-cookies");
    let invalid = "download_auth_invalid_file";
    let imported = if let Some(text) = pasted_cookie {
        if settings.mode != CookieMode::File {
            return Err(invalid);
        }
        let text = cookies::validate_pasted_cookie(text)?;
        fs::create_dir_all(&directory).map_err(|_| STORAGE)?;
        let mut file = tempfile::Builder::new()
            .prefix("cookie-")
            .suffix(".txt")
            .tempfile_in(&directory)
            .map_err(|_| STORAGE)?;
        file.write_all(text.as_bytes()).map_err(|_| STORAGE)?;
        file.as_file().sync_all().map_err(|_| STORAGE)?;
        settings.cookie_file = Some(file.path().to_owned());
        Some(file.into_temp_path())
    } else {
        if settings.mode == CookieMode::File {
            settings.cookie_file.clone_from(&previous.cookie_file);
        }
        None
    };
    let saved = save_options(path, settings, Some(destination))?;
    if let Some(mut file) = imported {
        file.disable_cleanup(true);
    }
    if let Some(old) = previous.cookie_file.as_ref()
        && Some(old) != saved.cookie_file.as_ref()
        && old.parent() == Some(directory.as_path())
        && old
            .file_name()
            .and_then(|name| name.to_str())
            .is_some_and(|name| name.starts_with("cookie-") && name.ends_with(".txt"))
    {
        let _ = fs::remove_file(old);
    }
    Ok(saved)
}

pub fn save_options(
    path: &Path,
    mut settings: DownloadAuthSettings,
    destination: Option<Destination>,
) -> Result<DownloadAuthSettings, &'static str> {
    let mut stored = read_stored(path)?;
    if let Some(d) = destination {
        if !Path::new(&d.folder).is_absolute() {
            return Err(STORAGE);
        }
        stored.destination = Some(d);
    }
    settings = settings.validate()?;
    if settings.mode == CookieMode::Browser {
        let selector = browser::browser_selector(&settings, &detect_browsers())?;
        if settings.profile.is_some() {
            settings.profile = selector
                .split_once(':')
                .map(|(_, profile)| profile.to_owned());
        }
    }
    if let Some(cookie_file) = &settings.cookie_file {
        cookies::open_cookie_file(cookie_file)?;
    }
    let directory = path.parent().ok_or("download_auth_storage")?;
    fs::create_dir_all(directory).map_err(|_| "download_auth_storage")?;
    let mut file = NamedTempFile::new_in(directory).map_err(|_| "download_auth_storage")?;
    stored.auth = settings.clone();
    serde_json::to_writer_pretty(&mut file, &stored).map_err(|_| STORAGE)?;
    if file.as_file().metadata().map_err(|_| STORAGE)?.len() > MAX_SETTINGS_BYTES {
        return Err(STORAGE);
    }
    file.as_file()
        .sync_all()
        .map_err(|_| "download_auth_storage")?;
    file.persist(path).map_err(|_| "download_auth_storage")?;
    Ok(settings)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn atomic_options_legacy_restart_and_failed_write() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("download-auth.json");
        fs::write(&path, r#"{"mode":"off","cookieTtlMinutes":60}"#)?;
        assert!(destination(&path)?.is_none());
        let mut auth = load(&path)?;
        assert_eq!(auth.cookie_ttl_minutes, 60);
        let mut d = Destination {
            folder: dir.path().display().to_string(),
            rate: 8,
            prevent_sleep: true,
            notify_download: false,
        };
        save_options(&path, auth.clone(), Some(d.clone()))?;
        let prior = fs::read(&path)?;
        auth.cookie_ttl_minutes = 30;
        d.folder.push_str(&"x".repeat(MAX_SETTINGS_BYTES as usize));
        assert!(save_options(&path, auth, Some(d)).is_err());
        assert_eq!(fs::read(&path)?, prior);
        assert_eq!(load(&path)?.cookie_ttl_minutes, 60);
        let restored = destination(&path)?.ok_or("missing destination")?;
        assert_eq!(Path::new(&restored.folder), dir.path());
        assert!(restored.prevent_sleep && !restored.notify_download);
        assert_eq!(restored.rate, 8);
        for bad in [
            "{",
            "[]",
            r#"{"destination":null}"#,
            r#"{"mode":"browser"}"#,
        ] {
            fs::write(&path, bad)?;
            assert!(save(&path, DownloadAuthSettings::default()).is_err());
            assert_eq!(fs::read_to_string(&path)?, bad);
        }
        Ok(())
    }

    #[test]
    fn pasted_cookie_replaces_only_after_successful_save() -> Result<(), Box<dyn std::error::Error>>
    {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("download-auth.json");
        let previous = DownloadAuthSettings::default();
        let settings = DownloadAuthSettings {
            mode: CookieMode::File,
            ..Default::default()
        };
        let destination = Destination {
            folder: dir.path().display().to_string(),
            rate: 0,
            prevent_sleep: false,
            notify_download: false,
        };
        let text = "# Netscape HTTP Cookie File\n#HttpOnly_.example.test\tTRUE\t/\tTRUE\t0\tdemo\tfixture-value\n";
        let saved = save_options_with_pasted_cookie(
            &path,
            &previous,
            settings.clone(),
            destination.clone(),
            Some(text),
        )?;
        let first = saved.cookie_file.as_ref().ok_or("missing cookie path")?;
        assert_eq!(fs::read_to_string(first)?, text);
        assert!(!fs::read_to_string(&path)?.contains("fixture-value"));
        assert_eq!(load(&path)?, saved);
        assert_eq!(
            save_options_with_pasted_cookie(
                &path,
                &saved,
                settings.clone(),
                destination.clone(),
                None,
            )?,
            saved
        );
        assert!(
            save_options_with_pasted_cookie(
                &path,
                &saved,
                settings.clone(),
                destination.clone(),
                Some("Cookie: demo=invalid"),
            )
            .is_err()
        );
        assert_eq!(load(&path)?, saved);
        assert!(first.exists());
        let replacement =
            save_options_with_pasted_cookie(&path, &saved, settings, destination, Some(text))?;
        assert_ne!(replacement.cookie_file, saved.cookie_file);
        assert!(!first.exists());
        Ok(())
    }

    #[test]
    fn validates_modes_and_clears_unused_fields() {
        let off = DownloadAuthSettings {
            mode: CookieMode::Off,
            browser: Some(Browser::Chrome),
            profile: Some("Default".into()),
            cookie_file: Some(PathBuf::from("/tmp/cookies.txt")),
            ..Default::default()
        }
        .validate();
        assert_eq!(off, Ok(DownloadAuthSettings::default()));
        assert!(
            DownloadAuthSettings {
                mode: CookieMode::Browser,
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        assert!(
            DownloadAuthSettings {
                mode: CookieMode::File,
                cookie_file: Some(PathBuf::from("relative.txt")),
                ..Default::default()
            }
            .validate()
            .is_err()
        );
        let browser = DownloadAuthSettings {
            mode: CookieMode::Browser,
            browser: Some(Browser::Chrome),
            profile: Some("Profile 1".into()),
            ..Default::default()
        }
        .validate();
        assert_eq!(
            browser.ok().map(|settings| settings.cookie_file),
            Some(None)
        );
    }

    #[test]
    fn saves_and_loads_file_mode() -> Result<(), Box<dyn std::error::Error>> {
        let root = tempfile::tempdir()?;
        let path = root.path().join("download-auth.json");
        let cookie = root.path().join("cookies.txt");
        fs::write(&cookie, b"# Netscape HTTP Cookie File\n")?;
        let saved = save(
            &path,
            DownloadAuthSettings {
                mode: CookieMode::File,
                cookie_file: Some(cookie.clone()),
                ..Default::default()
            },
        );
        assert!(
            saved
                .as_ref()
                .is_ok_and(|saved| saved.mode == CookieMode::File)
        );
        let loaded = load(&path);
        assert!(saved.is_ok() && loaded.is_ok());
        if let (Ok(saved), Ok(loaded)) = (saved, loaded) {
            assert_eq!(loaded, saved);
        }
        fs::write(&path, b"{bad")?;
        assert_eq!(load(&path), Err("download_auth_storage"));
        Ok(())
    }

    #[test]
    fn defaults_cookie_lifetime_for_legacy_settings() -> Result<(), Box<dyn std::error::Error>> {
        let legacy: DownloadAuthSettings =
            serde_json::from_str(r#"{"mode":"browser","browser":"chrome"}"#)?;
        assert_eq!(legacy.cookie_ttl_minutes, 7 * 24 * 60);
        let custom = DownloadAuthSettings {
            cookie_ttl_minutes: 10,
            ..Default::default()
        }
        .validate()?;
        assert_eq!(custom.cookie_ttl_minutes, 10);
        let week = DownloadAuthSettings {
            cookie_ttl_minutes: 10080,
            ..Default::default()
        }
        .validate()?;
        assert_eq!(week.cookie_ttl_minutes, 10080);
        let month = DownloadAuthSettings {
            cookie_ttl_minutes: MAX_COOKIE_TTL_MINUTES,
            ..Default::default()
        }
        .validate()?;
        assert_eq!(month.cookie_ttl_minutes, MAX_COOKIE_TTL_MINUTES);
        let invalid = DownloadAuthSettings {
            cookie_ttl_minutes: 0,
            ..Default::default()
        }
        .validate()?;
        assert_eq!(invalid.cookie_ttl_minutes, 7 * 24 * 60);
        let too_long = DownloadAuthSettings {
            cookie_ttl_minutes: MAX_COOKIE_TTL_MINUTES + 1,
            ..Default::default()
        }
        .validate()?;
        assert_eq!(too_long.cookie_ttl_minutes, 7 * 24 * 60);
        Ok(())
    }
}
