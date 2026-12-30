//! Cookie 文件校验、请求头提取与 yt-dlp 参数注入。
use super::{CookieMode, DownloadAuthSettings, browser::browser_selector, detect_browsers};
use std::{
    borrow::Cow,
    collections::HashMap,
    fmt::Write as _,
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;
use tokio::process::Command;
use url::Url;

const MAX_COOKIE_BYTES: u64 = 8 * 1024 * 1024;

const INVALID_COOKIE: &str = "download_auth_invalid_file";

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExportedCookie {
    domain: String,
    path: String,
    name: String,
    value: String,
    secure: bool,
    http_only: bool,
    host_only: Option<bool>,
    session: Option<bool>,
    expiration_date: Option<f64>,
}

pub(super) fn validate_pasted_cookie(text: &str) -> Result<Cow<'_, str>, &'static str> {
    if text.len() as u64 > MAX_COOKIE_BYTES || text.contains('\0') {
        return Err(INVALID_COOKIE);
    }
    let text = text.trim_start_matches('\u{feff}').trim_start();
    if !text.starts_with('[') {
        return validate_netscape(text).map(Cow::Borrowed);
    }

    let cookies: Vec<ExportedCookie> = serde_json::from_str(text).map_err(|_| INVALID_COOKIE)?;
    let mut jar = String::from("# Netscape HTTP Cookie File\n");
    for cookie in cookies {
        let host = cookie.domain.strip_prefix('.').unwrap_or(&cookie.domain);
        if host.is_empty()
            || !host.split('.').all(|label| {
                !label.is_empty()
                    && label
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b == b'-')
            })
            || !cookie.path.starts_with('/')
            || cookie.name.is_empty()
            || cookie.name.contains(['=', ';', ' '])
            || cookie.value.contains(';')
            || [&cookie.path, &cookie.name, &cookie.value]
                .iter()
                .any(|field| field.chars().any(char::is_control))
        {
            return Err(INVALID_COOKIE);
        }
        let expiry = match (cookie.session, cookie.expiration_date) {
            (Some(true), _) | (_, None) => 0,
            (_, Some(value)) if (0.0..9_007_199_254_740_992.0).contains(&value) => {
                value.floor() as u64
            }
            _ => return Err(INVALID_COOKIE),
        };
        let subdomains = !cookie.host_only.unwrap_or(!cookie.domain.starts_with('.'));
        let flag = |value| if value { "TRUE" } else { "FALSE" };
        writeln!(
            jar,
            "{}{prefix}{host}\t{}\t{}\t{}\t{expiry}\t{}\t{}",
            if cookie.http_only { "#HttpOnly_" } else { "" },
            flag(subdomains),
            cookie.path,
            flag(cookie.secure),
            cookie.name,
            cookie.value,
            prefix = if subdomains { "." } else { "" },
        )
        .map_err(|_| INVALID_COOKIE)?;
        if jar.len() as u64 > MAX_COOKIE_BYTES {
            return Err(INVALID_COOKIE);
        }
    }
    validate_netscape(&jar)?;
    Ok(Cow::Owned(jar))
}

