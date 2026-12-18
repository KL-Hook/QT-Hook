//! B 站/播放列表选集弹窗与错误文案。
use super::icon;
use dioxus::prelude::*;
use qt_hook_core::Language;
use qt_hook_download::playlist::{PlaylistError, PlaylistPreview};
use std::collections::BTreeSet;

pub(super) fn initial_selection(preview: &PlaylistPreview, url: &str) -> BTreeSet<usize> {
    // 从 YouTube 视频页进入时，附带的推荐列表只预选第一项。
    if qt_hook_download::playlist::is_youtube_video_list(url) {
        return preview
            .entries
            .first()
            .map(|e| e.index)
            .into_iter()
            .collect();
    }
    if let Some(focus) = preview.focus_id.as_deref()
        && let Some(entry) = preview.entries.iter().find(|entry| entry.id == focus)
    {
        return [entry.index].into_iter().collect();
    }
    let season = url.contains("/bangumi/play/ss");
    if season && preview.focus_id.is_none() {
        return BTreeSet::new();
    }
    preview.entries.iter().map(|entry| entry.index).collect()
}

pub(super) fn playlist_error_text(lang: Language, error: PlaylistError) -> &'static str {
    match error.code {
        "playlist_empty_anonymous" => lang.text(
            "该列表需要登录 Cookie 才能读取，请先在下载设置中配置 B 站 Cookie。",
            "This list needs a signed-in cookie. Configure Bilibili cookies in download options.",
        ),
        "playlist_empty" => lang.text(
            "列表为空或没有可下载的内容。",
            "The list is empty or has no downloadable items.",
        ),
        _ => lang.text(
            "无法读取该列表，请检查网络后重试。",
            "Cannot load this list. Check the network and retry.",
        ),
    }
}

pub(super) fn duration_text(seconds: Option<f64>) -> String {
    let Some(seconds) = seconds.filter(|seconds| *seconds > 0.0) else {
        return String::new();
    };
    let total = seconds.round() as u64;
    if total >= 3600 {
        format!("{}:{:02}:{:02}", total / 3600, total / 60 % 60, total % 60)
    } else {
        format!("{}:{:02}", total / 60, total % 60)
    }
}

