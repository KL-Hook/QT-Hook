use dioxus::desktop::{Config, LogicalSize, WindowBuilder, tao::window::Icon};
mod autostart;
mod lifecycle;

pub const ACCELERATION_SUPPORTED: bool = cfg!(any(target_os = "linux", target_os = "windows"));
mod runtime;

use anyhow::Context as _;
use dioxus::prelude::*;

const NAME: &str = "QT-Hook";
const ICON: Asset = asset!("/assets/icon.png");
const STYLE: Asset = asset!("/assets/main.css");
const FONT_LATIN: Asset = asset!("/assets/fonts/inter-latin-wght-normal.woff2");
const FONT_LATIN_EXT: Asset = asset!("/assets/fonts/inter-latin-ext-wght-normal.woff2");

// 窗口和托盘各自持有像素，PNG 只解码一次。
fn icon_pixels() -> anyhow::Result<(Vec<u8>, u32, u32)> {
    static PIXELS: std::sync::LazyLock<image::ImageResult<image::RgbaImage>> =
        std::sync::LazyLock::new(|| {
            image::load_from_memory(include_bytes!("../assets/icon.png")).map(|i| i.into_rgba8())
        });
    let image = PIXELS.as_ref().map_err(|e| anyhow::anyhow!("{e}"))?;
    Ok((image.as_raw().clone(), image.width(), image.height()))
}

fn window_icon() -> anyhow::Result<Icon> {
    let (pixels, width, height) = icon_pixels()?;
    Ok(Icon::from_rgba(pixels, width, height)?)
}

fn main() -> std::process::ExitCode {
    if let Err(error) = run() {
        tracing::error!(%error, "启动失败");
        eprintln!("{NAME}: {error:#}");
        return std::process::ExitCode::FAILURE;
    }
    std::process::ExitCode::SUCCESS
}

#[cfg(target_os = "linux")]
fn silence_appindicator_warning() {
    glib::log_set_handler(
        Some("libayatana-appindicator"),
        glib::LogLevels::LEVEL_WARNING,
        false,
        false,
        |domain, level, message| {
            // 只跳过库初始化时的弃用提示，保留托盘故障等其他告警。
            if message
                != "libayatana-appindicator is deprecated. Please use libayatana-appindicator-glib in newly written code."
            {
                glib::log_default_handler(domain, level, Some(message));
            }
        },
    );
}

fn run() -> anyhow::Result<()> {
    #[cfg(target_os = "linux")]
    silence_appindicator_warning();
    let Some((_lock, runtime)) = runtime::start()? else {
        return Ok(());
    };
    let size = runtime.initial_size();
    let min = qt_hook_core::WindowSize::MIN;
    let window = WindowBuilder::new()
        .with_title(NAME)
        .with_visible(false)
        .with_decorations(false)
        .with_always_on_top(runtime.settings.always_on_top)
        .with_inner_size(LogicalSize::new(size.width, size.height))
        .with_min_inner_size(LogicalSize::new(min.width, min.height));
    let config = Config::new()
        .with_custom_head(format!(r#"<link rel="stylesheet" href="{STYLE}">"#))
        .with_window(window)
        .with_data_directory(&runtime.webview)
        .with_icon(window_icon().context("加载窗口图标失败")?);
    #[cfg(target_os = "windows")]
    let config = if runtime.settings.hardware_acceleration {
        config
    } else {
        config.with_windows_browser_args("--disable-gpu")
    };
    dioxus::LaunchBuilder::desktop()
        .with_context(runtime)
        .with_cfg(config)
        .launch(App);
    Ok(())
}

mod shell;

#[cfg(target_os = "linux")]
fn disable_acceleration() -> Option<()> {
    use dioxus::desktop::wry::WebViewExtUnix;
    use webkit2gtk::{HardwareAccelerationPolicy, SettingsExt, WebViewExt};
    let view = dioxus::desktop::window().webview.webview();
    view.settings()?
        .set_hardware_acceleration_policy(HardwareAccelerationPolicy::Never);
    Some(())
}

#[component]
fn App() -> Element {
    #[cfg(target_os = "linux")]
    use_hook(|| {
        if !consume_context::<runtime::Runtime>()
            .settings
            .hardware_acceleration
            && disable_acceleration().is_none()
        {
            tracing::warn!("当前 WebKit 无法禁用硬件加速");
        }
    });
    let fonts = format!(
        concat!(
            "@font-face {{ font-family: \"Inter Variable\"; font-style: normal; font-display: swap; font-weight: 100 900; src: url(\"{}\") format(\"woff2-variations\"); unicode-range: U+100-2BA,U+2BD-2C5,U+2C7-2CC,U+2CE-2D7,U+2DD-2FF,U+304,U+308,U+329,U+1D00-1DBF,U+1E00-1E9F,U+1EF2-1EFF,U+2020,U+20A0-20AB,U+20AD-20C4,U+2113,U+2C60-2C7F,U+A720-A7FF; }}\n",
            "@font-face {{ font-family: \"Inter Variable\"; font-style: normal; font-display: swap; font-weight: 100 900; src: url(\"{}\") format(\"woff2-variations\"); unicode-range: U+??,U+131,U+152-153,U+2BB-2BC,U+2C6,U+2DA,U+2DC,U+304,U+308,U+329,U+2000-206F,U+20AC,U+2122,U+2191,U+2193,U+2212,U+2215,U+FEFF,U+FFFD; }}"
        ),
        FONT_LATIN_EXT, FONT_LATIN
    );
    // 隐藏窗口可能暂停动画帧；直接在首批 DOM 更新后读取主题并显示。
    use_effect(|| {
        spawn(async {
            let window = dioxus::desktop::window();
            let background = document::eval(
                "const bg = getComputedStyle(document.querySelector('.workspace')).backgroundColor;
                 document.documentElement.style.backgroundColor = bg;
                 return bg.match(/\\d+/g).slice(0, 3).map(Number);",
            )
            .join::<[u8; 3]>()
            .await;
            if let Ok([r, g, b]) = background
                && let Err(error) = window.webview.set_background_color((r, g, b, 255))
            {
                tracing::warn!(%error, "设置窗口背景失败");
            }
            window.set_visible(true);
        });
    });
    rsx! {
        style { "{fonts}" }
        shell::Workspace {}
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn embedded_icon_is_valid() -> Result<(), Box<dyn std::error::Error>> {
        super::window_icon()?;
        Ok(())
    }
}
