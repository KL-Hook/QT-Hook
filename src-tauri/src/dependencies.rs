use crate::dependency_api::{Action, Inventory, Phase, Row, Tool};
use qt_hook_download::{
    managed::{self, Progress, Source},
    release::{self, Issue, Package, Release},
    versions,
};
use std::path::{Path, PathBuf};
use tauri::{State, ipc::Channel};
use tokio::sync::Mutex;

// 原 Dioxus 根组件的互斥状态移到进程级，页面重新挂载也不能并发覆盖同一份清单。
pub struct Tools {
    root: PathBuf,
    releases: Mutex<[Option<Release>; 2]>,
}
impl Tools {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            releases: Mutex::new([None, None]),
        }
    }
}
fn issue(e: Issue) -> String {
    format!("{e:?}")
}
async fn inspect(
    root: &Path,
    pkg: Package,
    remote: Option<&Release>,
    system: Option<String>,
) -> Row {
    let mut row = Row {
        system,
        preferred_system: managed::selected_source(root, pkg) == Source::System,
        latest: remote.map(|r| r.version.clone()),
        ..Default::default()
    };
    match managed::current(root, pkg).await {
        Ok(Some(tool)) => {
            row.up_to_date = remote.is_some_and(|r| r.digest == tool.digest);
            row.managed = Some(tool.version)
        }
        Ok(None) => {}
        Err(e) => row.invalid = Some(issue(e)),
    }
    row
}
async fn execute(
    root: &Path,
    pkg: Package,
    action: Action,
    cached: &mut Option<Release>,
    report: impl FnMut(Progress),
) -> Result<(), Issue> {
    match action {
        Action::Scan => Ok(()),
        Action::Check => {
            *cached = None;
            *cached = Some(release::latest(pkg).await?);
            Ok(())
        }
        Action::Install => {
            let latest = match cached {
                Some(r) => r,
                None => cached.insert(release::latest(pkg).await?),
            };
            if let Err(e) = managed::install(root, latest, report).await {
                *cached = None;
                return Err(e);
            }
            managed::select_source(root, pkg, Source::Managed).await
        }
        Action::Managed => {
            managed::current(root, pkg).await?.ok_or(Issue::Version)?;
            managed::select_source(root, pkg, Source::Managed).await
        }
        Action::System => managed::select_source(root, pkg, Source::System).await,
    }
}
#[tauri::command]
pub async fn dependency_action(
    state: State<'_, Tools>,
    tool: Tool,
    action: Action,
    progress: Channel<Phase>,
) -> Result<(Inventory, Option<String>), &'static str> {
    let mut releases = state.releases.try_lock().map_err(|_| "busy")?;
    let root = &state.root;
    let (index, pkg) = match tool {
        Tool::YtDlp => (0, Package::YtDlp),
        Tool::Ffmpeg => (1, Package::Ffmpeg),
    };
    let error = execute(root, pkg, action, &mut releases[index], |phase| {
        let _ = progress.send(match phase {
            Progress::Download(n) => Phase::Download(n),
            Progress::Verify => Phase::Verify,
            Progress::Extract => Phase::Extract,
            Progress::Install => Phase::Install,
        });
    })
    .await
    .err()
    .map(issue);
    // 即使写入来源失败，安装也可能已经完成，最终状态始终以磁盘为准。
    let mut system = versions().await.into_iter();
    let inventory = Inventory {
        yt: inspect(
            root,
            Package::YtDlp,
            releases[0].as_ref(),
            system.next().flatten(),
        )
        .await,
        media: inspect(
            root,
            Package::Ffmpeg,
            releases[1].as_ref(),
            system.next().flatten(),
        )
        .await,
        probe: system.next().flatten(),
    };
    Ok((inventory, error))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn missing_or_corrupt_managed_tool_preserves_source() -> std::io::Result<()> {
        let dir = tempfile::tempdir()?;
        let root = dir.path();
        let pkg = Package::YtDlp;
        std::fs::write(root.join("yt-dlp-source"), "system")?;
        tauri::async_runtime::block_on(async {
            let missing = inspect(root, pkg, None, Some("system-version".into())).await;
            assert!(
                missing.preferred_system && missing.managed.is_none() && missing.invalid.is_none()
            );
            assert_eq!(
                execute(root, pkg, Action::Managed, &mut None, |_| {}).await,
                Err(Issue::Version)
            );
            std::fs::write(root.join("yt-dlp.json"), "{")?;
            let broken = inspect(root, pkg, None, None).await;
            assert!(broken.invalid.is_some());
            assert!(
                execute(root, pkg, Action::Managed, &mut None, |_| {})
                    .await
                    .is_err()
            );
            assert_eq!(managed::selected_source(root, pkg), Source::System);
            Ok(())
        })
    }
}
