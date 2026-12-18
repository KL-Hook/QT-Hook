//! Cookie 文件校验、请求头提取与 yt-dlp 参数注入。
use super::{
    Browser, CookieMode, DownloadAuthSettings, browser::browser_selector, detect_browsers,
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    process::Stdio,
    sync::Mutex,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tempfile::NamedTempFile;
use tokio::process::Command;
use url::Url;

const MAX_COOKIE_BYTES: u64 = 8 * 1024 * 1024;
const MAX_CACHED_JARS: usize = 4;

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
fn cookie_domain_matches(cookie_domain: &str, host: &str) -> bool {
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

fn file_cookie_header(path: &Path, domain: &str) -> Option<String> {
    let file = File::open(path).ok()?;
    let mut text = String::new();
    file.take(MAX_COOKIE_BYTES).read_to_string(&mut text).ok()?;
    cookie_header_from_text(&text, domain)
}

/// 只保留目标域名的 Cookie 行，避免把其他站点的 Cookie 落盘。
fn filter_cookie_jar(text: &str, host: &str) -> String {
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
/// 浏览器模式下 B 站请求共用 5 分钟缓存的 Cookie 文件，其余站点仍由 yt-dlp 直接读取浏览器。
pub async fn apply_cookie_args(
    command: &mut Command,
    settings: &DownloadAuthSettings,
    tools: &Path,
    url: &Url,
) -> Result<Option<NamedTempFile>, &'static str> {
    match settings.mode {
        CookieMode::Off => Ok(None),
        CookieMode::Browser => {
            if crate::playlist::is_bilibili_host(url)
                && let Some(jar) = bilibili_jar(settings, tools).await
            {
                command.arg("--cookies").arg(jar);
                return Ok(None);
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
            let copy = NamedTempFile::new().map_err(|_| "download_auth_storage")?;
            fs::copy(path, copy.path()).map_err(|_| "download_auth_invalid_file")?;
            command.arg("--cookies").arg(copy.path());
            Ok(Some(copy))
        }
    }
}

#[cfg(target_os = "linux")]
const SECRETSTORAGE_SHIM: &str = r#"try:
    from gi.repository import Gio, GLib
except Exception as error:
    raise ImportError(f"secretstorage shim unavailable: {error}")

_SERVICE = "org.freedesktop.secrets"
_ROOT = "/org/freedesktop/secrets"


def _call(bus, path, interface, method, parameters, reply):
    return bus.call_sync(
        _SERVICE, path, interface, method, parameters, reply,
        Gio.DBusCallFlags.NONE, 5000, None,
    )


class _Connection:
    def __init__(self, bus, session):
        self.bus = bus
        self.session = session

    def close(self):
        pass


class _Item:
    def __init__(self, connection, path):
        self.connection = connection
        self.path = path

    def get_label(self):
        return _call(
            self.connection.bus, self.path,
            "org.freedesktop.DBus.Properties", "Get",
            GLib.Variant("(ss)", ("org.freedesktop.Secret.Item", "Label")),
            GLib.VariantType.new("(v)"),
        ).unpack()[0]

    def get_secret(self):
        secret = _call(
            self.connection.bus, self.path,
            "org.freedesktop.Secret.Item", "GetSecret",
            GLib.Variant("(o)", (self.connection.session,)),
            GLib.VariantType.new("((oayays))"),
        ).unpack()[0]
        return bytes(secret[2])


class _Collection:
    def __init__(self, connection, path):
        self.connection = connection
        self.path = path

    def get_all_items(self):
        properties = _call(
            self.connection.bus, self.path,
            "org.freedesktop.DBus.Properties", "GetAll",
            GLib.Variant("(s)", ("org.freedesktop.Secret.Collection",)),
            GLib.VariantType.new("(a{sv})"),
        ).unpack()[0]
        return [_Item(self.connection, path) for path in properties.get("Items", [])]


def dbus_init():
    bus = Gio.bus_get_sync(Gio.BusType.SESSION, None)
    _, session = _call(
        bus, _ROOT, "org.freedesktop.Secret.Service", "OpenSession",
        GLib.Variant("(sv)", ("plain", GLib.Variant("s", ""))),
        GLib.VariantType.new("(vo)"),
    ).unpack()
    return _Connection(bus, session)


def get_default_collection(connection):
    collection = _call(
        connection.bus, _ROOT, "org.freedesktop.Secret.Service", "ReadAlias",
        GLib.Variant("(s)", ("default",)),
        GLib.VariantType.new("(o)"),
    ).unpack()[0]
    return _Collection(connection, collection)
"#;

#[cfg(target_os = "linux")]
struct ShimCache {
    interpreter: PathBuf,
    directory: PathBuf,
    result: Option<PathBuf>,
}

#[cfg(target_os = "linux")]
static PYTHON_SHIMS: Mutex<Vec<ShimCache>> = Mutex::new(Vec::new());

#[cfg(target_os = "linux")]
fn find_executable(executable: &Path) -> Option<PathBuf> {
    if executable.components().count() > 1 || executable.is_absolute() {
        return executable.is_file().then(|| executable.to_path_buf());
    }
    let mut directories: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|paths| std::env::split_paths(&paths).collect())
        .unwrap_or_default();
    for directory in ["/usr/bin", "/usr/local/bin", "/opt/homebrew/bin"] {
        let directory = PathBuf::from(directory);
        if !directories.contains(&directory) {
            directories.push(directory);
        }
    }
    directories
        .into_iter()
        .map(|directory| directory.join(executable))
        .find(|path| path.is_file())
}

#[cfg(target_os = "linux")]
fn python_interpreter(executable: &Path) -> Option<PathBuf> {
    let file = File::open(executable).ok()?;
    let mut line = String::new();
    BufReader::new(file).take(256).read_line(&mut line).ok()?;
    let mut parts = line.strip_prefix("#!")?.split_whitespace();
    let first = parts.next()?;
    let interpreter = if Path::new(first)
        .file_name()
        .is_some_and(|name| name == "env")
    {
        parts.next()?
    } else {
        first
    };
    Some(PathBuf::from(interpreter))
}

#[cfg(target_os = "linux")]
fn write_shim(directory: &Path) -> std::io::Result<()> {
    fs::create_dir_all(directory)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(directory, fs::Permissions::from_mode(0o700));
    }
    let path = directory.join("secretstorage.py");
    if fs::read(&path).is_ok_and(|existing| existing == SECRETSTORAGE_SHIM.as_bytes()) {
        return Ok(());
    }
    let mut file = tempfile::NamedTempFile::new_in(directory)?;
    file.write_all(SECRETSTORAGE_SHIM.as_bytes())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.as_file()
            .set_permissions(fs::Permissions::from_mode(0o600))?;
    }
    file.persist(&path).map_err(|error| error.error)?;
    Ok(())
}

