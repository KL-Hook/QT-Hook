use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use std::{
    process::{Command, Stdio},
    sync::atomic::{AtomicBool, Ordering},
};
use tauri::{Manager, WebviewWindow, ipc::Channel as IpcChannel};

#[derive(Serialize)]
#[serde(tag = "phase", rename_all = "snake_case")]
pub(crate) enum InstallProgress {
    Downloading { percent: u8 },
    DownloadingUnknown,
    Extracting,
    Verifying,
}

pub(super) fn download_events(mut send: impl FnMut(InstallProgress)) -> impl FnMut(Option<u8>) {
    move |percent| {
        send(match percent {
            Some(percent) => InstallProgress::Downloading { percent },
            None => InstallProgress::DownloadingUnknown,
        });
        // EOF precedes SHA-256 finalization and comparison in download_verified.
        if percent == Some(100) {
            send(InstallProgress::Verifying);
        }
    }
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(crate) enum BundledYtdlpStatus {
    Missing,
    Unavailable,
    Ready { version: String },
}

const NAME: &str = if cfg!(windows) {
    "qt-hook-yt-dlp.exe"
} else {
    "qt-hook-yt-dlp"
};
const YTDLP_VERSION: &str = "2026.12.06";
const YTDLP_ASSET: &str = if cfg!(windows) {
    "yt-dlp.exe"
} else if cfg!(target_os = "macos") {
    "yt-dlp_macos"
} else if cfg!(target_arch = "aarch64") {
    "yt-dlp_linux_aarch64"
} else {
    "yt-dlp_linux"
};
const YTDLP_SHA256: &str = match (
    cfg!(windows),
    cfg!(target_os = "macos"),
    cfg!(target_arch = "aarch64"),
) {
    (true, _, _) => "ac8abef21e2c2a6a341cff7969b05497aad40390b22beb5ab1bd1cdcf8792df5",
    (false, true, _) => "4cc85940e10e5d7f8705d1461dba87fda6d9f703fc3ea3de978349c4492c1417",
    (false, false, true) => "08f4e51c5b8ed97db1a9ee4b0a30d4865472223f8ebb8684dc343f726e2cac31",
    _ => "babeaad74de6d6457ea026b3934fff8de57e0d65a353d93895957af07c427046",
};

fn bundled_path() -> Option<PathBuf> {
    Some(
        tauri::utils::platform::current_exe()
            .ok()?
            .with_file_name(NAME),
    )
}

fn probe(path: &Path) -> BundledYtdlpStatus {
    if !path.exists() {
        return BundledYtdlpStatus::Missing;
    }
    match system_version(path, Dependency::Ytdlp) {
        Some(version) => BundledYtdlpStatus::Ready { version },
        None => BundledYtdlpStatus::Unavailable,
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Channel {
    Bundled,
    Stable,
}

#[derive(Serialize)]
pub(crate) struct YtdlpStatus {
    bundled: BundledYtdlpStatus,
    stable: BundledYtdlpStatus,
    selected: Channel,
}

fn channel(dir: &Path) -> Channel {
    if fs::read_to_string(dir.join("channel")).is_ok_and(|value| value == "stable") {
        Channel::Stable
    } else {
        Channel::Bundled
    }
}

fn preferred_channels(preferred: Channel) -> [Channel; 2] {
    match preferred {
        Channel::Bundled => [Channel::Bundled, Channel::Stable],
        Channel::Stable => [Channel::Stable, Channel::Bundled],
    }
}

fn status(dir: &Path) -> YtdlpStatus {
    let bundled = bundled_path().map_or(BundledYtdlpStatus::Unavailable, |path| probe(&path));
    let stable = probe(&dir.join(NAME));
    let preference = channel(dir);
    let selected = preferred_channels(preference)
        .into_iter()
        .find(|candidate| {
            let status = match candidate {
                Channel::Bundled => &bundled,
                Channel::Stable => &stable,
            };
            matches!(status, BundledYtdlpStatus::Ready { .. })
        })
        .unwrap_or(preference);
    YtdlpStatus {
        bundled,
        stable,
        selected,
    }
}

static MUTATING: AtomicBool = AtomicBool::new(false);
pub(super) struct Mutation;
impl Mutation {
    pub(super) fn start() -> Result<Self, String> {
        MUTATING
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map(|_| Self)
            .map_err(|_| "A dependency operation is already running".into())
    }
}
impl Drop for Mutation {
    fn drop(&mut self) {
        MUTATING.store(false, Ordering::Release);
    }
}

pub(crate) fn directory(window: &WebviewWindow) -> Result<PathBuf, String> {
    super::require_main(window)?;
    window
        .path()
        .app_local_data_dir()
        .map(|path| path.join("dependencies/yt-dlp"))
        .map_err(|error| error.to_string())
}

fn disk_error(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn save_channel(dir: &Path, selected: Channel) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(disk_error)?;
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(disk_error)?;
    let value = match selected {
        Channel::Bundled => "bundled",
        Channel::Stable => "stable",
    };
    file.write_all(value.as_bytes()).map_err(disk_error)?;
    file.persist(dir.join("channel")).map_err(disk_error)?;
    Ok(())
}

#[tauri::command]
pub(crate) async fn get_ytdlp_status(window: WebviewWindow) -> Result<YtdlpStatus, String> {
    let dir = directory(&window)?;
    tauri::async_runtime::spawn_blocking(move || status(&dir))
        .await
        .map_err(disk_error)
}

#[tauri::command]
pub(crate) async fn check_ytdlp_stable_update(window: WebviewWindow) -> Result<String, String> {
    super::require_main(&window)?;
    let client = reqwest::Client::builder()
        .user_agent("QT-Hook")
        .build()
        .map_err(|e| e.to_string())?;
    let release =
        crate::release::latest(&client, "yt-dlp/yt-dlp", "yt-dlp release metadata").await?;
    if !crate::release::valid_version_tag(&release.tag_name) || release.tag_name != YTDLP_VERSION {
        return Err("yt-dlp stable release is not pinned".into());
    }
    let asset = release
        .assets
        .iter()
        .find(|asset| asset.name == YTDLP_ASSET)
        .ok_or("yt-dlp stable asset unavailable")?;
    if crate::release::asset_digest(asset).as_deref() != Some(YTDLP_SHA256) {
        return Err("yt-dlp stable asset is not pinned".into());
    }
    Ok(release.tag_name)
}

#[tauri::command]
pub(crate) async fn install_ytdlp_stable(
    window: WebviewWindow,
    progress: IpcChannel<InstallProgress>,
) -> Result<YtdlpStatus, String> {
    let mutation = Mutation::start()?;
    let dir = directory(&window)?;
    super::require_main(&window)?;
    let client = reqwest::Client::builder()
        .user_agent("QT-Hook")
        .build()
        .map_err(|e| e.to_string())?;
    let release =
        crate::release::latest(&client, "yt-dlp/yt-dlp", "yt-dlp release metadata").await?;
    if !crate::release::valid_version_tag(&release.tag_name) || release.tag_name != YTDLP_VERSION {
        return Err("yt-dlp stable release is not pinned".into());
    }
    let asset = release
        .assets
        .iter()
        .find(|asset| asset.name == YTDLP_ASSET)
        .ok_or("yt-dlp stable asset unavailable")?;
    if crate::release::asset_digest(asset).as_deref() != Some(YTDLP_SHA256) {
        return Err("yt-dlp stable asset is not pinned".into());
    }
    let url = format!(
        "https://github.com/yt-dlp/yt-dlp/releases/download/{}/{}",
        release.tag_name, YTDLP_ASSET
    );
    let temporary = crate::release::download_verified(
        &client,
        &url,
        &dir,
        YTDLP_SHA256,
        "yt-dlp download",
        download_events(|event| {
            let _ = progress.send(event);
        }),
    )
    .await?;
    tauri::async_runtime::spawn_blocking(move || {
        let _mutation = mutation;
        let target = dir.join(NAME);
        let staging = tempfile::tempdir_in(&dir).map_err(disk_error)?;
        let candidate = staging.path().join(NAME);
        fs::rename(&temporary, &candidate).map_err(disk_error)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&candidate, fs::Permissions::from_mode(0o755))
                .map_err(disk_error)?;
        }
        if !matches!(probe(&candidate), BundledYtdlpStatus::Ready { .. }) {
            return Err("yt-dlp stable executable verification failed".into());
        }
        crate::release::atomic_commit(&candidate, &target)?;
        save_channel(&dir, Channel::Stable)?;
        Ok(status(&dir))
    })
    .await
    .map_err(disk_error)?
}

#[tauri::command]
pub(crate) async fn set_ytdlp_channel(
    window: WebviewWindow,
    selected: Channel,
) -> Result<YtdlpStatus, String> {
    let dir = directory(&window)?;
    let mutation = Mutation::start()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _mutation = mutation;
        let mut snapshot = status(&dir);
        let candidate = match selected {
            Channel::Bundled => &snapshot.bundled,
            Channel::Stable => &snapshot.stable,
        };
        if !matches!(candidate, BundledYtdlpStatus::Ready { .. }) {
            return Err("The selected yt-dlp channel is unavailable".into());
        }
        save_channel(&dir, selected)?;
        snapshot.selected = selected;
        Ok(snapshot)
    })
    .await
    .map_err(disk_error)?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verification_starts_at_download_eof() {
        let mut events = Vec::new();
        [None, Some(99), Some(100)]
            .into_iter()
            .for_each(download_events(|event| events.push(event)));
        assert!(matches!(
            events.as_slice(),
            [
                InstallProgress::DownloadingUnknown,
                InstallProgress::Downloading { percent: 99 },
                InstallProgress::Downloading { percent: 100 },
                InstallProgress::Verifying
            ]
        ));
    }

    #[test]
    fn channel_defaults_to_bundled_and_persists_changes() {
        let dir = tempfile::tempdir().unwrap();
        assert!(matches!(channel(dir.path()), Channel::Bundled));
        save_channel(dir.path(), Channel::Stable).unwrap();
        assert!(matches!(channel(dir.path()), Channel::Stable));
        save_channel(dir.path(), Channel::Bundled).unwrap();
        assert!(matches!(channel(dir.path()), Channel::Bundled));
    }

    #[test]
    fn probe_ffprobe_rejects_unusable_binary() {
        let dir = tempfile::tempdir().unwrap();
        let ffmpeg = dir.path().join(Dependency::Ffmpeg.program());
        fs::write(&ffmpeg, "dummy").unwrap();
        assert!(
            probe_ffprobe(&ffmpeg.with_file_name(if cfg!(windows) {
                "ffprobe.exe"
            } else {
                "ffprobe"
            }))
            .is_none()
        );
    }

    #[cfg(unix)]
    #[test]
    fn probes_system_versions_and_rejects_unusable_output() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let executable = dir.path().join("dependency");
        for (dependency, stdout, expected) in [
            (Dependency::Ytdlp, "2026.12.06", Some("2026.12.06")),
            (
                Dependency::Ffmpeg,
                "ffmpeg version 8.0 Copyright",
                Some("8.0"),
            ),
            (Dependency::Ffmpeg, "unexpected output", None),
        ] {
            fs::write(
                &executable,
                format!("#!/bin/sh\nprintf '%s\\n' '{stdout}'\n"),
            )
            .unwrap();
            fs::set_permissions(&executable, fs::Permissions::from_mode(0o700)).unwrap();
            assert_eq!(system_version(&executable, dependency).as_deref(), expected);
        }
    }

    #[cfg(unix)]
    #[test]
    fn ytdlp_falls_back_when_preferred_binary_cannot_run() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let broken = dir.path().join("broken");
        fs::write(&broken, b"unusable").unwrap();
        let ready = dir.path().join("ready");
        fs::write(&ready, b"#!/bin/sh\nprintf '2026.12.06\\n'\n").unwrap();
        fs::set_permissions(&ready, fs::Permissions::from_mode(0o700)).unwrap();

        assert_eq!(
            resolve_ytdlp(Channel::Stable, Some(ready.clone()), broken.clone()),
            Some(ready.clone())
        );
        assert_eq!(
            resolve_ytdlp(Channel::Bundled, Some(broken), ready.clone()),
            Some(ready)
        );
    }

    #[cfg(unix)]
    #[test]
    fn previously_installed_stable_is_still_resolved() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let installed = dir.path().join(NAME);
        fs::write(&installed, b"#!/bin/sh\nprintf '2026.12.06\\n'\n").unwrap();
        fs::set_permissions(&installed, fs::Permissions::from_mode(0o700)).unwrap();
        save_channel(dir.path(), Channel::Stable).unwrap();

        assert!(matches!(
            status(dir.path()).stable,
            BundledYtdlpStatus::Ready { .. }
        ));
        assert_eq!(download_ytdlp(dir.path()), Ok(installed));
    }
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Dependency {
    Ytdlp,
    Ffmpeg,
}

