mod app;
mod dependencies;
mod dependency_api;
mod download;
mod ipc;
mod monitor;
mod settings;
mod usage;
// 仅复用纯 Rust 词表，不把核心库的文件系统和网络依赖带入 WASM。
#[path = "../packages/core/src/locales.rs"]
mod locales;
#[derive(Clone, Copy, Default, PartialEq, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum Language {
    #[default]
    Zh,
    #[serde(rename = "zh-Hant")]
    Traditional,
    Ja,
    De,
    Hi,
    Fr,
    It,
    Ru,
    #[serde(rename = "pt-BR")]
    Pt,
    En,
}

use app::*;
use leptos::prelude::*;

fn main() {
    console_error_panic_hook::set_once();
    mount_to_body(|| {
        view! {
            <App/>
        }
    })
}
