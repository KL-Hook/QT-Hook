use serde::{Deserialize, Serialize};
use std::{fs, sync::Mutex};
use tauri::{AppHandle, Manager, Window, utils::config::WindowConfig};

#[derive(Clone, Copy, Deserialize, Serialize)]
struct WindowSize {
    width: f64,
    height: f64,
    maximized: bool,
}

pub(crate) struct SavedWindowSize(Mutex<Option<WindowSize>>);

impl SavedWindowSize {
    pub(crate) fn load(app: &AppHandle) -> Self {
        let saved = path(app)
            .ok()
            .and_then(|path| fs::read(path).ok())
            .and_then(|bytes| serde_json::from_slice::<WindowSize>(&bytes).ok())
            .filter(|size| {
                size.width.is_finite()
                    && size.width > 0.0
                    && size.height.is_finite()
                    && size.height > 0.0
            });
        Self(Mutex::new(saved))
    }

    pub(crate) fn restore(&self, config: &mut WindowConfig) {
        if let Some(size) = *self.0.lock().expect("window size lock") {
            config.width = size.width.max(config.min_width.unwrap_or_default());
            config.height = size.height.max(config.min_height.unwrap_or_default());
            config.maximized = size.maximized;
        }
    }

    pub(crate) fn capture(&self, window: &Window) -> tauri::Result<()> {
        if window.is_minimized()? || window.is_fullscreen()? {
            return Ok(());
        }
        let maximized = window.is_maximized()?;
        let (width, height) = logical_size(window)?;
        let mut saved = self.0.lock().expect("window size lock");
        if maximized && let Some(saved) = saved.as_mut() {
            saved.maximized = true;
        } else if width > 0.0 && height > 0.0 {
            *saved = Some(WindowSize {
                width,
                height,
                maximized,
            });
        }
        Ok(())
    }

    pub(crate) fn save(&self, app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
        let Some(size) = *self.0.lock().expect("window size lock") else {
            return Ok(());
        };
        let path = path(app)?;
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let temporary = path.with_extension("tmp");
        fs::write(&temporary, serde_json::to_vec(&size)?)?;
        fs::rename(temporary, path)?;
        Ok(())
    }
}

#[cfg(target_os = "linux")]
fn logical_size(window: &Window) -> tauri::Result<(f64, f64)> {
    use gtk::prelude::GtkWindowExt;

    // GTK reports the logical size accepted by the window builder on the next launch.
    let (width, height) = window.gtk_window()?.size();
    Ok((width.into(), height.into()))
}

#[cfg(not(target_os = "linux"))]
fn logical_size(window: &Window) -> tauri::Result<(f64, f64)> {
    let size = window
        .inner_size()?
        .to_logical::<f64>(window.scale_factor()?);
    Ok((size.width, size.height))
}

fn path(app: &AppHandle) -> tauri::Result<std::path::PathBuf> {
    app.path()
        .app_config_dir()
        .map(|dir| dir.join("window-size.json"))
}
