use crate::release::{Issue, Package, Release};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    process::Stdio,
    sync::{Mutex, OnceLock},
    time::Duration,
};
use tempfile::{NamedTempFile, TempDir};
use tokio::{task::spawn_blocking, time::timeout};

#[derive(Clone, Debug)]
pub struct Installed {
    pub dir: PathBuf,
    pub digest: String,
    pub version: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Managed,
    System,
}

fn source_file(package: Package) -> String {
    format!("{}-source", tools(package)[0])
}

pub fn selected_source(root: &Path, package: Package) -> Source {
    match fs::read_to_string(root.join(source_file(package))).as_deref() {
        Ok("system") => Source::System,
        _ => Source::Managed,
    }
}

pub async fn select_source(root: &Path, package: Package, source: Source) -> Result<(), Issue> {
    if source == Source::System && system_tool(package).await.is_none() {
        return Err(Issue::Version);
    }
    let root = root.to_owned();
    spawn_blocking(move || {
        fs::create_dir_all(&root).map_err(storage)?;
        let mut file = NamedTempFile::new_in(&root).map_err(storage)?;
        file.write_all(match source {
            Source::Managed => b"managed",
            Source::System => b"system",
        })
        .map_err(storage)?;
        file.persist(root.join(source_file(package)))
            .map_err(|_| Issue::Storage)?;
        Ok(())
    })
    .await
    .map_err(|_| Issue::Storage)?
}

pub async fn system_tool(package: Package) -> Option<PathBuf> {
    let name = executable(tools(package)[0]);
    let path = std::env::var_os("PATH");
    let dirs = path.iter().flat_map(std::env::split_paths);
    #[cfg(unix)]
    let dirs = dirs.chain(std::env::split_paths(std::ffi::OsStr::new(
        "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/opt/local/bin",
    )));
    let mut seen = HashSet::new();
    for dir in dirs.filter(|dir| dir.is_absolute()) {
        let path = dir.join(&name);
        if !path.is_file() || !seen.insert(path.clone()) {
            continue;
        }
        if probe_system(&path, package).await.is_some() {
            return Some(path);
        }
    }
    None
}

async fn probe_system(path: &Path, package: Package) -> Option<String> {
    let mut cmd = crate::command(path);
    let flag = if package == Package::YtDlp {
        "--version"
    } else {
        "-version"
    };
    cmd.arg(flag);
    let output = timeout(Duration::from_secs(5), cmd.output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let first = text.lines().next()?.trim();
    let version = match package {
        Package::YtDlp if first.as_bytes().first()?.is_ascii_digit() => first,
        Package::Ffmpeg => first
            .strip_prefix("ffmpeg version ")?
            .split_whitespace()
            .next()?,
        _ => return None,
    };
    (version.len() <= 128 && !version.contains(char::is_whitespace)).then(|| version.to_owned())
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Manifest {
    generation: String,
    digest: String,
    version: String,
    hashes: Vec<String>,
}

fn tools(package: Package) -> &'static [&'static str] {
    match package {
        Package::YtDlp => &["yt-dlp"],
        Package::Ffmpeg => &["ffmpeg", "ffprobe"],
    }
}

fn executable(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

fn manifest(root: &Path, package: Package) -> PathBuf {
    root.join(format!("{}.json", tools(package)[0]))
}

fn storage(_: io::Error) -> Issue {
    Issue::Storage
}

fn valid_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}

fn checksum(path: &Path) -> Result<String, Issue> {
    let meta = fs::symlink_metadata(path).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            Issue::Integrity
        } else {
            Issue::Storage
        }
    })?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(Issue::Integrity);
    }
    let mut hash = Sha256::new();
    io::copy(&mut File::open(path).map_err(storage)?, &mut hash).map_err(storage)?;
    Ok(format!("{:x}", hash.finalize()))
}

