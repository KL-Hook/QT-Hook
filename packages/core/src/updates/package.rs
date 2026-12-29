use super::{CURRENT, PREFIX, Proxy, Release, client};
use base64::{Engine, engine::general_purpose::STANDARD};
use reqwest::{Client, StatusCode};
use ring::{digest, signature};
use semver::Version;
use serde::Deserialize;
use std::{
    fs::File,
    io::{self, Read},
    path::{Path, PathBuf},
    time::Duration,
};
use tempfile::TempDir;
use tokio::io::AsyncWriteExt;

const ROOT: &str = "https://github.com/KL-Hook/QT-Hook/releases/download";
const MAX_SIZE: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, thiserror::Error)]
pub enum PackageError {
    #[error("update verification key not configured")]
    Key,
    #[error("invalid update package")]
    Invalid,
    #[error("update download failed")]
    Network(#[from] reqwest::Error),
    #[error("update storage failed")]
    Storage(#[from] io::Error),
}
use PackageError::Invalid;

fn public_key(encoded: Option<&str>) -> Option<[u8; 32]> {
    STANDARD.decode(encoded?).ok()?.try_into().ok()
}

const KEY: Option<&str> = option_env!("QT_HOOK_UPDATE_PUBLIC_KEY");

pub fn configured() -> bool {
    public_key(KEY).is_some()
}

fn filename(version: &Version, suffix: &str) -> Result<String, PackageError> {
    let local = Version::parse(CURRENT).map_err(|_| Invalid)?;
    if !version.pre.is_empty()
        || !version.cmp_precedence(&local).is_gt()
        || !suffix.starts_with(|c: char| c.is_ascii_alphanumeric())
        || suffix.ends_with('.')
        || suffix.contains("..")
        || !suffix
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
    {
        return Err(Invalid);
    }
    Ok(format!("QT-Hook_{version}_{suffix}"))
}

#[derive(Deserialize)]
struct Manifest {
    version: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    sha256: String,
}

#[derive(Debug)]
struct Expected {
    size: u64,
    hash: [u8; 32],
}

impl Expected {
    fn signed(
        key: &[u8; 32],
        raw: &[u8],
        sig: &[u8],
        version: &Version,
        name: &str,
    ) -> Result<Self, PackageError> {
        signature::UnparsedPublicKey::new(&signature::ED25519, key)
            .verify(raw, sig)
            .map_err(|_| Invalid)?;
        let manifest: Manifest = serde_json::from_slice(raw).map_err(|_| Invalid)?;
        let mut matches = manifest
            .assets
            .into_iter()
            .filter(|asset| asset.name == name);
        let asset = matches.next().ok_or(Invalid)?;
        if manifest.version != version.to_string()
            || matches.next().is_some()
            || !(1..=MAX_SIZE).contains(&asset.size)
            || asset.sha256.len() != 64
            || !asset
                .sha256
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        {
            return Err(Invalid);
        }
        let mut hash = [0; 32];
        for (i, byte) in hash.iter_mut().enumerate() {
            *byte = u8::from_str_radix(&asset.sha256[2 * i..2 * i + 2], 16).map_err(|_| Invalid)?;
        }
        Ok(Self {
            size: asset.size,
            hash,
        })
    }

    fn verify(&self, size: u64, digest: digest::Context) -> Result<(), PackageError> {
        if size != self.size || digest.finish().as_ref() != self.hash {
            return Err(Invalid);
        }
        Ok(())
    }
}

#[derive(Debug)]
pub struct Package {
    dir: TempDir,
    path: PathBuf,
    expected: Expected,
}

impl Package {
    fn new(cache: &Path, name: &str, expected: Expected) -> Result<Self, PackageError> {
        let mut builder = tempfile::Builder::new();
        builder.prefix("qt-hook-update-").rand_bytes(16);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(std::fs::Permissions::from_mode(0o700));
        }
        let dir = builder.tempdir_in(cache)?;
        let path = dir.path().join(name);
        Ok(Self {
            dir,
            path,
            expected,
        })
    }

    pub fn verified_path(&self) -> Result<&Path, PackageError> {
        let meta = self.path.symlink_metadata()?;
        if !self.dir.path().symlink_metadata()?.is_dir()
            || !meta.is_file()
            || meta.len() != self.expected.size
        {
            return Err(Invalid);
        }
        let mut file = File::open(&self.path)?.take(self.expected.size + 1);
        let mut digest = digest::Context::new(&digest::SHA256);
        let mut buf = [0; 32768];
        let mut size = 0;
        loop {
            let n = file.read(&mut buf)?;
            if n == 0 {
                break;
            }
            size += n as u64;
            digest.update(&buf[..n]);
        }
        self.expected.verify(size, digest)?;
        Ok(&self.path)
    }

    pub fn keep(self) -> Result<PathBuf, PackageError> {
        let _ = self.dir.keep();
        Ok(self.path)
    }
}

async fn metadata(client: &Client, url: String, limit: usize) -> Result<Vec<u8>, PackageError> {
    let mut response = client
        .get(url)
        .timeout(Duration::from_secs(30))
        .send()
        .await?
        .error_for_status()?;
    if response.status() != StatusCode::OK {
        return Err(Invalid);
    }
    let mut data = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if chunk.len() > limit - data.len() {
            return Err(Invalid);
        }
        data.extend_from_slice(&chunk);
    }
    Ok(data)
}

