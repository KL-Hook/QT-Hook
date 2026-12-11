use serde::{Deserialize, Serialize};
use std::{
    collections::VecDeque,
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::SystemTime,
};
use tauri::{Manager, WebviewWindow};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_opener::OpenerExt;

const OUTPUT_UNAVAILABLE: &str = "output_unavailable";
const MAX_OUTPUTS: usize = 4096;
const MAX_INDEX_BYTES: usize = 4 * 1024 * 1024;
static OUTPUT_INDEX_LOCK: Mutex<()> = Mutex::new(());

#[derive(Deserialize, Serialize)]
struct ConfirmedOutput {
    id: String,
    path: PathBuf,
    fingerprint: FileFingerprint,
}

#[derive(Deserialize, Eq, PartialEq, Serialize)]
struct FileFingerprint {
    len: u64,
    modified: SystemTime,
    #[cfg(unix)]
    identity: (u64, u64, i64, i64),
    #[cfg(windows)]
    identity: (u64, [u8; 16]),
}

impl FileFingerprint {
    fn read(path: &Path) -> Option<Self> {
        let metadata = fs::symlink_metadata(path).ok()?;
        if !metadata.is_file() || fs::canonicalize(path).ok()?.as_path() != path {
            return None;
        }
        #[cfg(unix)]
        use std::os::unix::fs::MetadataExt;
        #[cfg(windows)]
        let (metadata, identity) = windows_file_identity(path)?;
        Some(Self {
            len: metadata.len(),
            modified: metadata.modified().ok()?,
            #[cfg(unix)]
            identity: (
                metadata.dev(),
                metadata.ino(),
                metadata.ctime(),
                metadata.ctime_nsec(),
            ),
            #[cfg(windows)]
            identity,
        })
    }
}

#[cfg(windows)]
fn windows_file_identity(path: &Path) -> Option<(fs::Metadata, (u64, [u8; 16]))> {
    use std::os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::{AsRawHandle, RawHandle},
    };

    const FILE_READ_ATTRIBUTES: u32 = 0x80;
    const FILE_ATTRIBUTE_REPARSE_POINT: u32 = 0x400;
    const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
    const FILE_ID_INFO_CLASS: i32 = 18; // FILE_INFO_BY_HANDLE_CLASS::FileIdInfo

    #[repr(C)]
    #[derive(Default)]
    struct FileIdInfo {
        volume_serial_number: u64,
        file_id: [u8; 16],
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetFileInformationByHandleEx(
            handle: RawHandle,
            class: i32,
            info: *mut FileIdInfo,
            size: u32,
        ) -> i32;
    }

    let file = File::options()
        .access_mode(FILE_READ_ATTRIBUTES)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .ok()?;
    let metadata = file.metadata().ok()?;
    if !metadata.is_file() || metadata.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
        return None;
    }
    let mut info = FileIdInfo::default();
    // SAFETY: the live file handle and writable FILE_ID_INFO buffer match the requested class.
    let ok = unsafe {
        GetFileInformationByHandleEx(
            file.as_raw_handle(),
            FILE_ID_INFO_CLASS,
            &mut info,
            std::mem::size_of::<FileIdInfo>() as u32,
        )
    };
    (ok != 0).then_some((metadata, (info.volume_serial_number, info.file_id)))
}

fn index_path(window: &WebviewWindow) -> Result<PathBuf, &'static str> {
    Ok(window
        .path()
        .app_local_data_dir()
        .map_err(|_| OUTPUT_UNAVAILABLE)?
        .join("confirmed-download-outputs-v1.json"))
}