fn hashes(dir: &Path, package: Package) -> Result<Vec<String>, Issue> {
    tools(package)
        .iter()
        .map(|name| checksum(&dir.join(executable(name))))
        .collect()
}

pub async fn current(root: &Path, p: Package) -> Result<Option<Installed>, Issue> {
    let root = root.to_owned();
    spawn_blocking(move || select(&root, p, true))
        .await
        .map_err(|_| Issue::Storage)?
}

/// 仅解析已安装工具的路径，不做全量哈希校验；用于启动下载/探测进程。
pub async fn current_launch(root: &Path, p: Package) -> Result<Option<Installed>, Issue> {
    let root = root.to_owned();
    spawn_blocking(move || select(&root, p, false))
        .await
        .map_err(|_| Issue::Storage)?
}

type VerifiedKey = (PathBuf, Vec<String>, Vec<(u64, u128)>);

fn verified_tools() -> &'static Mutex<HashSet<VerifiedKey>> {
    static VERIFIED: OnceLock<Mutex<HashSet<VerifiedKey>>> = OnceLock::new();
    VERIFIED.get_or_init(|| Mutex::new(HashSet::new()))
}

fn select(root: &Path, p: Package, verify: bool) -> Result<Option<Installed>, Issue> {
    let path = manifest(root, p);
    match fs::symlink_metadata(&path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(_) => return Err(Issue::Storage),
        Ok(meta) if !meta.is_file() || meta.len() > 4096 => return Err(Issue::Integrity),
        Ok(_) => {}
    }
    let m: Manifest =
        serde_json::from_slice(&fs::read(path).map_err(storage)?).map_err(|_| Issue::Integrity)?;
    if m.generation.len() != 16
        || !m.generation.bytes().all(|b| b.is_ascii_alphanumeric())
        || !valid_digest(&m.digest)
        || !valid_version(&m.version)
        || (p == Package::YtDlp && m.hashes != [m.digest.clone()])
    {
        return Err(Issue::Integrity);
    }
    let dir = root.join(format!("{}-{}", tools(p)[0], m.generation));
    let meta = fs::symlink_metadata(&dir).map_err(|error| {
        if error.kind() == io::ErrorKind::NotFound {
            Issue::Integrity
        } else {
            Issue::Storage
        }
    })?;
    if !meta.is_dir() {
        return Err(Issue::Integrity);
    }
    let mut fingerprint = Vec::new();
    for name in tools(p) {
        let meta = fs::metadata(dir.join(executable(name))).map_err(|_| Issue::Integrity)?;
        let modified = meta
            .modified()
            .ok()
            .and_then(|time| time.duration_since(std::time::UNIX_EPOCH).ok())
            .map(|age| age.as_nanos())
            .unwrap_or(0);
        fingerprint.push((meta.len(), modified));
    }
    // FFmpeg 包摘要不等于解包后的文件摘要，清单变更时需重新核对。
    let key = (dir.clone(), m.hashes.clone(), fingerprint);
    let cached = verified_tools().lock().is_ok_and(|c| c.contains(&key));
    if verify && !cached {
        if hashes(&dir, p)? != m.hashes {
            return Err(Issue::Integrity);
        }
        if let Ok(mut cache) = verified_tools().lock() {
            cache.insert(key);
        }
    }
    Ok(Some(Installed {
        dir,
        digest: m.digest,
        version: m.version,
    }))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Progress {
    Download(Option<u8>),
    Verify,
    Extract,
    Install,
}

pub async fn install(
    root: &Path,
    r: &Release,
    mut report: impl FnMut(Progress),
) -> Result<(), Issue> {
    if r.package == Package::Ffmpeg && !cfg!(any(target_os = "linux", windows)) {
        return Err(Issue::Unsupported);
    }
    let root = root.to_owned();
    let p = r.package;
    let stage = spawn_blocking(move || staging(&root, p))
        .await
        .map_err(|_| Issue::Storage)??;
    r.download(&stage.path().join("payload"), |percent| {
        report(Progress::Download(percent))
    })
    .await?;
    finish(stage, p, &r.version, &r.digest, report).await
}

fn staging(root: &Path, p: Package) -> Result<TempDir, Issue> {
    fs::create_dir_all(root).map_err(storage)?;
    tempfile::Builder::new()
        .prefix(&format!("{}-", tools(p)[0]))
        .rand_bytes(16)
        .tempdir_in(root)
        .map_err(storage)
}

async fn finish(
    stage: TempDir,
    p: Package,
    tag: &str,
    digest: &str,
    mut report: impl FnMut(Progress),
) -> Result<(), Issue> {
    report(Progress::Verify);
    let dir = stage.path();
    let payload = dir.join("payload");
    let source = payload.clone();
    if spawn_blocking(move || checksum(&source))
        .await
        .map_err(|_| Issue::Storage)??
        != digest
    {
        return Err(Issue::Integrity);
    }
    match p {
        Package::YtDlp => tokio::fs::rename(payload, dir.join(executable("yt-dlp")))
            .await
            .map_err(storage)?,
        Package::Ffmpeg => {
            report(Progress::Extract);
            extract(dir).await?;
            tokio::fs::remove_file(payload).await.map_err(storage)?;
        }
    }
    report(Progress::Install);
    let path = dir.to_owned();
    let hashes = spawn_blocking(move || prepare(&path, p))
        .await
        .map_err(|_| Issue::Storage)??;
    if p == Package::YtDlp && hashes[0] != digest {
        return Err(Issue::Integrity);
    }
    let version = probe(dir, tools(p)[0]).await?;
    match p {
        Package::YtDlp if version != tag => return Err(Issue::Version),
        Package::Ffmpeg if probe(dir, "ffprobe").await? != version => return Err(Issue::Version),
        _ => {}
    }
    let generation = dir
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| s.rsplit('-').next())
        .ok_or(Issue::Storage)?
        .to_owned();
    let record = Manifest {
        generation,
        digest: digest.to_owned(),
        version,
        hashes,
    };
    spawn_blocking(move || publish(stage, p, record))
        .await
        .map_err(|_| Issue::Storage)?
}

