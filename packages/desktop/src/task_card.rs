use super::download_tasks::{PreviewState, Task, effective_quality};
use super::{error_text, group, icon, playlist_dialog};
use dioxus::prelude::*;
use qt_hook_core::Language;
use qt_hook_download::{State, video::PreviewFormat};

fn speed_label(bytes: u64) -> String {
    const KB: f64 = 1024.0;
    let value = bytes as f64;
    if value >= KB * KB * KB {
        format!("{:.2} GB/s", value / (KB * KB * KB))
    } else if value >= KB * KB {
        format!("{:.1} MB/s", value / (KB * KB))
    } else if value >= KB {
        format!("{:.0} KB/s", value / KB)
    } else {
        format!("{bytes} B/s")
    }
}

fn format_label(lang: Language, format: &PreviewFormat) -> String {
    if format
        .label
        .eq_ignore_ascii_case(&format!("{}P", format.height))
    {
        super::download_ui::quality_label(lang, format.height)
    } else {
        format.label.clone()
    }
}

#[component]
#[allow(clippy::too_many_arguments)]
pub(super) fn TaskCard(
    lang: Language,
    task: Task,
    state: State,
    selecting: bool,
    checked: bool,
    on_check: EventHandler<bool>,
    on_resolution: EventHandler<String>,
    on_retry_preview: EventHandler<()>,
    on_auth: EventHandler<()>,
    on_pause: EventHandler<()>,
    on_remove: EventHandler<()>,
) -> Element {
    // Job 克隆共享状态，独立快照才能让组件识别进度变化。
    let data = task.job.data();
    let fmt = task.format.label();
    let label = match state {
        State::Paused => lang.text("已暂停", "Paused"),
        State::Waiting => lang.text("等待中", "Waiting"),
        State::Running(_) => lang.text("下载中", "Downloading"),
        State::Done => lang.text("已完成", "Completed"),
        State::Cancelled => lang.text("已取消", "Cancelled"),
        State::Failed(error) => error_text(lang, error),
    };
    let options = task.visible_formats();
    let resolution = task
        .selected_format_id
        .as_deref()
        .and_then(|id| task.formats.iter().find(|format| format.id == id))
        .map(|format| format_label(lang, format))
        .or_else(|| {
            (!task.heights.is_empty())
                .then(|| effective_quality(task.quality, &task.heights, task.selected_height))
                .flatten()
                .map(|height| format!("{height}p"))
        });
    let preset = task
        .quality
        .map(|height| format!("≤ {height}p"))
        .unwrap_or_else(|| lang.text("最佳", "Best").to_owned());
    let auto = lang.text("自动", "Auto").to_owned();
    let can_resolution = task.can_change_resolution();
    let has_options = !options.is_empty() || !task.heights.is_empty();
    let show_select = can_resolution && task.preview == PreviewState::Done && has_options;
    let probing = can_resolution && task.preview == PreviewState::Probing;
    let show_retry = can_resolution
        && match task.preview {
            PreviewState::Failed | PreviewState::NeedsAuth => true,
            PreviewState::Done => !has_options,
            PreviewState::Probing => false,
        };
    let resolution_value = if task
        .selected_format_id
        .as_deref()
        .is_some_and(|id| options.iter().any(|format| format.id == id))
    {
        format!(
            "id:{}",
            task.selected_format_id.as_deref().unwrap_or_default()
        )
    } else if !options.is_empty() {
        "auto".to_owned()
    } else if let Some(height) = task.selected_height {
        format!("{height}p")
    } else {
        "auto".to_owned()
    };
    let auto_label = if let Some(height) = effective_quality(task.quality, &task.heights, None) {
        let name = options
            .iter()
            .find(|format| format.height == height)
            .map(|format| format_label(lang, format))
            .unwrap_or_else(|| super::download_ui::quality_label(lang, height));
        format!("{auto} · {name}")
    } else {
        auto.clone()
    };
    let duration = data
        .duration
        .filter(|duration| *duration > 0.0)
        .map(|duration| playlist_dialog::duration_text(Some(duration)))
        .unwrap_or_default();
    let is_audio = task.is_audio();
    let directory = task.job.directory.display().to_string();
    let open_folder_label = lang.text("打开文件夹", "Open folder");
    let link = task.url.clone();
    let remote = data.thumbnail.clone();
    let cached_cover = super::download_tasks::cached_cover(&link);
    let cover = use_resource(use_reactive(
        (&link, &remote),
        move |(link, remote)| async move { super::download_tasks::load_cover(link, remote).await },
    ));
    let native_supported = remote
        .as_deref()
        .is_some_and(qt_hook_download::video::thumbnail_supported)
        || qt_hook_download::video::is_youtube_link(&link);
    let fetched = match &*cover.read() {
        Some(Some(data)) => Some(data.clone()),
        _ => None,
    };
    let native_cover = cached_cover.or(fetched);
    let thumbnail = native_cover.or_else(|| (!native_supported).then_some(remote).flatten());
    let can_pause = matches!(state, State::Running(_) | State::Paused);
    let state_group = group(state);
    let title = data.title;
    let retry_label = if task.preview == PreviewState::NeedsAuth {
        lang.text("需要登录 Cookie", "Sign-in cookie needed")
    } else {
        lang.text("重试获取清晰度", "Retry quality")
    };
    rsx! {
        div { class: "job",
            if selecting {
                input {
                    r#type: "checkbox",
                    aria_label: "{title}",
                    checked,
                    onchange: move |event| on_check.call(event.checked()),
                }
            }
            div { class: "thumb",
                if let Some(thumbnail) = thumbnail.as_ref() {
                    img { src: "{thumbnail}", alt: "", loading: "lazy" }
                } else {
                    {icon(super::FILE)}
                }
            }
            div { class: "job-info",
                div { class: "job-title", title: "{title}", "{title}" }
                div { class: "job-meta",
                    b { "{fmt}" }
                    if !is_audio {
                        if state == State::Done {
                            if let Some((width, height)) = task.job.actual_resolution() {
                                span { "{width}×{height}" }
                            }
                        } else if show_select {
                            span { class: "job-quality-field",
                                select {
                                    class: "job-quality",
                                    aria_label: lang.text("清晰度", "Quality"),
                                    value: "{resolution_value}",
                                    onchange: move |event| on_resolution.call(event.value()),
                                    option { value: "auto", selected: resolution_value == "auto", "{auto_label}" }
                                    if !options.is_empty() {
                                        for format in &options {
                                            option {
                                                value: "id:{format.id}",
                                                selected: resolution_value == format!("id:{}", format.id),
                                                "{format_label(lang, format)}"
                                            }
                                        }
                                    } else {
                                        for height in &task.heights {
                                            option {
                                                value: "{height}p",
                                                selected: resolution_value == format!("{height}p"),
                                                "{height}p"
                                            }
                                        }
                                    }
                                }
                            }
                        } else if probing {
                            span { class: "job-hint", {lang.text("检查清晰度中…", "Checking quality…")} }
                        } else if show_retry {
                            button {
                                r#type: "button",
                                class: "job-hint job-retry",
                                onclick: move |_| {
                                    if task.preview == PreviewState::NeedsAuth {
                                        on_auth.call(());
                                    } else {
                                        on_retry_preview.call(());
                                    }
                                },
                                "{retry_label}"
                            }
                        } else if let Some(resolution) = &resolution {
                            span { "{resolution}" }
                        } else {
                            span { "{preset}" }
                        }
                    }
                    if !duration.is_empty() {
                        span { "{duration}" }
                    }
                }
                if let State::Running(progress) = state {
                    div { class: "job-progress",
                        if let Some(value) = progress {
                            progress { max: "100", value: "{value.percent.unwrap_or(0)}" }
                        } else {
                            progress { class: "merging", aria_label: lang.text("视频合成中", "Merging video") }
                        }
                        if let Some(percent) = progress.and_then(|value| value.percent) {
                            span { "{percent}%" }
                        }
                        if let Some(speed) = progress
                            .and_then(|value| value.speed)
                            .filter(|speed| *speed > 0)
                        {
                            span { class: "job-speed", "{speed_label(speed)}" }
                        }
                    }
                }
            }
            span { class: "badge state-{state_group}", title: label,
                if matches!(state, State::Failed(_)) {
                    {lang.text("失败", "Failed")}
                } else {
                    "{label}"
                }
            }
            if can_pause || !selecting {
                div { class: "actions",
                    if can_pause {
                        button { onclick: move |_| on_pause.call(()),
                            if state == State::Paused {
                                {lang.text("恢复", "Resume")}
                            } else {
                                {lang.text("暂停", "Pause")}
                            }
                        }
                    }
                    if state == State::Done && !selecting {
                        button {
                            aria_label: open_folder_label,
                            title: open_folder_label,
                            onclick: move |_| {
                                let path = directory.clone();
                                spawn(async move { super::download_ui::open_folder(path, lang).await });
                            },
                            {icon("M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z")}
                        }
                    }
                    if !selecting {
                        button {
                            aria_label: lang.text("移除", "Remove"),
                            onclick: move |_| on_remove.call(()),
                            {icon("M6 6l12 12M6 18 18 6")}
                        }
                    }
                }
            }
        }
    }
}
