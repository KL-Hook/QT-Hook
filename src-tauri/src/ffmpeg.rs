use super::dependencies::{
    self, Dependency, DependencySourceStatus, InstallProgress, SystemBinary,
};
use std::{
    fs,
    io::Write,
    path::{Path, PathBuf},
};
use tauri::{WebviewWindow, ipc::Channel};

const ACTIVE: &str = "ffmpeg-current";
const FFMPEG: &str = if cfg!(windows) {
    "ffmpeg.exe"
} else {
    "ffmpeg"
};
const FFPROBE: &str = if cfg!(windows) {
    "ffprobe.exe"
} else {
    "ffprobe"
};
const RELEASE_TAG: &str = "autobuild-2026-12-08-12-40";
const BUILD: &str = "ffmpeg-N-129650-g2b5f17425f";
const ASSET: &str = if cfg!(windows) {
    "ffmpeg-N-129650-g2b5f17425f-win64-gpl.zip"
} else if cfg!(target_arch = "aarch64") {
    "ffmpeg-N-129650-g2b5f17425f-linuxarm64-gpl.tar.xz"
} else {
    "ffmpeg-N-129650-g2b5f17425f-linux64-gpl.tar.xz"
};
const ARCHIVE_SHA256: &str = if cfg!(windows) {
    "54138c869a3221648afc4d0f1b08b636b2f201c18b77cfd7d2cebd8f76ce0570"
} else if cfg!(target_arch = "aarch64") {
    "83b648ad57ed69d2d2ff7bd535df5e1e0fe8f25b5d834c3e293749cec2abb8b6"
} else {
    "193960db91431a4be5b039ec511060783b455daf18bc8ea0755d689b649106a8"
};

#[cfg(unix)]
fn make_executable(path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())
}

#[cfg(not(unix))]
fn make_executable(_path: &Path) -> Result<(), String> {
    Ok(())
}

fn version_dir(dir: &Path, digest: &str) -> PathBuf {
    dir.join("ffmpeg").join(digest)
}

fn probe_version(dir: &Path) -> Option<String> {
    let version = dependencies::system_version(&dir.join(FFMPEG), Dependency::Ffmpeg)?;
    dependencies::probe_ffprobe(&dir.join(FFPROBE))?;
    Some(version)
}

pub(super) fn bundled_status() -> SystemBinary {
    if !cfg!(target_os = "linux")
        || !tauri::utils::platform::current_exe()
            .is_ok_and(|path| path == Path::new("/usr/bin/tauri-hook"))
    {
        return SystemBinary::Missing;
    }
    let dir = Path::new("/usr/lib/QT-Hook/ffmpeg");
    let path = dir.join(FFMPEG);
    if !path.is_file() {
        return SystemBinary::Missing;
    }
    match probe_version(dir) {
        Some(version) => SystemBinary::Ready { path, version },
        None => SystemBinary::Unavailable { path },
    }
}

pub(super) fn managed_status(dir: &Path) -> SystemBinary {
    match managed_status_in(dir) {
        SystemBinary::Missing => {
            // Older builds kept managed FFmpeg at the app data root.
            if let Some(root) = dir.parent().and_then(Path::parent)
                && root != dir
            {
                return managed_status_in(root);
            }
            SystemBinary::Missing
        }
        status => status,
    }
}

fn managed_status_in(dir: &Path) -> SystemBinary {
    let Ok(digest) = fs::read_to_string(dir.join(ACTIVE)) else {
        return SystemBinary::Missing;
    };
    if !crate::release::valid_digest(&digest) {
        return SystemBinary::Missing;
    }
    let installed = version_dir(dir, &digest);
    let path = installed.join(FFMPEG);
    match probe_version(&installed) {
        Some(version) => SystemBinary::Ready { path, version },
        None => SystemBinary::Unavailable { path },
    }
}