fn prepare(dir: &Path, p: Package) -> Result<Vec<String>, Issue> {
    let values = hashes(dir, p)?;
    #[cfg(unix)]
    for name in tools(p) {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(
            dir.join(executable(name)),
            fs::Permissions::from_mode(0o700),
        )
        .map_err(storage)?;
    }
    Ok(values)
}

fn publish(stage: TempDir, p: Package, record: Manifest) -> Result<(), Issue> {
    let root = stage.path().parent().ok_or(Issue::Storage)?;
    let mut file = NamedTempFile::new_in(root).map_err(storage)?;
    let bytes = serde_json::to_vec(&record).map_err(|_| Issue::Storage)?;
    file.write_all(&bytes).map_err(storage)?;
    file.as_file().sync_all().map_err(storage)?;
    // 仅切换清单，避免中断仍在使用旧版本的任务。
    file.persist(manifest(root, p))
        .map_err(|_| Issue::Storage)?;
    let _ = stage.keep();
    Ok(())
}

fn valid_version(value: &str) -> bool {
    value.len() <= 256
        && value.bytes().any(|b| b.is_ascii_digit())
        && value.bytes().all(|b| b.is_ascii_graphic())
}

async fn probe(dir: &Path, name: &str) -> Result<String, Issue> {
    let mut cmd = crate::command(dir.join(executable(name)));
    cmd.arg(if name == "yt-dlp" {
        "--version"
    } else {
        "-version"
    });
    let output = timeout(Duration::from_secs(30), cmd.output())
        .await
        .map_err(|_| Issue::Version)?
        .map_err(|_| Issue::Version)?;
    if !output.status.success() {
        return Err(Issue::Version);
    }
    let text = std::str::from_utf8(&output.stdout).map_err(|_| Issue::Version)?;
    let version = if name == "yt-dlp" {
        text.trim()
    } else {
        let mut words = text.split_whitespace();
        if words.next() != Some(name) || words.next() != Some("version") {
            return Err(Issue::Version);
        }
        words.next().ok_or(Issue::Version)?
    };
    if !valid_version(version) {
        return Err(Issue::Version);
    }
    Ok(version.to_owned())
}

