pub use linux::{icon, running};

#[cfg(target_os = "linux")]
mod linux {
    use anyhow::Context;
    use std::{
        collections::BTreeMap,
        fs,
        path::Path,
        sync::{Arc, Mutex},
        time::{Duration, Instant},
    };
    use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

    const TTL: Duration = Duration::from_secs(60);
    static ENTRIES: Mutex<Option<EntryCache>> = Mutex::new(None);

    struct EntryCache {
        loaded: Instant,
        items: Arc<[Entry]>,
    }

    // 采样和图标共用快照，过期后重新读取安装、隐藏及卸载变更。
    fn entries() -> Arc<[Entry]> {
        let mut cache = ENTRIES.lock().unwrap_or_else(|e| e.into_inner());
        cached_entries(&mut cache, Instant::now(), load_entries)
    }

    fn cached_entries(
        cache: &mut Option<EntryCache>,
        now: Instant,
        load: impl FnOnce() -> Vec<Entry>,
    ) -> Arc<[Entry]> {
        if let Some(snapshot) = cache
            && now.duration_since(snapshot.loaded) < TTL
        {
            return snapshot.items.clone();
        }
        let items = Arc::from(load());
        *cache = Some(EntryCache {
            loaded: now,
            items: Arc::clone(&items),
        });
        items
    }

