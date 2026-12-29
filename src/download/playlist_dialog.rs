use super::*;

impl Downloads {
    pub(super) fn preview(self, start: usize) {
        let url = self.url.get_untracked().trim().to_owned();
        if url.is_empty() || self.busy.get_untracked() {
            return;
        }
        self.busy.set(true);
        self.error.set(String::new());
        spawn_local(async move {
            match call("download_playlist", json!({"url":url,"start":start})).await {
                Ok(mut result) if result["single"] == true => {
                    self.add(result["entries"].take()).await;
                }
                Ok(result) => {
                    let entries = list(&result["entries"]);
                    let focus = result["focus"].as_str();
                    let focus_row = focus.and_then(|id| entries.iter().position(|t| t["id"] == id));
                    let first_only =
                        result["first"] == true || result["season"] == true || focus.is_some();
                    if start == 1 {
                        self.selected.set(
                            entries
                                .iter()
                                .enumerate()
                                .filter(|(n, _)| {
                                    if let Some(focused) = focus_row {
                                        *n == focused
                                    } else {
                                        !first_only || *n == 0
                                    }
                                })
                                .filter_map(|(_, r)| index(r))
                                .collect(),
                        );
                        self.playlist.set(result);
                    } else {
                        self.playlist.update(|v| {
                            let mut entries = list(&v["entries"]).to_vec();
                            let mut indices: BTreeSet<_> =
                                entries.iter().filter_map(index).collect();
                            let mut spare = indices.last().copied().unwrap_or_default();
                            for mut item in list(&result["entries"]).iter().cloned() {
                                if entries.iter().any(|r| r["identity"] == item["identity"]) {
                                    continue;
                                }
                                let Some(mut id) = index(&item) else { continue };
                                while !indices.insert(id) {
                                    spare = spare.wrapping_add(1);
                                    id = spare;
                                }
                                item["index"] = json!(id);
                                entries.push(item);
                            }
                            v["entries"] = json!(entries);
                            v["next"] = result["next"].clone();
                        });
                    }
                }
                Err(e) => self
                    .error
                    .set(e.as_string().unwrap_or_else(|| "Link".into())),
            }
            self.busy.set(false);
        });
    }
    async fn add(self, items: Value) {
        let format = if self.audio.get() {
            self.audio_format.get()
        } else {
            self.video_format.get()
        };
        if self
            .execute(
                json!({"action":"add","items":items,"format":format,"height":self.height.get()}),
            )
            .await
        {
            self.playlist.set(Value::Null);
            self.url.set(String::new());
            self.selected.set(Default::default());
        }
    }
}
fn index(v: &Value) -> Option<usize> {
    v["index"].as_u64().map(|n| n as usize)
}
#[component]
pub(super) fn Playlist() -> impl IntoView {
    let d = expect_context::<Downloads>();
    let p = expect_context::<Prefs>();
    let modal = NodeRef::<leptos::html::Dialog>::new();
    Effect::new(move |_| {
        let open = !d.playlist.with(Value::is_null);
        if let Some(el) = modal.get() {
            if open && !el.open() {
                if el.show_modal().is_ok() {
                    request_animation_frame(move || {
                        if !el.open() {
                            return;
                        }
                        if let Ok(Some(body)) = el.query_selector(".playlist-body") {
                            let offset = body
                                .query_selector(".entry:has(input:checked)")
                                .ok()
                                .flatten()
                                .map_or(0, |row| {
                                    use wasm_bindgen::JsCast;
                                    let row = row.unchecked_into::<leptos::web_sys::HtmlElement>();
                                    row.offset_top()
                                        - (body.client_height() - row.offset_height()) / 2
                                });
                            body.set_scroll_top(offset);
                        }
                    });
                }
            } else if !open && el.open() {
                el.close();
            }
        }
    });
    let close = move |_| d.playlist.set(Value::Null);
    view! {<dialog class="playlist-dialog" node_ref=modal aria-labelledby="playlist-title" on:cancel=move|e:leptos::ev::Event|{e.prevent_default();if !d.busy.get(){d.playlist.set(Value::Null)}}>
    <header class="playlist-head"><strong id="playlist-title" class="playlist-title">{move||d.playlist.with(|v|string(&v["title"]))}</strong><button type="button" class="icon-button" title=move||p.text("关闭","Close") aria-label=move||p.text("关闭","Close") disabled=move||d.busy.get() on:click=close><svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" aria-hidden="true"><path d="M6 6l12 12M6 18 18 6"/></svg></button></header>
    <div class="playlist-body"><div class="playlist-entries">{move||d.playlist.with(|v|list(&v["entries"]).iter().filter_map(|r|{let id=index(r)?;let title=string(&r["title"]);let tooltip=title.clone();Some(view!{<label class="entry"><input type="checkbox" disabled=move||d.busy.get() prop:checked=move||d.selected.with(|s|s.contains(&id)) on:change=move|_|d.selected.update(|s|{if !s.remove(&id){s.insert(id);}})/><span class="entry-index">{id}</span><span class="entry-title" title=tooltip>{title}</span></label>})}).collect_view())}</div>
    {move||d.playlist.with(|v|v["next"].as_u64()).map(|n|view!{<button disabled=move||d.busy.get() on:click=move|_|d.preview(n as usize)>{p.text("加载更多","Load more")}</button>})}
    {move||(!d.error.with(String::is_empty)).then(||view!{<p role="alert">{p.text("操作失败，请重试","Operation failed. Retry.")}</p>})}
    <section class="playlist-selection" aria-label=move||p.text("选中条目","Selected entries")>
    <span role="status">{move||{let n=d.selected.with(BTreeSet::len);if p.text("已勾选","Selected:")=="已勾选"{format!("已勾选 {n} 项")}else{format!("Selected: {n}")}}}</span>
    {move||{let selected=d.selected.get();(!selected.is_empty()).then(||view!{<ul>{d.playlist.with(|v|list(&v["entries"]).iter().filter(|r|index(r).is_some_and(|id|selected.contains(&id))).map(|r|view!{<li>{string(&r["title"])}</li>}).collect_view())}</ul>})}}
    </section>
    </div>
    <div class="playlist-foot"><div class="playlist-tools"><button disabled=move||d.busy.get() on:click=move|_|d.selected.set(d.playlist.with(|v|list(&v["entries"]).iter().filter_map(index).collect()))>{move||p.text("全选","Select all")}</button><button disabled=move||d.busy.get() on:click=move|_|d.selected.set(Default::default())>{move||p.text("取消选择","Deselect")}</button></div><button class="primary" disabled=move||d.busy.get()||d.selected.with(BTreeSet::is_empty) on:click=move|_|{d.busy.set(true);let items=d.playlist.with(|v|list(&v["entries"]).iter().filter(|r|index(r).is_some_and(|i|d.selected.with(|s|s.contains(&i)))).cloned().collect::<Vec<_>>());spawn_local(async move{d.add(json!(items)).await;d.busy.set(false)})}>{move||format!("{} ({})",p.text("添加所选","Add selected"),d.selected.with(BTreeSet::len))}</button></div>
    </dialog>}
}
