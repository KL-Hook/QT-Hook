<p align="center">
  <img src="docs/images/Logo.png" width="124" alt="QT-Hook 标志">
</p>

<h1 align="center">QT-Hook</h1>

<p align="center">下载视频、提取音频，实时查看系统资源和应用使用时长。</p>
<p align="center">
  <a href="https://github.com/KL-Hook/QT-Hook/releases">查看发行版</a> ·
  <a href="#快速上手">快速上手</a> ·
  <a href="#从源码运行">从源码运行</a> ·
  <a href="https://github.com/KL-Hook/QT-Hook/issues">反馈问题</a>
</p>

![下载页面：选择画质和输出格式，查看下载任务](docs/images/download.png)

## 安装

在 [GitHub Releases](https://github.com/KL-Hook/QT-Hook/releases) 打开已公开的版本，从 **Assets** 选择与你的系统和处理器匹配的安装包。下表是 `v0.1.3` 工作流计划生成的产物，不代表已经公开；下载时以所选版本的实际附件为准。

| 平台 | 安装包 | 如何选择 |
| --- | --- | --- |
| Windows x64 | `.exe`、`.msi` | 一般选 EXE；系统需安装 WebView2 Runtime |
| macOS ARM64 | `.dmg` | 适用于 Apple 芯片的 Mac，不适用于 Intel Mac |
| Linux x64 | `.deb`、`.rpm`、`.AppImage` | Ubuntu / Debian 选 DEB，Fedora 选 RPM；AppImage 需允许执行 |

此工作流不生成 Windows ARM64、Linux ARM64、Intel Mac 安装包或 Windows 免安装 ZIP。如果没有匹配的附件，请参考[从源码运行](#从源码运行)。GitHub 自动生成的 **Source code** 压缩包不是安装包。Ubuntu / Debian 用户可在下载目录执行 `sudo apt install ./实际文件名.deb`，将文件名替换为下载的文件。

## 快速上手

1. 打开 **依赖** 页面，安装 yt-dlp 和 FFmpeg，或使用系统已有的工具。FFmpeg 工具包包含用于读取媒体信息的 FFprobe。
2. 在 **下载** 页面粘贴 B 站或 YouTube 链接，点击 **添加**。如果弹出选集列表，勾选要下载的条目。
3. 选择画质和输出格式。可保存 MP4、MKV 视频，也可切换到音频模式单独提取音频。
4. 在 **下载设置** 中确认保存目录，点击 **开始下载**。完成后，点击任务旁的文件夹图标查看成品。

可选画质取决于视频源和当前账号的访问权限。请仅下载你有权保存的内容。

## 下载设置与任务日志

- 在 **下载 → 下载设置** 中填写下载目录和限速（单位 MiB/s，`0` 表示不限），点击 **保存** 一次应用全部设置。
- Cookie 默认不使用。需要登录才能访问的内容，可选 **从浏览器读取** 或 **从文件读取**，并设置 Cookie 保存时间。请只使用你自己的 Cookie，不要分享 Cookie 文件。
- 点击 **任务日志** 并选择任务，可查看传输、合并音视频和错误等阶段；日志窗口不会显示工具的原始输出。没有下载任务时会显示空状态，按 Esc 可关闭窗口。

## 暂停与恢复下载

- 点击 **全部暂停** 会暂停队列。点击 **开始下载** 可继续排队，单独暂停的任务仍需单独恢复。
- 任务列表、选定画质、输出格式和最近进度保存在本机。重启后队列默认暂停，原来正在下载的任务回到等待状态；已完成和失败的任务不会自动重下。能否断点续传取决于下载工具和视频源。
- 视频预览在内存中短暂缓存，封面可跨重启复用。

## 资源监控与应用统计

- **资源监控**：查看 CPU 使用率、内存占用、磁盘读写和网络收发速率。
- **应用统计**：按日期查看应用使用时长，可搜索应用并设置排除项。
- **看板连接**：在 **设置 → 看板连接** 中可独立开启本地直连或远程上传。本地直连通过本机套接字或命名管道提供数据；远程上传需要填写看板站点地址和一次性配对码。

## 启动与托盘

在 **设置 → 启动与托盘** 中可管理登录自启和系统托盘。托盘可用且开启 **关闭时隐藏到托盘** 时，关闭窗口只会隐藏；可从托盘恢复窗口或退出应用。

## 从源码运行

安装 [Rust](https://rustup.rs/) 和对应平台的 [Tauri 2 系统依赖](https://v2.tauri.app/start/prerequisites/)。然后安装 WebAssembly 编译目标、Trunk 和 Tauri CLI：

```bash
rustup target add wasm32-unknown-unknown
cargo install trunk --locked
cargo install tauri-cli --version '^2' --locked
```

在仓库根目录启动桌面开发版：

```bash
cargo tauri dev
```

构建桌面安装包：

```bash
cargo tauri build
```

Linux 上若只需构建 Debian 安装包，可执行 `cargo tauri build --bundles deb`。

## 发布流程

推送到 `main` 会触发代码检查。要试装，可在 [GitHub Actions](https://github.com/KL-Hook/QT-Hook/actions/workflows/release.yml) 手动运行 `Desktop packages`，完成后从该次运行的 **Artifacts** 下载安装包；手动运行不会创建 Release 草稿。

准备发行时，先确保 [Tauri 配置](src-tauri/tauri.conf.json)和[桌面 Cargo 包](src-tauri/Cargo.toml)的版本一致，并同步 [Cargo.lock](Cargo.lock)，再为该提交推送同版本标签（如 `v0.1.3`）。代码检查和打包都成功后，工作流会创建草稿或补齐现有草稿的附件。维护者核对附件并试装后，再手动公开。
