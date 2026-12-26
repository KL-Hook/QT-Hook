use crate::command;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    time::Duration,
};
use tokio::time::timeout;

pub(super) fn executable(name: &str) -> String {
    format!("{name}{}", std::env::consts::EXE_SUFFIX)
}

pub(super) async fn resolve(tool: &str) -> Option<(PathBuf, String)> {
    let path = std::env::var_os("PATH");
    let dirs = path.iter().flat_map(std::env::split_paths);
    #[cfg(unix)]
    let dirs = dirs.chain(std::env::split_paths(std::ffi::OsStr::new(
        "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/opt/local/bin",
    )));
    resolve_in(tool, dirs).await
}

async fn resolve_in(tool: &str, dirs: impl Iterator<Item = PathBuf>) -> Option<(PathBuf, String)> {
    let name = executable(tool);
    let mut seen = HashSet::new();
    for dir in dirs.filter(|dir| dir.is_absolute()) {
        let path = dir.join(&name);
        if path.is_file()
            && seen.insert(path.clone())
            && let Some(version) = probe(&path, tool).await
        {
            return Some((path, version));
        }
    }
    None
}

async fn probe(path: &Path, tool: &str) -> Option<String> {
    let flag = if tool == "yt-dlp" {
        "--version"
    } else {
        "-version"
    };
    let output = timeout(Duration::from_secs(5), command(path).arg(flag).output())
        .await
        .ok()?
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let first = text.lines().next()?.trim();
    let version = match tool {
        "yt-dlp" if first.as_bytes().first()?.is_ascii_digit() => first,
        "ffmpeg" | "ffprobe" => first
            .strip_prefix(tool)?
            .strip_prefix(" version ")?
            .split_whitespace()
            .next()?,
        _ => return None,
    };
    (version.len() <= 128 && !version.contains(char::is_whitespace)).then(|| version.to_owned())
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;
    use std::{fs, io, os::unix::fs::PermissionsExt};

    #[tokio::test]
    async fn resolver_skips_invalid_candidates_and_returns_path_with_version() -> io::Result<()> {
        let first = tempfile::tempdir()?;
        let fallback = tempfile::tempdir()?;
        for (tool, version) in [
            ("yt-dlp", "2026.12.25"),
            ("ffmpeg", "8.0"),
            ("ffprobe", "8.0"),
        ] {
            let invalid = first.path().join(tool);
            let valid = fallback.path().join(tool);
            let output = if tool == "yt-dlp" {
                version.to_owned()
            } else {
                format!("{tool} version {version} test")
            };
            fs::write(&invalid, "#!/bin/sh\necho invalid\n")?;
            fs::write(&valid, format!("#!/bin/sh\necho '{output}'\n"))?;
            for path in [&invalid, &valid] {
                fs::set_permissions(path, fs::Permissions::from_mode(0o755))?;
            }
            let dirs = [first.path().to_owned(), fallback.path().to_owned()];
            assert_eq!(
                resolve_in(tool, dirs.into_iter()).await,
                Some((valid, version.into()))
            );
        }
        Ok(())
    }
}