/// Linux 上 yt-dlp 脚本缺少 secretstorage 时，提供基于 Gio 的最小实现以解密浏览器 Cookie。
#[cfg(target_os = "linux")]
pub(crate) async fn python_shim(executable: &Path, root: &Path) -> Option<PathBuf> {
    let interpreter = python_interpreter(&find_executable(executable)?)?;
    let directory = root.join("pycookies");
    if let Ok(cache) = PYTHON_SHIMS.lock()
        && let Some(entry) = cache
            .iter()
            .find(|entry| entry.interpreter == interpreter && entry.directory == directory)
    {
        return entry.result.clone();
    }
    let status = tokio::time::timeout(
        Duration::from_secs(5),
        Command::new(&interpreter)
            .args(["-c", "import secretstorage"])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status(),
    )
    .await
    .ok()
    .and_then(Result::ok);
    let result = if status.is_some_and(|status| status.success()) {
        None
    } else {
        write_shim(&directory).ok().map(|()| directory.clone())
    };
    if let Ok(mut cache) = PYTHON_SHIMS.lock() {
        cache.push(ShimCache {
            interpreter,
            directory,
            result: result.clone(),
        });
    }
    result
}

struct CachedJar {
    key: String,
    path: PathBuf,
    at: Instant,
}

static BROWSER_JARS: Mutex<Vec<CachedJar>> = Mutex::new(Vec::new());

