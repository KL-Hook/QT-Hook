//! Windows Chromium Cookie 数据库导出。
use super::{Browser, browser::cookie_database, cookies::cookie_domain_matches, jar::CookieIssue};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use rusqlite::{Connection, OpenFlags, OptionalExtension};
use sha2::{Digest, Sha256};
use std::{
    fmt::{self, Write as _},
    fs::{self, File},
    io,
    path::{Path, PathBuf},
    time::SystemTime,
};
use windows_dpapi::{Scope, decrypt_data};

const CHROMIUM_EPOCH_OFFSET: i64 = 11_644_473_600;
const HOST_DIGEST_VERSION: i64 = 24;
const SNAPSHOT_FILES: [&str; 3] = ["", "-wal", "-journal"];

#[derive(Debug)]
pub(super) enum ExportError {
    MissingProfile,
    CopyDatabase(io::Error),
    ReadDatabase(rusqlite::Error),
    ReadLocalState,
    Dpapi,
    AppBound,
    InvalidCiphertext,
    InvalidCookie,
    WorkerFailed,
}

impl ExportError {
    pub(super) fn issue(&self) -> CookieIssue {
        match self {
            Self::MissingProfile => CookieIssue::MissingProfile,
            Self::CopyDatabase(_) => CookieIssue::Locked,
            Self::ReadLocalState | Self::Dpapi | Self::AppBound | Self::InvalidCiphertext => {
                CookieIssue::Decrypt
            }
            Self::ReadDatabase(_) | Self::InvalidCookie | Self::WorkerFailed => CookieIssue::Failed,
        }
    }
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingProfile => f.write_str("Chromium Cookie 数据库不存在"),
            Self::CopyDatabase(error) => write!(f, "无法复制 Chromium Cookie 数据库: {error}"),
            Self::ReadDatabase(error) => write!(f, "无法读取 Chromium Cookie 数据库: {error}"),
            Self::ReadLocalState => f.write_str("无法读取 Chromium Local State 中的传统加密密钥"),
            Self::Dpapi => f.write_str("Windows DPAPI 解密失败"),
            Self::AppBound => f.write_str("Chromium Cookie 使用 App-Bound Encryption"),
            Self::InvalidCiphertext => f.write_str("Chromium Cookie 密文格式或完整性检查失败"),
            Self::InvalidCookie => f.write_str("Chromium Cookie 无法写入 Netscape 格式"),
            Self::WorkerFailed => f.write_str("Chromium Cookie 导出任务失败"),
        }
    }
}

impl From<rusqlite::Error> for ExportError {
    fn from(error: rusqlite::Error) -> Self {
        Self::ReadDatabase(error)
    }
}

type FileStamp = Option<(u64, SystemTime)>;

fn snapshot_paths(database: &Path) -> [PathBuf; 3] {
    SNAPSHOT_FILES.map(|suffix| {
        let mut path = database.as_os_str().to_os_string();
        path.push(suffix);
        PathBuf::from(path)
    })
}