impl Dependency {
    pub(super) fn program(self) -> &'static str {
        match (self, cfg!(windows)) {
            (Self::Ytdlp, false) => "yt-dlp",
            (Self::Ytdlp, true) => "yt-dlp.exe",
            (Self::Ffmpeg, false) => "ffmpeg",
            (Self::Ffmpeg, true) => "ffmpeg.exe",
        }
    }

    fn source_file(self) -> &'static str {
        match self {
            Self::Ytdlp => "yt-dlp-source",
            Self::Ffmpeg => "ffmpeg-source",
        }
    }
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Source {
    Managed,
    Bundled,
    System,
}

#[derive(Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub(super) enum SystemBinary {
    Missing,
    Unavailable { path: PathBuf },
    Ready { path: PathBuf, version: String },
}

#[derive(Serialize)]
pub(crate) struct DependencySourceStatus {
    source: Source,
    system: SystemBinary,
    #[serde(skip_serializing_if = "Option::is_none")]
    managed: Option<SystemBinary>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bundled: Option<SystemBinary>,
}

pub(super) fn probe_output_line(
    path: &Path,
    args: impl IntoIterator<Item = impl AsRef<std::ffi::OsStr>>,
) -> Option<String> {
    use std::io::{Read, Seek};
    use std::time::{Duration, Instant};

    let mut output = tempfile::tempfile().ok()?;
    let mut command = Command::new(path);
    command.stdin(Stdio::null());
    command.stdout(output.try_clone().ok()?);
    command.stderr(output.try_clone().ok()?);
    command.args(args);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(0x08000000); // CREATE_NO_WINDOW
    }
    let mut child = command.spawn().ok()?;
    let start = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => break,
            Ok(Some(_)) => return None,
            Ok(None) if start.elapsed() < Duration::from_secs(3) => {
                std::thread::sleep(Duration::from_millis(25));
            }
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    output.rewind().ok()?;
    let mut bytes = Vec::new();
    output.take(4096).read_to_end(&mut bytes).ok()?;
    Some(
        String::from_utf8_lossy(&bytes)
            .lines()
            .next()?
            .trim()
            .to_owned(),
    )
}

