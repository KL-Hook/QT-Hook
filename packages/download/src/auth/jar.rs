//! B 站浏览器 Cookie 导出、登录状态检查与自动刷新。
use super::{
    Browser, CookieMode, DownloadAuthSettings,
    browser::browser_selector,
    cookies::{cookie_domain_matches, cookie_header_from_text, filter_cookie_jar},
    detect_browsers,
};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::Stdio,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tokio::io::AsyncReadExt;
use url::Url;

const AUTH_COOKIE_NAMES: [&str; 3] = ["SESSDATA", "bili_jct", "DedeUserID"];
const STDERR_LIMIT: u64 = 16 * 1024;
/// 距离过期不足该时间即重新从浏览器导出，避免使用即将失效的登录状态。
const EXPIRY_SKEW: Duration = Duration::from_secs(5 * 60);
/// 浏览器未导出到登录 Cookie 时，间隔多久再次尝试导出。
const ANONYMOUS_RETRY: Duration = Duration::from_secs(5 * 60);
const DB_MTIME_TOLERANCE: Duration = Duration::from_secs(1);

/// B 站登录状态或播放权限提示。
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
pub enum CookieIssue {
    /// 浏览器加密的 Cookie 无法解密（Windows 上新版 Edge/Chrome 常见）。
    Decrypt,
    /// Cookie 数据库被浏览器占用或无法复制。
    Locked,
    /// 找不到所选浏览器配置文件的 Cookie 数据库。
    MissingProfile,
    /// 其他导出失败。
    Failed,
    /// 导出成功但没有可用的 B 站登录 Cookie。
    NotLoggedIn,
    PreviewOnly,
    Restricted,
    LoginUnknown,
}

impl CookieIssue {
    pub(crate) fn blocks_browser_retry(self) -> bool {
        cfg!(windows)
            && matches!(
                self,
                Self::Decrypt | Self::Locked | Self::MissingProfile | Self::Failed
            )
    }
}

/// 根据 yt-dlp 输出判断浏览器 Cookie 导出失败的原因。
fn classify_export_issue(stderr: &str) -> Option<CookieIssue> {
    let text = stderr.to_ascii_lowercase();
    let decrypt = text.contains("unknown cookie version")
        || text.contains("could not be decrypted")
        || text.contains("cannot decrypt")
        || text.contains("no key found")
        || text.contains("app-bound encryption")
        || text.contains("app bound encryption")
        || ((text.contains("failed to decrypt") || text.contains("could not decrypt"))
            && (text.contains("dpapi") || text.contains("cookie")));
    if decrypt {
        return Some(CookieIssue::Decrypt);
    }
    if text.contains("could not copy") && text.contains("cookie") && text.contains("database") {
        return Some(CookieIssue::Locked);
    }
    if (text.contains("could not find") || text.contains("no such file"))
        && (text.contains("cookies database") || text.contains("cookie database"))
    {
        return Some(CookieIssue::MissingProfile);
    }
    if text.contains("failed to load cookies") || text.contains("failed to read cookies") {
        return Some(CookieIssue::Failed);
    }
    None
}

fn export_failure(issue: Option<CookieIssue>, success: bool) -> Option<CookieIssue> {
    issue.or((!success).then_some(CookieIssue::Failed))
}

