use super::Preferences;
use dioxus::prelude::*;
use qt_hook_download::{Error, Queue, State};
#[path = "dependencies.rs"]
mod dependencies;
#[path = "download_options.rs"]
mod download_options;
#[path = "download_tasks.rs"]
mod download_tasks;
#[path = "download_ui.rs"]
mod download_ui;
#[path = "playlist_dialog.rs"]
mod playlist_dialog;
#[path = "power.rs"]
mod power;
#[path = "task_card.rs"]
mod task_card;
pub use dependencies::DependenciesPage;
use download_tasks::Task;
use download_ui::quality_label;
pub(super) use download_ui::{FILE, error_text, group, icon};
use qt_hook_download::{
    auth::DownloadAuthSettings,
    history::History,
    media::{Entry, Format, Media},
    playlist::{self, PlaylistError, PlaylistPreview},
};
use std::sync::Arc;
use tokio::sync::Semaphore;

#[derive(Clone)]
struct Downloads {
    media: Signal<Media>,
    queue: Signal<Queue>,
    tasks: Signal<Vec<Task>>,
    effects: power::Effects,
    paused: Signal<bool>,
    folder: Signal<String>,
    rate: Signal<String>,
    auth: Signal<DownloadAuthSettings>,
    auth_path: std::path::PathBuf,
    preview_slots: Signal<Arc<Semaphore>>,
}
pub fn use_downloads() {
    let runtime = use_context::<crate::runtime::Runtime>();
    let path = runtime.webview.with_file_name("downloads.json");
    let tools = path.with_file_name("tools");
    let auth_path = path.with_file_name("download-auth.json");
    dependencies::use_tools(tools.clone());
    let history = use_signal(|| History::start(path));
    let queue = use_signal(|| {
        let queue = Queue::start(history(), tools, auth_path.clone());
        queue.pause(true);
        queue
    });
    let media = use_signal(|| Media {
        format: Format::Mp4,
        height: Some(1080),
        format_id: None,
        exact_height: false,
    });
    let auth = use_signal(|| qt_hook_download::auth::load(&auth_path).unwrap_or_default());
    let tasks = use_signal(Vec::<Task>::new);
    let paused = use_signal(|| true);
    let destination = runtime.destination;
    let rate = use_signal(|| destination.as_ref().map_or(0, |d| d.rate).to_string());
    let folder = use_signal(|| {
        if let Some(saved) = destination {
            return saved.folder;
        }
        dirs::download_dir()
            .or_else(|| dirs::home_dir().map(|p| p.join("Downloads")))
            .unwrap_or_default()
            .display()
            .to_string()
    });
    let preview_slots = use_signal(|| Arc::new(Semaphore::new(3)));
    let effects = power::use_effects(use_context::<Preferences>().current);
    use_context_provider(|| Downloads {
        effects,
        media,
        queue,
        tasks,
        paused,
        folder,
        rate,
        auth,
        auth_path,
        preview_slots,
    });
}
#[allow(clippy::too_many_arguments)]
fn enqueue(
    mut tasks: Signal<Vec<Task>>,
    queue: &Queue,
    entry: Entry,
    directory: std::path::PathBuf,
    limit: u32,
    media: &Media,
    tools: &std::path::Path,
    auth: &DownloadAuthSettings,
    slots: &Arc<Semaphore>,
    effects: power::Effects,
) -> Result<(), Error> {
    let job = queue.add(&entry, directory, limit, media.clone())?;
    effects.track(&job);
    let task = Task::new(job, entry.url, media);
    let id = task.id;
    tasks.write().push(task);
    download_tasks::spawn_preview(tasks, id, tools.to_path_buf(), auth.clone(), slots.clone());
    Ok(())
}
fn remove_tasks(mut tasks: Signal<Vec<Task>>, matches: impl Fn(&Task) -> bool) {
    tasks.write().retain_mut(|task| {
        if !matches(task) {
            return true;
        }
        task.cancel_probe();
        if task.job.state().is_active() {
            task.job.cancel();
        }
        false
    });
}

