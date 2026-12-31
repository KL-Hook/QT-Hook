# Windows 浏览器 Cookie 读取修复计划

## Context

Windows 版 QT-Hook 当前的浏览器 Cookie 链路依赖 yt-dlp 的 `--cookies-from-browser`：在 [jar.rs](file:///home/hook/code-hook/QT-Hook/packages/download/src/auth/jar.rs) 中先导出浏览器 Cookie 到临时 Netscape 文件，再复用缓存；B 站下载和预览都经过 [cookies.rs](file:///home/hook/code-hook/QT-Hook/packages/download/src/auth/cookies.rs)。Windows 新版 Edge/Chrome 可能使用 App-Bound Encryption，yt-dlp 无法直接解密时，单纯关闭浏览器不能修复；当前代码只能分类为 `Decrypt`/`Failed`，没有给用户一个可执行的 Windows 导入路径。

本次目标不是绕过浏览器保护，而是让 Windows Cookie 失败可诊断、可恢复：保留浏览器读取作为首选；失败时明确提示使用 Netscape 文件或支持的明文 JSON 粘贴；确保粘贴内容能真正落盘并被 B 站预览/下载使用；不记录或输出 Cookie 内容。

## 推荐方案

1. 在 [jar.rs](file:///home/hook/code-hook/QT-Hook/packages/download/src/auth/jar.rs) 保留现有浏览器导出、缓存、过期和错误分类逻辑，并完善 Windows 失败信息，区分 `Decrypt`、`Locked`、`MissingProfile` 与 `Failed`。不要把 Windows 解密失败伪装成网络或目录权限问题。
2. 在 [cookies.rs](file:///home/hook/code-hook/QT-Hook/packages/download/src/auth/cookies.rs) 复用现有 `validate_pasted_cookie`、Netscape 校验和 Cookie-Editor 明文 JSON 转换，确认文件模式对临时副本使用稳定的 Windows 路径和生命周期；确保 B 站浏览器模式失败时不会回退到一个必然再次失败的 `--cookies-from-browser` 调用而覆盖真实错误。
3. 在 [download_auth.rs](file:///home/hook/code-hook/QT-Hook/src/download/download_auth.rs) 增加 Windows 可操作的说明：Edge/Chrome 解密失败时改用 Cookie-Editor 的 Netscape 导出或明文 JSON 数组，并提示关闭浏览器只对数据库锁定有效，对 App-Bound Encryption 无效。真实 Cookie 只保存在本机设置/临时文件中，不显示到日志。
4. 在 [task_card.rs](file:///home/hook/code-hook/QT-Hook/src/download/task_card.rs) 和日志诊断中把浏览器读取失败提示映射到具体建议；`Decrypt` 提示“浏览器加密 Cookie 无法读取，请使用 Netscape/明文 JSON 导入”，`Locked` 提示“完全退出浏览器后重试”，其它错误保留通用失败提示。不要把 `NotLoggedIn` 当成解密失败。
5. 补充跨平台单元测试：浏览器错误分类、Windows 失败时不覆盖有效旧缓存、Netscape/JSON 导入和无效输入拒绝、Cookie 文件模式向 yt-dlp 注入 `--cookies`。测试使用模拟路径和模拟 Cookie，不读取真实浏览器数据库。

## 关键文件

- [packages/download/src/auth/browser.rs](file:///home/hook/code-hook/QT-Hook/packages/download/src/auth/browser.rs)：浏览器安装位置、Profile 和 Cookie 数据库发现。
- [packages/download/src/auth/jar.rs](file:///home/hook/code-hook/QT-Hook/packages/download/src/auth/jar.rs)：yt-dlp 导出、缓存、Windows 错误分类和 B 站登录状态。
- [packages/download/src/auth/cookies.rs](file:///home/hook/code-hook/QT-Hook/packages/download/src/auth/cookies.rs)：Cookie 文件校验、JSON/Netscape 转换、参数注入。
- [src/download/download_auth.rs](file:///home/hook/code-hook/QT-Hook/src/download/download_auth.rs)：下载设置中的 Cookie 交互和说明。
- [src/download/task_card.rs](file:///home/hook/code-hook/QT-Hook/src/download/task_card.rs)：任务卡片错误提示和重试入口。
- [src-tauri/src/downloads/download_tasks.rs](file:///home/hook/code-hook/QT-Hook/src-tauri/src/downloads/download_tasks.rs)：预览诊断事件、Cookie 错误传递和强制重探测。

## 验证

1. `cargo fmt --all -- --check`。
2. `cargo test --locked -p qt-hook-download`，覆盖 Cookie、浏览器错误分类和视频预览测试。
3. `cargo test --locked -p qt-hook --lib downloads::`，验证预览诊断、认证变更刷新和任务重试。
4. `cargo check --locked --target wasm32-unknown-unknown`。
5. Windows 实机：Edge 开启、Edge 完全退出、浏览器加密读取失败、Netscape 导入、明文 JSON 导入、无效输入、Cookie 文件无权限、B 站预览和实际下载分别验证；记录预览最高画质与成品分辨率，不上传 Cookie。
6. Windows CI 使用仓库的 `release.yml` 打包 `.exe`/`.msi`，确认安装版和开发版行为一致。

## 限制

如果 Windows Edge/Chrome 的 App-Bound Encryption 仍由当前 yt-dlp 版本拒绝解密，应用本身不能安全地绕过该保护；验收标准应是：错误被准确识别、提示用户使用本地导出的 Netscape/明文 JSON、导入后 B 站预览和下载正常，而不是强行解密浏览器数据库。