#[cfg(test)]
#[test]
fn imports_plain_json_and_rejects_unsupported_exports() -> Result<(), &'static str> {
    let json = r#"[
        {"domain":"example.com","hostOnly":false,"path":"/","name":"demo","value":"test","secure":true,"httpOnly":true,"expirationDate":1900000000.75},
        {"domain":"example.com","hostOnly":true,"path":"/account","name":"session","value":"test","secure":false,"httpOnly":false,"session":true}
    ]"#;
    let expected = "# Netscape HTTP Cookie File\n#HttpOnly_.example.com\tTRUE\t/\tTRUE\t1900000000\tdemo\ttest\nexample.com\tFALSE\t/account\tFALSE\t0\tsession\ttest\n";
    assert_eq!(validate_pasted_cookie(json)?, expected);
    assert_eq!(validate_pasted_cookie(expected)?, expected);
    let invalid = json.replace("\"test\"", r#""injected\tfield""#);
    assert!(validate_pasted_cookie(&invalid).is_err());
    assert!(validate_pasted_cookie("[]").is_err());
    assert!(
        validate_pasted_cookie(r#"{"url":"https://example.com","version":2,"data":"opaque"}"#)
            .is_err()
    );
    Ok(())
}

#[cfg(test)]
#[tokio::test]
async fn imported_cookie_reaches_preview_and_downloader() -> Result<(), Box<dyn std::error::Error>>
{
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("测试 Cookie.txt");
    let settings = DownloadAuthSettings {
        mode: CookieMode::File,
        cookie_file: Some(path.clone()),
        ..Default::default()
    };
    let netscape = "# Netscape HTTP Cookie File\r\n#HttpOnly_.bilibili.com\tTRUE\t/\tTRUE\t0\tSESSDATA\ttest\r\n";
    let json = r#"[{"domain":".bilibili.com","path":"/","name":"SESSDATA","value":"test","secure":true,"httpOnly":true,"session":true}]"#;
    let url = Url::parse("https://www.bilibili.com/")?;
    for input in [netscape, json] {
        let jar = validate_pasted_cookie(input)?;
        fs::write(&path, jar.as_bytes())?;
        assert_eq!(
            super::jar::bilibili_cookie_header(&settings, dir.path(), &url)
                .await
                .as_deref(),
            Some("SESSDATA=test")
        );
        let mut command = Command::new("yt-dlp");
        let copy = apply_cookie_args(&mut command, &settings, dir.path(), &url, false)
            .await?
            .ok_or("missing cookie copy")?;
        let args: Vec<_> = command.as_std().get_args().collect();
        assert_eq!(
            args,
            [std::ffi::OsStr::new("--cookies"), copy.path().as_os_str()]
        );
        assert_eq!(fs::read(&copy)?, jar.as_bytes());
        let copy_path = copy.path().to_owned();
        drop(copy);
        assert!(!copy_path.exists());
        assert!(path.exists());
    }
    Ok(())
}

fn validate_netscape(text: &str) -> Result<&str, &'static str> {
    let invalid = INVALID_COOKIE;
    let mut lines = text.lines();
    let header = lines.next().ok_or(invalid)?.trim_end();
    if !header.eq_ignore_ascii_case("# Netscape HTTP Cookie File") && header != "# HTTP Cookie File"
    {
        return Err(invalid);
    }
    let mut found = false;
    for line in lines {
        let line = match line.strip_prefix("#HttpOnly_") {
            Some(row) => row,
            None if line.starts_with('#') || line.trim().is_empty() => continue,
            None => line,
        };
        let fields: Vec<_> = line.split('\t').collect();
        let [
            domain,
            include_subdomains,
            path,
            secure,
            expiry,
            name,
            _value,
        ] = fields.as_slice()
        else {
            return Err(invalid);
        };
        if domain.is_empty()
            || !path.starts_with('/')
            || name.is_empty()
            || !matches!(*include_subdomains, "TRUE" | "FALSE")
            || !matches!(*secure, "TRUE" | "FALSE")
            || expiry.parse::<u64>().is_err()
        {
            return Err(invalid);
        }
        found = true;
    }
    if !found {
        return Err(invalid);
    }
    Ok(text)
}

pub(super) fn open_cookie_file(path: &Path) -> Result<BufReader<File>, &'static str> {
    let mut file = BufReader::new(File::open(path).map_err(|_| "download_auth_invalid_file")?);
    let mut header = Vec::new();
    file.by_ref()
        .take(64)
        .read_until(b'\n', &mut header)
        .map_err(|_| "download_auth_invalid_file")?;
    let header = String::from_utf8_lossy(&header);
    let header = header.trim_start_matches('\u{feff}').trim_end();
    if !header.starts_with("# HTTP Cookie File")
        && !header.starts_with("# Netscape HTTP Cookie File")
        && !header
            .to_ascii_lowercase()
            .starts_with("# netscape http cookie file")
    {
        return Err("download_auth_invalid_file");
    }
    file.seek(SeekFrom::Start(0))
        .map_err(|_| "download_auth_invalid_file")?;
    Ok(file)
}

