use leptos::{prelude::*, task::spawn_local};
use serde_json::{Value, json};
use wasm_bindgen::prelude::*;

// 通过 Tauri 2 调用原生端，拒绝时交回界面处理，不把 JS 异常抛出 WASM。
#[wasm_bindgen(
    inline_js = "export async function dependency(tool,action,notify){const {Channel,invoke}=window.__TAURI__.core;const progress=new Channel();progress.onmessage=notify;try{return await invoke('dependency_action',{tool,action,progress})}finally{progress.onmessage=()=>{}}} export async function invoke(cmd,args){return window.__TAURI__.core.invoke(cmd,args)} export async function control(action){const w=window.__TAURI__.window.getCurrentWindow(); await w[action]();}"
)]
extern "C" {
    #[wasm_bindgen(catch)]
    async fn invoke(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    async fn control(action: &str) -> Result<(), JsValue>;
    #[wasm_bindgen(catch)]
    pub async fn dependency(
        tool: JsValue,
        action: JsValue,
        notify: &js_sys::Function,
    ) -> Result<JsValue, JsValue>;
}
// 清理可早于异步订阅完成，避免切页后调用已经释放的 WASM 回调。
#[wasm_bindgen(inline_js = r#"
export function watchEvent(event, cb) {
    let alive = true;
    const notify = () => { if (alive) cb(true); };
    const pending = window.__TAURI__.event.listen(event, notify);
    pending.then(notify, () => { if (alive) cb(false); });
    return () => { alive = false; pending.then(stop => stop(), () => {}); };
}
"#)]
extern "C" {
    #[wasm_bindgen(js_name = watchEvent)]
    fn watch_event(event: &str, cb: &js_sys::Function) -> js_sys::Function;
}
pub fn watch_tauri_event(event: &str, notify: impl Fn(bool) + 'static) {
    let cb = Closure::<dyn Fn(bool)>::new(notify);
    let stop = watch_event(event, cb.as_ref().unchecked_ref());
    let cleanup = send_wrapper::SendWrapper::new((stop, cb));
    on_cleanup(move || {
        let (stop, _cb) = cleanup.take();
        let _ = stop.call0(&JsValue::NULL);
    });
}
pub async fn call(cmd: &str, args: Value) -> Result<Value, JsValue> {
    use serde::Serialize;
    let args = args.serialize(&serde_wasm_bindgen::Serializer::json_compatible())?;
    Ok(serde_wasm_bindgen::from_value(invoke(cmd, args).await?)?)
}
// 首屏已挂载后同步背景；隐藏的 WebView 不保证执行动画帧回调。
#[wasm_bindgen(inline_js = r#"
export async function revealWorkspace() {
    const workspace = document.querySelector('.workspace');
    if (!workspace) return;
    const bg = getComputedStyle(workspace).backgroundColor;
    document.documentElement.style.backgroundColor = bg;
    const canvas = document.createElement('canvas');
    canvas.width = canvas.height = 1;
    const ctx = canvas.getContext('2d');
    let background = null;
    if (ctx) {
        ctx.fillStyle = bg;
        ctx.fillRect(0, 0, 1, 1);
        background = Array.from(ctx.getImageData(0, 0, 1, 1).data.slice(0, 3));
    }
    await window.__TAURI__.core.invoke('frontend_ready', { background });
}
"#)]
extern "C" {
    #[wasm_bindgen(catch, js_name = revealWorkspace)]
    async fn reveal_workspace() -> Result<(), JsValue>;
}

pub fn notify_frontend_ready() {
    spawn_local(async {
        if reveal_workspace().await.is_err() {
            leptos::logging::error!("无法通知桌面端显示首屏");
        }
    });
}

pub fn desktop() -> bool {
    js_sys::Reflect::has(&window(), &"__TAURI__".into()).unwrap_or(false)
}
pub fn window_action(action: &'static str) {
    spawn_local(async move {
        if control(action).await.is_err() {
            leptos::logging::error!("窗口操作失败")
        }
    })
}
#[derive(Clone, Copy)]
pub struct Prefs {
    pub info: RwSignal<Value>,
    pub busy: RwSignal<bool>,
    pub error: RwSignal<bool>,
    pub tray_active: RwSignal<bool>,
    pub proxy: RwSignal<Value>,
    pub status: RwSignal<Option<Result<u64, ()>>>,
}
impl Prefs {
    pub fn new() -> Self {
        let p = Self {
            info: RwSignal::new(Value::Null),
            busy: RwSignal::new(false),
            error: RwSignal::new(false),
            tray_active: RwSignal::new(false),
            proxy: RwSignal::new(Value::Null),
            status: RwSignal::new(None),
        };
        if desktop() {
            watch_tauri_event("tray-changed", move |_| {
                spawn_local(async move {
                    if let Ok(active) = call("tray_active", json!({})).await
                        && !p.tray_active.is_disposed()
                    {
                        p.tray_active.set(active == true);
                    }
                })
            });
            spawn_local(async move {
                match call("load_settings", json!({})).await {
                    Ok(info) => {
                        p.proxy.set(info["settings"]["proxy"].clone());
                        p.info.set(info)
                    }
                    Err(_) => p.error.set(true),
                }
            })
        } else {
            // Trunk 独立预览仅在内存中演示外观，绝不模拟原生服务。
            let defaults = json!({"theme":"system","language":"zh","proxy":"auto"});
            p.proxy.set(json!("auto"));
            p.info.set(
                json!({"settings":defaults,"defaults":defaults,"protected":false,"platform":"Web"}),
            );
        }
        p
    }
    pub fn text(self, zh: &'static str, en: &'static str) -> &'static str {
        let lang = self.info.with(|v| {
            serde_json::from_value(v["settings"]["language"].clone()).unwrap_or_default()
        });
        crate::locales::text(lang, zh, en)
    }
    pub fn value(self, key: &str) -> Value {
        self.info.with(|v| v["settings"][key].clone())
    }
    pub fn disabled(self) -> bool {
        self.busy.get() || self.info.with(|v| v["protected"] != false)
    }
    pub fn dirty(self) -> bool {
        self.proxy.get() != self.value("proxy")
    }
    pub fn change(self, key: &str, val: Value) {
        let mut next = self.info.with_untracked(|v| v["settings"].clone());
        next[key] = val;
        self.save(next, key == "proxy")
    }
    pub fn save(self, next: Value, reset_proxy: bool) {
        if self.disabled() {
            return;
        }
        if !desktop() {
            self.info.update(|v| v["settings"] = next);
            return;
        }
        self.busy.set(true);
        self.error.set(false);
        spawn_local(async move {
            match call("save_settings", json!({"settings":next})).await {
                Ok(saved) => {
                    if reset_proxy {
                        self.proxy.set(saved["proxy"].clone());
                        self.status.set(None)
                    }
                    self.info.update(|v| v["settings"] = saved)
                }
                Err(_) => {
                    self.error.set(true);
                    self.info.update(|_| {});
                }
            }
            self.busy.set(false)
        })
    }
}
