use std::{
    env, fs,
    io::{self, Write},
    path::{Path, PathBuf},
};

pub fn enabled() -> io::Result<bool> {
    matches_entry(&entry_path()?, &env::current_exe()?)
}

pub fn set(enable: bool) -> io::Result<()> {
    update(&entry_path()?, &env::current_exe()?, enable)
}

fn entry_path() -> io::Result<PathBuf> {
    #[cfg(target_os = "linux")]
    let path = dirs::config_dir().map(|p| p.join("autostart/qt-hook-desktop.desktop"));
    #[cfg(target_os = "windows")]
    let path = dirs::config_dir()
        .map(|p| p.join("Microsoft/Windows/Start Menu/Programs/Startup/QT-Hook.cmd"));
    #[cfg(target_os = "macos")]
    let path = dirs::home_dir().map(|p| p.join("Library/LaunchAgents/com.qt-hook.desktop.plist"));
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    let path: Option<PathBuf> = None;
    path.filter(|p| p.is_absolute())
        .ok_or_else(|| io::Error::new(io::ErrorKind::Unsupported, "找不到用户自启目录"))
}

fn matches_entry(path: &Path, exe: &Path) -> io::Result<bool> {
    match fs::read(path) {
        Ok(bytes) => {
            let text = String::from_utf8_lossy(&bytes);
            let expected = entry(exe)?;
            #[cfg(target_os = "linux")]
            {
                // 只检查主组，复用生成器的两层转义，避免路径前缀误判。
                let mut app = false;
                let mut command = false;
                let expected = expected
                    .lines()
                    .find_map(|s| s.strip_prefix("Exec="))
                    .unwrap_or_default();
                for line in text
                    .lines()
                    .map(str::trim)
                    .skip_while(|s| *s != "[Desktop Entry]")
                    .skip(1)
                    .take_while(|s| !s.starts_with('['))
                {
                    let Some((key, value)) = line.split_once('=') else {
                        continue;
                    };
                    let value = value.trim();
                    match key.trim() {
                        "Type" => app = value == "Application",
                        "Hidden" if value.eq_ignore_ascii_case("true") => return Ok(false),
                        "X-GNOME-Autostart-enabled" if value.eq_ignore_ascii_case("false") => {
                            return Ok(false);
                        }
                        "Exec" => {
                            command = value == expected
                                || (!value.contains([' ', '\\', '"', '$', '`', ';', '&', '|'])
                                    && format!("\"{value}\"") == expected)
                        }
                        _ => (),
                    }
                }
                Ok(app && command)
            }
            #[cfg(target_os = "windows")]
            {
                Ok(expected.lines().last().is_some_and(|cmd| {
                    text.lines()
                        .map(str::trim)
                        .take_while(|s| !s.to_ascii_lowercase().starts_with("exit"))
                        .any(|s| s.eq_ignore_ascii_case(cmd))
                }))
            }
            #[cfg(target_os = "macos")]
            {
                let compact = |s: &str| s.lines().map(str::trim).collect::<String>();
                let text = compact(&text);
                Ok(!text.contains("<key>Disabled</key><true/>")
                    && text.contains("<key>RunAtLoad</key><true/>")
                    && expected
                        .lines()
                        .find(|s| s.starts_with("<key>ProgramArguments"))
                        .is_some_and(|s| text.contains(s)))
            }
            #[cfg(not(any(target_os = "linux", target_os = "macos", target_os = "windows")))]
            {
                Ok(text == expected)
            }
        }
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e),
    }
}

fn update(path: &Path, exe: &Path, enable: bool) -> io::Result<()> {
    if !enable {
        return match fs::remove_file(path) {
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            result => result,
        };
    }
    let content = entry(exe)?;
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    let mut file = tempfile::NamedTempFile::new_in(parent)?;
    file.write_all(content.as_bytes())?;
    file.persist(path).map_err(|e| e.error)?;
    Ok(())
}

fn entry(exe: &Path) -> io::Result<String> {
    let exe = exe
        .to_str()
        .filter(|s| !s.contains(char::is_control))
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "自启程序路径无效"))?;
    #[cfg(target_os = "linux")]
    return Ok(linux_entry(exe));
    #[cfg(target_os = "windows")]
    return Ok(windows_entry(exe));
    #[cfg(target_os = "macos")]
    return Ok(mac_entry(exe));
    #[cfg(not(any(target_os = "linux", target_os = "windows", target_os = "macos")))]
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(any(test, target_os = "linux"))]
fn linux_entry(exe: &str) -> String {
    // Exec 的双引号转义先于 Desktop Entry 字符串层转义。
    let mut arg = String::new();
    for ch in exe.chars() {
        match ch {
            '"' | '`' | '$' | '\\' => arg.push('\\'),
            '%' => arg.push('%'),
            _ => {}
        }
        arg.push(ch);
    }
    let arg = arg.replace('\\', "\\\\");
    format!("[Desktop Entry]\nType=Application\nName=QT-Hook\nExec=\"{arg}\"\nTerminal=false\n")
}

#[cfg(any(test, target_os = "windows"))]
fn windows_entry(exe: &str) -> String {
    let arg = exe.replace('%', "%%");
    format!(
        "@echo off\r\nsetlocal DisableDelayedExpansion\r\nchcp 65001 >nul\r\nstart \"\" \"{arg}\"\r\n"
    )
}

#[cfg(any(test, target_os = "macos"))]
fn mac_entry(exe: &str) -> String {
    let arg = exe
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;");
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0"><dict>
<key>Label</key><string>com.qt-hook.desktop</string>
<key>ProgramArguments</key><array><string>{arg}</string></array>
<key>RunAtLoad</key><true/>
</dict></plist>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn toggle_in_temp_dir() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("startup/test");
        let exe = dir.path().join("测试 QT-Hook");
        assert!(!matches_entry(&path, &exe)?);
        assert!(!path.exists());
        for enable in [true, true, false, false] {
            update(&path, &exe, enable)?;
            assert_eq!(matches_entry(&path, &exe)?, enable);
            assert!(!matches_entry(&path, &dir.path().join("old"))?);
        }
        assert!(!path.exists());
        assert!(update(&path, Path::new("bad\npath"), true).is_err());
        Ok(())
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn startup_checks_main_group_and_disabled_flags() -> io::Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("test.desktop");
        let exe = Path::new("/opt/qt-hook");
        for (fields, enabled) in [
            ("Exec=/opt/qt-hook", true),
            ("Exec=/opt/qt-hook-old", false),
            ("Exec=/opt/qt-hook\nHidden=true", false),
            ("X-GNOME-Autostart-enabled=false\nExec=/opt/qt-hook", false),
            ("[Desktop Action Open]\nExec=/opt/qt-hook", false),
        ] {
            fs::write(
                &path,
                format!("[Desktop Entry]\nType=Application\n{fields}"),
            )?;
            assert_eq!(matches_entry(&path, exe)?, enabled, "{fields}");
        }
        Ok(())
    }

    #[test]
    fn escapes_platform_paths() {
        assert!(linux_entry(r#"/a b/"$`\%f"#).contains(r#"Exec="/a b/\\"\\$\\`\\\\%%f""#));
        assert!(
            windows_entry(r"C:\a b\%VAR%&!.exe").contains(r#"start "" "C:\a b\%%VAR%%&!.exe""#)
        );
        assert!(mac_entry("/a & <b>").contains("<string>/a &amp; &lt;b&gt;</string>"));
    }
}