fn state_issue(state: LoginState) -> Option<CookieIssue> {
    match state {
        LoginState::LoggedIn { .. } => None,
        LoginState::Anonymous | LoginState::Expired => Some(CookieIssue::NotLoggedIn),
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum LoginState {
    LoggedIn { expires_at: Option<u64> },
    Anonymous,
    Expired,
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or(0)
}

fn cookie_fields(line: &str) -> Option<(&str, u64, &str, &str)> {
    let line = line.trim_end_matches('\r');
    let data = match line.strip_prefix("#HttpOnly_") {
        Some(rest) => rest,
        None if line.starts_with('#') => return None,
        None => line,
    };
    let mut fields = data.split('\t');
    let domain = fields.next()?;
    fields.next()?;
    fields.next()?;
    fields.next()?;
    let expiry = fields.next()?.trim().parse::<u64>().ok()?;
    let name = fields.next()?;
    let value = fields.next()?;
    Some((domain, expiry, name, value))
}

fn bilibili_login_state_at(text: &str, now: u64) -> LoginState {
    let mut sessdata_expiry = None;
    let mut earliest_expiry = None;
    let mut expired = false;
    for line in text.lines() {
        let Some((domain, expiry, name, value)) = cookie_fields(line) else {
            continue;
        };
        if !cookie_domain_matches(domain, "bilibili.com") || name.is_empty() || value.is_empty() {
            continue;
        }
        if AUTH_COOKIE_NAMES.contains(&name) && expiry > 0 {
            if expiry <= now + EXPIRY_SKEW.as_secs() {
                expired = true;
            }
            earliest_expiry =
                Some(earliest_expiry.map_or(expiry, |current: u64| current.min(expiry)));
        }
        if name == "SESSDATA" {
            sessdata_expiry = Some(expiry);
        }
    }
    let Some(expiry) = sessdata_expiry else {
        return LoginState::Anonymous;
    };
    if expired {
        return LoginState::Expired;
    }
    LoginState::LoggedIn {
        expires_at: earliest_expiry.or((expiry > 0).then_some(expiry)),
    }
}

fn bilibili_login_state(text: &str) -> LoginState {
    bilibili_login_state_at(text, unix_now())
}

fn jar_fresh(age: Duration, state: LoginState, db_newer: bool, ttl: Duration) -> bool {
    if age >= ttl || db_newer {
        return false;
    }
    match state {
        LoginState::LoggedIn { .. } => true,
        LoginState::Anonymous => age < ANONYMOUS_RETRY,
        LoginState::Expired => false,
    }
}

fn inspect_jar(path: &Path) -> Option<(Duration, LoginState)> {
    let meta = fs::metadata(path).ok()?;
    if !meta.is_file() {
        return None;
    }
    let age = meta.modified().ok()?.elapsed().ok()?;
    let text = fs::read_to_string(path).ok()?;
    Some((age, bilibili_login_state(&text)))
}

fn usable_cache_after_failure(path: &Path, ttl: Duration) -> Option<PathBuf> {
    inspect_jar(path)
        .filter(|(age, state)| *age < ttl && matches!(state, LoginState::LoggedIn { .. }))
        .map(|_| path.to_owned())
}

fn has_cookie_lines(jar: &str) -> bool {
    jar.lines().any(|line| cookie_fields(line).is_some())
}

fn newest_modified(path: &Path) -> Option<SystemTime> {
    let mut newest = fs::metadata(path).and_then(|meta| meta.modified()).ok()?;
    for suffix in ["-wal", "-journal"] {
        let mut name = path.as_os_str().to_os_string();
        name.push(suffix);
        if let Ok(modified) = fs::metadata(PathBuf::from(name)).and_then(|meta| meta.modified())
            && modified > newest
        {
            newest = modified;
        }
    }
    Some(newest)
}

/// 浏览器 Cookie 数据库在导出后被更新时，缓存视为过期。
fn browser_db_newer(selector: &str, jar: &Path) -> bool {
    let Some((name, profile)) = selector.split_once(':') else {
        return false;
    };
    let browser_name = name.split_once('+').map_or(name, |(browser, _)| browser);
    let Ok(browser) = browser_name.parse::<Browser>() else {
        return false;
    };
    let Some(database) = super::browser::cookie_database(browser, Path::new(profile)) else {
        return false;
    };
    let (Some(db_mtime), Some(jar_mtime)) = (newest_modified(&database), newest_modified(jar))
    else {
        return false;
    };
    db_mtime > jar_mtime + DB_MTIME_TOLERANCE
}

fn cache_directory() -> PathBuf {
    std::env::temp_dir().join("qt-hook-cookies")
}

fn jar_path(key: &str) -> PathBuf {
    let digest = Sha256::digest(key.as_bytes());
    let name = digest
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    cache_directory().join(format!("{name}.txt"))
}

fn store_jar(key: String, text: &str) -> Option<PathBuf> {
    let directory = cache_directory();
    fs::create_dir_all(&directory).ok()?;
    let path = jar_path(&key);
    let mut file = tempfile::NamedTempFile::new_in(&directory).ok()?;
    file.write_all(text.as_bytes()).ok()?;
    file.as_file().sync_all().ok()?;
    file.persist(&path).ok()?;
    Some(path)
}

/// B 站临时文件在配置有效期内复用；登录 Cookie 临近过期、缺失或浏览器已更新 Cookie 时自动重新导出。
pub(super) async fn bilibili_jar_with_issue(
    settings: &DownloadAuthSettings,
    tools: &Path,
    force: bool,
) -> (Option<PathBuf>, Option<CookieIssue>) {
    let selector = match browser_selector(settings, &detect_browsers()) {
        Ok(selector) => selector,
        Err("download_auth_invalid_profile" | "download_auth_browser_unavailable") => {
            return (None, Some(CookieIssue::MissingProfile));
        }
        Err(_) => return (None, Some(CookieIssue::Failed)),
    };
    let key = format!("bilibili.com|{selector}");
    let path = jar_path(&key);
    if !force
        && let Some((age, state)) = inspect_jar(&path)
        && jar_fresh(
            age,
            state,
            browser_db_newer(&selector, &path),
            settings.cookie_ttl(),
        )
    {
        return (Some(path), state_issue(state));
    }
    #[cfg(not(target_os = "windows"))]
    let native_issue = None;
    #[cfg(target_os = "windows")]
    let native_issue = if let Some((browser, profile)) = selector.split_once(':')
        && let Ok(browser @ (Browser::Edge | Browser::Chrome)) = browser.parse::<Browser>()
    {
        match super::native_cookie_windows::export_chromium_cookie_jar(
            browser,
            profile.into(),
            "bilibili.com",
        )
        .await
        {
            Ok(text) => {
                let state = bilibili_login_state(&text);
                if let Some(stored) = store_jar(key.clone(), &text) {
                    return (Some(stored), state_issue(state));
                }
                Some(CookieIssue::Failed)
            }
            Err(error) => {
                tracing::debug!(%error, browser = browser.as_str(), "Chromium 原生 Cookie 导出失败，回退到 yt-dlp");
                Some(error.issue())
            }
        }
    } else {
        None
    };
    #[cfg(target_os = "linux")]
    if let Some((browser_name, profile)) = selector.split_once(':')
        && browser_name.ends_with("+gnomekeyring")
    {
        let browser_name = browser_name.trim_end_matches("+gnomekeyring");
        if matches!(
            browser_name,
            "brave" | "chrome" | "chromium" | "edge" | "opera" | "vivaldi" | "whale"
        ) {
            if let Ok(text) = super::native_cookie::export_chromium_cookie_jar(
                browser_name,
                Path::new(profile),
                "bilibili.com",
            )
            .await
            {
                let filtered = filter_cookie_jar(&text, "bilibili.com");
                let state = bilibili_login_state(&filtered);
                if let Some(stored) = store_jar(key.clone(), &filtered) {
                    let issue = match state {
                        LoginState::LoggedIn { .. } => None,
                        LoginState::Anonymous | LoginState::Expired => {
                            Some(CookieIssue::NotLoggedIn)
                        }
                    };
                    return (Some(stored), issue);
                }
            }
        }
    }
    let fallback_unavailable = || {
        let cached =
            native_issue.and_then(|_| usable_cache_after_failure(&path, settings.cookie_ttl()));
        (cached, native_issue.or(Some(CookieIssue::Failed)))
    };
    let Ok(mut raw) = tempfile::Builder::new().suffix(".txt").tempfile() else {
        return fallback_unavailable();
    };
    if raw.write_all(b"# Netscape HTTP Cookie File\n").is_err() {
        return fallback_unavailable();
    }
    let raw_path = raw.path().to_path_buf();
    let Ok(mut cmd) = crate::downloader(tools).await else {
        return fallback_unavailable();
    };
    cmd.args([
        "--ignore-config",
        "--skip-download",
        "--flat-playlist",
        "--quiet",
        "--socket-timeout",
        "10",
        "--cookies-from-browser",
        &selector,
        "--cookies",
    ])
    .arg(&raw_path)
    .args(["--", "https://www.bilibili.com/"]);
    cmd.stdout(Stdio::null()).stderr(Stdio::piped());
    let Some(mut child) = cmd.spawn().ok() else {
        return fallback_unavailable();
    };
    let mut pipe = child.stderr.take();
    let mut stderr = Vec::new();
    let wait = async {
        if let Some(pipe) = pipe.as_mut() {
            let _ = (&mut *pipe)
                .take(STDERR_LIMIT)
                .read_to_end(&mut stderr)
                .await;
        }
        child.wait().await.ok()
    };
    let result = tokio::time::timeout(Duration::from_secs(20), wait).await;
    let status = match result {
        Ok(status) => status,
        Err(_) => {
            let _ = child.kill().await;
            let _ = child.wait().await;
            None
        }
    };
    let issue = classify_export_issue(&String::from_utf8_lossy(&stderr));
    let text = fs::read_to_string(&raw_path).unwrap_or_default();
    let filtered = filter_cookie_jar(&text, "bilibili.com");
    let state = bilibili_login_state(&filtered);
    if cfg!(windows) && !matches!(state, LoginState::LoggedIn { .. }) {
        let success = status.is_some_and(|status| status.success());
        let issue = if success && has_cookie_lines(&filtered) {
            issue
        } else {
            issue.or(native_issue)
        };
        if let Some(issue) = export_failure(issue, success) {
            return (
                usable_cache_after_failure(&path, settings.cookie_ttl()),
                Some(issue),
            );
        }
    }
    if !has_cookie_lines(&filtered)
        && !status.is_some_and(|status| status.success())
        && path.is_file()
    {
        // 导出失败时保留旧缓存，避免临时错误清空已有 Cookie。
        let previous = inspect_jar(&path)
            .map(|(_, state)| state_issue(state))
            .unwrap_or(None);
        return (Some(path), issue.or(previous));
    }
    let stored = store_jar(key, &filtered);
    if cfg!(windows) && stored.is_none() {
        return (None, Some(CookieIssue::Failed));
    }
    let issue = match state {
        LoginState::LoggedIn { .. } => None,
        LoginState::Anonymous | LoginState::Expired => issue.or(Some(CookieIssue::NotLoggedIn)),
    };
    (stored, issue)
}

/// 获取 B 站 Cookie 请求头；浏览器模式按有效期与 Cookie 过期时间自动刷新。
pub async fn bilibili_cookie_header(
    settings: &DownloadAuthSettings,
    tools: &Path,
    url: &Url,
) -> Option<String> {
    bilibili_cookie_header_with_issue(settings, tools, url)
        .await
        .0
}

/// 获取 B 站 Cookie 请求头，并返回浏览器导出 Cookie 失败的原因。
pub async fn bilibili_cookie_header_with_issue(
    settings: &DownloadAuthSettings,
    tools: &Path,
    url: &Url,
) -> (Option<String>, Option<CookieIssue>) {
    bilibili_cookie_header_with_issue_force(settings, tools, url, false).await
}

pub async fn bilibili_cookie_header_with_issue_force(
    settings: &DownloadAuthSettings,
    tools: &Path,
    _url: &Url,
    force: bool,
) -> (Option<String>, Option<CookieIssue>) {
    match settings.mode {
        CookieMode::Off => (None, None),
        CookieMode::File => {
            let Some(path) = settings.cookie_file.as_deref() else {
                return (None, Some(CookieIssue::Failed));
            };
            (
                super::cookies::file_cookie_header(path, "bilibili.com"),
                None,
            )
        }
        CookieMode::Browser => {
            let (jar, issue) = bilibili_jar_with_issue(settings, tools, force).await;
            let header = jar
                .and_then(|jar| fs::read_to_string(&jar).ok())
                .and_then(|text| cookie_header_from_text(&text, "bilibili.com"));
            (header, issue)
        }
    }
}

/// 强制重新从浏览器导出 B 站 Cookie，用于清晰度探测发现登录状态失效时自动恢复。
pub async fn refresh_bilibili_cookie(
    settings: &DownloadAuthSettings,
    tools: &Path,
) -> Option<String> {
    refresh_bilibili_cookie_with_issue(settings, tools).await.0
}

/// 强制重新导出 B 站 Cookie，并返回导出失败的原因。
pub async fn refresh_bilibili_cookie_with_issue(
    settings: &DownloadAuthSettings,
    tools: &Path,
) -> (Option<String>, Option<CookieIssue>) {
    if settings.mode != CookieMode::Browser {
        return (None, None);
    }
    let (jar, issue) = bilibili_jar_with_issue(settings, tools, true).await;
    let header = jar
        .and_then(|jar| fs::read_to_string(&jar).ok())
        .and_then(|text| cookie_header_from_text(&text, "bilibili.com"));
    (header, issue)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn separates_export_failure_from_success_without_login() {
        assert_eq!(export_failure(None, true), None);
        assert_eq!(export_failure(None, false), Some(CookieIssue::Failed));
        for (message, issue) in [
            ("ERROR: Failed to decrypt with DPAPI", CookieIssue::Decrypt),
            (
                "ERROR: Could not copy Edge cookie database",
                CookieIssue::Locked,
            ),
            (
                "ERROR: could not find Edge cookie database",
                CookieIssue::MissingProfile,
            ),
            ("WARNING: App-Bound Encryption", CookieIssue::Decrypt),
            ("ERROR: Failed to read cookies", CookieIssue::Failed),
        ] {
            assert_eq!(
                export_failure(classify_export_issue(message), false),
                Some(issue)
            );
            assert_eq!(issue.blocks_browser_retry(), cfg!(windows));
        }
        assert!(!CookieIssue::NotLoggedIn.blocks_browser_retry());
        assert!(!CookieIssue::LoginUnknown.blocks_browser_retry());
    }

    #[test]
    fn failed_refresh_keeps_only_usable_cached_login() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("cache.txt");
        let jar = "# Netscape HTTP Cookie File\n#HttpOnly_.bilibili.com\tTRUE\t/\tTRUE\t0\tSESSDATA\ttest\n";
        fs::write(&path, jar)?;
        assert!(has_cookie_lines(jar));
        assert_eq!(
            usable_cache_after_failure(&path, Duration::from_secs(60)),
            Some(path.clone())
        );
        assert_eq!(usable_cache_after_failure(&path, Duration::ZERO), None);
        assert_eq!(fs::read_to_string(&path)?, jar);
        Ok(())
    }

    #[test]
    fn detects_login_state_and_cookie_expiry() {
        let now = 1_700_000_000u64;
        let header = "# Netscape HTTP Cookie File\n";
        let logged = format!(
            "{header}.bilibili.com\tTRUE\t/\tTRUE\t{}\tSESSDATA\tabc\n\
             .bilibili.com\tTRUE\t/\tTRUE\t{}\tbili_jct\txyz\n",
            now + 86_400,
            now + 3_600
        );
        assert_eq!(
            bilibili_login_state_at(&logged, now),
            LoginState::LoggedIn {
                expires_at: Some(now + 3_600)
            }
        );
        let near = format!(
            "{header}.bilibili.com\tTRUE\t/\tTRUE\t{}\tSESSDATA\tabc\n",
            now + 60
        );
        assert_eq!(bilibili_login_state_at(&near, now), LoginState::Expired);
        let expired = format!(
            "{header}.bilibili.com\tTRUE\t/\tTRUE\t{}\tSESSDATA\tabc\n",
            now - 1
        );
        assert_eq!(bilibili_login_state_at(&expired, now), LoginState::Expired);
        let anonymous = format!(
            "{header}.bilibili.com\tTRUE\t/\tTRUE\t{}\tbuvid3\tabc\n",
            now + 86_400
        );
        assert_eq!(
            bilibili_login_state_at(&anonymous, now),
            LoginState::Anonymous
        );
        let session = format!("{header}.bilibili.com\tTRUE\t/\tTRUE\t0\tSESSDATA\tabc\n");
        assert_eq!(
            bilibili_login_state_at(&session, now),
            LoginState::LoggedIn { expires_at: None }
        );
    }

    #[test]
    fn classifies_browser_cookie_export_issues() {
        assert_eq!(
            classify_export_issue("WARNING: unknown cookie version: \"b'v20'\""),
            Some(CookieIssue::Decrypt)
        );
        assert_eq!(
            classify_export_issue("WARNING: Failed to decrypt with DPAPI"),
            Some(CookieIssue::Decrypt)
        );
        assert_eq!(
            classify_export_issue("ERROR: could not copy Chrome cookie database"),
            Some(CookieIssue::Locked)
        );
        assert_eq!(
            classify_export_issue("ERROR: could not find chrome cookies database in /tmp"),
            Some(CookieIssue::MissingProfile)
        );
        assert_eq!(classify_export_issue("WARNING: something else"), None);
    }

    #[test]
    fn refreshes_stale_or_anonymous_jar() {
        let ttl = Duration::from_secs(7 * 24 * 3600);
        let logged = LoginState::LoggedIn { expires_at: None };
        assert!(jar_fresh(Duration::from_secs(60), logged, false, ttl));
        assert!(!jar_fresh(ttl, logged, false, ttl));
        assert!(!jar_fresh(Duration::from_secs(60), logged, true, ttl));
        assert!(jar_fresh(
            Duration::from_secs(60),
            LoginState::Anonymous,
            false,
            ttl
        ));
        assert!(!jar_fresh(
            Duration::from_secs(60),
            LoginState::Expired,
            false,
            ttl
        ));
    }
}