fn extract_archive(archive: &Path, staging: &Path) -> Result<(), String> {
    fs::create_dir_all(staging).map_err(|e| e.to_string())?;
    if ASSET.ends_with(".zip") {
        let file = fs::File::open(archive).map_err(|e| e.to_string())?;
        let mut zip = zip::ZipArchive::new(file).map_err(|e| e.to_string())?;
        for index in 0..zip.len() {
            let mut entry = zip.by_index(index).map_err(|e| e.to_string())?;
            let name = entry.name().replace('\\', "/");
            let base = format!("{BUILD}-win64-gpl/bin/");
            let Some(relative) = name.strip_prefix(&base) else {
                continue;
            };
            if relative != FFMPEG && relative != FFPROBE {
                continue;
            }
            let target = staging.join(relative);
            let mut output = fs::File::create(&target).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut output).map_err(|e| e.to_string())?;
            make_executable(&target)?;
        }
    } else {
        let file = fs::File::open(archive).map_err(|e| e.to_string())?;
        let decoder = xz2::read::XzDecoder::new(file);
        let mut tar = tar::Archive::new(decoder);
        for entry in tar.entries().map_err(|e| e.to_string())? {
            let mut entry = entry.map_err(|e| e.to_string())?;
            let name = entry
                .path()
                .map_err(|e| e.to_string())?
                .to_string_lossy()
                .replace('\\', "/");
            let prefix = if ASSET.contains("linuxarm64") {
                format!("{BUILD}-linuxarm64-gpl/bin/")
            } else {
                format!("{BUILD}-linux64-gpl/bin/")
            };
            let Some(relative) = name.strip_prefix(&prefix) else {
                continue;
            };
            if relative != FFMPEG && relative != FFPROBE {
                continue;
            }
            let target = staging.join(relative);
            let mut output = fs::File::create(&target).map_err(|e| e.to_string())?;
            std::io::copy(&mut entry, &mut output).map_err(|e| e.to_string())?;
            make_executable(&target)?;
        }
    }
    Ok(())
}

fn save_active(dir: &Path, digest: &str) -> Result<(), String> {
    let mut file = tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
    file.write_all(digest.as_bytes())
        .map_err(|e| e.to_string())?;
    file.persist(dir.join(ACTIVE)).map_err(|e| e.to_string())?;
    Ok(())
}

#[tauri::command]
pub(crate) async fn install_ffmpeg(
    window: WebviewWindow,
    progress: Channel<dependencies::InstallProgress>,
) -> Result<DependencySourceStatus, String> {
    super::require_main(&window)?;
    // Managed FFmpeg builds are only published for Windows and Linux. Refuse the
    // managed install on macOS instead of downloading an unrunnable Linux binary;
    // macOS users should rely on a system or bundled FFmpeg.
    if cfg!(target_os = "macos") {
        return Err("ffmpeg_managed_unsupported".to_string());
    }
    let dir = dependencies::directory(&window)?;
    let mutation = dependencies::Mutation::start()?;
    let client = reqwest::Client::builder()
        .user_agent("QT-Hook")
        .build()
        .map_err(|e| e.to_string())?;
    let url = format!(
        "https://github.com/FFmpeg-Builds/FFmpeg-Builds/releases/download/{RELEASE_TAG}/{ASSET}"
    );
    let archive = crate::release::download_verified(
        &client,
        &url,
        &dir,
        ARCHIVE_SHA256,
        "FFmpeg download",
        dependencies::download_events(|event| {
            let _ = progress.send(event);
        }),
    )
    .await?;
    tauri::async_runtime::spawn_blocking(move || {
        let _mutation = mutation;
        let destination = version_dir(&dir, ARCHIVE_SHA256);
        if probe_version(&destination).is_none() {
            if destination.exists() {
                fs::remove_dir_all(&destination).map_err(|e| e.to_string())?;
            }
            let temporary = tempfile::tempdir_in(&dir).map_err(|e| e.to_string())?;
            let _ = progress.send(InstallProgress::Extracting);
            extract_archive(&archive, temporary.path())?;
            let _ = progress.send(InstallProgress::Verifying);
            if probe_version(temporary.path()).is_none() {
                return Err("FFmpeg executable verification failed".into());
            }
            let versions = dir.join("ffmpeg");
            fs::create_dir_all(&versions).map_err(|e| e.to_string())?;
            let installed = tempfile::tempdir_in(&versions).map_err(|e| e.to_string())?;
            for name in [FFMPEG, FFPROBE] {
                let target = installed.path().join(name);
                fs::copy(temporary.path().join(name), &target).map_err(|e| e.to_string())?;
                make_executable(&target)?;
            }
            fs::create_dir_all(destination.parent().unwrap()).map_err(|e| e.to_string())?;
            crate::release::atomic_commit(installed.path(), &destination)?;
        }
        save_active(&dir, ARCHIVE_SHA256)?;
        Ok(dependencies::source_status(&dir, Dependency::Ffmpeg))
    })
    .await
    .map_err(|e| e.to_string())?
}

