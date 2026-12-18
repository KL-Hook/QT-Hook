use base64::{Engine as _, engine::general_purpose::STANDARD};
use std::{collections::BTreeMap, sync::Mutex};

static ICONS: Mutex<BTreeMap<String, Vec<u8>>> = Mutex::new(BTreeMap::new());

pub fn icon(id: &str) -> Option<Vec<u8>> {
    ICONS.lock().ok()?.get(id).cloned()
}

#[cfg(target_os = "windows")]
pub fn running() -> anyhow::Result<BTreeMap<String, String>> {
    use anyhow::Context;
    use std::{os::windows::process::CommandExt, path::PathBuf, process::Command};

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let root = PathBuf::from(std::env::var_os("SystemRoot").context("无法定位 Windows 目录")?);
    let shell = root.join(r"System32\WindowsPowerShell\v1.0\powershell.exe");
    let output = Command::new(shell)
        .args([
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-Command",
            SCRIPT,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .context("无法启动本机应用统计")?;
    anyhow::ensure!(output.status.success(), "无法读取当前会话应用");
    parse(&output.stdout)
}

#[cfg(not(target_os = "windows"))]
pub fn running() -> anyhow::Result<BTreeMap<String, String>> {
    anyhow::bail!("Windows 应用统计仅支持 Windows")
}

#[cfg(target_os = "windows")]
const SCRIPT: &str = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
$session = [Diagnostics.Process]::GetCurrentProcess().SessionId
$seen = @{}
try { Add-Type -AssemblyName System.Drawing } catch {}

function Get-LocalIcon($process) {
    $icon = $bitmap = $graphics = $stream = $null
    try {
        $path = $process.MainModule.FileName
        if ($path -notmatch '^[A-Za-z]:\\') { return }
        $drive = [IO.DriveInfo]::new([IO.Path]::GetPathRoot($path))
        if ($drive.DriveType -ne [IO.DriveType]::Fixed) { return }
        $icon = [Drawing.Icon]::ExtractAssociatedIcon($path)
        if (!$icon) { return }
        $bitmap = [Drawing.Bitmap]::new(32, 32)
        $graphics = [Drawing.Graphics]::FromImage($bitmap)
        $graphics.DrawIcon($icon, [Drawing.Rectangle]::new(0, 0, 32, 32))
        $stream = [IO.MemoryStream]::new()
        $bitmap.Save($stream, [Drawing.Imaging.ImageFormat]::Png)
        return [Convert]::ToBase64String($stream.ToArray())
    } catch {
        return
    } finally {
        foreach ($item in @($graphics, $bitmap, $icon, $stream)) {
            if ($null -ne $item) { $item.Dispose() }
        }
    }
}

$apps = @(foreach ($p in [Diagnostics.Process]::GetProcesses()) {
    try {
        if ($p.Id -eq $PID -or $p.SessionId -ne $session -or
            $p.MainWindowHandle -eq [IntPtr]::Zero) { continue }
        $name = $p.ProcessName
        if (!$name -or $seen.ContainsKey($name)) { continue }
        $seen[$name] = $true
        @{ name = $name; png = (Get-LocalIcon $p) }
    } catch {
        continue
    } finally {
        $p.Dispose()
    }
})
ConvertTo-Json -InputObject $apps -Compress
"#;

fn parse(output: &[u8]) -> anyhow::Result<BTreeMap<String, String>> {
    let output = output.strip_prefix(b"\xef\xbb\xbf").unwrap_or(output);
    let rows: Vec<serde_json::Value> = serde_json::from_slice(output)?;
    let mut apps = BTreeMap::new();
    for row in rows {
        let Some(name) = row["name"].as_str().map(str::trim) else {
            continue;
        };
        if name.is_empty() || name.contains(['/', '\\', ':']) || name.chars().any(char::is_control)
        {
            continue;
        }
        let id = name.to_lowercase();
        apps.entry(id.clone()).or_insert_with(|| name.to_owned());
        if let Some(encoded) = row["png"].as_str()
            && encoded.len() <= 16 * 1024
            && let Ok(png) = STANDARD.decode(encoded)
            && png.starts_with(b"\x89PNG\r\n\x1a\n")
            && let Ok(mut icons) = ICONS.lock()
        {
            icons.insert(id, png);
        }
    }
    Ok(apps)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_names_without_paths_or_titles() -> anyhow::Result<()> {
        let data = r#"[
            {"name":"Editor", "title":"private", "png":null},
            {"name":"EDITOR", "png":"invalid"},
            {"name":"计算器"}, {"name":"C:\\private\\app.exe"},
            {"name":"  "}, {"title":"private"}
        ]"#;
        let apps = parse(data.as_bytes())?;
        assert_eq!(apps.len(), 2);
        assert_eq!(apps["editor"], "Editor");
        assert_eq!(apps["计算器"], "计算器");
        assert!(icon("editor").is_none());
        Ok(())
    }

    #[test]
    fn caches_png_across_snapshots() -> anyhow::Result<()> {
        let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=";
        let data = serde_json::json!([{"name":"Paint", "png":png}]);
        assert_eq!(parse(&serde_json::to_vec(&data)?)?["paint"], "Paint");
        assert!(parse(b"\xef\xbb\xbf[]\r\n")?.is_empty());
        assert_eq!(icon("paint"), Some(STANDARD.decode(png)?));
        assert!(parse(b"not json").is_err());
        Ok(())
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn does_not_launch_powershell_on_other_platforms() {
        assert!(running().is_err());
    }
}
