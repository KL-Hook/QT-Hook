use dioxus::prelude::*;

#[component]
pub fn Row(
    title: &'static str,
    #[props(default)] hint: &'static str,
    #[props(default)] badge: &'static str,
    children: Element,
) -> Element {
    rsx! {
        div { class: "row",
            div { "{title}" if !hint.is_empty() { small { "{hint}" } } }
            div { class: "value",
                if !badge.is_empty() { span { class: "row-badge", "{badge}" } }
                {children}
            }
        }
    }
}

#[component]
pub fn Toggle(
    label: &'static str,
    checked: bool,
    disabled: bool,
    change: EventHandler<bool>,
) -> Element {
    rsx! {
        button { r#type: "button", class: "toggle", role: "switch", aria_label: label, aria_checked: checked, disabled,
            onclick: move |_| change.call(!checked) }
    }
}

#[component]
pub fn Toast(
    text: &'static str,
    dismiss_label: &'static str,
    dismiss: EventHandler<()>,
) -> Element {
    rsx! {
        div { class: "toast", role: "status", "{text}"
            button { aria_label: dismiss_label, onclick: move |_| dismiss.call(()), "×" }
        }
    }
}

// 每个弹窗组件只打开自己的实例。
pub fn modal_id() -> String {
    format!("modal-{}", dioxus::core::current_scope_id().0)
}

pub fn show_modal(id: &str) {
    document::eval(&format!(
        "const dialog = document.getElementById({id:?}); if (dialog && !dialog.open) dialog.showModal();"
    ));
}

#[component]
pub fn Confirm(
    title: &'static str,
    detail: &'static str,
    action: &'static str,
    cancel: &'static str,
    decide: EventHandler<bool>,
) -> Element {
    let id = modal_id();
    let detail_id = format!("{id}-detail");
    rsx! {
        dialog { id: "{id}", aria_label: title, aria_describedby: "{detail_id}",
            onmounted: move |_| show_modal(&id),
            oncancel: move |_| decide.call(false),
            strong { "{title}" }
            p { id: "{detail_id}", "{detail}" }
            div { class: "actions",
                button { onclick: move |_| decide.call(false), "{cancel}" }
                button { class: "primary", onclick: move |_| decide.call(true), "{action}" }
            }
        }
    }
}