fn read_output_index(path: &Path) -> io::Result<VecDeque<ConfirmedOutput>> {
    let file = match File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(VecDeque::new()),
        Err(error) => return Err(error),
    };
    let mut bytes = Vec::new();
    file.take(MAX_INDEX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() > MAX_INDEX_BYTES {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let index: VecDeque<ConfirmedOutput> = serde_json::from_slice(&bytes)
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if index.len() > MAX_OUTPUTS {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(index)
}

fn save_confirmed_output(index_path: &Path, id: &str, path: &Path) -> io::Result<()> {
    let fingerprint = FileFingerprint::read(path).ok_or(io::ErrorKind::InvalidData)?;
    let mut index = match read_output_index(index_path) {
        Ok(index) => index,
        // A damaged index must not block recording newly confirmed outputs.
        Err(error) if error.kind() == io::ErrorKind::InvalidData => VecDeque::new(),
        Err(error) => return Err(error),
    };
    index.retain(|entry| entry.id != id);
    index.push_back(ConfirmedOutput {
        id: id.to_owned(),
        path: path.to_owned(),
        fingerprint,
    });
    if index.len() > MAX_OUTPUTS {
        index.pop_front();
    }
    let bytes = loop {
        let bytes = serde_json::to_vec(&index)?;
        if bytes.len() <= MAX_INDEX_BYTES {
            break bytes;
        }
        if index.len() == 1 {
            return Err(io::ErrorKind::InvalidData.into());
        }
        index.pop_front();
    };
    let parent = index_path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    let mut staged = tempfile::NamedTempFile::new_in(parent)?;
    staged.write_all(&bytes)?;
    staged.as_file().sync_all()?;
    staged.persist(index_path)?;
    #[cfg(unix)]
    File::open(parent)?.sync_all()?;
    if FileFingerprint::read(path).as_ref() != index.back().map(|entry| &entry.fingerprint) {
        return Err(io::ErrorKind::InvalidData.into());
    }
    Ok(())
}

pub(super) fn record_completed_output(window: &WebviewWindow, id: &str, path: &Path) -> bool {
    let Ok(index) = index_path(window) else {
        return false;
    };
    let Ok(_lock) = OUTPUT_INDEX_LOCK.lock() else {
        return false;
    };
    save_confirmed_output(&index, id, path).is_ok()
}

fn confirmed_destination(index: &Path, id: &str) -> Result<PathBuf, &'static str> {
    let entry = read_output_index(index)
        .map_err(|_| OUTPUT_UNAVAILABLE)?
        .into_iter()
        .rev()
        .find(|entry| entry.id == id)
        .ok_or(OUTPUT_UNAVAILABLE)?;
    if FileFingerprint::read(&entry.path).as_ref() != Some(&entry.fingerprint) {
        return Err(OUTPUT_UNAVAILABLE);
    }
    entry
        .path
        .parent()
        .map(Path::to_owned)
        .ok_or(OUTPUT_UNAVAILABLE)
}

#[tauri::command]
pub(crate) async fn paste_download_link(window: WebviewWindow) -> Result<String, String> {
    super::require_main(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        if let Ok(text) = window.clipboard().read_text()
            && !text.trim().is_empty()
        {
            return Ok(text);
        }
        #[cfg(target_os = "linux")]
        {
            let (send, receive) = std::sync::mpsc::sync_channel(1);
            window
                .run_on_main_thread(move || {
                    if let Some(display) = gtk::gdk::Display::default() {
                        gtk::Clipboard::for_display(&display, &gtk::gdk::SELECTION_CLIPBOARD)
                            .request_text(move |_, text| {
                                let _ = send.send(text.map(str::to_owned));
                            });
                    }
                })
                .map_err(|_| "clipboard_unavailable")?;
            if let Ok(Some(text)) = receive.recv_timeout(std::time::Duration::from_secs(2)) {
                return Ok(text);
            }
        }
        Err("clipboard_unavailable".into())
    })
    .await
    .map_err(|_| "clipboard_unavailable")?
}

pub(super) fn download_directory(
    window: &WebviewWindow,
    create_default: bool,
) -> Result<PathBuf, &'static str> {
    const ERROR: &str = "output_unavailable";
    let stored = super::download_auth::settings_path(window.app_handle()).map_err(|_| ERROR)?;
    let settings = super::download_auth::read_stored_settings(&stored).map_err(|_| ERROR)?;
    if let Some(path) = settings.download_directory {
        // Do not recreate a removed custom directory or follow a replacement symlink.
        if path.is_absolute()
            && path.is_dir()
            && path.canonicalize().is_ok_and(|current| current == path)
        {
            return Ok(path);
        }
        return Err(ERROR);
    }
    let default = window
        .path()
        .download_dir()
        .map_err(|_| ERROR)?
        .join("QT-Hook");
    if create_default {
        fs::create_dir_all(&default).map_err(|_| ERROR)?;
        default.canonicalize().map_err(|_| ERROR)
    } else {
        Ok(default)
    }
}