#[component]
pub fn DownloadPage() -> Element {
    let lang = (use_context::<Preferences>().current)().language;
    let tools = use_context::<dependencies::Tools>().root;
    let Downloads {
        mut media,
        queue,
        mut tasks,
        effects,
        mut paused,
        folder,
        rate,
        auth,
        auth_path: _,
        preview_slots,
    } = use_context();
    let mut link = use_signal(String::new);
    let mut loading = use_signal(|| false);
    let mut batch = use_signal(download_ui::Batch::default);
    let options = media();
    let audio = options.format.is_audio();
    let mut video_format = use_signal(|| if audio { Format::Mp4 } else { options.format });
    let mut audio_format = use_signal(|| if audio { options.format } else { Format::Mp3 });
    let mut error = use_signal(|| None::<Error>);
    let states = use_memo(move || {
        let _changes = effects.changes.read();
        tasks
            .read()
            .iter()
            .map(|task| task.job.state())
            .collect::<Vec<_>>()
    });
    let mut panel = use_signal(|| 0);
    let mut filter = use_signal(|| 0usize);
    let mut selecting = use_signal(|| false);
    let mut checked = use_signal(std::collections::BTreeSet::<u64>::new);
    let mut playlist_open = use_signal(|| false);
    let mut playlist_data = use_signal(|| None::<PlaylistPreview>);
    let mut playlist_loading = use_signal(|| false);
    let mut playlist_more = use_signal(|| false);
    let mut playlist_error = use_signal(|| None::<PlaylistError>);
    let mut playlist_url = use_signal(String::new);
    let mut playlist_selected = use_signal(std::collections::BTreeSet::<usize>::new);
    let enqueue_one = move |entry: Entry| -> Option<Error> {
        let Ok(limit) = rate().parse::<u32>() else {
            return Some(Error::Folder);
        };
        let media_value = media();
        let queue_guard = queue.peek();
        enqueue(
            tasks,
            &queue_guard,
            entry,
            folder().into(),
            limit,
            &media_value,
            &tools(),
            &auth(),
            &preview_slots(),
            effects,
        )
        .err()
    };
    let mut generation = use_signal(playlist_dialog::Request::default);
    let mut dismiss = move || {
        generation.write().cancel();
        batch.set(Default::default());
        playlist_selected.write().clear();
        playlist_open.set(false);
        playlist_loading.set(false);
        playlist_more.set(false);
        playlist_data.set(None);
        playlist_error.set(None);
    };
    let open_list = move |raw: String| {
        dismiss();
        let request = generation();
        let url = raw.trim().to_owned();
        if url.is_empty() || loading() || playlist_loading() {
            return;
        }
        let required = playlist::requires_playlist(&url);
        playlist_url.set(url.clone());
        playlist_open.set(true);
        playlist_loading.set(true);
        error.set(None);
        let tools_root = tools();
        let auth_settings = auth();
        // 普通视频页并行预热清晰度，入队后任务卡直接命中同一次探测。
        if !required && let Some(target) = playlist::preview_target(&url) {
            download_tasks::prewarm_preview(
                target,
                tools_root.clone(),
                auth_settings.clone(),
                preview_slots(),
            );
        }
        let limit = playlist::FIRST_PAGE;
        spawn(async move {
            match playlist::preview(url.clone(), 1, limit, tools_root, auth_settings).await {
                _ if request != generation() => (),
                Ok(preview) => {
                    if !required && preview.entries.len() <= 1 && !preview.truncated {
                        playlist_open.set(false);
                        playlist_loading.set(false);
                        playlist_data.set(None);
                        if let Some(entry) = preview.entries.into_iter().next() {
                            let entry = Entry {
                                title: entry.title,
                                url: entry.url,
                                thumbnail: None,
                                duration: entry.duration,
                            };
                            if let Some(failure) = enqueue_one(entry) {
                                error.set(Some(failure));
                                return;
                            }
                        }
                        link.set(String::new());
                        error.set(None);
                        panel.set(0);
                        filter.set(0);
                        return;
                    }
                    let initial = playlist_dialog::initial_selection(&preview, &url);
                    playlist_selected.set(initial);
                    playlist_data.set(Some(preview));
                    playlist_loading.set(false);
                }
                Err(failure) => {
                    if required {
                        playlist_error.set(Some(failure));
                        playlist_loading.set(false);
                        return;
                    }
                    playlist_open.set(false);
                    playlist_loading.set(false);
                    let entry = Entry {
                        title: String::new(),
                        url,
                        thumbnail: None,
                        duration: None,
                    };
                    if let Some(failure) = enqueue_one(entry) {
                        error.set(Some(failure));
                        return;
                    }
                    link.set(String::new());
                    error.set(None);
                    panel.set(0);
                    filter.set(0);
                }
            }
        });
    };
    let added = use_memo(move || {
        playlist_data
            .read()
            .as_ref()
            .map(|p| batch.read().added_indices(p))
            .unwrap_or_default()
    });
    let tasks_read = tasks.read();
    let snapshot = states.read();
    let tab = filter();
    let mut visible = Vec::new();
    let mut counts = [0usize; 6];
    counts[0] = tasks_read.len();
    for (i, &state) in snapshot.iter().enumerate() {
        let bucket = group(state);
        counts[bucket] += 1;
        if tab == 0 || tab == bucket {
            visible.push(i);
        }
    }
    let stopped = paused();
    let idle = counts[1] + counts[2] == 0;
    use_effect(use_reactive((&idle,), move |(idle,)| {
        if idle && !*paused.peek() {
            queue.peek().pause(true);
            paused.set(true);
        }
    }));
    let format_value = options.format.ext();
    let selected = checked.read();
    let selected_count = visible
        .iter()
        .filter(|i| selected.contains(&tasks_read[**i].id))
        .count();
    let all_selected = !visible.is_empty() && selected_count == visible.len();
    let visible_ids = visible
        .iter()
        .map(|&i| tasks_read[i].id)
        .collect::<Vec<_>>();
    rsx! {
        article { class: "download",
            h1 { {lang.text("下载", "Downloads")} }
            {effects.feedback(lang)}
            form {
                onsubmit: move |_| {
                    let raw = link().trim().to_owned();
                    if raw.is_empty() || loading() || playlist_loading() {
                        return;
                    }
                    if playlist::is_list_candidate(&raw) {
                        let mut open_list = open_list;
                        open_list(raw);
                        return;
                    }
                    let entry = Entry {
                        title: String::new(),
                        url: raw,
                        thumbnail: None,
                        duration: None,
                    };
                    if let Some(failure) = enqueue_one(entry) {
                        error.set(Some(failure));
                        return;
                    }
                    panel.set(0);
                    filter.set(0);
                    link.set(String::new());
                    error.set(None);
                },
                div { class: "add-line",
                    div { class: "url-field",
                    input {
                        required: true,
                        aria_label: lang.text("视频链接", "Video URL"),
                        placeholder: lang.text("添加视频链接...", "Add video URL..."),
                        value: link(),
                        disabled: loading(),
                        oninput: move |e| {
                            link.set(e.value());
                            error.set(None);
                        },
                    }
                    }
                    button { class: "primary", r#type: "submit", disabled: loading() || playlist_loading() || link().trim().is_empty(),
                        {icon("M5 12h14M12 5v14")} {lang.text("添加", "Add")}
                    }
                }
                div { class: "media-options",
                    div { class: "switch-mode",
                        button { r#type: "button", aria_pressed: !audio, onclick: move |_| media.write().format = video_format(), {icon(FILE)} {lang.text("视频", "Video")} }
                        button { r#type: "button", aria_pressed: audio, onclick: move |_| media.write().format = audio_format(), {icon("M10 17V3l9 4M10 17a4 3 0 1 1-8 0 4 3 0 1 1 8 0")} {lang.text("音频", "Audio")} }
                    }
                    label { class: "format",
                        select { aria_label: lang.text("格式", "Format"),
                            onchange: move |e| {
                                let fmt = match e.value().as_str() {
                                    "mkv" => Format::Mkv,
                                    "mp3" => Format::Mp3,
                                    "m4a" => Format::M4a,
                                    "opus" => Format::Opus,
                                    _ => Format::Mp4,
                                };
                                if fmt.is_audio() { audio_format.set(fmt); } else { video_format.set(fmt); }
                                media.write().format = fmt;
                            },
                            if audio {
                                for (id, text) in [("mp3", "MP3"), ("m4a", "M4A"), ("opus", "Opus")] {
                                    option { value: id, selected: format_value == id, "{text}" }
                                }
                            } else {
                                for (id, text) in [("mp4", "MP4"), ("mkv", "MKV")] {
                                    option { value: id, selected: format_value == id, "{text}" }
                                }
                            }
                        }
                    }
                    label {
                        select { aria_label: lang.text("最高画质", "Max quality"),
                            disabled: audio,
                            onchange: move |e| {
                                media.write().format_id = None;
                                media.write().exact_height = false;
                                media.write().height = if e.value() == "best" { None } else { e.value().parse().ok() };
                            },
                            option { value: "best", selected: options.height.is_none(), {lang.text("最佳画质", "Best quality")} }
                            for height in [4320u16, 2160, 1440, 1080, 720, 480, 360] {
                                option {
                                    value: "{height}",
                                    selected: options.height == Some(height),
                                    {quality_label(lang, height)}
                                }
                            }
                        }
                    }
                }
                if let Some(e) = error() {
                    p { role: "alert", {error_text(lang, e)} }
                }
            }
            if panel() == 2 {
                download_options::DownloadOptions { lang, close: move |_| panel.set(0) }
            }
            if playlist_open() {
                playlist_dialog::PlaylistDialog {
                    lang,
                    preview: playlist_data(),
                    loading: playlist_loading(),
                    more: playlist_more(),
                    error: playlist_error(),
                    selected: playlist_selected(),
                    added: added(),
                    adding: loading(),
                    failure: error().map(|e| error_text(lang, e)),
                    on_toggle: move |index| {
                        if loading() || added.read().contains(&index) { return; }
                        let mut set = playlist_selected.write();
                        if !set.remove(&index) { set.insert(index); }
                    },
                    on_select_all: move |select| {
                        let mut set = playlist_selected.write();
                        set.clear();
                        if select && let Some(preview) = playlist_data.peek().as_ref() {
                            let done = added.read();
                            set.extend(preview.entries.iter().map(|e| e.index).filter(|i| !done.contains(i)));
                        }
                    },
                    on_more: move |_| {
                        let Some(start) = playlist_data.peek().as_ref().and_then(|p| p.next_start) else { return };
                        if playlist_more() || loading() { return; }
                        let request = generation();
                        playlist_more.set(true);
                        let url = playlist_url();
                        let tools_root = tools();
                        let auth_settings = auth();
                        spawn(async move {
                            match playlist::preview(url, start, playlist::NEXT_PAGE, tools_root, auth_settings).await {
                                _ if request != generation() => return,
                                Ok(next) => {
                                    if let Some(current) = playlist_data.write().as_mut() {
                                        current.append_page(start, next);
                                    }
                                    playlist_error.set(None);
                                }
                                Err(error) => playlist_error.set(Some(error)),
                            }
                            playlist_more.set(false);
                        });
                    },
                    on_retry: move |_| { let mut open_list = open_list; open_list(playlist_url()); },
                    on_add: move |_| {
                        if loading() || playlist_more() || playlist_selected.peek().is_empty() { return; }
                        let Some(preview) = playlist_data.peek().clone() else { return };
                        loading.set(true);
                        let result = batch.write().submit(&preview, &mut playlist_selected.write(), enqueue_one);
                        loading.set(false);
                        if let Err(failure) = result {
                            error.set(Some(failure));
                            return;
                        }
                        dismiss();
                        link.set(String::new());
                        error.set(None);
                        panel.set(0);
                        filter.set(0);
                    },
                    on_close: move |_| dismiss(),
                    on_settings: move |_| {
                        dismiss();
                        panel.set(2);
                    },
                }
            }
            div { class: "status-tabs",
                for (i, (text, glyph)) in [
                    (lang.text("全部", "All"), "M2 8l10-5 10 5-10 5zM2 12l10 5 10-5M2 16l10 5 10-5"),
                    (lang.text("等待中", "Waiting"), "M12 6v6l4 2M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0"),
                    (lang.text("进行中", "Active"), "M12 3v12m-5-5 5 5 5-5M4 15v5h16v-5"),
                    (lang.text("已完成", "Done"), "M8 12l3 3 5-6M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0"),
                    (lang.text("失败", "Failed"), "M12 7v5m0 4v.1M22 12a10 10 0 1 1-20 0 10 10 0 1 1 20 0"),
                ].into_iter().enumerate() {
                    button { aria_pressed: filter()==i, onclick: move |_| {filter.set(i);checked.write().clear();panel.set(0);}, {icon(glyph)} "{text}  {counts[i]}" }
                }
                button { aria_pressed: selecting(), onclick: move |_| { selecting.toggle(); checked.write().clear(); panel.set(0); }, {icon("M2 7l2 2 4-4M2 16l2 2 4-4M12 7h10M12 16h10")} {lang.text("选择", "Select")} }
            }
            div { class: "job-list",
            if counts[filter()] == 0 {
                p { {lang.text("暂无下载任务。", "No downloads yet.")} }
            }
            for (index, task) in visible.iter().map(|&i| (i, &tasks_read[i])) {
                {
                    let task_id = task.id;
                    let pause_job = task.job.clone();
                    rsx! {
                        task_card::TaskCard {
                            key: "{task_id}",
                            lang,
                            state: snapshot[index],
                            task: task.clone(),
                            selecting: selecting(),
                            checked: selected.contains(&task_id),
                            on_check: move |yes: bool| { if yes { checked.write().insert(task_id); } else { checked.write().remove(&task_id); } },
                            on_resolution: move |value: String| {
                                if let Some(item) = tasks.write().iter_mut().find(|item| item.id == task_id) {
                                    item.set_resolution(&value);
                                }
                            },
                            on_retry_preview: move |_| {
                                download_tasks::spawn_preview(tasks, task_id, tools(), auth(), preview_slots());
                            },
                            on_auth: move |_| panel.set(2),
                            on_pause: move |_| { let paused_now = pause_job.state() == State::Paused; pause_job.pause(!paused_now); },
                            on_remove: move |_| {
                                checked.write().remove(&task_id);
                                remove_tasks(tasks, |item| item.id == task_id);
                            },
                        }
                    }
                }
            }
            }
            footer {
                if selecting() {
                    button { disabled: visible.is_empty(), aria_pressed: all_selected, onclick: move |_| {
                        checked.write().clear();
                        if !all_selected { checked.write().extend(visible_ids.iter().copied()); }
                    }, {if all_selected { lang.text("取消全选", "Deselect all") } else { lang.text("全选", "Select all") }} }
                    button { disabled: selected_count == 0, onclick: move |_| {
                        let ids = checked.peek();
                        remove_tasks(tasks, |item| ids.contains(&item.id) && (tab == 0 || group(item.job.state()) == tab));
                        drop(ids);
                        checked.write().clear(); selecting.set(false);
                    }, {lang.text("移除", "Remove")} " ({selected_count})" }
                } else {
                    button { title: folder(), onclick: move |_| {
                        let path = folder();
                        spawn(async move { download_ui::open_folder(path, lang).await; });
                    }, {icon("M2 19V5h7l3 3h8v4M2 19l4-7h16l-4 7z")} {lang.text("下载目录", "Folder")} }
                    button { aria_pressed: panel()==2, onclick: move |_| panel.set(if panel()==2 {0} else {2}), {icon("M3 7h4m5 0h9M3 17h10m5 0h3M7 7a2.5 2.5 0 1 0 5 0 2.5 2.5 0 1 0-5 0M13 17a2.5 2.5 0 1 0 5 0 2.5 2.5 0 1 0-5 0")} {lang.text("下载设置", "Options")} }
                }
                button { class: "primary", disabled: counts[1]+counts[2]==0, onclick: move |_| {queue.peek().pause(!stopped);paused.set(!stopped);},
                    if stopped { {icon("M5 3l15 9-15 9z")} {lang.text("开始下载", "Start")} } else { {lang.text("暂停调度", "Pause queue")} }
                }
            }
        }
    }
}
