use super::Preferences;
use dioxus::prelude::*;
use qt_hook_core::{Settings, proxy::Proxy};
use ui::{Row, Toggle};

#[component]
pub(super) fn Autostart() -> Element {
    let lang = (use_context::<Preferences>().current)().language;
    let label = lang.text("开机启动", "Launch at login");
    let mut enabled = use_signal(|| None);
    let mut busy = use_signal(|| true);
    let mut failed = use_signal(|| false);
    use_future(move || async move {
        enabled.set(
            tokio::task::spawn_blocking(crate::autostart::enabled)
                .await
                .ok()
                .and_then(Result::ok),
        );
        busy.set(false);
    });
    let hint = if !busy() && enabled().is_none() {
        lang.text("系统自启动不可用。", "Login startup is unavailable.")
    } else if failed() {
        lang.text(
            "未能更改自启动，请检查系统权限。",
            "Startup change failed. Check permissions.",
        )
    } else {
        ""
    };
    rsx! {
        Row { title: label, hint,
            if !busy() || enabled().is_some() {
                Toggle { label, checked: enabled().unwrap_or(false), disabled: busy() || enabled().is_none(),
                    change: move |value| {
                        if *busy.peek() {
                            return;
                        }
                        busy.set(true);
                        failed.set(false);
                        enabled.set(Some(value));
                        spawn(async move {
                            let result = tokio::task::spawn_blocking(move || {
                                let saved = crate::autostart::set(value).is_ok();
                                (saved, crate::autostart::enabled().ok())
                            }).await.unwrap_or_default();
                            enabled.set(result.1);
                            failed.set(!result.0 || result.1 != Some(value));
                            busy.set(false);
                        });
                    }
                }
            }
        }
    }
}

#[component]
pub(super) fn DesktopOptions() -> Element {
    let Preferences {
        current,
        saving,
        save,
        ..
    } = use_context();
    let settings = current();
    let lang = settings.language;
    let acceleration = lang.text("硬件加速", "Hardware acceleration");
    let restart = lang.text("重启应用后生效", "Takes effect after restarting the app");
    let changed = settings.hardware_acceleration
        != use_context::<crate::runtime::Runtime>()
            .settings
            .hardware_acceleration;
    rsx! {
        if crate::ACCELERATION_SUPPORTED {
            section {
                Row { title: acceleration, badge: if changed { restart } else { "" },
                    Toggle { label: acceleration, checked: settings.hardware_acceleration, disabled: saving(),
                        change: move |value| save.call(Settings { hardware_acceleration: value, ..settings }) }
                }
            }
        }
        section { Network {} }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Auto,
    Direct,
    Manual,
}
impl From<Proxy> for Mode {
    fn from(proxy: Proxy) -> Self {
        match proxy {
            Proxy::Auto => Self::Auto,
            Proxy::Direct => Self::Direct,
            _ => Self::Manual,
        }
    }
}

#[component]
fn Network() -> Element {
    let Preferences {
        current,
        saving,
        save,
        ..
    } = use_context();
    let settings = current();
    let lang = settings.language;
    let label = lang.text("代理模式", "Proxy mode");
    let mut mode = use_signal(|| Mode::from(settings.proxy));
    let mut address = use_signal(|| settings.proxy.address().unwrap_or_default().to_owned());
    let mut testing = use_signal(|| false);
    let mut result = use_signal(|| None::<Result<u128, ()>>);
    let saved = use_memo(move || current().proxy);
    use_effect(move || {
        let proxy = saved();
        mode.set(proxy.into());
        address.set(proxy.address().unwrap_or_default().to_owned());
        result.set(None);
    });
    let draft = match mode() {
        Mode::Auto => Some(Proxy::Auto),
        Mode::Direct => Some(Proxy::Direct),
        Mode::Manual => Proxy::manual(address.read().trim()).ok(),
    };
    let unchanged = draft == Some(settings.proxy);
    let busy = saving() || testing();
    rsx! {
        div { class: "row proxy-row",
            span { {label} }
            div { class: "proxy-actions",
                button { disabled: busy || draft.is_none(),
                    onclick: move |_| {
                        let Some(proxy) = draft else { return };
                        testing.set(true);
                        result.set(None);
                        spawn(async move {
                            let start = std::time::Instant::now();
                            let success = qt_hook_download::test_proxy(proxy).await.is_ok();
                            if saved() == settings.proxy {
                                result.set(Some(if success { Ok(start.elapsed().as_millis()) } else { Err(()) }));
                            }
                            testing.set(false);
                        });
                    },
                    if testing() { {lang.text("正在测试连接…", "Testing…")} } else { {lang.text("测试连接", "Test connection")} }
                }
                span { class: "proxy-select",
                    select { aria_label: label, disabled: busy,
                        onchange: move |event| {
                            mode.set(match event.value().as_str() {
                                "auto" => Mode::Auto,
                                "direct" => Mode::Direct,
                                _ => Mode::Manual,
                            });
                            result.set(None);
                        },
                        option { value: "auto", selected: mode() == Mode::Auto, {lang.text("自动", "Auto")} }
                        option { value: "direct", selected: mode() == Mode::Direct, {lang.text("关闭", "Off")} }
                        option { value: "manual", selected: mode() == Mode::Manual, {lang.text("手动", "Manual")} }
                    }
                }
                button { class: if !unchanged && draft.is_some() { "primary" } else { "" }, disabled: busy || unchanged || draft.is_none(),
                    onclick: move |_| if let Some(proxy) = draft { save.call(Settings { proxy, ..settings }); },
                    {lang.text("保存", "Save")}
                }
            }
        }
        if mode() == Mode::Manual {
            div { class: "proxy-manual",
                input { aria_label: lang.text("代理地址", "Proxy address"), placeholder: "http://127.0.0.1:7890", autocomplete: "off",
                    value: address, disabled: busy, oninput: move |e| { address.set(e.value()); result.set(None); } }
                if draft.is_none() {
                    small { role: "alert", {lang.text("请输入有效的代理地址，不含用户名或密码。", "Enter a valid proxy URL without credentials.")} }
                }
            }
        }
        if let Some(status) = result() {
            div { class: "proxy-status", role: "status",
                if let Ok(ms) = status { {lang.text("连接成功", "Connected")} " · {ms} ms" }
                else { {lang.text("连接失败，请检查网络和代理设置。", "Connection failed. Check the network and proxy settings.")} }
            }
        }
    }
}