pub(super) fn probe_ffprobe(path: &Path) -> Option<()> {
    probe_output_line(path, ["-version"])?
        .starts_with("ffprobe version ")
        .then_some(())
}

pub(super) fn system_version(path: &Path, dependency: Dependency) -> Option<String> {
    let output = match dependency {
        Dependency::Ytdlp => probe_output_line(path, ["--ignore-config", "--version"]),
        Dependency::Ffmpeg => probe_output_line(path, ["-version"]),
    }?;
    let first = output.as_str();
    let version = match dependency {
        Dependency::Ytdlp if first.as_bytes().first()?.is_ascii_digit() => first,
        Dependency::Ytdlp => return None,
        Dependency::Ffmpeg => first
            .strip_prefix("ffmpeg version ")?
            .split_whitespace()
            .next()?,
    };
    (!version.is_empty() && version.len() <= 128 && !version.contains(char::is_whitespace))
        .then(|| version.to_owned())
}

fn resolve_system(dependency: Dependency) -> SystemBinary {
    let mut dirs: Vec<_> = std::env::var_os("PATH")
        .map(|path| std::env::split_paths(&path).collect())
        .unwrap_or_default();
    #[cfg(unix)]
    dirs.extend(
        [
            "/opt/homebrew/bin",
            "/usr/local/bin",
            "/usr/bin",
            "/opt/local/bin",
        ]
        .map(PathBuf::from),
    );
    #[cfg(windows)]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            dirs.push(PathBuf::from(local).join("Microsoft/WinGet/Links"));
        }
        if let Some(profile) = std::env::var_os("USERPROFILE") {
            dirs.push(PathBuf::from(profile).join("scoop/shims"));
        }
        if let Some(program_data) = std::env::var_os("ProgramData") {
            dirs.push(PathBuf::from(program_data).join("chocolatey/bin"));
        }
    }
    // Ignore relative PATH entries and probe each absolute candidate only once.
    let mut seen = std::collections::HashSet::new();
    let mut first_failure = None;
    for dir in dirs.into_iter().filter(|dir| dir.is_absolute()) {
        let path = dir.join(dependency.program());
        if !path.is_file() || !seen.insert(path.clone()) {
            continue;
        }
        if let Some(version) = system_version(&path, dependency) {
            return SystemBinary::Ready { path, version };
        }
        first_failure.get_or_insert(path);
    }
    first_failure.map_or(SystemBinary::Missing, |path| SystemBinary::Unavailable {
        path,
    })
}

