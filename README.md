# QT-Hook

> 跨平台桌面视频下载工具：基于 Tauri 2 + Rust + React/TypeScript，使用 yt-dlp 下载、FFmpeg 合并与转码，支持队列管理、依赖管理、代理与应用内自动更新。

[![Release](https://img.shields.io/github/v/release/KL-Hook/QT-Hook)](https://github.com/KL-Hook/QT-Hook/releases)
[![CI](https://github.com/KL-Hook/QT-Hook/actions/workflows/ci.yml/badge.svg)](https://github.com/KL-Hook/QT-Hook/actions)
[![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20Linux%20%7C%20macOS-blue)](#-安装步骤)

**源码版本：`0.1.5`** · [下载](https://github.com/KL-Hook/QT-Hook/releases/latest) · [文档中心](docs/README.md) · [问题反馈](https://github.com/KL-Hook/QT-Hook/issues)

## ✨ 功能特性

- **链接解析与预览**：粘贴视频链接，获取标题、封面、时长与可用格式。
- **队列化下载**：按分辨率与格式选择任务，实时查看进度与产物路径。
- **音视频处理**：依托 FFmpeg 完成音视频合并、音频提取与 MKV 输出。
- **依赖管理**：yt-dlp 与 FFmpeg 支持内置版、稳定版、系统版三种来源，下载带 SHA-256 校验。
- **网络与代理**：自动 / 直连 / 手动代理，支持连接测试。
- **桌面集成**：无边框窗口、系统托盘、开机自启、窗口尺寸记忆。
- **多语言与主题**：12 种界面语言，深色主题。
- **自动更新**：Windows 与 Linux AppImage 支持应用内检查更新、下载安装与重启。

## 🖼️ 界面预览

**下载主页 · 链接解析与队列管理**
粘贴视频链接即可解析，选择视频 / 音频、清晰度与输出格式后加入队列，并实时查看每个任务的状态（等待中 / 进行中 / 已完成 / 失败 / 已取消）。

![下载主页：链接解析与下载队列](docs/assets/download-home.png)

**播放列表导入 · 批量选择分集**
解析合集或播放列表后，在导入列表中按需勾选分集，支持全选 / 清空与已选计数，一键批量加入下载队列。

![播放列表导入：批量勾选分集](docs/assets/playlist-import.png)

**下载设置 · 目录、限速与 Cookie 认证**
自定义下载目录与速度限制；Cookie 来源支持关闭、从浏览器读取或从文件导入，适用于需要登录或受限内容的下载场景。

![下载设置：下载目录、速度限制与 Cookie 来源](docs/assets/download-settings.png)

**依赖管理 · yt-dlp 与 FFmpeg 多来源切换**
分别管理 yt-dlp 与 FFmpeg，在应用管理版（稳定版）与系统版之间切换，支持一键检测更新，下载带 SHA-256 完整性校验。

![依赖管理：yt-dlp 与 FFmpeg 的来源与更新](docs/assets/dependencies.png)

## 🚀 快速开始

使用者请直接跳到 [安装步骤](#-安装步骤)，以下为源码运行方式。

### 环境要求

| 依赖 | 版本 | 说明 |
| --- | --- | --- |
| Bun | 1.4.5 | 前端依赖与脚本 |
| Rust | stable，edition 2024 | 后端构建 |

### 三步跑起来

```bash
# 1. 克隆仓库
git clone https://github.com/KL-Hook/QT-Hook.git
cd QT-Hook

# 2. 安装前端依赖
bun install

# 3. 启动开发模式（同时启动前端与桌面窗口）
bun run tauri dev
```

启动后会打开 QT-Hook 桌面窗口，进入「依赖管理」确认 yt-dlp 可用即可开始下载。

## 📦 安装步骤

### 方式一：预编译包（推荐）

从 [Releases](https://github.com/KL-Hook/QT-Hook/releases/latest) 下载对应产物：

| 平台 | 产物 | 安装方式 |
| --- | --- | --- |
| Windows | `QT-Hook_<版本>_x64-setup.exe` / `QT-Hook_<版本>_x64.msi` | 双击安装；未签名安装包可能触发 SmartScreen |
| Linux | `QT-Hook_<版本>_amd64.deb` | `sudo apt install ./QT-Hook_<版本>_amd64.deb` |
| Linux | `QT-Hook_<版本>_amd64.AppImage` | `chmod +x QT-Hook_<版本>_amd64.AppImage && ./QT-Hook_<版本>_amd64.AppImage` |
| macOS | `QT-Hook_<版本>_arm64.dmg` / `QT-Hook_<版本>_x64.dmg` | 拖入「应用程序」（Apple Silicon 选 arm64，Intel 选 x64；仅 CI 构建与冒烟验证） |

> 更新方式：Windows 与 AppImage 可在应用内更新；deb 用户请使用 apt 重新安装新版本。

### 方式二：源码构建

```bash
bun install
bun run tauri build -- --locked
```

产物位于 `src-tauri/target/release/bundle/`。

其他打包方式（Debian 分版本、内置依赖 sidecar）见 [部署指南](docs/deployment/README.md)。

## 🧭 使用示例

### 下载一个视频

1. 粘贴视频链接并解析，确认标题与封面。
2. 选择分辨率与输出格式。
3. 开始任务，在队列中查看进度，完成后打开输出目录。

### 切换依赖来源

进入「依赖管理」，将 yt-dlp 或 FFmpeg 切换为「系统」可使用本机已安装版本；选择「托管」则由应用下载并校验。

### 检查更新

进入「设置 → 更新」，点击检查更新，下载完成后按提示重启。

## ⚙️ 配置说明

| 平台 | 配置目录 | 用户数据目录（含托管依赖） |
| --- | --- | --- |
| Windows | `%APPDATA%\top.hook` | `%LOCALAPPDATA%\top.hook` |
| Linux | `~/.config/top.hook` | `~/.local/share/top.hook` |
| macOS | `~/Library/Application Support/top.hook` | 同左 |

托管的 yt-dlp 与 FFmpeg 位于用户数据目录下的 `dependencies/yt-dlp/`。

| 配置项 | 说明 |
| --- | --- |
| 下载目录 | 视频与音频的输出位置 |
| 代理模式 | 自动 / 直连 / 手动代理 |
| 依赖来源 | 内置（bundled）/ 稳定版（managed）/ 系统（system） |
| 界面语言与主题 | 12 种语言，深色主题 |
| 开机自启、托盘 | 桌面集成行为开关 |

CI 环境变量：`TAURI_SIGNING_PRIVATE_KEY`（更新签名私钥，仅存于 GitHub Secrets）。

---

## 🏗️ 技术栈与结构

| 层 | 技术 |
| --- | --- |
| 前端 | React 19、TypeScript、Vite、Tailwind CSS v4 |
| 后端 | Rust（edition 2024）、Tauri 2、reqwest、sha2 |
| 外部工具 | yt-dlp、FFmpeg / FFprobe |
| 发布 | GitHub Actions、NSIS / MSI / deb / AppImage / DMG、latest.json 签名更新 |

```text
QT-Hook/
├── src/                # 前端，按 features/<功能>/ 划分
├── src-tauri/          # Rust 后端与 Tauri 配置
│   └── src/            # download / dependencies / ffmpeg / release 等模块
├── scripts/            # 打包与依赖准备脚本
├── tests/              # 前端测试
├── docs/               # 开发文档中心
└── .github/workflows/  # CI 与发布流程
```

## 🧪 测试

```bash
# 后端
cd src-tauri
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked

# 前端
cd ..
bun run typecheck
bun run test
bun run build
```

## 📚 文档

- [文档中心与编写规范](docs/README.md)
- [项目开发手册](docs/development/project-handbook.md)
- [部署与发布指南](docs/deployment/README.md)
- [运维手册](docs/operations/README.md)
- [变更记录](docs/changelog/CHANGELOG.md)

## 📄 许可证

<!-- TODO: 选择并添加 LICENSE 文件（如 MIT / Apache-2.0），并补充 yt-dlp、FFmpeg 等第三方组件的许可说明。 -->

本项目许可证待补充，详见根目录 `LICENSE`（尚未添加）。