#[component]
#[allow(clippy::too_many_arguments)]
pub(super) fn PlaylistDialog(
    lang: Language,
    preview: Option<PlaylistPreview>,
    loading: bool,
    more: bool,
    error: Option<PlaylistError>,
    selected: BTreeSet<usize>,
    added: BTreeSet<usize>,
    adding: bool,
    failure: Option<&'static str>,
    on_toggle: EventHandler<usize>,
    on_select_all: EventHandler<bool>,
    on_more: EventHandler<()>,
    on_retry: EventHandler<()>,
    on_add: EventHandler<()>,
    on_close: EventHandler<()>,
    on_settings: EventHandler<()>,
) -> Element {
    let title = lang.text("选择要下载的视频", "Select videos");
    let all_selected = preview.as_ref().is_some_and(|preview| {
        !preview.entries.is_empty()
            && preview
                .entries
                .iter()
                .all(|entry| added.contains(&entry.index) || selected.contains(&entry.index))
    });
    let id = ui::modal_id();
    rsx! {
        dialog { id: "{id}", class: "playlist-dialog", aria_label: title,
            onmounted: move |_| {
                ui::show_modal(&id);
                // 列表可能异步加载，只在当前弹窗内等待目标项。
                document::eval(&format!(r#"
                    const root = document.getElementById('{id}');
                    if (!root) return;
                    const scroll = () => {{
                        const entry = root.querySelector('.entry.focused');
                        entry?.scrollIntoView({{ block: 'center' }});
                        return entry;
                    }};
                    if (scroll()) return;
                    const observer = new MutationObserver(() => {{
                        if (scroll()) observer.disconnect();
                    }});
                    observer.observe(root, {{ childList: true, subtree: true }});
                    setTimeout(() => observer.disconnect(), 15000);
                "#));
            },
            oncancel: move |_| on_close.call(()),
            div { class: "playlist-head",
                div { class: "playlist-title",
                    if let Some(preview) = preview.as_ref() {
                        small { "{preview.total}" {lang.text(" 项", " items")} }
                    }
                }
                button { r#type: "button", class: "icon-button", aria_label: lang.text("关闭", "Close"), onclick: move |_| on_close.call(()), {icon("M6 6l12 12M6 18 18 6")} }
            }
            div { class: "playlist-body",
                if loading {
                    p { class: "playlist-state", {lang.text("正在解析列表…", "Loading list…")} }
                } else if let Some(error) = error.filter(|_| preview.is_none()) {
                    div { class: "playlist-state",
                        p { role: "alert", {playlist_error_text(lang, error)} }
                        div { class: "actions",
                            button { r#type: "button", onclick: move |_| on_settings.call(()), {lang.text("下载设置", "Download options")} }
                            button { r#type: "button", onclick: move |_| on_retry.call(()), {lang.text("重试", "Retry")} }
                        }
                    }
                } else if let Some(preview) = preview.as_ref() {
                    for warning in &preview.warnings {
                        p { class: "playlist-warning", "{warning}" }
                    }
                    div { class: "playlist-entries",
                        for entry in &preview.entries {
                            {
                                let index = entry.index;
                                let id = entry.id.clone();
                                let focused = preview.focus_id.as_deref() == Some(id.as_str());
                                let duration = duration_text(entry.duration);
                                rsx! {
                                    label { class: if focused { "entry focused" } else { "entry" },
                                        input { r#type: "checkbox", disabled: adding || added.contains(&index), checked: selected.contains(&index), onchange: move |_| on_toggle.call(index) }
                                        span { class: "entry-index", "{entry.index}" }
                                        span { class: "entry-title", "{entry.title}" }
                                        if focused { span { class: "entry-focus", {lang.text("当前", "Current")} } }
                                        if !duration.is_empty() { span { class: "entry-duration", "{duration}" } }
                                    }
                                }
                            }
                        }
                    }
                    if preview.next_start.is_some() {
                        div { class: "playlist-more",
                            button { r#type: "button", disabled: more, onclick: move |_| on_more.call(()),
                                if more { {lang.text("加载中…", "Loading…")} } else if error.is_some() { {lang.text("加载失败，重试", "Load failed, retry")} } else { {lang.text("加载更多", "Load more")} }
                            }
                        }
                    }
                }
            }
            if let Some(message) = failure { p { role: "alert", "{message}" } }
            div { class: "playlist-foot",
                div { class: "playlist-tools",
                    button { r#type: "button", disabled: loading || preview.is_none(), onclick: move |_| on_select_all.call(!all_selected),
                        if all_selected { {lang.text("全不选", "Select none")} } else { {lang.text("全选", "Select all")} }
                    }
                }
                div { class: "actions",
                    button { r#type: "button", onclick: move |_| on_close.call(()), {lang.text("取消", "Cancel")} }
                    button { class: "primary", r#type: "button", disabled: adding || more || selected.is_empty(), onclick: move |_| on_add.call(()),
                        {lang.text("添加", "Add")} " ({selected.len()})"
                    }
                }
            }
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq)]
pub(super) struct Request(u64);
impl Request {
    pub(super) fn cancel(&mut self) {
        self.0 = self.0.wrapping_add(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dismiss_and_reopen_reject_late_pages() {
        let mut current = Request::default();
        let first = current;
        current.cancel();
        assert!(current != first);
        let page = current;
        current.cancel();
        assert!(current != first && current != page);
    }
    use qt_hook_download::playlist::PlaylistEntry;

    fn entry(index: usize, id: &str) -> PlaylistEntry {
        PlaylistEntry {
            index,
            id: id.into(),
            title: format!("item {index}"),
            url: format!("https://www.bilibili.com/video/{id}"),
            duration: Some(61.0),
        }
    }

    #[test]
    fn initial_selection_uses_focus_or_selects_all() {
        let entries = vec![entry(1, "BV1"), entry(2, "BV2")];
        let focused = PlaylistPreview {
            title: "list".into(),
            total: 2,
            truncated: false,
            next_start: None,
            focus_id: Some("BV2".into()),
            warnings: Vec::new(),
            entries: entries.clone(),
        };
        assert_eq!(
            initial_selection(&focused, "https://www.bilibili.com/video/BV1?p=2"),
            [2].into_iter().collect()
        );
        let unfocused = PlaylistPreview {
            focus_id: None,
            ..focused
        };
        assert!(
            initial_selection(&unfocused, "https://www.bilibili.com/bangumi/play/ss123").is_empty()
        );
        assert_eq!(
            initial_selection(&unfocused, "https://space.bilibili.com/1/lists"),
            [1, 2].into_iter().collect()
        );
    }

    #[test]
    fn youtube_video_only_preselects_first_entry() {
        let preview = PlaylistPreview {
            title: String::new(),
            total: 2,
            truncated: false,
            next_start: None,
            focus_id: None,
            warnings: vec![],
            entries: vec![entry(1, "HGmTVMZR0hE"), entry(2, "other")],
        };
        let url = "https://www.youtube.com/watch?v=HGmTVMZR0hE&list=RDHGmTVMZR0hE&start_radio=1";
        assert_eq!(initial_selection(&preview, url), BTreeSet::from([1]));
        let list = "https://www.youtube.com/playlist?list=PL123";
        assert_eq!(initial_selection(&preview, list), BTreeSet::from([1, 2]));
    }

    #[test]
    fn retry_skips_success_even_after_reselecting_all() {
        use super::super::download_ui::Batch;
        use qt_hook_download::Error;
        let mut part = entry(3, "BV1");
        part.url.push_str("?p=2");
        let preview = PlaylistPreview {
            title: String::new(),
            total: 3,
            truncated: false,
            next_start: None,
            focus_id: None,
            warnings: vec![],
            entries: vec![entry(1, "BV1"), entry(2, "BV2"), part],
        };
        let mut batch = Batch::default();
        let mut selected = initial_selection(&preview, "");
        let mut calls = Vec::new();
        let result = batch.submit(&preview, &mut selected, |item| {
            calls.push(item.title);
            (calls.len() == 2).then_some(Error::Queue)
        });
        assert_eq!(result, Err(Error::Queue));
        assert_eq!(selected, BTreeSet::from([2, 3]));
        assert_eq!(batch.added_indices(&preview), BTreeSet::from([1]));
        selected.insert(1);
        assert!(
            batch
                .submit(&preview, &mut selected, |item| {
                    calls.push(item.title);
                    None
                })
                .is_ok()
        );
        assert_eq!(calls, ["item 1", "item 2", "item 2", "item 3"]);
        assert!(selected.is_empty());
        selected.insert(1);
        assert!(
            Batch::default()
                .submit(&preview, &mut selected, |item| {
                    calls.push(item.title);
                    None
                })
                .is_ok()
        );
        assert_eq!(calls.len(), 5);
    }

    #[test]
    fn formats_durations() {
        assert_eq!(duration_text(Some(61.0)), "1:01");
        assert_eq!(duration_text(Some(3661.0)), "1:01:01");
        assert_eq!(duration_text(None), "");
        assert_eq!(duration_text(Some(0.0)), "");
    }
}
