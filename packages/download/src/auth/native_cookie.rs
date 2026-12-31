//! Linux Chromium Cookie 数据库读取与原生解密。
#![cfg(target_os = "linux")]

use aes::Aes256;
use cbc::cipher::{BlockDecryptMut, KeyIvInit, block_padding::Pkcs7};
use rusqlite::{Connection, OpenFlags};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, fmt, fs, path::Path};
use tempfile::tempdir;
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Value};
use zbus::{Connection as DbusConnection, Proxy};

const SECRET_SERVICE: &str = "org.freedesktop.secrets";
const SECRET_PATH: &str = "/org/freedesktop/secrets";
const SECRET_INTERFACE: &str = "org.freedesktop.Secret.Service";
const AES_IV: [u8; 16] = [b' '; 16];

type Aes256CbcDec = cbc::Decryptor<Aes256>;

#[derive(Debug)]
pub(super) enum NativeCookieError {
    Io(std::io::Error),
    Sqlite(rusqlite::Error),
    Bus(zbus::Error),
    Decode(String),
    Unsupported(String),
}

impl fmt::Display for NativeCookieError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "Cookie 文件操作失败: {error}"),
            Self::Sqlite(error) => write!(f, "Cookie 数据库读取失败: {error}"),
            Self::Bus(error) => write!(f, "Secret Service 访问失败: {error}"),
            Self::Decode(error) => write!(f, "Cookie 解密失败: {error}"),
            Self::Unsupported(error) => write!(f, "不支持的 Cookie 加密格式: {error}"),
        }
    }
}

impl From<std::io::Error> for NativeCookieError {
    fn from(error: std::io::Error) -> Self {
        Self::Io(error)
    }
}
impl From<rusqlite::Error> for NativeCookieError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Sqlite(error)
    }
}
impl From<zbus::Error> for NativeCookieError {
    fn from(error: zbus::Error) -> Self {
        Self::Bus(error)
    }
}

async fn safe_storage_key(browser: &str) -> Result<Vec<u8>, NativeCookieError> {
    let connection = DbusConnection::session().await?;
    let service = Proxy::new(&connection, SECRET_SERVICE, SECRET_PATH, SECRET_INTERFACE).await?;
    let (_, session) = service
        .call_method("OpenSession", &("plain", Value::from("")))
        .await?
        .body()
        .deserialize::<(OwnedValue, OwnedObjectPath)>()
        .map_err(|error| NativeCookieError::Decode(error.to_string()))?;
    let attributes = [
        ("application", browser),
        ("xdg:schema", "chrome_libsecret_os_crypt_password"),
    ];
    let reply = service
        .call_method(
            "SearchItems",
            &(attributes.into_iter().collect::<HashMap<_, _>>()),
        )
        .await?;
    let (unlocked, locked) = reply
        .body()
        .deserialize::<(Vec<OwnedObjectPath>, Vec<OwnedObjectPath>)>()
        .map_err(|error| NativeCookieError::Decode(error.to_string()))?;
    let item =
        unlocked.into_iter().chain(locked).next().ok_or_else(|| {
            NativeCookieError::Decode(format!("未找到 {browser} Safe Storage 密钥"))
        })?;
    let item_proxy = Proxy::new(
        &connection,
        SECRET_SERVICE,
        item.as_str(),
        "org.freedesktop.Secret.Item",
    )
    .await?;
    let secret = item_proxy
        .call_method("GetSecret", &(session,))
        .await?
        .body()
        .deserialize::<(
            OwnedObjectPath,
            Vec<u8>,
            HashMap<String, OwnedValue>,
            String,
        )>()
        .map_err(|error| NativeCookieError::Decode(error.to_string()))?;
    let mut key = Sha256::new();
    key.update(secret.1);
    Ok(key.finalize().to_vec())
}

