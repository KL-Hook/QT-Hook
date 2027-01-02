//! 浏览器与配置文件的探测（含各平台安装位置与 profile 解析）。
use serde::Serialize;
use std::{
    fs::{self, File},
    io::Read,
    path::{Path, PathBuf},
};

use super::{Browser, DownloadAuthSettings, validate_profile};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DetectedBrowser {
    pub browser: Browser,
    pub profiles: Vec<BrowserProfile>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct BrowserProfile {
    pub value: String,
    pub label: String,
}

pub(super) fn cookie_database(browser: Browser, path: &Path) -> Option<PathBuf> {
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

pub(super) fn browser_profiles(browser: Browser, root: &Path) -> Vec<BrowserProfile> {
    let mut profiles = Vec::new();
    let mut add = |path: &Path, label: Option<&str>| {
        if let Some(value) = path.to_str()
            && path.is_absolute()
            && validate_profile(value).is_ok()
            // yt-dlp expands environment variables in profile paths.
            && !value.contains('$')
            && (!cfg!(windows) || !value.contains('%'))
            && path.is_dir()
            && !profiles
                .iter()
                .any(|profile: &BrowserProfile| Path::new(&profile.value) == Path::new(value))
        {
            let folder = path
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or(value);
            let label = match label.filter(|name| !name.is_empty() && *name != folder) {
                Some(name) => format!("{folder} ({name})"),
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
    } else if browser != Browser::Safari {
        let preferences_name = |path: &Path| {
            let file = File::open(path.join("Preferences")).ok()?;
            let prefs: serde_json::Value =
                serde_json::from_reader(file.take(4 * 1024 * 1024)).ok()?;
            prefs["profile"]["name"].as_str().map(str::to_owned)
        };
        // Opera 等浏览器也可能直接把用户数据根目录当作 Profile。
        if root.join("Preferences").is_file() {
            add(root, preferences_name(root).as_deref());
        }
        if let Ok(entries) = fs::read_dir(root) {
            for entry in entries.flatten().take(512) {
                let path = entry.path();
                if !matches!(
                    entry.file_name().to_str(),
                    Some("System Profile" | "Guest Profile")
                ) && path.join("Preferences").is_file()
                {
                    add(&path, preferences_name(&path).as_deref());
                }
            }
        }
    }
    if browser != Browser::Firefox {
        profiles.sort_by(|a, b| {
            let is_default = |profile: &BrowserProfile| {
                Path::new(&profile.value).file_name() == Some(std::ffi::OsStr::new("Default"))
            };
            is_default(b)
                .cmp(&is_default(a))
                .then_with(|| {
                    Path::new(&a.value)
                        .file_name()
                        .cmp(&Path::new(&b.value).file_name())
                })
                .then_with(|| a.value.cmp(&b.value))
        });
    }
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

pub fn detect_browsers() -> Vec<DetectedBrowser> {
    #[cfg(target_os = "linux")]
    use Browser::*;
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
            Some(DetectedBrowser { browser, profiles })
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
        .filter(|(_, _, installed)| *installed)
        .map(|(browser, root, _)| DetectedBrowser {
            browser,
            profiles: browser_profiles(browser, &root),
        })
        .collect()
}

pub(super) fn browser_selector(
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
        entry.profiles.first()
    }
    .ok_or("download_auth_invalid_profile")?;
    #[cfg(target_os = "linux")]
    if matches!(
        browser,
        Browser::Brave
            | Browser::Chrome
            | Browser::Chromium
            | Browser::Edge
            | Browser::Opera
            | Browser::Vivaldi
            | Browser::Whale
    ) {
        return Ok(format!(
            "{}+gnomekeyring:{}",
            browser.as_str(),
            profile.value
        ));
    }
    Ok(format!("{}:{}", browser.as_str(), profile.value))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    #[test]
    fn firefox_snap_launcher_requires_snap_installation() -> Result<(), Box<dyn std::error::Error>>
    {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("firefox");
        fs::write(&path, b"#!/bin/sh\nexec /snap/bin/firefox \"$@\"\n")?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755))?;
        assert!(!linux_browser_executable(&path, Browser::Firefox, false));
        assert!(linux_browser_executable(&path, Browser::Firefox, true));
        Ok(())
    }

    #[test]
    fn firefox_profiles_resolve_relative_and_external_paths()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let root = dir.path().join("firefox");
        let relative = root.join("Profiles/abc.default-release");
        let external = dir.path().join("external profile");
        for path in [&relative, &external] {
            fs::create_dir_all(path)?;
        }
        fs::write(
            root.join("profiles.ini"),
            format!(
                "[Profile0]\nName=Default\nIsRelative=1\nPath=Profiles/abc.default-release\n[Profile1]\nName=Work\nIsRelative=0\nPath={}\n[Profile2]\nName=Deleted\nIsRelative=1\nPath=Profiles/stale\n",
                external.display()
            ),
        )?;
        let profiles = browser_profiles(Browser::Firefox, &root);
        assert_eq!(profiles.len(), 2);
        assert_eq!(profiles[0].value, relative.to_str().unwrap_or_default());
        assert_eq!(profiles[1].value, external.to_str().unwrap_or_default());
        Ok(())
    }

    #[test]
    fn browser_selector_resolves_real_profiles_and_rejects_stale_ones()
    -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let profile = dir.path().join("Profile 1");
        fs::create_dir_all(profile.join("Network"))?;
        fs::write(profile.join("Network/Cookies"), [])?;
        fs::write(
            profile.join("Preferences"),
            r#"{"profile":{"name":"Work"}}"#,
        )?;
        for name in ["Default", "Guest Profile", "System Profile"] {
            let path = dir.path().join(name);
            fs::create_dir(&path)?;
            fs::write(path.join("Preferences"), "{}")?;
        }
        let profiles = browser_profiles(Browser::Chrome, dir.path());
        assert_eq!(profiles.len(), 2);
        assert_eq!(profiles[0].label, "Default");
        assert_eq!(profiles[1].label, "Profile 1 (Work)");
        let detected = [DetectedBrowser {
            browser: Browser::Chrome,
            profiles,
        }];
        let mut settings = DownloadAuthSettings {
            mode: super::super::CookieMode::Browser,
            browser: Some(Browser::Chrome),
            profile: Some("Profile 1".into()),
            ..Default::default()
        };
        #[cfg(target_os = "linux")]
        let expected = format!("chrome+gnomekeyring:{}", profile.display());
        #[cfg(not(target_os = "linux"))]
        let expected = format!("chrome:{}", profile.display());
        assert_eq!(
            browser_selector(&settings, &detected).ok().as_deref(),
            Some(expected.as_str())
        );
        settings.profile = None;
        assert!(
            browser_selector(&settings, &detected)?.ends_with(
                dir.path()
                    .join("Default")
                    .to_str()
                    .ok_or("invalid fixture path")?
            )
        );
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
        Ok(())
    }
}
