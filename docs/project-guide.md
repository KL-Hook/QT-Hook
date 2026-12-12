# QT-Hook 项目文档

- 文档版本：1.1
- 状态：已发布
- 负责人：@KL-Hook
- 创建日期：2026-12-11
- 最近更新：2026-12-12
- 适用应用版本：0.1.5
- 关联代码：仓库 `KL-Hook/QT-Hook`，根目录 `README.md`，`docs/` 文档中心

> 本文件是面向**新接入开发者**的一站式项目文档，覆盖项目背景、技术栈、架构、功能模块、本地部署、配置、排障与版本记录。代码行为以仓库源码为准；各专题的深度文档见 `docs/` 下对应目录，本文在相关章节给出相对路径链接。

---

## 目录

1. [项目概述与背景](#1-项目概述与背景)
2. [技术栈说明](#2-技术栈说明)
3. [系统架构设计](#3-系统架构设计)
4. [核心功能模块说明](#4-核心功能模块说明)
5. [本地环境部署步骤](#5-本地环境部署步骤)
6. [配置项说明](#6-配置项说明)
7. [常见问题排查指南](#7-常见问题排查指南)
8. [版本更新记录](#8-版本更新记录)

---

## 1. 项目概述与背景

### 1.1 项目简介

**QT-Hook** 是一款跨平台桌面视频下载工具，基于 Tauri 2 构建，后端使用 Rust、前端使用 React/TypeScript。它把命令行工具 **yt-dlp**（下载）与 **FFmpeg**（音视频合并 / 转码）封装为图形界面，并在此之上提供队列管理、依赖管理、代理、系统托盘、多语言与应用内自动更新等能力。

- 仓库：`https://github.com/KL-Hook/QT-Hook`
- 应用标识（bundle identifier）：`top.hook`
- 源码版本：`0.1.5`；已发布安装包以 GitHub Releases 为准
- 支持平台：Windows（x64）、Linux（x64）、macOS（Apple Silicon / Intel）

### 1.2 背景与目标

yt-dlp 功能强大但仅提供命令行接口，普通用户上手成本高，且在多任务、依赖维护、网络代理等方面缺少一体化体验。QT-Hook 的目标是：

- 提供「粘贴链接 → 预览 → 选格式 → 队列下载 → 产物管理」的完整图形化流程；
- 内置 yt-dlp 与 FFmpeg 的来源管理（内置 / 稳定版托管 / 系统），带 SHA-256 完整性校验，降低环境配置门槛；
- 支持 B 站播放列表 / 合集 / UP 主空间的批量解析与导入；
- 通过 GitHub Releases + 签名 `latest.json` 实现应用内自动更新（Windows、Linux AppImage）；
- 保持轻量：Tauri 2 + WebView，release profile 启用 LTO / strip，产物远小于 Electron 同类应用。

### 1.3 适用人群

- 终端用户：下载各平台视频 / 音频、批量导入播放列表；
- 开发者：二次开发下载流程、接入新平台、调整打包与发布流程；
- 运维 / 发布负责人：构建、签名、发版与故障处理。

---

## 2. 技术栈说明

### 2.1 总览

| 层 | 技术选型 | 说明 |
| --- | --- | --- |
| 前端框架 | React 19 + TypeScript 6 | UI 与状态管理 |
| 构建工具 | Vite 8 | 开发服务器与生产构建 |
| 样式 | Tailwind CSS v4 + shadcn/ui | 组件基元见 `components.json` 与 `src/components/ui/` |
| 图标 | lucide-react | — |
| 包管理器 / 运行时 | Bun 1.4.5 | 前端依赖安装、脚本执行、测试运行 |
| 桌面容器 | Tauri 2 | WebView 桌面壳 + IPC |
| 后端语言 | Rust（stable，edition 2024） | 命令实现、子进程编排 |
| HTTP / 网络 | reqwest 0.13（`rustls` + `system-proxy`） | 预览解析、依赖下载、代理探测 |
| 序列化 | serde / serde_json | IPC 数据结构 |
| 完整性校验 | sha2 | 下载资产的 SHA-256 校验 |
| 压缩 / 解压 | tar / xz2 / zip | FFmpeg、yt-dlp 发行包解压 |
| 外部工具 | yt-dlp、FFmpeg / FFprobe | 实际下载与音视频处理 |
| 持续集成 / 发布 | GitHub Actions | 见 `.github/workflows/ci.yml` |

### 2.2 Tauri 插件

在 `src-tauri/src/lib.rs` 的 `run()` 中注册：

| 插件 | 用途 |
| --- | --- |
| `tauri-plugin-dialog` | 文件 / 目录选择对话框（选下载目录、cookie 文件等） |
| `tauri-plugin-clipboard-manager` | 读取剪贴板链接 |
| `tauri-plugin-opener` | 用系统浏览器打开白名单链接 |
| `tauri-plugin-updater` | 应用内检查更新、下载安装与重启 |
| `tauri-plugin-process` | 进程相关能力 |
| `tauri-plugin-notification` | 下载完成等系统通知 |
| `tauri-plugin-autostart` | 开机自启 |

> 前端对应依赖见 `package.json` 的 `@tauri-apps/plugin-*`。

### 2.3 发布产物

`src-tauri/tauri.conf.json` 的 `bundle.targets`：`deb`、`appimage`、`nsis`、`msi`、`dmg`；CI 额外构建 `flatpak`。自动更新签名资产：`*.AppImage.sig`、`*-setup.exe.sig`，以及更新清单 `latest.json`。

---

## 3. 系统架构设计

### 3.1 分层结构

QT-Hook 是典型的「前端 UI ↔ IPC ↔ Rust 后端 ↔ 外部工具 / 网络」四层结构：

```mermaid
flowchart LR
    subgraph FE["前端 src/（React + TS）"]
        UI["页面与组件<br/>features/downloads · dependencies · settings"]
        State["状态与持久化<br/>useDownloadRunner · storage.ts · i18n"]
    end
    subgraph IPC["Tauri IPC"]
        INV["invoke（命令调用）"]
        CH["Channel（进度推送）"]
    end
    subgraph BE["后端 src-tauri/src/（Rust）"]
        CMD["命令层 lib.rs 注册"]
        DL["download.rs 下载编排"]
        DEP["dependencies.rs / ffmpeg.rs 依赖管理"]
        NET["network.rs / desktop.rs 网络与桌面"]
    end
    subgraph EXT["外部"]
        YT["yt-dlp 子进程"]
        FF["FFmpeg / FFprobe 子进程"]
        NET2["视频平台 / GitHub Releases"]
    end

    UI --> INV --> CMD
    CMD --> DL --> YT
    DL --> FF
    DEP --> NET2
    NET --> NET2
    YT --> CH --> State
    FF --> CH --> State
    State --> UI
```

### 3.2 目录结构

```text
QT-Hook/
├── src/                     # 前端
│   ├── features/            # 按功能划分：downloads / dependencies / settings / shell / updates
│   ├── components/ui/       # shadcn/ui 基元组件
│   ├── lib/i18n/            # 12 语言文案（shell + downloads + settings）
│   ├── lib/                 # utils、window 工具
│   ├── App.tsx              # 应用骨架：侧边栏 + 懒加载页面 + 队列注入
│   └── main.tsx             # 前端入口
├── src-tauri/
│   ├── src/                 # Rust 后端
│   │   ├── lib.rs           # 入口：插件注册、setup、命令注册（generate_handler）
│   │   ├── download.rs      # 下载编排、播放列表解析、进度事件
│   │   ├── download_auth.rs # 下载认证（浏览器 / cookie / 下载目录）
│   │   ├── download_desktop.rs # 剪贴板、封面、打开文件夹
│   │   ├── dependencies.rs  # yt-dlp 来源与托管下载
│   │   ├── ffmpeg.rs        # FFmpeg 安装与校验
│   │   ├── network.rs       # 代理构建、连接测试
│   │   ├── desktop.rs       # 桌面设置、开机自启
│   │   ├── release.rs       # 带 SHA-256 校验的资产下载
│   │   ├── tray.rs / tray_language.rs / window_size.rs # 托盘与窗口
│   │   └── main.rs          # 二进制入口
│   ├── tauri.conf.json      # Tauri 主配置
│   ├── tauri.release.conf.json / tauri.sidecar.conf.json # 发布 / 内置依赖变体
│   ├── capabilities/default.json  # IPC 能力白名单
│   ├── Cargo.toml           # 后端依赖与 release profile
│   └── binaries/            # 内置 yt-dlp / FFmpeg 资产与打包配置
├── scripts/                 # 打包与依赖准备脚本（TS）
├── tests/                   # 前端单元测试（bun test）
├── docs/                    # 文档中心（本文档所在）
├── .github/workflows/ci.yml # CI 与发布流程
├── package.json             # 前端脚本与依赖
└── README.md                # 项目首页
```

### 3.3 核心数据流：一次下载

```mermaid
sequenceDiagram
    participant U as 用户
    participant FE as 前端
    participant IPC as Tauri IPC
    participant BE as 后端 download.rs
    participant YT as yt-dlp
    participant FF as FFmpeg

    U->>FE: 粘贴链接
    FE->>IPC: invoke get_download_preview(url)
    IPC->>BE: 解析 / 预览
    BE-->>IPC: 返回标题、封面、格式
    IPC-->>FE: 渲染预览
    U->>FE: 选择分辨率 → 加入队列 → 开始
    FE->>IPC: invoke run_download_queue(requests, Channel)
    BE->>YT: spawn 子进程下载
    YT-->>BE: stdout 进度
    BE-->>IPC: Channel 推送 running 进度事件
    IPC-->>FE: 前端合并进度并更新队列
    BE->>FF: 合并 / 转码（按需）
    BE-->>IPC: Channel 推送 completed / failed
    FE->>FE: 标记完成、持久化队列、发送通知
```

> 前端收到 `running` 事件后，以 50ms 窗口合并高频进度；终态事件不等待该窗口。B 站合集补全由后端以最多 4 路并发抓取。

### 3.4 架构约束与取舍

- **CSP 严格隔离**：`tauri.conf.json` 的 CSP 仅放行白名单图片域名（`i.ytimg.com`、`i*.hdslb.com`、`blob:`）与 `ipc:` 通信，`default-src 'none'`，前端不能随意外联。
- **MSI 版本号限制**：使用 `X.Y.Z` 或 `X.Y.Z-N`，其中 `N` 为 `0..65535` 的单段数字且无前导零。
- **自动更新平台差异**：Windows（NSIS passive）与 Linux AppImage 支持应用内更新；deb / dmg 需手动安装（参见 0.1.3 迁移说明）。
- **reqwest 默认特性关闭**：使用 `rustls`（纯 Rust TLS，避免 OpenSSL 依赖）与 `system-proxy`（跟随系统代理）。
- **release profile**：`lto = true`、`strip = true`、`panic = "abort"`、`codegen-units = 1`，以体积与启动速度为先。

---

## 4. 核心功能模块说明

> IPC 命令清单以 `src-tauri/src/lib.rs` 中 `invoke_handler(tauri::generate_handler![...])` 为准。下表按模块归类。

### 4.1 下载与队列（`download.rs`）

| 命令 | 作用 |
| --- | --- |
| `get_download_preview` | 解析单个视频链接，返回标题、封面、时长、可用格式 |
| `get_playlist_preview` | 解析播放列表 / 合集 / UP 主空间，返回条目列表与分页信息；B 站合集补全并发抓取（上限 4） |
| `run_download_queue` | 执行下载队列，通过 `Channel` 实时推送 `running` / `completed` / `failed` / `cancelled` 事件 |
| `cancel_download` | 取消指定下载任务 |
| `pause_downloads` | 暂停队列中正在运行的任务 |

前端对应：`src/features/downloads/`（`DownloadPage`、`DownloadComposer`、`PlaylistDialog`、`useDownloadRunner`、`useDownloadComposer`、`queue.ts`、`storage.ts`、`eventCoalescer.ts`）。

关键行为：
- 队列持久化到本地（`storage.ts`），读写失败会在 UI 顶部提示；新版记录损坏时，如果旧版记录仍存在，会尝试迁移，并继续对持久化字段做白名单过滤；
- 暂停命令只发出停止请求。任务状态由当前下载批次的事件更新，旧暂停响应不会覆盖新批次状态；
- 播放列表请求使用 `playlistRequestRef` 标记当前请求，关闭弹窗或重新解析后，过期响应不会覆盖当前列表；
- 下载队列最多同时发出 3 个媒体预览请求。换链、重试或删除任务后，旧请求即使失效，也会占用槽位直到完成，且结果不会回写；
- B 站解析失败区分「不适用」与「失败」，失败合集保留部分条目并在 UI 显示警告；
- B 站 UP 主「合集与系列」首页请求重新抓取，后续分页可复用 120 秒内的内存快照（最多 8 份，单份最多 10,000 条，按 UP 主和认证配置隔离）；不影响普通投稿列表。
- 新下载文件名包含请求质量、目标格式、媒体 ID 和实际格式 ID，减少不同画质或回退结果命中同名文件的情况。旧文件不会改名，升级前留下的断点文件不会被新模板自动复用。

### 4.2 下载认证（`download_auth.rs`）

| 命令 | 作用 |
| --- | --- |
| `get_download_auth_settings` / `save_download_auth_settings` / `reset_download_auth_settings` | 读取 / 保存 / 重置下载认证配置 |
| `detect_download_browsers` | 探测本机浏览器以辅助获取 cookie |
| `pick_download_cookie_file` | 选择 cookie 文件 |
| `pick_download_directory` | 选择下载目录 |

### 4.3 下载桌面辅助（`download_desktop.rs`）

| 命令 | 作用 |
| --- | --- |
| `paste_download_link` | 从剪贴板读取下载链接 |
| `get_youtube_cover` | 获取 YouTube 封面（绕过 CSP 外联限制） |
| `open_download_folder` / `open_download_directory` | 在文件管理器中打开产物或下载目录 |

### 4.4 依赖管理（`dependencies.rs`）

| 命令 | 作用 |
| --- | --- |
| `get_ytdlp_status` | 查询当前 yt-dlp 是否可用及版本 |
| `check_ytdlp_stable_update` / `install_ytdlp_stable` / `set_ytdlp_channel` | 检查 / 安装稳定版 / 切换更新通道 |
| `get_dependency_source` / `set_dependency_source` | 切换依赖来源：内置（bundled）/ 稳定版（managed）/ 系统（system） |

托管下载由 `release.rs` 完成，带 SHA-256 校验。

### 4.5 FFmpeg（`ffmpeg.rs`）

| 命令 | 作用 |
| --- | --- |
| `install_ffmpeg` | 下载并安装托管 FFmpeg / FFprobe，解压与权限修正 |
| `check_ffmpeg_update` | 检查 FFmpeg 更新 |

> 历史修复（0.1.1 / 0.1.2）：Linux 解压后补执行权限；Windows 兼容旧安装目录识别；Windows 系统 FFmpeg 不再强制要求同目录 ffprobe。

### 4.6 桌面与设置（`desktop.rs` / `tray` / `window_size`）

| 命令 | 作用 |
| --- | --- |
| `desktop_settings` / `save_desktop_settings` | 读取 / 保存桌面设置 |
| `set_launch_at_startup` | 开机自启开关 |
| `test_connection` | 测试网络 / 代理连通性 |
| `open_external`（`lib.rs`） | 仅允许打开 `https://github.com/` 白名单链接 |
| `save_tray_language`（`tray_language.rs`） | 保存托盘菜单语言 |

桌面集成行为：无边框窗口、自定义标题栏拖动、窗口尺寸记忆、关闭最小化到托盘、Linux 硬件加速可关闭（`--disable-hardware-acceleration`）。

### 4.7 前端应用骨架（`src/App.tsx`）

- `AppSidebar` 提供页面切换：`download` / `dependencies` / `plugins` / `settings`；
- 页面采用 `lazy` + `Suspense` 按需加载（`DownloadPage`、`DependenciesPage`、`SettingsPage`）；
- `useDownloadRunner` 向页面注入下载状态与操作；
- `storage.ts` 负责队列持久化；`i18n` 支持 12 种语言；`useAppearance` 管理主题与语言。

### 4.8 自动更新

前端 `src/features/updates/UpdateSection.tsx` 调用 `@tauri-apps/plugin-updater`；后端在 `tauri.conf.json` 配置更新端点 `https://github.com/KL-Hook/QT-Hook/releases/latest/download/latest.json` 与签名公钥。CI 发布任务生成 `latest.json` 并上传 `.sig` 签名。

---

## 5. 本地环境部署步骤

### 5.1 前置依赖

| 依赖 | 版本 | 用途 | 获取方式 |
| --- | --- | --- | --- |
| Bun | 1.4.5 | 前端依赖 / 脚本 / 测试 | `https://bun.sh`，安装后通常位于 `~/.bun/bin/bun` |
| Rust | stable（edition 2024） | 后端构建 | `https://rustup.rs` |
| Git | 任意 | 克隆仓库 | 系统包管理器 |

> 若终端提示 `bun: command not found`，将 `~/.bun/bin` 加入 PATH：`export PATH="$HOME/.bun/bin:$PATH"`（写入 `~/.bashrc` / `~/.zshrc` 持久化）。

### 5.2 平台系统依赖

Tauri 2 需要各平台的 WebView 与系统库：

**Linux（Debian / Ubuntu）**——来自 CI 的最小集合：

```bash
sudo apt-get update
sudo apt-get install -y \
  libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev \
  librsvg2-dev libxdo-dev libssl-dev build-essential pkg-config
```

**macOS**：安装 Xcode Command Line Tools（`xcode-select --install`），并按需添加 Rust target：`aarch64-apple-darwin`（Apple Silicon）或 `x86_64-apple-darwin`（Intel）。

**Windows**：安装 Visual Studio Build Tools（含 MSVC v143 + Windows 10/11 SDK）；WebView2 运行时通常随系统或由 Tauri 安装包携带。

### 5.3 三步跑起来

```bash
# 1. 克隆仓库
git clone https://github.com/KL-Hook/QT-Hook.git
cd QT-Hook

# 2. 安装前端依赖
bun install

# 3. 启动开发模式（同时启动 Vite 与桌面窗口）
bun run tauri dev
```

开发模式前端地址为 `http://localhost:1420`（见 `tauri.conf.json` 的 `devUrl`）。启动后进入「依赖管理」确认 yt-dlp 与 FFmpeg 可用即可开始下载。

### 5.4 生产构建

```bash
# 标准构建（产物：src-tauri/target/release/bundle/）
bun install
bun run tauri build -- --locked

# 内置依赖（sidecar）变体：先准备 yt-dlp，再用 sidecar 配置构建
bun run dev:bundled      # 开发模式 + 内置 yt-dlp
bun run build:bundled    # 生产构建 + 内置 yt-dlp
```

> 前端单独构建用 `bun run build`（`tsc && vite build`）；Tauri 构建的前端步骤由 `scripts/build-tauri-frontend.ts`（`beforeBuildCommand`）驱动。

### 5.5 测试与质量门禁

```bash
# 后端（在 src-tauri/ 目录下）
cd src-tauri
cargo fmt --check
cargo clippy --locked --all-targets -- -D warnings
cargo test --locked
cd ..

# 前端
bun run typecheck
bun test tests
```

CI（`.github/workflows/ci.yml`）在 Linux / Windows / macOS 三平台矩阵上执行上述检查并构建安装包；仅当 Tag 形如 `v*` 且与 `tauri.conf.json` 版本一致时才会发布 GitHub Release 草稿。

---

## 6. 配置项说明

### 6.1 Tauri 主配置（`src-tauri/tauri.conf.json`）

| 字段 | 值 | 说明 |
| --- | --- | --- |
| `productName` | `QT-Hook` | 产品名 |
| `mainBinaryName` | `tauri-hook` | 可执行文件名 |
| `version` | `0.1.4` | 源码版本（发布 Tag 须与版本和构建提交一致） |
| `identifier` | `top.hook` | 反向域名标识，决定配置/数据目录名 |
| `build.beforeDevCommand` | `bun run dev` | 开发前启动前端 |
| `build.devUrl` | `http://localhost:1420` | 开发模式前端地址 |
| `build.beforeBuildCommand` | `bun run scripts/build-tauri-frontend.ts` | 构建前打包前端 |
| `build.frontendDist` | `../dist` | 前端产物目录 |
| `app.windows[0]` | 920×600，最小 560×400，无边框、初始隐藏 | 主窗口配置 |
| `bundle.targets` | `deb, appimage, nsis, msi, dmg` | 打包目标 |
| `plugins.updater.endpoints` | GitHub Releases `latest.json` | 更新源 |
| `plugins.updater.pubkey` | minisign 公钥 | 更新签名校验公钥 |

CSP（`app.security.csp`）要点：`default-src 'none'`；`script-src 'self'`；图片仅允许 `i.ytimg.com`、`i0/i1/i2.hdslb.com`、`blob:`；通信仅 `ipc:` / `http://ipc.localhost`。开发模式下 `devCsp` 为空。

### 6.2 配置变体

| 文件 | 用途 |
| --- | --- |
| `src-tauri/tauri.release.conf.json` | CI 发布构建使用（覆盖打包相关配置） |
| `src-tauri/tauri.sidecar.conf.json` | 内置 yt-dlp 作为 sidecar 的变体 |
| `src-tauri/capabilities/default.json` | IPC 能力白名单（前端可调用哪些命令 / 事件） |
| `src-tauri/build.rs` | 构建脚本（`tauri-build`） |

### 6.3 桌面设置（`desktop.rs`，运行时）

存储于用户配置目录的 `top.hook` 下，主要项：

| 配置项 | 说明 |
| --- | --- |
| 下载目录 | 视频 / 音频输出位置 |
| 代理模式 | 自动 / 直连 / 手动代理（含主机、端口、用户认证） |
| 依赖来源 | 内置（bundled）/ 稳定版（managed）/ 系统（system），yt-dlp 与 FFmpeg 各自独立 |
| 界面语言 | 12 种语言 |
| 主题 | 深色 / 跟随系统 |
| 下载限速 | `speedLimitMb` |
| 开机自启、托盘图标 | 桌面集成开关 |
| 关闭最小化到托盘、启动时最小化到托盘 | 窗口行为 |
| 记住窗口尺寸 | 窗口尺寸记忆 |
| 关闭硬件加速 | 仅 Linux，修复白屏 / 黑屏（见 FAQ） |

### 6.4 配置与数据目录（按平台）

| 平台 | 配置目录 | 用户数据目录（含托管依赖） |
| --- | --- | --- |
| Windows | `%APPDATA%\top.hook` | `%LOCALAPPDATA%\top.hook` |
| Linux | `~/.config/top.hook` | `~/.local/share/top.hook` |
| macOS | `~/Library/Application Support/top.hook` | 同左 |

托管的 yt-dlp 与 FFmpeg 位于用户数据目录下的 `dependencies/`。

### 6.5 环境变量与签名

| 变量 | 说明 |
| --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY` | 更新签名私钥（仅存于 GitHub Secrets，本地无需） |
| `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` | 私钥密码（同上） |
| `TAURI_SKIP_FRONTEND_BUILD` | CI 中设为 `1`，跳过前端构建（复用前端产物） |
| 命令行参数 `--disable-hardware-acceleration` | Linux 图形恢复模式，关闭 WebKit 硬件加速 |

---

## 7. 常见问题排查指南

### 7.1 启动类

**Q：Linux 启动后白屏 / 黑屏？**
A：多为 WebKit GPU / 驱动问题。在「设置」中开启「关闭硬件加速」后重启；或在终端以恢复模式启动：
```bash
tauri-hook --disable-hardware-acceleration
```
该模式会设置 `WEBKIT_DISABLE_COMPOSITING_MODE=1` 与 `WEBKIT_DISABLE_DMABUF_RENDERER=1` 并将 WebKit 硬件加速策略设为 `Never`。

**Q：窗口不显示 / 只在托盘？**
A：检查「启动时最小化到托盘」设置；从托盘菜单恢复窗口，或在配置目录删除对应设置项后重启。

### 7.2 依赖类

**Q：提示找不到 yt-dlp 或 FFmpeg？**
A：进入「依赖管理」：
- 选「稳定版（managed）」由应用下载并校验；
- 选「系统（system）」使用本机已安装版本（确保 `yt-dlp` / `ffmpeg` 在 PATH 中）；
- 托管依赖位于用户数据目录的 `dependencies/`（见 6.4），可手动检查文件是否存在、是否有执行权限。

**Q：Windows 安装 FFmpeg 后仍提示「找不到符合设置的单文件」？**
A：0.1.2 已修复安装目录与读取目录不一致的问题，并兼容旧安装位置。请升级到最新版；若仍异常，删除用户数据目录下的托管 FFmpeg 后重新安装。

**Q：Linux 上 FFmpeg 安装失败？**
A：0.1.1 已修复解压后缺少执行权限的问题。若手动放置，请确保 `ffmpeg` / `ffprobe` 有可执行位：`chmod +x ffmpeg ffprobe`。

### 7.3 下载类

**Q：解析链接失败 / 提示 412？**
A：B 站对高频请求会返回 412 限流。合集补全已限制并发上限 4；若仍出现，等待片刻后点「重试」，或在「设置」中配置代理后再试。非 B 站链接失败会回退到 yt-dlp 解析。

**Q：播放列表导入后条目不全？**
A：当某个合集的完整列表拉取失败时，应用会保留已取到的部分条目，并在 UI 顶部以 warning 提示「合集『…』的完整列表加载失败，仅显示部分内容」。可重试或检查网络 / 代理。

**Q：下载进度不更新 / 卡顿？**
A：进度事件已在前端合并（50ms 窗口）以降低重渲染；若大队列（数百条）滚动明显卡顿，属已知长列表渲染瓶颈，后续将引入虚拟化。

### 7.4 网络与代理类

**Q：代理不生效？**
A：在「设置」中选择代理模式并填写主机 / 端口，点击「测试连接」确认连通性。`reqwest` 启用了 `system-proxy`，「自动」模式会跟随系统代理。

### 7.5 安装与更新类

**Q：Windows 安装包被 SmartScreen 拦截？**
A：当前安装包未做代码签名，SmartScreen 提示属正常现象，选择「仍要运行」即可。

**Q：旧版本（0.1.2 及更早）无法自动更新到 0.1.3+？**
A：0.1.3 将仓库与更新地址迁移至 `KL-Hook/QT-Hook`，旧版本的更新端点指向旧仓库。请**手动下载安装一次 0.1.3 或更高版本**，之后即可恢复应用内自动更新。

**Q：deb / dmg 用户如何更新？**
A：deb 请用 `apt` 重新安装新版本；dmg 请替换「应用程序」中的旧版。自动更新当前仅覆盖 Windows 与 Linux AppImage。

### 7.6 开发与构建类

**Q：`bun: command not found`？**
A：Bun 不在 PATH。执行 `export PATH="$HOME/.bun/bin:$PATH"`，或确认 Bun 安装位置并加入 shell 配置。

**Q：`cargo build` 报 `--locked` 锁文件不一致？**
A：`Cargo.toml` 依赖变更后未更新 `Cargo.lock`。先在 `src-tauri/` 下运行 `cargo build`（不带 `--locked`）更新锁文件，再提交 `Cargo.lock`。

**Q：构建很慢？**
A：首次构建需编译全部 Rust 依赖；CI 使用 `Swatinem/rust-cache` 加速。本地可使用 `sccache`。release profile 启用 LTO 会显著增加链接时间，属预期。

**Q：前端 `bun test` 失败？**
A：确认依赖已安装（`bun install`）；测试位于 `tests/`，运行 `bun test tests`。新增测试遵循现有命名 `tests/<feature>.test.ts`。

---

## 8. 版本更新记录

> 完整、面向用户的变更记录见 [`docs/changelog/CHANGELOG.md`](changelog/CHANGELOG.md)（遵循 Keep a Changelog + SemVer）。以下为摘要。

| 版本 | 日期 | 主要变更 |
| --- | --- | --- |
| **0.1.3** | 2026-12-11 | 源码与发布统一迁移至 `KL-Hook/QT-Hook`，应用内更新地址指向新仓库；仓库重建为无历史根提交。**注意**：0.1.2 及更早版本需手动安装一次 0.1.3 才能继续自动更新。 |
| 0.1.2 | 2026-12-11 | 修复 Windows 上托管 FFmpeg 安装目录与读取目录不一致导致的「找不到符合设置的单文件」；兼容旧安装位置，已有 FFmpeg 无需重装。 |
| 0.1.1 | 2026-12-11 | 新增应用内检查更新、下载安装与重启（Windows / Linux AppImage）；系统依赖路径改为 GitHub 链接。修复：Linux 解压后 FFmpeg 缺执行权限、Windows 系统 FFmpeg 强制同目录 ffprobe、依赖下载无进度反馈、基于 Content-Length 的误报校验（保留 SHA-256）。变更：版本号改为 MSI 可接受的数字形式，产品名统一为 QT-Hook。 |

### 版本号统一更改

版本号记录在 **4 个文件**中，手动逐改易漏（尤其 `Cargo.lock`，漏改会让 CI 的 `--locked` 构建失败）。用一键脚本同步：

```bash
bun run version:bump 0.1.5 --dry-run  # 只预览改动，不写文件
bun run version:bump 0.1.5            # 同步全部 4 处版本号
```

脚本检查四处原版本是否一致，不一致时停止；同版本重复执行不会写文件。为兼容 MSI，版本应为 `X.Y.Z`，可选单段数字后缀 `-N`（`0..65535`）。脚本只修改应用版本，不修改依赖版本。

### CI 触发方式

普通分支 push 和 Pull Request 不触发此工作流。需要验证时，可在 GitHub Actions 手动运行，留空 `release_tag` 执行不签名的纯 CI；发布走 `v*` 标签推送，或手动填写已有的 `release_tag`。手动发布和标签发布都要求标签指向同一构建提交，仅版本号相同不够。详见[部署与发布指南](deployment/README.md)。

### 发版流程（概要）

1. `bun run version:bump <新版本>` 一键同步 4 处版本号；
2. 填写 `docs/changelog/CHANGELOG.md`；
3. 提交并推送 Tag `v<版本>`（须与 `tauri.conf.json` 版本一致，CI 会校验）；
4. CI 三平台构建 → 生成 `latest.json` 与 `.sig` → 创建 GitHub Release 草稿 → 人工确认后发布。

---

## 附录：相关文档

| 文档 | 相对路径 | 说明 |
| --- | --- | --- |
| 项目首页 | [`../README.md`](../README.md) | 功能特性、快速开始、安装步骤 |
| 文档中心 | [`README.md`](README.md) | 文档目录规范、命名与协作流程 |
| 开发手册 | [`development/project-handbook.md`](development/project-handbook.md) | 开发规范与流程 |
| 架构设计 | [`architecture/README.md`](architecture/README.md) | 分层、模块、数据流的深度文档 |
| 接口文档 | [`api/README.md`](api/README.md) | IPC 命令、事件、数据结构契约 |
| 部署与发布 | [`deployment/README.md`](deployment/README.md) | 构建矩阵、打包、签名、发布 |
| 运维手册 | [`operations/README.md`](operations/README.md) | 安装、升级、卸载、故障处理 |
| 测试策略 | [`testing/README.md`](testing/README.md) | 测试范围与用例 |
| 安全规范 | [`security/README.md`](security/README.md) | 密钥、校验、外部输入边界 |
| 决策记录 | [`decisions/README.md`](decisions/README.md) | ADR 索引 |
| 变更记录 | [`changelog/CHANGELOG.md`](changelog/CHANGELOG.md) | 版本变更明细 |

---

## 修订记录

| 日期 | 版本 | 作者 | 变更摘要 |
| --- | --- | --- | --- |
| 2026-12-11 | 1.0 | @KL-Hook | 初始版本：建立覆盖 8 个核心模块的一站式项目文档，内容与仓库源码、CI 配置、变更记录对齐。 |