pub async fn download(
    release: Release,
    proxy: Proxy,
    suffix: &'static str,
    mut progress: impl FnMut(u64, u64),
) -> Result<Package, PackageError> {
    let key = public_key(KEY).ok_or(PackageError::Key)?;
    let version = &release.version;
    let name = filename(version, suffix)?;
    let base = format!("{ROOT}/{PREFIX}{version}");
    let client = client(proxy, Duration::from_secs(1800))?;
    let raw = metadata(&client, format!("{base}/latest.json"), 256 * 1024).await?;
    let sig = metadata(&client, format!("{base}/latest.json.sig"), 64).await?;
    let expected = Expected::signed(&key, &raw, &sig, version, &name)?;
    let total = expected.size;
    let mut response = client
        .get(format!("{base}/{name}"))
        .send()
        .await?
        .error_for_status()?;
    if response.status() != StatusCode::OK || response.content_length().is_some_and(|n| n != total)
    {
        return Err(Invalid);
    }
    let cache = dirs::cache_dir().ok_or_else(|| io::Error::from(io::ErrorKind::NotFound))?;
    tokio::fs::create_dir_all(&cache).await?;
    let package = Package::new(&cache, &name, expected)?;
    let mut file = tokio::fs::File::create_new(&package.path).await?;
    let mut hash = digest::Context::new(&digest::SHA256);
    let mut received = 0;
    progress(0, total);
    while let Some(chunk) = response.chunk().await? {
        received += chunk.len() as u64;
        if received > total {
            return Err(Invalid);
        }
        file.write_all(&chunk).await?;
        hash.update(&chunk);
        progress(received, total);
    }
    file.flush().await?;
    package.expected.verify(received, hash)?;
    Ok(package)
}

#[cfg(test)]
mod tests {
    use super::*;
    use signature::{Ed25519KeyPair, KeyPair};
    use std::fs;

    const SHA: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn requires_standard_base64_and_exact_key_length() {
        assert_eq!(
            public_key(Some(&STANDARD.encode([255; 32]))),
            Some([255; 32])
        );
        assert_eq!(public_key(Some(&STANDARD.encode([1; 31]))), None);
        assert_eq!(public_key(Some("not a key")), None);
        assert_eq!(public_key(None), None);
    }

    #[test]
    fn only_newer_stable_and_safe_names() -> Result<(), semver::Error> {
        let current = Version::parse(CURRENT)?;
        let next = Version::new(current.major + 1, 0, 0);
        let suffix = "linux_amd64.deb";
        assert_eq!(
            filename(&next, suffix).ok(),
            Some(format!("QT-Hook_{next}_{suffix}"))
        );
        for version in [
            current,
            Version::new(0, 0, 0),
            Version::parse(&format!("{next}-rc.1"))?,
        ] {
            assert!(filename(&version, suffix).is_err());
        }
        for bad in [
            "", "../pkg", "a/../pkg", "a\\pkg", "a%2fb", "a:b", "a?b", "a#b", "a.",
        ] {
            assert!(filename(&next, bad).is_err());
        }
        Ok(())
    }

    #[test]
    fn verifies_original_bytes_and_unique_exact_asset() -> Result<(), PackageError> {
        let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).map_err(|_| Invalid)?;
        let key = pair.public_key().as_ref().try_into().map_err(|_| Invalid)?;
        let version = Version::new(1, 0, 0);
        let name = "QT-Hook_1.0.0_linux_amd64.deb";
        let asset = serde_json::json!({"name":name,"sha256":SHA,"size":3});
        let raw = serde_json::json!({"version":"1.0.0","assets":[asset]}).to_string();
        let verify =
            |text: &str, sig: &[u8]| Expected::signed(&key, text.as_bytes(), sig, &version, name);
        let sig = pair.sign(raw.as_bytes());
        verify(&raw, sig.as_ref())?;
        assert!(verify(&format!("{raw} "), sig.as_ref()).is_err());
        assert!(verify(&raw, &sig.as_ref()[..63]).is_err());
        for bad in [
            raw.replace("\"version\":\"1.0.0\"", "\"version\":\"1.0.1\""),
            raw.replace(name, "other"),
            raw.replace(SHA, &SHA.to_uppercase()),
            raw.replace(SHA, "00"),
            raw.replace("\"size\":3", "\"size\":0"),
            raw.replace(&asset.to_string(), &format!("{asset},{asset}")),
        ] {
            assert!(verify(&bad, pair.sign(bad.as_bytes()).as_ref()).is_err());
        }
        Ok(())
    }

    #[test]
    fn rechecks_disk_and_cleans_unless_kept() -> Result<(), PackageError> {
        fn assert_traits<T: Send + Sync + std::fmt::Debug>() {}
        assert_traits::<Package>();
        let cache = tempfile::tempdir()?;
        let create = || {
            Package::new(
                cache.path(),
                "installer",
                Expected {
                    size: 3,
                    hash: digest::digest(&digest::SHA256, b"abc")
                        .as_ref()
                        .try_into()
                        .map_err(|_| Invalid)?,
                },
            )
        };
        let package = create()?;
        let dir = package.dir.path().to_owned();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(dir.metadata()?.permissions().mode() & 0o077, 0);
        }
        fs::write(&package.path, b"abc")?;
        package.verified_path()?;
        for bad in ["ab", "abd", "abcd"] {
            fs::write(&package.path, bad)?;
            assert!(package.verified_path().is_err());
        }
        #[cfg(unix)]
        {
            let target = cache.path().join("other");
            fs::write(&target, b"abc")?;
            fs::remove_file(&package.path)?;
            std::os::unix::fs::symlink(target, &package.path)?;
            assert!(package.verified_path().is_err());
        }
        drop(package);
        assert!(!dir.exists());
        let kept = create()?;
        fs::write(&kept.path, b"abc")?;
        let path = kept.verified_path()?.to_owned();
        assert_eq!(kept.keep()?, path);
        assert_eq!(fs::read(path)?, b"abc");
        Ok(())
    }
}
