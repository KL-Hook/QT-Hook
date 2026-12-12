use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Child, Command},
    sync::Mutex,
};
use tauri::{Manager, WebviewWindow};
use tauri_plugin_dialog::DialogExt;

/// 工具清单随程序发布；工具本体通过清单里的地址下载，独立于主仓库演进。
const CATALOG: &str = include_str!("../tools/catalog.json");

/// 已启动的工具进程，退出应用时统一回收。
static RUNNING: Mutex<BTreeMap<String, Child>> = Mutex::new(BTreeMap::new());

#[derive(Deserialize)]
struct Catalog {
    tools: Vec<ToolManifest>,
}

#[derive(Deserialize, Clone)]
struct ToolManifest {
    id: String,
    name: String,
    version: String,
    #[serde(default)]
    description: BTreeMap<String, String>,
    #[serde(default)]
    homepage: Option<String>,
    #[serde(default)]
    platforms: BTreeMap<String, ToolAsset>,
}

/// 某个平台对应的下载产物；摘要固定写在清单里，缺失一律拒绝安装。
#[derive(Deserialize, Clone)]
struct ToolAsset {
    url: String,
    sha256: String,
    executable: String,
}

#[derive(Serialize)]
pub(crate) struct ToolStatus {
    id: String,
    name: String,
    version: String,
    description: BTreeMap<String, String>,
    homepage: Option<String>,
    /// 当前平台是否在清单中被声明支持。
    supported: bool,
    installed_version: Option<String>,
    running: bool,
}

/// 工具的可配置快捷键；键名固定，取值只允许功能键与 Escape。
#[derive(Deserialize, Serialize, Clone)]
pub(crate) struct ToolSettings {
    toggle: String,
    invert: String,
    pause: String,
    exit: String,
}

impl Default for ToolSettings {
    fn default() -> Self {
        Self {
            toggle: "F1".into(),
            invert: "F2".into(),
            pause: "F3".into(),
            exit: "Escape".into(),
        }
    }
}

impl ToolSettings {
    fn valid(&self) -> bool {
        [&self.toggle, &self.invert, &self.pause, &self.exit]
            .into_iter()
            .all(|key| valid_hotkey(key))
    }
}

const SETTINGS: &str = "settings.json";

/// 当前平台在清单中的标识，形如 `windows-x86_64`。
fn platform_key() -> &'static str {
    if cfg!(windows) {
        if cfg!(target_arch = "aarch64") {
            "windows-aarch64"
        } else {
            "windows-x86_64"
        }
    } else if cfg!(target_os = "macos") {
        if cfg!(target_arch = "aarch64") {
            "macos-aarch64"
        } else {
            "macos-x86_64"
        }
    } else if cfg!(target_arch = "aarch64") {
        "linux-aarch64"
    } else {
        "linux-x86_64"
    }
}

/// 只允许简单标识符，避免拼出 `..` 之类的路径穿越。
fn valid_id(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_')
}

fn valid_version(value: &str) -> bool {
    !value.is_empty() && value.len() <= 32 && value.chars().all(|c| c.is_ascii_digit() || c == '.')
}

fn valid_executable(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 64
        && value
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
}

fn valid_sha256(value: &str) -> bool {
    value.len() == 64 && value.chars().all(|c| c.is_ascii_hexdigit())
}

/// 工具只允许从 https 下载，本地文件安装走单独的兜底入口。
fn valid_url(value: &str) -> bool {
    value.starts_with("https://") && value.len() <= 2048
}

/// 快捷键白名单：`F1`–`F24` 与 `Escape`，与工具端的解析保持一致。
fn valid_hotkey(value: &str) -> bool {
    let upper = value.trim().to_ascii_uppercase();
    if upper == "ESCAPE" || upper == "ESC" {
        return true;
    }
    let Some(number) = upper.strip_prefix('F') else {
        return false;
    };
    matches!(number.parse::<u8>(), Ok(1..=24))
}

fn catalog() -> Result<Vec<ToolManifest>, String> {
    let catalog: Catalog =
        serde_json::from_str(CATALOG).map_err(|error| format!("tool_catalog_invalid: {error}"))?;
    if catalog.tools.iter().any(|manifest| {
        !valid_id(&manifest.id)
            || !valid_version(&manifest.version)
            || manifest
                .platforms
                .values()
                .any(|asset| !valid_executable(&asset.executable))
    }) {
        return Err("tool_catalog_invalid".into());
    }
    Ok(catalog.tools)
}