/// `cookie_domain` 为 Cookie 域（可带前导点），`host` 为目标主机或域。
pub(super) fn cookie_domain_matches(cookie_domain: &str, host: &str) -> bool {
    let cookie_host = cookie_domain.trim_start_matches('.').to_ascii_lowercase();
    let host = host.trim_start_matches('.').to_ascii_lowercase();
    host == cookie_host || host.ends_with(&format!(".{cookie_host}"))
}

pub(super) fn cookie_header_from_text(text: &str, domain: &str) -> Option<String> {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).ok()?.as_secs();
    let mut order: Vec<String> = Vec::new();
    let mut values: HashMap<String, String> = HashMap::new();
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let line = match line.strip_prefix("#HttpOnly_") {
            Some(rest) => rest,
            None if line.starts_with('#') => continue,
            None => line,
        };
        let mut fields = line.split('\t');
        let (
            Some(cookie_domain),
            Some(_flag),
            Some(_path),
            Some(_secure),
            Some(expiry),
            Some(name),
            Some(value),
        ) = (
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
            fields.next(),
        )
        else {
            continue;
        };
        if !cookie_domain_matches(cookie_domain, domain) {
            continue;
        }
        if let Ok(expiry) = expiry.trim().parse::<u64>()
            && expiry > 0
            && expiry < now
        {
            continue;
        }
        if name.is_empty() || value.is_empty() {
            continue;
        }
        if !values.contains_key(name) {
            order.push(name.to_owned());
        }
        values.insert(name.to_owned(), value.to_owned());
    }
    if order.is_empty() {
        return None;
    }
    Some(
        order
            .into_iter()
            .filter_map(|name| values.get(&name).map(|value| format!("{name}={value}")))
            .collect::<Vec<_>>()
            .join("; "),
    )
}

pub(super) fn file_cookie_header(path: &Path, domain: &str) -> Option<String> {
    let file = File::open(path).ok()?;
    let mut text = String::new();
    file.take(MAX_COOKIE_BYTES).read_to_string(&mut text).ok()?;
    cookie_header_from_text(&text, domain)
}

/// 只保留目标域名的 Cookie 行，避免把其他站点的 Cookie 落盘。
pub(super) fn filter_cookie_jar(text: &str, host: &str) -> String {
    let mut filtered = String::from("# Netscape HTTP Cookie File\n");
    for line in text.lines() {
        let line = line.trim_end_matches('\r');
        let data = match line.strip_prefix("#HttpOnly_") {
            Some(rest) => rest,
            None if line.starts_with('#') => continue,
            None => line,
        };
        let Some(cookie_domain) = data.split('\t').next() else {
            continue;
        };
        if cookie_domain_matches(cookie_domain, host) {
            filtered.push_str(line);
            filtered.push('\n');
        }
    }
    filtered
}