fn decrypt_value(encrypted: &[u8], key: &[u8]) -> Result<String, NativeCookieError> {
    if encrypted.is_empty() {
        return Ok(String::new());
    }
    if !encrypted.starts_with(b"v10") && !encrypted.starts_with(b"v11") {
        return String::from_utf8(encrypted.to_vec())
            .map_err(|_| NativeCookieError::Unsupported("未知 Cookie 格式".into()));
    }
    if key.len() != 32 || encrypted.len() <= 3 || (encrypted.len() - 3) % 16 != 0 {
        return Err(NativeCookieError::Decode("AES-CBC 数据长度无效".into()));
    }
    let mut data = encrypted[3..].to_vec();
    let plain = Aes256CbcDec::new_from_slices(key, &AES_IV)
        .map_err(|error| NativeCookieError::Decode(error.to_string()))?
        .decrypt_padded_mut::<Pkcs7>(&mut data)
        .map_err(|error| NativeCookieError::Decode(error.to_string()))?;
    String::from_utf8(plain.to_vec()).map_err(|error| NativeCookieError::Decode(error.to_string()))
}

fn chromium_epoch_to_unix(value: i64) -> i64 {
    if value <= 0 {
        return 0;
    }
    value / 1_000_000 - 11_644_473_600
}

fn browser_secret_name(browser: &str) -> &str {
    match browser {
        "edge" => "microsoft edge",
        "brave" => "brave",
        "chromium" => "chromium",
        "opera" => "opera",
        "vivaldi" => "vivaldi",
        "whale" => "naver whale",
        _ => "chrome",
    }
}

fn read_cookie_jar(database: &Path, key: &[u8], domain: &str) -> Result<String, NativeCookieError> {
    let directory = tempdir()?;
    let copied_path = directory.path().join("Cookies");
    fs::copy(database, &copied_path)?;
    let connection = Connection::open_with_flags(&copied_path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
    let mut statement = connection.prepare(
        "SELECT host_key, name, value, encrypted_value, path, expires_utc, is_secure FROM cookies",
    )?;
    let mut rows = statement.query([])?;
    let mut output = String::from("# Netscape HTTP Cookie File\n");
    while let Some(row) = rows.next()? {
        let host: String = row.get(0)?;
        if !host.trim_start_matches('.').ends_with(domain) {
            continue;
        }
        let name: String = row.get(1)?;
        let value: String = row.get(2)?;
        let encrypted: Vec<u8> = row.get(3)?;
        let value = if value.is_empty() {
            decrypt_value(&encrypted, key)?
        } else {
            value
        };
        if value.is_empty() {
            continue;
        }
        let path: String = row.get(4)?;
        let expires = chromium_epoch_to_unix(row.get(5)?);
        let secure: i64 = row.get(6)?;
        let include_subdomains = host.starts_with('.');
        let http_only = false;
        let prefix = if http_only { "#HttpOnly_" } else { "" };
        output.push_str(&format!(
            "{prefix}{host}\t{}\t{path}\t{}\t{expires}\t{name}\t{value}\n",
            include_subdomains as u8,
            secure != 0
        ));
    }
    Ok(output)
}

pub(super) async fn export_chromium_cookie_jar(
    browser: &str,
    profile: &Path,
    domain: &str,
) -> Result<String, NativeCookieError> {
    let database = [profile.join("Network/Cookies"), profile.join("Cookies")]
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| {
            NativeCookieError::Io(std::io::Error::new(
                std::io::ErrorKind::NotFound,
                "Cookie 数据库不存在",
            ))
        })?;
    let key = safe_storage_key(browser_secret_name(browser)).await?;
    let domain = domain.to_owned();
    tokio::task::spawn_blocking(move || read_cookie_jar(&database, &key, &domain))
        .await
        .map_err(|error| NativeCookieError::Decode(error.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decrypts_v10_cookie_value() {
        use cbc::cipher::{BlockEncryptMut, block_padding::Pkcs7};
        let key = [7u8; 32];
        let mut data = b"hello".to_vec();
        let len = data.len();
        data.resize(len + 16, 0);
        let encrypted = cbc::Encryptor::<Aes256>::new_from_slices(&key, &AES_IV)
            .unwrap()
            .encrypt_padded_mut::<Pkcs7>(&mut data, len)
            .unwrap();
        let mut value = b"v10".to_vec();
        value.extend_from_slice(encrypted);
        assert_eq!(decrypt_value(&value, &key).unwrap(), "hello");
    }
}