fn find(id: &str) -> Result<ToolManifest, String> {
    catalog()?
        .into_iter()
        .find(|manifest| manifest.id == id)
        .ok_or_else(|| "tool_not_found".to_string())
}

fn asset_for(manifest: &ToolManifest) -> Result<&ToolAsset, String> {
    manifest
        .platforms
        .get(platform_key())
        .ok_or_else(|| "tool_unsupported".to_string())
}

/// 清单里声明的是不带扩展名的主文件名，按平台补全。
fn executable_name(asset: &ToolAsset) -> String {
    if cfg!(windows) {
        format!("{}.exe", asset.executable)
    } else {
        asset.executable.clone()
    }
}

fn directory(window: &WebviewWindow) -> Result<PathBuf, String> {
    window
        .path()
        .app_local_data_dir()
        .map(|path| path.join("tools"))
        .map_err(|error| error.to_string())
}

fn install_target(root: &Path, manifest: &ToolManifest, asset: &ToolAsset) -> PathBuf {
    root.join(&manifest.id)
        .join(&manifest.version)
        .join(executable_name(asset))
}

fn installed_path(root: &Path, manifest: &ToolManifest) -> Option<PathBuf> {
    let asset = manifest.platforms.get(platform_key())?;
    let path = install_target(root, manifest, asset);
    path.is_file().then_some(path)
}

fn is_running(id: &str) -> bool {
    RUNNING.lock().is_ok_and(|mut running| {
        running
            .get_mut(id)
            .is_some_and(|child| child.try_wait().is_ok_and(|status| status.is_none()))
    })
}

fn status_of(root: &Path, manifest: &ToolManifest) -> ToolStatus {
    let installed = installed_path(root, manifest).is_some();
    ToolStatus {
        id: manifest.id.clone(),
        name: manifest.name.clone(),
        version: manifest.version.clone(),
        description: manifest.description.clone(),
        homepage: manifest.homepage.clone(),
        supported: manifest.platforms.contains_key(platform_key()),
        installed_version: installed.then(|| manifest.version.clone()),
        running: is_running(&manifest.id),
    }
}

/// 把文件复制进版本目录，先写临时文件再原子替换，避免留下半个安装。
fn commit(source: &Path, target: &Path) -> Result<(), String> {
    let source = source
        .canonicalize()
        .map_err(|_| "tool_source_unavailable".to_string())?;
    if !source.is_file() {
        return Err("tool_source_unavailable".into());
    }
    let parent = target.parent().ok_or("tool_install_failed")?;
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    let staged = parent.join(format!(".install-{}.tmp", std::process::id()));
    fs::copy(&source, &staged).map_err(|error| error.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&staged, fs::Permissions::from_mode(0o755))
            .map_err(|error| error.to_string())?;
    }
    crate::release::atomic_commit(&staged, target).inspect_err(|_| {
        let _ = fs::remove_file(&staged);
    })
}

/// 读取工具设置；文件缺失或内容非法时回退默认值。
fn load_settings(root: &Path, id: &str) -> ToolSettings {
    fs::read_to_string(root.join(id).join(SETTINGS))
        .ok()
        .and_then(|text| serde_json::from_str::<ToolSettings>(&text).ok())
        .filter(ToolSettings::valid)
        .unwrap_or_default()
}

/// 写入工具设置，先写临时文件再原子替换。
fn save_settings(root: &Path, id: &str, settings: &ToolSettings) -> Result<(), String> {
    let directory = root.join(id);
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let text = serde_json::to_vec_pretty(settings).map_err(|error| error.to_string())?;
    let mut file =
        tempfile::NamedTempFile::new_in(&directory).map_err(|error| error.to_string())?;
    file.write_all(&text).map_err(|error| error.to_string())?;
    file.persist(directory.join(SETTINGS))
        .map_err(|error| error.error.to_string())?;
    Ok(())
}

fn stop(id: &str) -> Result<(), String> {
    let mut running = RUNNING
        .lock()
        .map_err(|_| "tool_state_unavailable".to_string())?;
    let Some(mut child) = running.remove(id) else {
        return Ok(());
    };
    if child
        .try_wait()
        .map_err(|error| error.to_string())?
        .is_none()
    {
        child.kill().map_err(|error| error.to_string())?;
        let _ = child.wait();
    }
    Ok(())
}