fn source_choice(dir: &Path, dependency: Dependency) -> Source {
    match fs::read_to_string(dir.join(dependency.source_file())).as_deref() {
        Ok("system") => Source::System,
        Ok("managed") => Source::Managed,
        Ok("bundled") if dependency == Dependency::Ffmpeg => Source::Bundled,
        _ if dependency == Dependency::Ffmpeg => Source::Bundled,
        _ => Source::Managed,
    }
}

pub(super) fn source_status(dir: &Path, dependency: Dependency) -> DependencySourceStatus {
    let mut source = source_choice(dir, dependency);
    let system = resolve_system(dependency);
    let (managed, bundled) = if dependency == Dependency::Ffmpeg {
        let managed = super::ffmpeg::managed_status(dir);
        let bundled = super::ffmpeg::bundled_status();
        source = effective_ffmpeg_source(source, &managed, &bundled, &system);
        (Some(managed), Some(bundled))
    } else {
        (None, None)
    };
    DependencySourceStatus {
        source,
        system,
        managed,
        bundled,
    }
}

fn effective_ffmpeg_source(
    preferred: Source,
    managed: &SystemBinary,
    bundled: &SystemBinary,
    system: &SystemBinary,
) -> Source {
    let ready = |binary: &SystemBinary| matches!(binary, SystemBinary::Ready { .. });
    ffmpeg_sources(preferred)
        .iter()
        .copied()
        .find(|source| match source {
            Source::Managed => ready(managed),
            Source::Bundled => ready(bundled),
            Source::System => preferred == Source::System || ready(system),
        })
        .unwrap_or(Source::Managed)
}