/// 为 yt-dlp 注入 Cookie 参数；文件模式返回临时副本，调用方需保持其存活直到命令结束。
/// 浏览器模式下 B 站共用按有效期与 Cookie 过期时间自动刷新的 Cookie 文件，其余站点仍由 yt-dlp 直接读取浏览器。
pub async fn apply_cookie_args(
    command: &mut Command,
    settings: &DownloadAuthSettings,
    tools: &Path,
    url: &Url,
    force_cookie_refresh: bool,
) -> Result<Option<NamedTempFile>, &'static str> {
    match settings.mode {
        CookieMode::Off => Ok(None),
        CookieMode::Browser => {
            if crate::playlist::is_bilibili_host(url) {
                let (jar, issue) =
                    super::jar::bilibili_jar_with_issue(settings, tools, force_cookie_refresh)
                        .await;
                if let Some(jar) = jar {
                    command.arg("--cookies").arg(jar);
                    return Ok(None);
                }
                if issue.is_some_and(super::CookieIssue::blocks_browser_retry) {
                    return Err("download_auth_browser_read_failed");
                }
            }
            let selector = browser_selector(settings, &detect_browsers())?;
            command.args(["--cookies-from-browser", &selector]);
            Ok(None)
        }
        CookieMode::File => {
            let path = settings
                .cookie_file
                .as_ref()
                .ok_or("download_auth_file_required")?;
            open_cookie_file(path)?;
            let copy = tempfile::Builder::new()
                .suffix(".txt")
                .tempfile()
                .map_err(|_| "download_auth_storage")?;
            fs::copy(path, copy.path()).map_err(|_| "download_auth_invalid_file")?;
            command.arg("--cookies").arg(copy.path());
            Ok(Some(copy))
        }
    }
}

#[cfg(target_os = "linux")]
#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn filters_domains_expiry_and_http_only() -> Result<(), Box<dyn std::error::Error>> {
        let jar = "# Netscape HTTP Cookie File\n\
            .bilibili.com\tTRUE\t/\tTRUE\t4102444800\tSESSDATA\tabc\n\
            #HttpOnly_.bilibili.com\tTRUE\t/\tTRUE\t4102444800\tbili_jct\txyz\n\
            .bilibili.com\tTRUE\t/\tTRUE\t1\tOLD\texpired\n\
            .example.com\tTRUE\t/\tTRUE\t4102444800\tOTHER\tno\n\
            bilibili.com\tFALSE\t/\tTRUE\t0\tDedeUserID\t42\n";
        let header = cookie_header_from_text(jar, "bilibili.com");
        assert_eq!(
            header.as_deref(),
            Some("SESSDATA=abc; bili_jct=xyz; DedeUserID=42")
        );
        assert_eq!(
            cookie_header_from_text("# Netscape HTTP Cookie File\n", "bilibili.com"),
            None
        );
        assert!(cookie_domain_matches(".bilibili.com", "space.bilibili.com"));
        assert!(!cookie_domain_matches(".bilibili.com", "notbilibili.com"));
        Ok(())
    }

    #[test]
    fn filters_jar_to_target_domain_only() {
        let jar = "# Netscape HTTP Cookie File\n\
            .bilibili.com\tTRUE\t/\tTRUE\t0\tSESSDATA\tabc\n\
            #HttpOnly_.bilibili.com\tTRUE\t/\tTRUE\t0\tbili_jct\txyz\n\
            .youtube.com\tTRUE\t/\tTRUE\t0\tLOGIN_INFO\tsecret\n\
            # a comment\n";
        let filtered = filter_cookie_jar(jar, "bilibili.com");
        assert!(filtered.contains("SESSDATA\tabc"));
        assert!(filtered.contains("#HttpOnly_.bilibili.com"));
        assert!(!filtered.contains("youtube.com"));
        assert!(!filtered.contains("a comment"));
        assert_eq!(
            cookie_header_from_text(&filtered, "bilibili.com").as_deref(),
            Some("SESSDATA=abc; bili_jct=xyz")
        );
    }

    #[test]
    fn validates_and_reads_netscape_file() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let valid = dir.path().join("cookies.txt");
        let mut file = File::create(&valid)?;
        writeln!(file, "# Netscape HTTP Cookie File")?;
        writeln!(file, ".bilibili.com\tTRUE\t/\tTRUE\t0\tSESSDATA\tvalue")?;
        assert!(open_cookie_file(&valid).is_ok());
        assert_eq!(
            file_cookie_header(&valid, "bilibili.com").as_deref(),
            Some("SESSDATA=value")
        );
        let invalid = dir.path().join("bad.txt");
        fs::write(&invalid, b"not a cookie jar\n")?;
        assert_eq!(
            open_cookie_file(&invalid).err(),
            Some("download_auth_invalid_file")
        );
        Ok(())
    }
}