/// 应用退出时结束所有工具，避免留下孤儿进程。
pub(crate) fn shutdown_tools() {
    if let Ok(mut running) = RUNNING.lock() {
        for (_, mut child) in std::mem::take(&mut *running) {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[tauri::command]
pub(crate) async fn list_tools(window: WebviewWindow) -> Result<Vec<ToolStatus>, String> {
    super::require_main(&window)?;
    let root = directory(&window)?;
    Ok(catalog()?
        .iter()
        .map(|manifest| status_of(&root, manifest))
        .collect())
}

#[tauri::command]
pub(crate) async fn get_tool_settings(
    window: WebviewWindow,
    id: String,
) -> Result<ToolSettings, String> {
    super::require_main(&window)?;
    let root = directory(&window)?;
    let manifest = find(&id)?;
    Ok(load_settings(&root, &manifest.id))
}

#[tauri::command]
pub(crate) async fn save_tool_settings(
    window: WebviewWindow,
    id: String,
    settings: ToolSettings,
) -> Result<ToolSettings, String> {
    super::require_main(&window)?;
    let root = directory(&window)?;
    let manifest = find(&id)?;
    if !settings.valid() {
        return Err("tool_settings_invalid".into());
    }
    let directory = root.clone();
    let tool = manifest.id.clone();
    tauri::async_runtime::spawn_blocking(move || save_settings(&directory, &tool, &settings))
        .await
        .map_err(|error| error.to_string())??;
    Ok(load_settings(&root, &manifest.id))
}

/// 按清单里的地址下载并校验摘要后安装。
#[tauri::command]
pub(crate) async fn install_tool(window: WebviewWindow, id: String) -> Result<ToolStatus, String> {
    super::require_main(&window)?;
    let root = directory(&window)?;
    let manifest = find(&id)?;
    let asset = asset_for(&manifest)?.clone();
    if !valid_url(&asset.url) {
        return Err("tool_url_invalid".into());
    }
    if !valid_sha256(&asset.sha256) {
        return Err("tool_checksum_missing".into());
    }
    let target = install_target(&root, &manifest, &asset);
    let directory = target.parent().ok_or("tool_install_failed")?.to_path_buf();
    let client = reqwest::Client::builder()
        .user_agent("QT-Hook")
        .build()
        .map_err(|error| error.to_string())?;
    let temporary = crate::release::download_verified(
        &client,
        &asset.url,
        &directory,
        &asset.sha256,
        "tool download",
        |_| {},
    )
    .await?;
    tauri::async_runtime::spawn_blocking(move || {
        crate::release::atomic_commit(&temporary, &target)
    })
    .await
    .map_err(|error| error.to_string())??;
    Ok(status_of(&root, &manifest))
}

/// 本地文件兜底安装：离线或开发者自测时使用；用户取消返回 `None`。
#[tauri::command]
pub(crate) async fn install_tool_from_file(
    window: WebviewWindow,
    id: String,
) -> Result<Option<ToolStatus>, String> {
    super::require_main(&window)?;
    let root = directory(&window)?;
    let manifest = find(&id)?;
    let asset = asset_for(&manifest)?.clone();
    let dialog_window = window.clone();
    let title = manifest.name.clone();
    let picked = tauri::async_runtime::spawn_blocking(move || {
        let dialog = dialog_window
            .dialog()
            .file()
            .set_title(&title)
            .add_filter("Executable", &["exe", "bin"])
            .add_filter("All files", &["*"]);
        #[cfg(any(target_os = "macos", target_os = "windows"))]
        let dialog = dialog.set_parent(&dialog_window);
        dialog
            .blocking_pick_file()
            .and_then(|file| file.into_path().ok())
    })
    .await
    .map_err(|error| error.to_string())?;
    let Some(source) = picked else {
        return Ok(None);
    };
    let target = install_target(&root, &manifest, &asset);
    tauri::async_runtime::spawn_blocking(move || commit(&source, &target))
        .await
        .map_err(|error| error.to_string())??;
    Ok(Some(status_of(&root, &manifest)))
}

#[tauri::command]
pub(crate) async fn uninstall_tool(window: WebviewWindow, id: String) -> Result<(), String> {
    super::require_main(&window)?;
    let root = directory(&window)?;
    let manifest = find(&id)?;
    stop(&id)?;
    let directory = root.join(&manifest.id);
    tauri::async_runtime::spawn_blocking(move || {
        if directory.exists() {
            fs::remove_dir_all(&directory).map_err(|error| error.to_string())?;
        }
        Ok::<(), String>(())
    })
    .await
    .map_err(|error| error.to_string())?
}

#[tauri::command]
pub(crate) async fn launch_tool(window: WebviewWindow, id: String) -> Result<u32, String> {
    super::require_main(&window)?;
    let root = directory(&window)?;
    let manifest = find(&id)?;
    let path = installed_path(&root, &manifest).ok_or("tool_not_installed")?;
    let mut running = RUNNING
        .lock()
        .map_err(|_| "tool_state_unavailable".to_string())?;
    if let Some(child) = running.get_mut(&id)
        && child
            .try_wait()
            .map_err(|error| error.to_string())?
            .is_none()
    {
        return Ok(child.id());
    }
    // 快捷键随参数下发，工具缺省时会回退到内置默认值。
    let settings = load_settings(&root, &manifest.id);
    let child = Command::new(&path)
        .current_dir(path.parent().unwrap_or(&root))
        .arg("--toggle")
        .arg(&settings.toggle)
        .arg("--invert")
        .arg(&settings.invert)
        .arg("--pause")
        .arg(&settings.pause)
        .arg("--exit")
        .arg(&settings.exit)
        .spawn()
        .map_err(|error| error.to_string())?;
    let pid = child.id();
    running.insert(id, child);
    Ok(pid)
}

#[tauri::command]
pub(crate) async fn stop_tool(window: WebviewWindow, id: String) -> Result<(), String> {
    super::require_main(&window)?;
    stop(&id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_whitelist_accepts_function_keys_and_escape() {
        for key in ["F1", "f12", "F24", "Escape", "esc"] {
            assert!(valid_hotkey(key), "{key} 应被接受");
        }
        for key in ["", "F0", "F25", "A", "Ctrl+F1", "F1+F2"] {
            assert!(!valid_hotkey(key), "{key} 应被拒绝");
        }
    }

    #[test]
    fn settings_round_trip_and_reject_invalid_values() {
        let root = tempfile::tempdir().unwrap();
        assert_eq!(load_settings(root.path(), "winhole").toggle, "F1");
        let settings = ToolSettings {
            toggle: "F5".into(),
            invert: "F6".into(),
            pause: "F7".into(),
            exit: "Escape".into(),
        };
        save_settings(root.path(), "winhole", &settings).unwrap();
        assert_eq!(load_settings(root.path(), "winhole").toggle, "F5");
        assert!(ToolSettings::default().valid());
        assert!(
            !ToolSettings {
                toggle: "nope".into(),
                ..Default::default()
            }
            .valid()
        );
    }

    #[test]
    fn catalog_entries_are_valid() {
        let tools = catalog().expect("catalog parses");
        assert!(!tools.is_empty());
        assert!(tools.iter().any(|tool| tool.id == "winhole"));
    }

    #[test]
    fn identifiers_reject_path_traversal() {
        assert!(valid_id("winhole"));
        assert!(valid_id("win-hole_1"));
        assert!(!valid_id("../evil"));
        assert!(!valid_id("WinHole"));
        assert!(!valid_id(""));
    }

    #[test]
    fn versions_and_executables_are_restricted() {
        assert!(valid_version("0.1.0"));
        assert!(!valid_version("0.1.0-beta"));
        assert!(!valid_version("1/../../etc"));
        assert!(valid_executable("winhole"));
        assert!(!valid_executable("../../winhole"));
        assert!(!valid_executable("win hole"));
    }

    #[test]
    fn checksums_and_urls_are_restricted() {
        assert!(valid_sha256(&"a".repeat(64)));
        assert!(!valid_sha256(""));
        assert!(!valid_sha256(&"a".repeat(63)));
        assert!(!valid_sha256(&"z".repeat(64)));
        assert!(valid_url(
            "https://github.com/KL-Hook/winhole/releases/download/v0.1.0/winhole.exe"
        ));
        assert!(!valid_url("http://example.com/winhole.exe"));
        assert!(!valid_url("file:///tmp/winhole.exe"));
    }

    #[test]
    fn platform_key_matches_current_platform() {
        let key = platform_key();
        assert!(key.starts_with(if cfg!(windows) {
            "windows-"
        } else if cfg!(target_os = "macos") {
            "macos-"
        } else {
            "linux-"
        }));
    }

    #[test]
    fn installed_path_requires_matching_version() {
        let root = tempfile::tempdir().unwrap();
        let manifest = find("winhole").unwrap();
        assert!(installed_path(root.path(), &manifest).is_none());
        let asset = manifest.platforms.values().next().unwrap();
        let target = install_target(root.path(), &manifest, asset);
        fs::create_dir_all(target.parent().unwrap()).unwrap();
        fs::write(&target, b"stub").unwrap();
        // 只有当前平台对应的产物才会被识别为已安装。
        let expected = manifest
            .platforms
            .get(platform_key())
            .map(|_| target.clone());
        assert_eq!(installed_path(root.path(), &manifest), expected);
    }
}