#[tauri::command]
pub(crate) async fn open_download_directory(window: WebviewWindow) -> Result<(), String> {
    open_destination(window, None).await
}

#[tauri::command]
pub(crate) async fn open_download_folder(window: WebviewWindow, id: String) -> Result<(), String> {
    if id.is_empty() || id.len() > 128 {
        return Err("invalid_request".into());
    }
    open_destination(window, Some(id)).await
}

async fn open_destination(window: WebviewWindow, id: Option<String>) -> Result<(), String> {
    super::require_main(&window)?;
    tauri::async_runtime::spawn_blocking(move || {
        let destination = if let Some(id) = id {
            let index = index_path(&window)?;
            let _lock = OUTPUT_INDEX_LOCK.lock().map_err(|_| OUTPUT_UNAVAILABLE)?;
            confirmed_destination(&index, &id)?
        } else {
            download_directory(&window, true)?
        };
        window
            .opener()
            .open_path(
                destination.to_str().ok_or("output_unavailable")?,
                None::<&str>,
            )
            .map_err(|_| "output_unavailable".into())
    })
    .await
    .map_err(|_| "output_unavailable")?
}

#[tauri::command]
pub(crate) async fn get_youtube_cover(
    window: WebviewWindow,
    state: tauri::State<'_, crate::desktop::DesktopState>,
    video_id: String,
) -> Result<tauri::ipc::Response, String> {
    super::require_main(&window)?;
    if video_id.len() != 11
        || !video_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err("invalid_video_id".into());
    }
    let proxy = state
        .settings
        .lock()
        .map_err(|_| "preview_unavailable")?
        .proxy
        .clone();
    let builder = reqwest::Client::builder()
        .https_only(true)
        .redirect(reqwest::redirect::Policy::none())
        .timeout(std::time::Duration::from_secs(8));
    let client = super::network::apply_proxy(builder, proxy)
        .map_err(|_| "preview_unavailable")?
        .build()
        .map_err(|_| "preview_unavailable")?;
    for size in ["hqdefault", "mqdefault", "default"] {
        let url = format!("https://i.ytimg.com/vi/{video_id}/{size}.jpg");
        let Ok(mut response) = client
            .get(url)
            .send()
            .await
            .and_then(reqwest::Response::error_for_status)
        else {
            continue;
        };
        if !response.status().is_success()
            || !response
                .headers()
                .get(reqwest::header::CONTENT_TYPE)
                .is_some_and(|value| value.as_bytes().starts_with(b"image/jpeg"))
        {
            continue;
        }
        let mut bytes = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) if bytes.len() + chunk.len() <= 1024 * 1024 => {
                    bytes.extend_from_slice(&chunk)
                }
                Ok(None) if bytes.starts_with(&[0xff, 0xd8, 0xff]) => {
                    return Ok(tauri::ipc::Response::new(bytes));
                }
                _ => break,
            }
        }
    }
    Err("preview_unavailable".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reload_resolves_only_confirmed_ids_and_rejects_missing_or_modified_files() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap();
        let index = folder.join("native/outputs.json");
        let file = folder.join("video.mp4");
        fs::write(&file, b"original").unwrap();
        save_confirmed_output(&index, "first", &file).unwrap();
        save_confirmed_output(&index, "second", &file).unwrap();

        // Each lookup loads the saved index without relying on any in-memory registration.
        assert_eq!(confirmed_destination(&index, "first"), Ok(folder.clone()));
        assert_eq!(confirmed_destination(&index, "second"), Ok(folder.clone()));
        assert_eq!(
            confirmed_destination(&index, file.to_str().unwrap()),
            Err(OUTPUT_UNAVAILABLE)
        );
        fs::write(&file, b"different length").unwrap();
        assert_eq!(
            confirmed_destination(&index, "first"),
            Err(OUTPUT_UNAVAILABLE)
        );
        save_confirmed_output(&index, "first", &file).unwrap();
        assert_eq!(confirmed_destination(&index, "first"), Ok(folder));
        fs::remove_file(&file).unwrap();
        assert_eq!(
            confirmed_destination(&index, "first"),
            Err(OUTPUT_UNAVAILABLE)
        );
    }

    #[test]
    fn index_is_bounded_and_can_recover_from_corruption() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap();
        let index = folder.join("outputs.json");
        let file = folder.join("video.mp4");
        fs::write(&file, b"video").unwrap();
        fs::write(&index, b"corrupt").unwrap();
        assert_eq!(
            confirmed_destination(&index, "new"),
            Err(OUTPUT_UNAVAILABLE)
        );
        save_confirmed_output(&index, "new", &file).unwrap();
        assert_eq!(confirmed_destination(&index, "new"), Ok(folder.clone()));

        let records: Vec<_> = (0..MAX_OUTPUTS)
            .map(|i| ConfirmedOutput {
                id: i.to_string(),
                path: file.clone(),
                fingerprint: FileFingerprint::read(&file).unwrap(),
            })
            .collect();
        fs::write(&index, serde_json::to_vec(&records).unwrap()).unwrap();
        save_confirmed_output(&index, "new", &file).unwrap();
        assert_eq!(read_output_index(&index).unwrap().len(), MAX_OUTPUTS);
        assert_eq!(confirmed_destination(&index, "0"), Err(OUTPUT_UNAVAILABLE));
        assert_eq!(confirmed_destination(&index, "new"), Ok(folder));
    }

    #[test]
    fn reload_rejects_same_size_and_mtime_replacement() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap();
        let index = folder.join("outputs.json");
        let file = folder.join("video.mp4");
        let replacement = folder.join("other.mp4");
        fs::write(&file, b"video").unwrap();
        fs::write(&replacement, b"video").unwrap();
        let original_time = fs::metadata(&file).unwrap().modified().unwrap();
        File::options()
            .write(true)
            .open(&replacement)
            .unwrap()
            .set_modified(original_time)
            .unwrap();
        save_confirmed_output(&index, "task", &file).unwrap();
        fs::rename(&replacement, &file).unwrap();
        assert_eq!(
            confirmed_destination(&index, "task"),
            Err(OUTPUT_UNAVAILABLE)
        );
    }

    #[cfg(unix)]
    #[test]
    fn reload_rejects_symlinked_file_and_parent() {
        use std::os::unix::fs::symlink;

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let index = root.join("outputs.json");
        let folder = root.join("download");
        fs::create_dir(&folder).unwrap();
        let file = folder.join("video.mp4");
        let replacement = folder.join("other.mp4");
        fs::write(&file, b"video").unwrap();
        save_confirmed_output(&index, "task", &file).unwrap();

        let moved = root.join("moved");
        fs::rename(&folder, &moved).unwrap();
        symlink(&moved, &folder).unwrap();
        // The same file identity is reachable, but only through a symlinked parent.
        assert_eq!(
            confirmed_destination(&index, "task"),
            Err(OUTPUT_UNAVAILABLE)
        );
        assert!(save_confirmed_output(&index, "alias", &file).is_err());
        fs::remove_file(&folder).unwrap();
        fs::rename(&moved, &folder).unwrap();

        fs::rename(&file, &replacement).unwrap();
        symlink(&replacement, &file).unwrap();
        assert_eq!(
            confirmed_destination(&index, "task"),
            Err(OUTPUT_UNAVAILABLE)
        );
        assert!(save_confirmed_output(&index, "alias", &file).is_err());
    }

    #[test]
    fn missing_output_is_not_registered() {
        let dir = tempfile::tempdir().unwrap();
        let folder = dir.path().canonicalize().unwrap();
        let index = folder.join("outputs.json");
        let file = folder.join("video.mp4");
        assert!(save_confirmed_output(&index, "task", &file).is_err());
        assert!(!index.exists());
        assert_eq!(
            confirmed_destination(&index, "task"),
            Err(OUTPUT_UNAVAILABLE)
        );
    }
}