    pub fn running() -> anyhow::Result<BTreeMap<String, String>> {
        let mut system = System::new().map_err(|_| anyhow::anyhow!("无法初始化进程信息"))?;
        system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .without_tasks()
                .with_user(UpdateKind::OnlyIfNotSet)
                .with_exe(UpdateKind::OnlyIfNotSet),
        );
        let uid = system
            .process(Pid::from_u32(std::process::id()))
            .and_then(|process| process.user_id())
            .context("无法确定当前用户")?;
        let entries = entries();
        let mut apps = BTreeMap::new();
        for process in system.processes().values() {
            if process.user_id() != Some(uid) {
                continue;
            }
            if let Some(entry) =
                identify(&entries, &process.name().to_string_lossy(), process.exe())
            {
                apps.insert(entry.id.clone(), entry.name.clone());
            }
        }
        Ok(apps)
    }

    struct Entry {
        id: String,
        name: String,
        icon: String,
        keys: [String; 4],
    }

    fn load_entries() -> Vec<Entry> {
        let mut dirs = Vec::new();
        if let Some(home) = std::env::home_dir() {
            dirs.push(home.join(".local/share/applications"));
            dirs.push(home.join(".local/share/flatpak/exports/share/applications"));
        }
        dirs.extend(
            [
                "/usr/local/share/applications",
                "/usr/share/applications",
                "/var/lib/flatpak/exports/share/applications",
                "/var/lib/snapd/desktop/applications",
            ]
            .map(std::path::PathBuf::from),
        );
        let mut entries = BTreeMap::new();
        for dir in dirs {
            let Ok(files) = fs::read_dir(dir) else {
                continue;
            };
            for file in files.flatten() {
                let filename = file.file_name();
                let Some(id) = filename.to_str().and_then(|s| s.strip_suffix(".desktop")) else {
                    continue;
                };
                // 用户目录中的隐藏条目也应覆盖系统条目。
                entries
                    .entry(id.to_owned())
                    .or_insert_with(|| parse(id, &fs::read_to_string(file.path()).ok()?));
            }
        }
        entries.into_values().flatten().collect()
    }

    fn parse(id: &str, text: &str) -> Option<Entry> {
        let mut lines = text.lines().map(str::trim);
        lines.find(|line| *line == "[Desktop Entry]")?;
        let mut icon = "";
        let (mut kind, mut name, mut exec, mut class) = ("", "", "", "");
        for line in lines.take_while(|line| !line.starts_with('[')) {
            let Some((key, value)) = line.split_once('=') else {
                continue;
            };
            let value = value.trim();
            match key.trim() {
                "Icon" => icon = value,
                "Type" => kind = value,
                "Name" => name = value,
                "Exec" => exec = value,
                "StartupWMClass" => class = value,
                "Hidden" | "NoDisplay" if value.eq_ignore_ascii_case("true") => return None,
                _ => {}
            }
        }
        if kind != "Application" || id.is_empty() || name.is_empty() {
            return None;
        }
        let binary = if let Some(quoted) = exec.strip_prefix('"') {
            quoted.split_once('"')?.0
        } else {
            exec.split_whitespace().next()?
        };
        let binary = Path::new(binary).file_name()?.to_str()?;
        Some(Entry {
            id: id.to_owned(),
            name: name.to_owned(),
            icon: icon.to_owned(),
            keys: [id, binary, class, name].map(str::to_lowercase),
        })
    }

    fn identify<'a>(entries: &'a [Entry], process: &str, exe: Option<&Path>) -> Option<&'a Entry> {
        let name = process.trim().to_lowercase();
        if name.is_empty() || name.starts_with('[') {
            return None;
        }
        let binary = exe
            .and_then(Path::file_name)
            .and_then(|s| s.to_str())
            .unwrap_or_default()
            .to_lowercase();
        entries
            .iter()
            .find(|entry| entry.keys[..3].contains(&name))
            .or_else(|| {
                entries
                    .iter()
                    .filter(|entry| {
                        let short = entry.keys[0].rsplit('.').next().unwrap_or_default();
                        name.strip_suffix("-helper") == Some(short)
                            || entry
                                .keys
                                .iter()
                                .any(|key| !key.is_empty() && key == &binary)
                    })
                    .min_by_key(|entry| entry.name.len())
            })
    }

    pub fn icon(id: &str) -> Option<Vec<u8>> {
        let entries = entries();
        let entry = entries.iter().find(|e| e.id == id)?;
        let name = if entry.icon.is_empty() {
            id
        } else {
            &entry.icon
        };
        let path = Path::new(name);
        if path.is_absolute() {
            return png(path);
        }
        if name.contains('/') {
            return None;
        }
        let mut roots = Vec::new();
        if let Some(home) = std::env::home_dir() {
            roots.push(home.join(".local/share"));
            roots.push(home.join(".local/share/flatpak/exports/share"));
        }
        roots.extend(
            [
                "/usr/local/share",
                "/usr/share",
                "/var/lib/flatpak/exports/share",
            ]
            .map(std::path::PathBuf::from),
        );
        for root in roots {
            for dir in [
                "icons/hicolor/64x64/apps",
                "icons/hicolor/48x48/apps",
                "icons/hicolor/scalable/apps",
                "icons/hicolor/128x128/apps",
                "icons/hicolor/256x256/apps",
                "icons/hicolor/32x32/apps",
                "icons/Adwaita/scalable/apps",
                "pixmaps",
            ] {
                for suffix in [".png", ".svg", ".xpm", ""] {
                    if let Some(bytes) = png(&root.join(dir).join(format!("{name}{suffix}"))) {
                        return Some(bytes);
                    }
                }
            }
        }
        None
    }

    fn png(path: &Path) -> Option<Vec<u8>> {
        if !matches!(path.extension()?.to_str()?, "png" | "svg" | "xpm") {
            return None;
        }
        let metadata = path.metadata().ok()?;
        if !metadata.is_file() || metadata.len() > 2 * 1024 * 1024 {
            return None;
        }
        gdk_pixbuf::Pixbuf::from_file_at_scale(path, 64, 64, true)
            .ok()?
            .save_to_bufferv("png", &[])
            .ok()
    }

    #[cfg(test)]
    mod tests {
        #[test]
        fn converts_local_icon() -> anyhow::Result<()> {
            let entry = parse("test", &format!("{APP}Icon=test-icon\n")).context("无效图标")?;
            assert_eq!(entry.icon, "test-icon");
            let dir = tempfile::tempdir()?;
            let file = dir.path().join("icon.svg");
            fs::write(
                &file,
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="10" height="10"><circle cx="5" cy="5" r="5"/></svg>"#,
            )?;
            assert!(png(&file).is_some_and(|p| p.starts_with(b"\x89PNG")));
            Ok(())
        }
        use super::*;

        const APP: &str = "[Desktop Entry]\nType=Application\nName=Sample Editor\nExec=\"/opt/My Apps/edit-bin\" %F\nStartupWMClass=EditMain\n";

        #[test]
        fn refreshes_empty_and_removed_entries_at_expiry() -> anyhow::Result<()> {
            let mut cache = None;
            let now = Instant::now();
            assert!(cached_entries(&mut cache, now, Vec::new).is_empty());
            let app = parse("editor", APP).context("无效测试条目")?;
            let loaded = cached_entries(&mut cache, now + TTL, || vec![app]);
            assert_eq!(loaded.len(), 1);
            let hit = cached_entries(&mut cache, now + TTL * 2 - Duration::from_secs(1), Vec::new);
            assert!(Arc::ptr_eq(&loaded, &hit));
            assert!(cached_entries(&mut cache, now + TTL * 2, Vec::new).is_empty());
            Ok(())
        }

        #[test]
        fn filters_non_applications_and_hidden_entries() {
            for field in ["Hidden=true", "NoDisplay=true", "Type=Link", "Exec="] {
                assert!(parse("editor", &format!("{APP}{field}")).is_none());
            }
        }

        #[test]
        fn matches_desktop_metadata_only() -> anyhow::Result<()> {
            let text = format!("{APP}[Desktop Action New]\nName=New\nExec=other");
            let entries = [parse("org.sample.Editor", &text).context("无效测试条目")?];
            for name in ["ORG.SAMPLE.EDITOR", "edit-bin", "editmain", "editor-helper"] {
                assert_eq!(
                    identify(&entries, name, None).map(|e| e.name.as_str()),
                    Some("Sample Editor")
                );
            }
            assert!(identify(&entries, "other", Some(Path::new("/bin/edit-bin"))).is_some());
            for name in ["", "[editor]", "ed", "other"] {
                assert!(identify(&entries, name, None).is_none());
            }
            Ok(())
        }
    }
}