fn snapshot_stamps(paths: &[PathBuf; 3]) -> io::Result<[FileStamp; 3]> {
    let mut stamps = [None; 3];
    for (index, path) in paths.iter().enumerate() {
        match fs::metadata(path) {
            Ok(meta) => stamps[index] = Some((meta.len(), meta.modified()?)),
            Err(error) if index != 0 && error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
    }
    Ok(stamps)
}

fn copy_database(database: &Path, destination: &Path) -> Result<(), ExportError> {
    let sources = snapshot_paths(database);
    let targets = snapshot_paths(destination);
    let copy = || -> io::Result<()> {
        let before = snapshot_stamps(&sources)?;
        for ((source, target), stamp) in sources.iter().zip(&targets).zip(before) {
            if let Some((size, _)) = stamp {
                // 普通共享读取。SQLite 只打开副本，并自行重建共享内存索引。
                let mut input = File::open(source)?;
                let mut output = File::create(target)?;
                if io::copy(&mut input, &mut output)? != size {
                    return Err(io::Error::other("Cookie 数据库在复制期间发生变化"));
                }
            } else if let Err(error) = fs::remove_file(target)
                && error.kind() != io::ErrorKind::NotFound
            {
                return Err(error);
            }
        }
        if snapshot_stamps(&sources)? != before {
            return Err(io::Error::other("Cookie 数据库在复制期间发生变化"));
        }
        Ok(())
    };
    for _ in 0..2 {
        if copy().is_ok() {
            return Ok(());
        }
        std::thread::sleep(std::time::Duration::from_millis(25));
    }
    copy().map_err(ExportError::CopyDatabase)
}

fn dpapi_unprotect(encrypted: &[u8]) -> Result<Vec<u8>, ExportError> {
    decrypt_data(encrypted, Scope::User, None).map_err(|_| ExportError::Dpapi)
}

fn load_legacy_key(profile: &Path) -> Result<LessSafeKey, ExportError> {
    // Local State 位于 User Data 根目录。检测器也允许根目录本身作为 profile。
    let state = [Some(profile), profile.parent()]
        .into_iter()
        .flatten()
        .map(|path| path.join("Local State"))
        .find(|path| path.is_file())
        .ok_or(ExportError::ReadLocalState)?;
    let file = File::open(state).map_err(|_| ExportError::ReadLocalState)?;
    let state: serde_json::Value =
        serde_json::from_reader(file).map_err(|_| ExportError::ReadLocalState)?;
    let os_crypt = &state["os_crypt"];
    let Some(encoded) = os_crypt["encrypted_key"].as_str() else {
        return if os_crypt["app_bound_encrypted_key"].is_string() {
            Err(ExportError::AppBound)
        } else {
            Err(ExportError::ReadLocalState)
        };
    };
    let wrapped = STANDARD
        .decode(encoded)
        .map_err(|_| ExportError::ReadLocalState)?;
    let wrapped = wrapped
        .strip_prefix(b"DPAPI")
        .filter(|data| !data.is_empty())
        .ok_or(ExportError::ReadLocalState)?;
    let key = dpapi_unprotect(wrapped)?;
    let key = UnboundKey::new(&AES_256_GCM, &key).map_err(|_| ExportError::InvalidCiphertext)?;
    Ok(LessSafeKey::new(key))
}

fn decrypt_cookie(
    encrypted: &[u8],
    key: &mut Option<LessSafeKey>,
    profile: &Path,
    host: &str,
    has_host_digest: bool,
) -> Result<String, ExportError> {
    let plain = match encrypted.get(..3) {
        Some(b"v20") => return Err(ExportError::AppBound),
        Some(b"v10" | b"v11") => {
            let data = &encrypted[3..];
            let (nonce, ciphertext) = data
                .split_at_checked(NONCE_LEN)
                .filter(|(_, body)| body.len() >= AES_256_GCM.tag_len())
                .ok_or(ExportError::InvalidCiphertext)?;
            if key.is_none() {
                *key = Some(load_legacy_key(profile)?);
            }
            let mut ciphertext = ciphertext.to_vec();
            key.as_ref()
                .ok_or(ExportError::ReadLocalState)?
                .open_in_place(
                    Nonce::try_assume_unique_for_key(nonce)
                        .map_err(|_| ExportError::InvalidCiphertext)?,
                    Aad::empty(),
                    &mut ciphertext,
                )
                .map_err(|_| ExportError::InvalidCiphertext)?
                .to_vec()
        }
        _ => dpapi_unprotect(encrypted)?,
    };
    let value = if has_host_digest {
        // Chromium v24 起将 SHA-256(host_key) 放在加密明文的开头。
        plain
            .strip_prefix(Sha256::digest(host.as_bytes()).as_slice())
            .ok_or(ExportError::InvalidCiphertext)?
    } else {
        &plain
    };
    String::from_utf8(value.to_vec()).map_err(|_| ExportError::InvalidCiphertext)
}

fn chromium_epoch_to_unix(expires: i64) -> i64 {
    if expires == 0 {
        return 0;
    }
    // Netscape 的 0 代表会话 Cookie。早于 Unix 纪元的持久 Cookie 仍应视为过期。
    (expires / 1_000_000 - CHROMIUM_EPOCH_OFFSET).max(1)
}

fn read_cookie_jar(
    connection: &Connection,
    profile: &Path,
    domain: &str,
) -> Result<String, ExportError> {
    let has_meta: bool = connection.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE type = 'table' AND name = 'meta')",
        [],
        |row| row.get(0),
    )?;
    let version: Option<i64> = if has_meta {
        connection
            .query_row(
                "SELECT CAST(value AS INTEGER) FROM meta WHERE key = 'version'",
                [],
                |row| row.get(0),
            )
            .optional()?
    } else {
        None
    };
    let has_host_digest = version.is_some_and(|version| version >= HOST_DIGEST_VERSION);
    let mut statement = connection.prepare(
        "SELECT host_key, name, value, encrypted_value, path, expires_utc, is_secure FROM cookies",
    )?;
    let mut rows = statement.query([])?;
    let mut output = String::from("# Netscape HTTP Cookie File\n");
    let mut key = None;
    while let Some(row) = rows.next()? {
        let host: String = row.get(0)?;
        if !cookie_domain_matches(&host, domain) {
            continue;
        }
        let name: String = row.get(1)?;
        let mut value: String = row.get(2)?;
        let encrypted: Vec<u8> = row.get(3)?;
        if !encrypted.is_empty() {
            value = decrypt_cookie(&encrypted, &mut key, profile, &host, has_host_digest)?;
        }
        let path: String = row.get(4)?;
        let expires = chromium_epoch_to_unix(row.get(5)?);
        let secure: bool = row.get(6)?;
        if host.starts_with('#')
            || [&host, &path, &name, &value]
                .iter()
                .any(|field| field.contains(['\t', '\r', '\n', '\0']))
        {
            return Err(ExportError::InvalidCookie);
        }
        let subdomains = if host.starts_with('.') {
            "TRUE"
        } else {
            "FALSE"
        };
        let secure = if secure { "TRUE" } else { "FALSE" };
        writeln!(
            output,
            "{host}\t{subdomains}\t{path}\t{secure}\t{expires}\t{name}\t{value}"
        )
        .map_err(|_| ExportError::InvalidCookie)?;
    }
    Ok(output)
}

