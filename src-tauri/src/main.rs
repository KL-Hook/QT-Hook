// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    #[cfg(target_os = "linux")]
    {
        // 在 GTK 和 WebKit 初始化前，仅关闭本进程及其子进程的无障碍桥接。
        let _ = gio::glib::setenv("NO_AT_BRIDGE", "1", true);
        let _ = gio::glib::setenv("WEBKIT_A11Y_BUS_ADDRESS", "", true);
    }
    qt_hook_lib::run()
}