/// 托管构建随应用固定发布：只要本地记录的摘要不是本版本内置的摘要，就需要更新。
fn needs_update(dir: &Path) -> bool {
    match fs::read_to_string(dir.join(ACTIVE)) {
        Ok(active) => active.trim() != ARCHIVE_SHA256,
        Err(_) => true,
    }
}

#[tauri::command]
pub(crate) async fn check_ffmpeg_update(window: WebviewWindow) -> Result<bool, String> {
    super::require_main(&window)?;
    let dir = dependencies::directory(&window)?;
    Ok(needs_update(&dir))
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn update_check_compares_the_installed_build_digest() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        assert!(needs_update(dir), "未安装时应提示安装");
        fs::write(dir.join(ACTIVE), "b".repeat(64)).unwrap();
        assert!(needs_update(dir), "旧构建应提示更新");
        fs::write(dir.join(ACTIVE), ARCHIVE_SHA256).unwrap();
        assert!(!needs_update(dir), "已是最新构建时不应提示更新");
    }

    #[test]
    fn marks_installed_binaries_executable() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("ffmpeg");
        fs::write(&path, b"binary").unwrap();
        make_executable(&path).unwrap();
        let mode = fs::metadata(&path).unwrap().permissions().mode();
        assert_eq!(mode & 0o111, 0o111);
    }

    #[test]
    fn previously_installed_ffmpeg_is_still_resolved() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path();
        let digest = "a".repeat(64);
        let installed = version_dir(dir, &digest);
        fs::create_dir_all(&installed).unwrap();
        fs::write(dir.join(ACTIVE), &digest).unwrap();

        for name in [FFMPEG, FFPROBE] {
            let path = installed.join(name);
            fs::write(
                &path,
                format!("#!/bin/sh\nprintf '%s\\n' '{name} version 8.0'\n"),
            )
            .unwrap();
            fs::set_permissions(&path, fs::Permissions::from_mode(0o700)).unwrap();
        }

        let ffmpeg = installed.join(FFMPEG);
        assert!(
            matches!(managed_status(dir), SystemBinary::Ready { path, version } if path == ffmpeg && version == "8.0")
        );
        assert_eq!(dependencies::download_ffmpeg(dir), Some(ffmpeg.clone()));
        let current = dir.join("dependencies/yt-dlp");
        assert_eq!(
            dependencies::download_ffmpeg(&current),
            Some(ffmpeg.clone())
        );

        fs::remove_file(installed.join(FFPROBE)).unwrap();
        assert!(
            matches!(managed_status(dir), SystemBinary::Unavailable { path } if path == ffmpeg)
        );
        assert_eq!(fs::read_to_string(dir.join(ACTIVE)).unwrap(), digest);
    }

    #[test]
    fn rejects_invalid_managed_version_directory() {
        let root = tempfile::tempdir().unwrap();
        fs::write(root.path().join(ACTIVE), "../unexpected").unwrap();
        assert!(matches!(managed_status(root.path()), SystemBinary::Missing));
    }
}