fn ffmpeg_sources(preferred: Source) -> &'static [Source] {
    match preferred {
        Source::Managed => &[Source::Managed, Source::Bundled, Source::System],
        Source::Bundled => &[Source::Bundled, Source::Managed, Source::System],
        Source::System => &[Source::System],
    }
}

fn install_source_file(dir: &Path, name: &str, value: &str) -> Result<(), String> {
    fs::create_dir_all(dir).map_err(disk_error)?;
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(disk_error)?;
    file.write_all(value.as_bytes()).map_err(disk_error)?;
    file.persist(dir.join(name)).map_err(disk_error)?;
    Ok(())
}

#[tauri::command]
pub(crate) async fn get_dependency_source(
    window: WebviewWindow,
    dependency: Dependency,
) -> Result<DependencySourceStatus, String> {
    let dir = directory(&window)?;
    tauri::async_runtime::spawn_blocking(move || source_status(&dir, dependency))
        .await
        .map_err(disk_error)
}

#[tauri::command]
pub(crate) async fn set_dependency_source(
    window: WebviewWindow,
    dependency: Dependency,
    source: Source,
) -> Result<DependencySourceStatus, String> {
    let dir = directory(&window)?;
    let mutation = Mutation::start()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _mutation = mutation;
        let mut status = source_status(&dir, dependency);
        if source == Source::System && !matches!(&status.system, SystemBinary::Ready { .. }) {
            return Err("The system executable is unavailable".into());
        }
        if source == Source::Bundled && !matches!(&status.bundled, Some(SystemBinary::Ready { .. }))
        {
            return Err("The bundled FFmpeg is unavailable".into());
        }
        let value = match source {
            Source::Bundled => "bundled",
            Source::Managed => "managed",
            Source::System => "system",
        };
        install_source_file(&dir, dependency.source_file(), value)?;
        status.source = source;
        Ok(status)
    })
    .await
    .map_err(disk_error)?
}

pub(crate) fn download_ytdlp(dir: &Path) -> Result<PathBuf, &'static str> {
    if fs::read_to_string(dir.join(Dependency::Ytdlp.source_file()))
        .is_ok_and(|value| value == "system")
    {
        return system_path(Dependency::Ytdlp).ok_or("yt_dlp_unavailable");
    }
    resolve_ytdlp(channel(dir), bundled_path(), dir.join(NAME)).ok_or("yt_dlp_unavailable")
}

fn resolve_ytdlp(preferred: Channel, bundled: Option<PathBuf>, stable: PathBuf) -> Option<PathBuf> {
    preferred_channels(preferred)
        .into_iter()
        .filter_map(|candidate| match candidate {
            Channel::Bundled => bundled.as_deref(),
            Channel::Stable => Some(stable.as_path()),
        })
        .find(|path| matches!(probe(path), BundledYtdlpStatus::Ready { .. }))
        .map(Path::to_path_buf)
}

fn system_path(dependency: Dependency) -> Option<PathBuf> {
    match resolve_system(dependency) {
        SystemBinary::Ready { path, .. } => Some(path),
        _ => None,
    }
}

pub(crate) fn download_ffmpeg(dir: &Path) -> Option<PathBuf> {
    ffmpeg_sources(source_choice(dir, Dependency::Ffmpeg))
        .iter()
        .find_map(|source| {
            let status = match source {
                Source::Managed => super::ffmpeg::managed_status(dir),
                Source::Bundled => super::ffmpeg::bundled_status(),
                Source::System => resolve_system(Dependency::Ffmpeg),
            };
            match status {
                SystemBinary::Ready { path, .. } => Some(path),
                _ => None,
            }
        })
}