fn member<'a>(listing: &'a str, name: &str) -> Result<&'a str, Issue> {
    let suffix = format!("/bin/{}", executable(name));
    let mut entries = listing.lines().filter(|line| line.ends_with(&suffix));
    let entry = entries.next().ok_or(Issue::Archive)?;
    let prefix = entry.strip_suffix(&suffix).ok_or(Issue::Archive)?;
    if entries.next().is_some()
        || prefix.is_empty()
        || matches!(prefix, "." | "..")
        || !prefix
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"._+-".contains(&c))
    {
        return Err(Issue::Archive);
    }
    Ok(entry)
}

async fn extract(dir: &Path) -> Result<(), Issue> {
    let tar = || {
        let mut cmd = crate::command("tar");
        cmd.current_dir(dir).env_remove("TAR_OPTIONS");
        cmd
    };
    let output = tar()
        .args(["-tf", "payload"])
        .output()
        .await
        .map_err(|_| Issue::Archive)?;
    if !output.status.success() {
        return Err(Issue::Archive);
    }
    let listing = std::str::from_utf8(&output.stdout).map_err(|_| Issue::Archive)?;
    let ffmpeg = member(listing, "ffmpeg")?;
    let ffprobe = member(listing, "ffprobe")?;
    if ffmpeg.split('/').next() != ffprobe.split('/').next() {
        return Err(Issue::Archive);
    }
    for (name, entry) in [("ffmpeg", ffmpeg), ("ffprobe", ffprobe)] {
        // 只读取文件内容，不允许压缩包指定路径、链接和权限。
        let path = dir.join(executable(name));
        let file = tokio::fs::File::create_new(&path).await.map_err(storage)?;
        let status = tar()
            .args(["-xOf", "payload", "--", entry])
            .stdout(Stdio::from(file.into_std().await))
            .status()
            .await
            .map_err(|_| Issue::Archive)?;
        if !status.success() || tokio::fs::metadata(path).await.map_err(storage)?.len() == 0 {
            return Err(Issue::Archive);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_unique_bin_members() {
        let entry = format!("ffmpeg-N-123/bin/{}", executable("ffmpeg"));
        assert_eq!(member(&entry, "ffmpeg"), Ok(entry.as_str()));
        for bad in [
            format!("../{entry}"),
            format!("/{entry}"),
            format!("{entry}\n{entry}"),
        ] {
            assert_eq!(member(&bad, "ffmpeg"), Err(Issue::Archive));
        }
    }
    #[test]
    fn rejects_manifest_paths() -> Result<(), Issue> {
        let root = tempfile::tempdir().map_err(storage)?;
        let p = Package::Ffmpeg;
        let record = Manifest {
            generation: "../outside-folder".into(),
            digest: "a".repeat(64),
            version: "7.1".into(),
            hashes: vec![],
        };
        fs::write(
            manifest(root.path(), p),
            serde_json::to_vec(&record).map_err(|_| Issue::Storage)?,
        )
        .map_err(storage)?;
        assert!(matches!(
            select(root.path(), p, true),
            Err(Issue::Integrity)
        ));
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn failed_upgrade_preserves_previous_generation() -> Result<(), Issue> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(storage)?
            .block_on(async {
                let temp = tempfile::tempdir().map_err(storage)?;
                let root = temp.path();
                let p = Package::YtDlp;
                assert!(current(root, p).await?.is_none());
                let stage = |version: &str| -> Result<(TempDir, String), Issue> {
                    let dir = staging(root, p)?;
                    let file = dir.path().join("payload");
                    fs::write(&file, format!("#!/bin/sh\necho {version}\n")).map_err(storage)?;
                    Ok((dir, checksum(&file)?))
                };
                let (first, digest) = stage("2026.01.01")?;
                finish(first, p, "2026.01.01", &digest, |_| {}).await?;
                let old = current(root, p).await?.ok_or(Issue::Storage)?;
                let (bad, _) = stage("2026.02.01")?;
                assert_eq!(
                    finish(bad, p, "2026.02.01", &digest, |_| {}).await,
                    Err(Issue::Integrity)
                );
                let (wrong, hash) = stage("2026.02.01")?;
                assert_eq!(
                    finish(wrong, p, "2026.03.01", &hash, |_| {}).await,
                    Err(Issue::Version)
                );
                assert_eq!(current(root, p).await?.ok_or(Issue::Storage)?.dir, old.dir);
                let (new, hash) = stage("2026.02.01")?;
                let mut phases = Vec::new();
                finish(new, p, "2026.02.01", &hash, |phase| phases.push(phase)).await?;
                assert!(phases == [Progress::Verify, Progress::Install]);
                assert_eq!(checksum(&old.dir.join("yt-dlp"))?, digest);
                let installed = current(root, p).await?.ok_or(Issue::Storage)?;
                assert_eq!(installed.version, "2026.02.01");
                fs::write(installed.dir.join("yt-dlp"), "changed").map_err(storage)?;
                assert!(matches!(current(root, p).await, Err(Issue::Integrity)));
                Ok(())
            })
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn ffmpeg_pair_must_match_and_remain_intact() -> Result<(), Issue> {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .map_err(storage)?
            .block_on(async {
                let temp = tempfile::tempdir().map_err(storage)?;
                let root = temp.path();
                let p = Package::Ffmpeg;
                let bin = root.join("build/bin");
                fs::create_dir_all(&bin).map_err(storage)?;
                fs::write(bin.join("ffmpeg"), "#!/bin/sh\necho ffmpeg version N-123\n")
                    .map_err(storage)?;
                fs::write(bin.join("extra"), "unused").map_err(storage)?;
                for version in ["N-124", "N-123"] {
                    fs::write(
                        bin.join("ffprobe"),
                        format!("#!/bin/sh\necho ffprobe version {version}\n"),
                    )
                    .map_err(storage)?;
                    let stage = staging(root, p)?;
                    let archive = stage.path().join("payload");
                    let status = crate::command("tar")
                        .current_dir(root)
                        .arg("-cJf")
                        .arg(&archive)
                        .arg("build")
                        .status()
                        .await
                        .map_err(storage)?;
                    assert!(status.success());
                    let result = finish(stage, p, "latest", &checksum(&archive)?, |_| {}).await;
                    if version == "N-124" {
                        assert_eq!(result, Err(Issue::Version));
                        assert!(current(root, p).await?.is_none());
                    } else {
                        result?;
                    }
                }
                let installed = current(root, p).await?.ok_or(Issue::Storage)?;
                assert_eq!(installed.version, "N-123");
                assert_eq!(fs::read_dir(&installed.dir).map_err(storage)?.count(), 2);
                let path = manifest(root, p);
                let text = fs::read_to_string(&path).map_err(storage)?;
                let hash = checksum(&installed.dir.join("ffprobe"))?;
                fs::write(&path, text.replace(&hash, &"0".repeat(64))).map_err(storage)?;
                assert!(matches!(current(root, p).await, Err(Issue::Integrity)));
                fs::write(path, text).map_err(storage)?;
                fs::write(installed.dir.join("ffprobe"), "changed").map_err(storage)?;
                assert!(matches!(current(root, p).await, Err(Issue::Integrity)));
                Ok(())
            })
    }
}