pub(super) async fn export_chromium_cookie_jar(
    browser: Browser,
    profile: PathBuf,
    domain: &'static str,
) -> Result<String, ExportError> {
    tokio::task::spawn_blocking(move || {
        let database = cookie_database(browser, &profile).ok_or(ExportError::MissingProfile)?;
        let directory = tempfile::tempdir().map_err(ExportError::CopyDatabase)?;
        let copied = directory.path().join("Cookies");
        copy_database(&database, &copied)?;
        // SQLite 可以在副本上恢复回滚日志，或为 WAL 创建共享内存文件。
        let connection = Connection::open_with_flags(copied, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        read_cookie_jar(&connection, &profile, domain)
    })
    .await
    .map_err(|_| ExportError::WorkerFailed)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    use windows_dpapi::encrypt_data;

    const DOMAIN: &str = "bilibili.com";
    const SCHEMA: &str = "CREATE TABLE cookies (
        host_key TEXT, name TEXT, value TEXT, encrypted_value BLOB,
        path TEXT, expires_utc INTEGER, is_secure INTEGER
    );";

    #[tokio::test]
    async fn exports_snapshot_with_committed_wal_rows() -> Result<(), Box<dyn std::error::Error>> {
        let directory = tempfile::tempdir()?;
        let profile = directory.path().join("Default");
        fs::create_dir_all(profile.join("Network"))?;
        let connection = Connection::open(profile.join("Network/Cookies"))?;
        connection.execute_batch("PRAGMA journal_mode = WAL; PRAGMA wal_autocheckpoint = 0;")?;
        connection.execute_batch(SCHEMA)?;
        connection.execute(
            "INSERT INTO cookies VALUES
                ('.bilibili.com', 'SESSDATA', 'demo', X'', '/secure', ?1, 1),
                ('bilibili.com', 'session', '', X'', '/', 0, 0),
                ('fakebilibili.com', 'ignored', '', X'763230', '/', 0, 0)",
            [(CHROMIUM_EPOCH_OFFSET + 1_720_000_000) * 1_000_000],
        )?;
        assert!(profile.join("Network/Cookies-wal").is_file());
        for browser in [Browser::Edge, Browser::Chrome] {
            let exported = export_chromium_cookie_jar(browser, profile.clone(), DOMAIN).await;
            assert_eq!(
                exported.as_deref().map_err(ExportError::issue),
                Ok(concat!(
                    "# Netscape HTTP Cookie File\n",
                    ".bilibili.com\tTRUE\t/secure\tTRUE\t1720000000\tSESSDATA\tdemo\n",
                    "bilibili.com\tFALSE\t/\tFALSE\t0\tsession\t\n",
                )),
                "{browser:?}"
            );
        }
        Ok(())
    }

    #[tokio::test]
    async fn exports_chrome_dpapi_and_reports_app_bound() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempfile::tempdir()?;
        let profile = directory.path().join("Google/Chrome/User Data/Profile 1");
        fs::create_dir_all(&profile)?;
        let connection = Connection::open(profile.join("Cookies"))?;
        connection.execute_batch(SCHEMA)?;
        let encrypted = encrypt_data(b"chrome-demo", Scope::User, None)?;
        connection.execute(
            "INSERT INTO cookies VALUES ('.bilibili.com', 'SESSDATA', '', ?1, '/', 0, 1)",
            [encrypted],
        )?;
        let jar = export_chromium_cookie_jar(Browser::Chrome, profile.clone(), DOMAIN).await;
        assert_eq!(
            jar.as_deref().map_err(ExportError::issue),
            Ok(concat!(
                "# Netscape HTTP Cookie File\n",
                ".bilibili.com\tTRUE\t/\tTRUE\t0\tSESSDATA\tchrome-demo\n",
            ))
        );
        connection.execute("UPDATE cookies SET encrypted_value = X'763230'", [])?;
        assert!(matches!(
            export_chromium_cookie_jar(Browser::Chrome, profile, DOMAIN).await,
            Err(ExportError::AppBound)
        ));
        Ok(())
    }

    #[test]
    fn converts_session_and_persistent_timestamps() {
        let unix_epoch_micros = CHROMIUM_EPOCH_OFFSET * 1_000_000;
        assert_eq!(chromium_epoch_to_unix(0), 0);
        assert_eq!(chromium_epoch_to_unix(-1), 1);
        assert_eq!(chromium_epoch_to_unix(unix_epoch_micros), 1);
        assert_eq!(chromium_epoch_to_unix(unix_epoch_micros + 42_123_456), 42);
    }

    #[test]
    fn unprotects_legacy_dpapi_cookie() -> Result<(), Box<dyn std::error::Error>> {
        let encrypted = encrypt_data(b"demo", Scope::User, None)?;
        let value = decrypt_cookie(&encrypted, &mut None, Path::new(""), DOMAIN, false);
        assert_eq!(value.as_deref().map_err(ExportError::issue), Ok("demo"));
        Ok(())
    }

    #[test]
    fn reads_dpapi_wrapped_key_and_authenticates_v10_v11() -> Result<(), Box<dyn std::error::Error>>
    {
        let directory = tempfile::tempdir()?;
        let profile = directory.path().join("Default");
        fs::create_dir(&profile)?;
        let key_bytes = [7_u8; 32];
        let mut wrapped_key = b"DPAPI".to_vec();
        wrapped_key.extend(encrypt_data(&key_bytes, Scope::User, None)?);
        fs::write(
            directory.path().join("Local State"),
            serde_json::json!({"os_crypt": {"encrypted_key": STANDARD.encode(wrapped_key)}})
                .to_string(),
        )?;
        let connection = Connection::open_in_memory()?;
        connection.execute_batch(SCHEMA)?;
        connection.execute_batch(
            "CREATE TABLE meta (key TEXT, value TEXT);
             INSERT INTO meta VALUES ('version', '24');",
        )?;
        let Ok(key) = UnboundKey::new(&AES_256_GCM, &key_bytes) else {
            return Err(io::Error::other("无法构造测试 AES 密钥").into());
        };
        let key = LessSafeKey::new(key);
        for (version, nonce) in [("v10", [1; NONCE_LEN]), ("v11", [2; NONCE_LEN])] {
            let mut data = Sha256::digest(DOMAIN.as_bytes()).to_vec();
            data.extend_from_slice(b"demo");
            key.seal_in_place_append_tag(
                Nonce::assume_unique_for_key(nonce),
                Aad::empty(),
                &mut data,
            )
            .map_err(|_| io::Error::other("无法生成测试密文"))?;
            let mut encrypted = version.as_bytes().to_vec();
            encrypted.extend_from_slice(&nonce);
            encrypted.extend(data);
            connection.execute(
                "INSERT INTO cookies VALUES (?1, ?2, '', ?3, '/', 0, 1)",
                rusqlite::params![DOMAIN, version, encrypted],
            )?;
        }
        let jar = read_cookie_jar(&connection, &profile, DOMAIN);
        assert_eq!(
            jar.as_deref().map_err(ExportError::issue),
            Ok(concat!(
                "# Netscape HTTP Cookie File\n",
                "bilibili.com\tFALSE\t/\tTRUE\t0\tv10\tdemo\n",
                "bilibili.com\tFALSE\t/\tTRUE\t0\tv11\tdemo\n",
            ))
        );
        connection.execute("UPDATE cookies SET host_key = '.bilibili.com'", [])?;
        assert!(matches!(
            read_cookie_jar(&connection, &profile, DOMAIN),
            Err(ExportError::InvalidCiphertext)
        ));
        Ok(())
    }

    #[test]
    fn distinguishes_app_bound_dpapi_and_copy_errors() -> io::Result<()> {
        let directory = tempfile::tempdir()?;
        let db = directory.path().join("Cookies");
        let _exclusive = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .open(&db)?;
        assert!(matches!(
            copy_database(&db, &directory.path().join("Copy")),
            Err(error @ ExportError::CopyDatabase(_)) if error.issue() == CookieIssue::Locked
        ));
        for (encrypted, app_bound) in [(b"v20".as_slice(), true), (b"invalid".as_slice(), false)] {
            let result = decrypt_cookie(&encrypted, &mut None, directory.path(), DOMAIN, false);
            let expected = if app_bound {
                ExportError::AppBound
            } else {
                ExportError::Dpapi
            };
            assert!(matches!(
                result,
                Err(error) if std::mem::discriminant(&error) == std::mem::discriminant(&expected)
                    && error.issue() == CookieIssue::Decrypt
            ));
        }
        assert_eq!(
            ExportError::MissingProfile.issue(),
            CookieIssue::MissingProfile
        );
        assert_eq!(ExportError::InvalidCookie.issue(), CookieIssue::Failed);
        Ok(())
    }
}
