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
        // 浏览器启动脚本与主程序名称不同。只认安装路径，避免把其他程序内置的 Chromium 算成 Chrome。
        let browser = match exe.and_then(Path::to_str) {
            Some("/opt/google/chrome/chrome") => Some("google-chrome"),
            Some("/opt/google/chrome-beta/chrome") => Some("google-chrome-beta"),
            Some("/opt/google/chrome-unstable/chrome") => Some("google-chrome-unstable"),
            Some("/opt/microsoft/msedge/msedge") => Some("microsoft-edge"),
            Some("/opt/brave.com/brave/brave") => Some("brave-browser"),
            _ => None,
        };
        if let Some(id) = browser
            && let Some(entry) = entries.iter().find(|entry| entry.id == id)
        {
            return Some(entry);
        }
        let probes = [name.as_str(), binary.as_str()].map(|s| if distinctive(s) { s } else { "" });
        for exact in [true, false] {
            let mut matches = entries.iter().filter(|entry| {
                probes.iter().any(|probe| {
                    if probe.is_empty() {
                        return false;
                    }
                    if exact {
                        return entry.keys.iter().any(|key| key == probe);
                    }
                    let short = entry.keys[0].rsplit('.').next().unwrap_or_default();
                    entry
                        .keys
                        .iter()
                        .map(String::as_str)
                        .chain([short])
                        .any(|key| {
                            distinctive(key)
                                && (key == *probe || prefix(key, probe) || prefix(probe, key))
                        })
                })
            });
            if let Some(first) = matches.next() {
                return matches.next().is_none().then_some(first);
            }
        }
        None
    }

    fn distinctive(value: &str) -> bool {
        value.chars().take(3).count() == 3
            && !matches!(
                value,
                "env"
                    | "flatpak"
                    | "snap"
                    | "electron"
                    | "java"
                    | "javaw"
                    | "node"
                    | "nodejs"
                    | "bash"
                    | "dash"
                    | "zsh"
                    | "fish"
                    | "ruby"
                    | "perl"
                    | "wine"
                    | "wine64"
                    | "mono"
                    | "systemd"
                    | "bwrap"
                    | "helper"
                    | "launcher"
                    | "app"
                    | "runtime"
                    | "gjs"
                    | "dotnet"
            )
            && !value.starts_with("python")
    }

    fn prefix(value: &str, stem: &str) -> bool {
        stem.chars().take(4).count() == 4
            && value.strip_prefix(stem).is_some_and(|tail| {
                tail.starts_with(['-', '_', '.', ' ']) || (stem.len() == 15 && !tail.is_empty())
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
        let mut roots = Vec::new();
        let mut flatpak = vec![std::path::PathBuf::from("/var/lib/flatpak")];
        if let Some(home) = std::env::home_dir() {
            roots.push(home.join(".icons"));
            roots.push(home.join(".local/share/icons"));
            roots.push(home.join(".local/share/pixmaps"));
            flatpak.insert(0, home.join(".local/share/flatpak"));
        }
        roots.extend(flatpak.iter().map(|p| p.join("exports/share/icons")));
        roots.extend(
            [
                "/usr/local/share/icons",
                "/usr/share/icons",
                "/usr/local/share/pixmaps",
                "/usr/share/pixmaps",
                "/var/lib/snapd/desktop/icons",
            ]
            .map(std::path::PathBuf::from),
        );
        resolve_icon(name, &roots, &flatpak)
    }

    fn icon_themes(roots: &[std::path::PathBuf]) -> Vec<String> {
        use gdk_pixbuf::gio::{Settings, SettingsSchemaSource, prelude::SettingsExt};
        let mut themes = Vec::new();
        if let Some(schema) = SettingsSchemaSource::default()
            .and_then(|source| source.lookup("org.gnome.desktop.interface", true))
            .filter(|schema| schema.has_key("icon-theme"))
        {
            let settings =
                Settings::new_full(&schema, None::<&gdk_pixbuf::gio::SettingsBackend>, None);
            add_theme(&settings.string("icon-theme"), roots, &mut themes);
        }
        for fallback in [
            "hicolor",
            "Yaru",
            "Adwaita",
            "breeze",
            "Breeze",
            "Papirus",
            "Papirus-Dark",
            "breeze-dark",
        ] {
            if !themes.iter().any(|t| t == fallback) {
                themes.push(fallback.to_owned());
            }
        }
        themes
    }

    // 深色主题经常只覆盖少量图标，其他图标沿 Inherits 顺序查找。
    fn add_theme(name: &str, roots: &[std::path::PathBuf], themes: &mut Vec<String>) {
        if themes.len() >= 16
            || Path::new(name).file_name().and_then(|n| n.to_str()) != Some(name)
            || themes.iter().any(|t| t == name)
        {
            return;
        }
        themes.push(name.to_owned());
        if let Some(index) = roots
            .iter()
            .find_map(|root| fs::read_to_string(root.join(name).join("index.theme")).ok())
            && let Some(parents) = index
                .lines()
                .find_map(|line| line.strip_prefix("Inherits="))
        {
            for parent in parents.split([',', ';']) {
                add_theme(parent.trim(), roots, themes);
            }
        }
    }

    fn resolve_icon(
        name: &str,
        roots: &[std::path::PathBuf],
        flatpak: &[std::path::PathBuf],
    ) -> Option<Vec<u8>> {
        let load = |path: &Path| {
            let real = path.canonicalize().ok()?;
            let exported = flatpak.iter().any(|base| {
                real.strip_prefix(base.join("app")).is_ok_and(|relative| {
                    let mut components = relative.components();
                    components.nth(3);
                    let rest = components.as_path();
                    rest.starts_with("export/share/icons") || rest.starts_with("files/share/icons")
                })
            });
            if exported || roots.iter().any(|root| real.starts_with(root)) {
                png(&real)
            } else {
                None
            }
        };
        let path = Path::new(name);
        if path.is_absolute() {
            if path
                .components()
                .any(|c| c == std::path::Component::ParentDir)
                || !(roots.iter().any(|r| path.starts_with(r))
                    || path.starts_with("/opt")
                    || path.starts_with("/snap"))
            {
                return None;
            }
            // 部分发行包用绝对路径指向安装目录中的图标，如腾讯会议和 Snap 应用中心。
            if path.starts_with("/opt") || path.starts_with("/snap") {
                use std::os::unix::fs::MetadataExt;
                let real = path.canonicalize().ok()?;
                let meta = real.metadata().ok()?;
                if (real.starts_with("/opt") || real.starts_with("/snap"))
                    && meta.uid() == 0
                    && meta.mode() & 0o022 == 0
                {
                    return png(&real);
                }
                return None;
            }
            return load(path);
        }
        if path.file_name()?.to_str()? != name {
            return None;
        }
        let find = |dir: &Path| {
            if !dir.is_dir() {
                return None;
            }
            [".png", ".svg", ".xpm", ""]
                .into_iter()
                .find_map(|suffix| load(&dir.join(format!("{name}{suffix}"))))
        };
        for theme in icon_themes(roots) {
            for root in roots {
                let dir = root.join(&theme);
                if !dir.is_dir() {
                    continue;
                }
                for size in [
                    "64", "72", "96", "128", "scalable", "48", "256", "512", "32", "24", "22", "16",
                ] {
                    let sized = if size == "scalable" {
                        size.to_owned()
                    } else {
                        format!("{size}x{size}")
                    };
                    for sub in [
                        format!("{sized}/apps"),
                        format!("apps/{size}"),
                        format!("{size}/apps"),
                    ] {
                        if let Some(bytes) = find(&dir.join(sub)) {
                            return Some(bytes);
                        }
                    }
                }
            }
        }
        roots.iter().find_map(|root| find(root))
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
        fn browser_launcher_is_distinct_from_embedded_chromium() -> anyhow::Result<()> {
            let entries = [parse("google-chrome", "[Desktop Entry]\nType=Application\nName=Google Chrome\nExec=/usr/bin/google-chrome-stable %U\nStartupWMClass=google-chrome").ok_or_else(|| anyhow::anyhow!("无法解析 Chrome 启动项"))?];
            let detect = |path| {
                identify(&entries, "chrome", Some(Path::new(path))).map(|entry| entry.id.as_str())
            };
            assert_eq!(detect("/opt/google/chrome/chrome"), Some("google-chrome"));
            assert_eq!(detect("/opt/editor/chrome"), None);
            Ok(())
        }

        #[test]
        fn follows_theme_inheritance_before_hicolor() -> anyhow::Result<()> {
            let dir = tempfile::tempdir()?;
            let roots = [dir.path().to_owned()];
            for (theme, parents) in [("Yaru-dark", "Yaru,hicolor"), ("Yaru", "Yaru-dark")] {
                fs::create_dir(dir.path().join(theme))?;
                fs::write(
                    dir.path().join(theme).join("index.theme"),
                    format!("Inherits={parents}"),
                )?;
            }
            let mut themes = Vec::new();
            add_theme("Yaru-dark", &roots, &mut themes);
            assert_eq!(themes, ["Yaru-dark", "Yaru", "hicolor"]);
            Ok(())
        }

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
            let roots = [dir.path().join("icons")];
            for theme in ["Yaru/64x64/apps", "breeze/apps/48", "Papirus/64x64/apps"] {
                let folder = roots[0].join(theme);
                fs::create_dir_all(&folder)?;
                let name = theme.split('/').next().context("缺少主题")?;
                fs::copy(&file, folder.join(format!("{name}.svg")))?;
                assert!(resolve_icon(name, &roots, &[]).is_some());
            }
            std::os::unix::fs::symlink(&file, roots[0].join("escape.svg"))?;
            for bad in ["escape", "../icon.svg", file.to_str().context("路径错误")?] {
                assert!(resolve_icon(bad, &roots, &[]).is_none());
            }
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
        fn fuzzy_requires_unique_distinctive_name() -> anyhow::Result<()> {
            let app = |id| parse(id, APP).context("无效测试条目");
            let entries = [
                app("org.example.Writer")?,
                app("writer-pro")?,
                app("python3")?,
            ];
            assert_eq!(
                identify(&entries, "writer-pro", None).map(|e| e.id.as_str()),
                Some("writer-pro")
            );
            assert!(identify(&entries[..1], "writer-beta", None).is_some());
            for name in ["writer", "edit-bin", "python3", "wri", "writerly"] {
                assert!(identify(&entries, name, None).is_none());
            }
            Ok(())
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