fn cache_key(settings: &DownloadAuthSettings) -> String {
    format!(
        "{}:{}",
        settings.browser.map(Browser::as_str).unwrap_or_default(),
        settings.profile.as_deref().unwrap_or_default()
    )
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

fn cached_jar(key: &str, ttl: Duration) -> Option<PathBuf> {
    if let Ok(mut cache) = BROWSER_JARS.lock() {
        cache.retain(|entry| entry.at.elapsed() < ttl);
        if let Some(path) = cache
            .iter()
            .find(|entry| entry.key == key)
            .map(|entry| entry.path.clone())
        {
            return path.is_file().then_some(path);
        }
    }
    let path = jar_path(key);
    let age = fs::metadata(&path)
        .and_then(|meta| meta.modified())
        .ok()
        .and_then(|time| time.elapsed().ok())
        .filter(|age| *age < ttl)?;
    if !path.is_file() {
        return None;
    }
    if let Ok(mut cache) = BROWSER_JARS.lock() {
        cache.retain(|entry| entry.key != key);
        cache.push(CachedJar {
            key: key.to_owned(),
            path: path.clone(),
            at: Instant::now().checked_sub(age).unwrap_or_else(Instant::now),
        });
    }
    Some(path)
}

fn store_jar(key: String, text: &str) -> Option<PathBuf> {
    let directory = cache_directory();
    fs::create_dir_all(&directory).ok()?;
    let path = jar_path(&key);
    let temp = path.with_extension("tmp");
    fs::write(&temp, text).ok()?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&temp, fs::Permissions::from_mode(0o600));
    }
    fs::rename(&temp, &path).ok()?;
    if let Ok(mut cache) = BROWSER_JARS.lock() {
        cache.retain(|entry| entry.key != key);
        while cache.len() >= MAX_CACHED_JARS {
            if let Some(evicted) = cache.first() {
                let _ = fs::remove_file(&evicted.path);
            }
            cache.remove(0);
        }
        cache.push(CachedJar {
            key,
            path: path.clone(),
            at: Instant::now(),
        });
    }
    Some(path)
}

/// B 站临时文件按配置的有效期缓存，供预览、探测、下载与 B 站 API 共用。
async fn bilibili_jar(settings: &DownloadAuthSettings, tools: &Path) -> Option<PathBuf> {
    let key = format!("bilibili.com|{}", cache_key(settings));
    if let Some(path) = cached_jar(&key, settings.cookie_ttl()) {
        return Some(path);
    }
    let selector = browser_selector(settings, &detect_browsers()).ok()?;
    let mut raw = tempfile::Builder::new().suffix(".txt").tempfile().ok()?;
    raw.write_all(b"# Netscape HTTP Cookie File\n").ok()?;
    let raw_path = raw.path().to_path_buf();
    let mut cmd = crate::downloader(tools).await;
    cmd.args([
        "--ignore-config",
        "--skip-download",
        "--flat-playlist",
        "--quiet",
        "--no-warnings",
        "--socket-timeout",
        "10",
        "--cookies-from-browser",
        &selector,
        "--cookies",
    ])
    .arg(&raw_path)
    .args(["--", "https://www.bilibili.com/"]);
    cmd.stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = cmd.spawn().ok()?;
    let _ = tokio::time::timeout(Duration::from_secs(20), child.wait()).await;
    let text = fs::read_to_string(&raw_path).ok()?;
    let filtered = filter_cookie_jar(&text, "bilibili.com");
    store_jar(key, &filtered)
}

/// 获取 B 站 Cookie 请求头；浏览器模式复用 5 分钟缓存的 Cookie 文件。
pub async fn bilibili_cookie_header(
    settings: &DownloadAuthSettings,
    tools: &Path,
    _url: &Url,
) -> Option<String> {
    match settings.mode {
        CookieMode::Off => None,
        CookieMode::File => file_cookie_header(settings.cookie_file.as_deref()?, "bilibili.com"),
        CookieMode::Browser => {
            let jar = bilibili_jar(settings, tools).await?;
            let text = fs::read_to_string(&jar).ok()?;
            cookie_header_from_text(&text, "bilibili.com")
        }
    }
}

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

    #[cfg(target_os = "linux")]
    #[test]
    fn resolves_python_shebang_interpreter() -> Result<(), Box<dyn std::error::Error>> {
        let dir = tempfile::tempdir()?;
        let direct = dir.path().join("yt-dlp");
        fs::write(&direct, "#!/usr/bin/python3\nprint(1)\n")?;
        assert_eq!(
            python_interpreter(&direct).as_deref(),
            Some(Path::new("/usr/bin/python3"))
        );
        let env = dir.path().join("yt-dlp-env");
        fs::write(&env, "#!/usr/bin/env python3\n")?;
        assert_eq!(
            python_interpreter(&env).as_deref(),
            Some(Path::new("python3"))
        );
        let binary = dir.path().join("yt-dlp-bin");
        fs::write(&binary, [0x7f, b'E', b'L', b'F'])?;
        assert_eq!(python_interpreter(&binary), None);
        Ok(())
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
