# QT-Hook 项目文档

> 桌面端视频下载工具 `QT-Hook`。基于 Tauri 2 + Rust 后端 + React/TypeScript 前端，使用 yt-dlp 下载、FFmpeg 合并/转码，提供多语言界面、系统托盘、代理与依赖管理。
>
> 本文档是项目的单一事实来源，供开发者与 AI 协作者快速理解全貌、定位代码并正确执行开发/调试/维护操作。文中所有命令均在仓库根目录 `/home/hook/桌面/hook/tauri-hook` 下执行，除非另有说明。

- 版本：`0.1.3`（`src-tauri/tauri.conf.json`）
- 应用标识：`top.hook`
- 产品名：`QT-Hook`，窗口标题：`QT-Hook`
- 文档中心：仓库 `docs/`（结构与管理规范见 [../README.md](../README.md)，变更记录见 [../changelog/CHANGELOG.md](../changelog/CHANGELOG.md)）
- 文档生成日期：2026-12-10

---

## 1. 项目概述

QT-Hook 是一个跨平台桌面应用，核心能力：

- **视频下载**：粘贴 YouTube / Bilibili 等链接，队列化管理，按分辨率与格式选择下载，支持音视频合并、音频提取、MKV 输出（依赖 FFmpeg）。
- **依赖管理**：管理 yt-dlp 与 FFmpeg 的来源（内置 / 稳定版 / 系统版），校验发行资产 SHA-256。
- **系统集成**：无边框窗口、系统托盘、开机自启、窗口尺寸记忆、硬件加速策略。
- **网络与代理**：自动 / 直连 / 手动代理，连接测试，公网地址过滤。
- **多语言**：12 种界面语言，深色主题。

架构上分两层：

- **前端（WebView）**：React 19 + TypeScript + Vite + Tailwind CSS v4 + shadcn/ui，负责 UI、队列状态、与 Rust 的 IPC 调用。
- **后端（Rust）**：Tauri 2 命令层，负责子进程执行（yt-dlp / FFmpeg）、文件系统、网络、托盘/窗口生命周期、持久化。

两层之间通过 Tauri IPC（`invoke` / `Channel`）通信；前端**不直接**执行进程或访问敏感文件路径，所有高权限操作由 Rust 命令完成。

---

## 2. 技术栈说明

### 2.1 前端（`package.json`）

| 类别 | 技术 | 版本 | 用途 |
|---|---|---|---|
| 运行时 | React / React DOM | `^19.3.1` | UI 框架 |
| 构建 | Vite | `^8.4.2` | 开发服务器 + 生产构建（Rolldown 分包） |
| 语言 | TypeScript | `~6.0.3` | 类型系统，`strict` 模式 |
| 样式 | Tailwind CSS | `^4.3.5` | 原子化样式（`@tailwindcss/vite` 插件） |
| UI 组件 | shadcn / `@ui-sdk/react` | `^0.1.0-beta.24` | UI 组件库 |
| 图标 | lucide-react | `^1.89.0` | 图标 |
| 桌面桥接 | `@tauri-apps/api` | `^2.13.0` | `invoke` / `Channel` / 窗口 API |
| 通知 | `@tauri-apps/plugin-notification` | `^2.8.1` | 下载完成通知 |
| 包管理 | Bun | `1.4.5`（CI 固定） | 依赖安装与脚本运行 |
| 开发依赖 | `@tauri-apps/cli` | `^2.13.0` | Tauri 命令行 |
| 开发依赖 | `@vitejs/plugin-react` | `^6.3.1` | React Fast Refresh |

### 2.2 后端（`src-tauri/Cargo.toml`）

| 类别 | 技术 | 版本 | 用途 |
|---|---|---|---|
| 语言 | Rust | stable，edition `2024` | 后端实现 |
| 框架 | Tauri | `2`（`tray-icon` feature） | 桌面应用框架 |
| 序列化 | serde / serde_json | `1` | 配置与 IPC 数据 |
| 网络 | reqwest | `0.13.5`（rustls + system-proxy） | 连接测试、发行校验 |
| 哈希 | sha2 | `0.11` | 资产 SHA-256 校验 |
| 临时文件 | tempfile | `3` | 原子写入、测试 |
| 唤醒 | keepawake | `0.6.1` | 连接测试期间防休眠 |
| 插件 | tauri-plugin-autostart / dialog / clipboard-manager / opener / notification | `2.x` | 自启、对话框、剪贴板、打开路径、通知 |
| Linux 专属 | gtk / webkit2gtk / dirs | — | 窗口控制、WebView、配置目录 |

> release profile：`codegen-units=1`、`lto=true`、`opt-level=3`、`panic=abort`、`strip=true`，体积优先。

### 2.3 平台与构建工具

- **操作系统**：正式发布仅 Linux（amd64 / arm64 `.deb`）；Windows x64 与 macOS arm64 仅在 CI 做构建与启动 smoke 验证，不纳入正式发布。
- **包管理器**：前端 Bun，后端 Cargo。
- **CI**：GitHub Actions（`.github/workflows/`）。

---

## 3. 系统架构

### 3.1 总体分层

```mermaid
flowchart LR
  subgraph WebView["前端 WebView (React/TS)"]
    UI[界面组件<br/>features/*]
    State[队列与状态<br/>queue.ts / storage.ts]
    IPC["invoke / Channel<br/>@tauri-apps/api"]
  end
  subgraph Rust["Rust 后端 (Tauri)"]
    CMD["命令层<br/>lib.rs 注册"]
    DL[download.rs 下载编排]
    AUTH[download_auth.rs 认证/目录]
    DESK[download_desktop.rs 输出索引/打开]
    DEP[dependencies.rs / ffmpeg.rs 依赖]
    NET[network.rs 网络/代理]
    TR[desktop.rs / tray.rs 桌面集成]
  end
  Ext[("yt-dlp / FFmpeg<br/>子进程")]
  FS[("本地文件系统<br/>下载目录 / 配置")]

  UI --> State --> IPC
  IPC -->|invoke| CMD
  CMD --> DL --> Ext
  CMD --> AUTH --> FS
  CMD --> DESK --> FS
  CMD --> DEP --> Ext
  CMD --> NET --> Ext
  CMD --> TR
  Ext -->|stdout 进度| DL -->|Channel 事件| IPC --> UI
```

### 3.2 下载任务数据流（端到端）

```mermaid
sequenceDiagram
  participant U as 用户
  participant FE as 前端队列
  participant RS as Rust download.rs
  participant YT as yt-dlp 子进程
  participant IDX as 输出索引(download_desktop.rs)
  participant FS as 文件系统

  U->>FE: 粘贴链接入队
  FE->>FE: storage.ts 白名单持久化(敏感/超长 URL 标 needsLink)
  FE->>RS: invoke get_download_preview(url)
  RS->>YT: 运行 yt-dlp -J
  YT-->>RS: JSON 元数据
  RS-->>FE: 标题/封面/时长/可选格式
  U->>FE: 选择分辨率/格式并开始
  FE->>RS: invoke run_download_queue(requests, Channel)
  RS->>YT: 串行执行下载
  YT-->>RS: QT_PROGRESS / QT_FILE 标记
  RS-->>FE: Channel: running 进度
  YT->>FS: 写出媒体文件
  RS->>IDX: record_completed_output(id, path) 持久化指纹
  IDX->>FS: 写 confirmed-download-outputs-v1.json
  RS-->>FE: Channel: completed{ outputAvailable }
  FE->>FE: 仅 outputAvailable===true 标记可打开
  U->>FE: 点击"打开文件夹"
  FE->>RS: invoke open_download_folder{ id }
  RS->>IDX: 按 id 重读并复验文件指纹
  alt 指纹匹配
    RS->>FS: opener 打开父目录
  else 丢失/篡改/符号链接
    RS-->>FE: Err "output_unavailable"
  end
```

### 3.3 安全边界（关键设计决策）

- **敏感 URL 不落盘**：含凭据/签名/hash 的链接以及超过 8192 字符的链接，前端只存任务元数据并标记 `needsLink`，重启后要求用户补录；不持久化缩略图 URL、输出路径。存储键版本化：`qt-hook-download-queue-v1`，旧键 `qt-hook-download-queue` 迁移后删除。
- **输出打开不信任前端路径**：`open_download_folder` 只接收 `{ id }`，Rust 从持久化的已确认输出索引按 id 重读，并复验文件指纹（大小/mtime/inode 或 Windows FileId），拒绝丢失、被替换或符号链接指向的输出。
- **生产 CSP**：`tauri.conf.json` 配置生产 CSP，`img-src` 仅白名单 YouTube / Bilibili 已知 host 与 `blob:`，`devCsp` 为空以保留 HMR。
- **动态依赖在线安装/更新默认拒绝**：在独立签名验证方案就绪前，yt-dlp / FFmpeg 的在线安装与更新入口返回 `dependency_signature_verification_unavailable`，不退回同源 SHA256；已有托管、内置工具状态及版本切换保持可用。
- **窗口权限收敛**：`capabilities/default.json` 仅授予 `main` 窗口最小化/最大化/关闭/拖动与通知权限；未注册 filesystem / shell 等通用插件。

---

## 4. 目录结构详解

```text
tauri-hook/
├── index.html                         # Vite HTML 入口，加载 src/main.tsx
├── package.json                       # 前端依赖与 Bun 脚本
├── bun.lock                           # Bun 锁文件（CI 用 --frozen-lockfile）
├── components.json                    # shadcn / ui-sdk 配置
├── vite.config.ts                     # React + Tailwind 插件，固定端口 1420
├── tsconfig.json                      # 前端 TS 配置（strict，@/* 别名）
├── tsconfig.node.json                 # 脚本/构建工具 TS 配置
├── README.md                          # 本文档
│
├── src/                               # 前端源码
│   ├── main.tsx                       # React 根入口，挂载 App 到 #root
│   ├── App.tsx                        # 侧栏导航、页面路由、窗口控件、全局状态
│   ├── App.css                        # OKLCH 深色主题变量、窗口拖动区、全局样式
│   ├── vite-env.d.ts                  # Vite 类型声明
│   ├── components/
│   │   ├── icons/index.tsx            # QT-Hook Logo 与 SVG 图标
│   │   └── ui/                        # shadcn/ui 组件（button/input/select/sidebar…）
│   ├── features/
│   │   ├── downloads/                 # 下载功能（核心）
│   │   │   ├── queue.ts               # 任务模型、状态机、筛选、事件去重
│   │   │   ├── storage.ts             # 版本化白名单持久化、旧键迁移、错误状态
│   │   │   ├── useDownloadQueue.ts    # 队列视图状态（筛选/选择/取消/打开目录）
│   │   │   ├── useDownloadRunner.ts   # 预览拉取 + run_download_queue 编排
│   │   │   ├── useDownloadComposer.ts # 链接输入与批量入队
│   │   │   ├── useDownloadAuthSettings.ts # 下载目录/Cookie 来源设置
│   │   │   ├── DownloadPage.tsx       # 下载页容器
│   │   │   ├── DownloadQueue.tsx      # 队列列表与筛选栏
│   │   │   ├── TaskCard.tsx           # 单任务卡片（含补链/打开目录错误提示）
│   │   │   ├── TaskThumbnail.tsx      # 封面（IntersectionObserver 门控）
│   │   │   ├── nativeThumbnail.ts     # 原生封面请求合并与 Blob URL 生命周期
│   │   │   ├── media.ts               # 视频 ID 解析、封面回退、分辨率标签
│   │   │   ├── messages.ts            # 下载相关文案
│   │   │   ├── authMessages.ts        # 认证/错误码到用户文案的映射
│   │   │   ├── notify.ts              # 下载完成系统通知
│   │   │   ├── BatchLinksDialog.tsx   # 批量链接对话框
│   │   │   ├── DownloadComposer.tsx   # 链接输入组件
│   │   │   └── DownloadSettings.tsx   # 下载设置面板
│   │   ├── dependencies/              # 依赖管理页
│   │   │   ├── DependenciesPage.tsx
│   │   │   ├── ProgressRow.tsx
│   │   │   ├── useDependencies.ts
│   │   │   ├── messages.ts
│   │   │   └── types.ts
│   │   ├── settings/                  # 设置页（外观/桌面/语言）
│   │   │   ├── SettingsPage.tsx
│   │   │   ├── model.ts               # 偏好数据模型与 localStorage 键
│   │   │   ├── useAppearance.ts
│   │   │   └── useDesktopSettings.ts
│   │   └── shell/                     # 应用外壳
│   │       ├── AppSidebar.tsx         # 侧栏与窄窗抽屉
│   │       └── WindowControls.tsx     # 最小化/最大化/关闭控件
│   ├── hooks/use-mobile.ts            # 移动端视口判断
│   └── lib/
│       ├── utils.ts                   # shadcn 类名工具（cn）
│       ├── window.ts                  # 窗口辅助
│       └── i18n/                      # 国际化（见下）
│           ├── index.ts               # i18n 入口与语言匹配
│           ├── languages.ts           # 语言列表与匹配逻辑
│           ├── downloads.ts / settings.ts # 领域文案
│           └── shell/                 # 12 种语言：en/zh-Hans/zh-Hant/ja/ko/fr/de/es/pt/ru/ar/hi + types.ts
│
├── scripts/                           # 构建与工具脚本（Bun + TS）
│   ├── build-deb.ts                   # Linux .deb 打包（lite/full/ytdlp/ffmpeg）
│   ├── build-tauri-frontend.ts        # Tauri 构建前的前端构建（产物不变则保留 mtime）
│   ├── prepare-ffmpeg.ts              # 下载/校验/提取 FFmpeg 静态构建
│   ├── prepare-ytdlp.ts               # 准备并校验内置 yt-dlp
│   ├── bench-download-queue.ts        # 队列性能微基准
│   └── tsconfig.json                  # 脚本的 TS 配置
│
├── tests/                             # 前端测试（Bun test）
│   ├── download-media.test.ts
│   ├── download-queue.test.ts
│   ├── download-queue-storage.test.ts # 存储迁移/敏感链接/坏数据回归
│   ├── download-native-thumbnail.test.ts
│   └── download-auth-messages.test.ts
│
├── .github/workflows/
│   ├── ci.yml                         # PR/推送 CI（前端 + Rust + 跨平台 smoke）
│   └── release.yml                    # Linux Lite .deb 自动发布草稿
│
└── src-tauri/                         # Rust 后端
    ├── Cargo.toml / Cargo.lock        # crate 与依赖锁
    ├── tauri.conf.json                # 窗口/CSP/打包配置（生产 CSP 在此）
    ├── tauri.sidecar.conf.json        # 内置 yt-dlp 的打包配置
    ├── build.rs                       # tauri_build::build()
    ├── capabilities/default.json      # main 窗口最小权限
    ├── gen/schemas/                   # Tauri 生成的能力/ACL schema
    ├── icons/                         # 各平台图标
    ├── binaries/                      # 内置 yt-dlp、FFmpeg 归档（缓存，部分 gitignore）
    └── src/
        ├── main.rs                    # 可执行入口（调 lib::run）
        ├── lib.rs                     # 应用组装：插件、setup、窗口事件、命令注册
        ├── download.rs                # 下载编排：选项校验、子进程、进度解析、取消
        ├── download_auth.rs           # 下载目录/Cookie/浏览器检测与持久化
        ├── download_desktop.rs        # 已确认输出索引、按 id 复验、打开目录、原生封面
        ├── dependencies.rs            # yt-dlp 来源状态与通道切换
        ├── ffmpeg.rs                  # FFmpeg 来源状态与版本解析
        ├── release.rs                 # 发行标签/校验/在线操作默认拒绝
        ├── network.rs                 # 代理设置与连接测试
        ├── desktop.rs                 # 桌面设置持久化与系统集成命令
        ├── tray.rs / tray_language.rs # 托盘构建与多语言菜单
        └── window_size.rs             # 窗口尺寸记忆
```

### 前端存储键速查

| 键 | 位置 | 内容 |
|---|---|---|
| `qt-hook-download-queue-v1` | `localStorage` | 版本化白名单队列快照 |
| `qt-hook-download-queue` | `localStorage` | 旧键，迁移后删除 |
| `qt-hook-preferences` | `localStorage` | 下载/外观等前端偏好 |
| 界面语言/配色 | `localStorage` | 见 `src/features/settings/model.ts` |
| `desktop-settings.json` | Tauri `app_config_dir()` | 托盘/代理/硬件加速等权威设置（Rust） |
| `confirmed-download-outputs-v1.json` | Tauri `app_local_data_dir()` | 已确认下载输出索引（Rust） |

---

## 5. 环境配置步骤

### 5.1 前置依赖

| 工具 | 版本要求 | 说明 |
|---|---|---|
| Bun | `1.4.5`（CI 固定） | 前端包管理与脚本 |
| Rust | stable，支持 edition 2024（≥1.85） | 后端编译；CI 安装 `stable-<target>` |
| Tauri CLI | `2.x`（随 `@tauri-apps/cli`） | 一般通过 `bunx tauri` 调用 |
| Linux 系统包 | 见下 | 仅 Linux 编译需要 |

Linux 编译/运行所需开发包（CI 已安装，本地也需具备）：

```bash
sudo apt-get update
sudo apt-get install -y \
  libwebkit2gtk-4.1-dev libgtk-3-dev libayatana-appindicator3-dev \
  librsvg2-dev libxdo-dev libssl-dev build-essential pkg-config
```

> FFmpeg 构建脚本额外需要 `tar` 与 `xz-utils`。

### 5.2 安装与启动

```bash
# 1. 安装前端依赖（使用锁文件，保证可复现）
bun install --frozen-lockfile

# 2. 仅启动 Vite 前端开发服务器（端口 1420，strictPort）
bun run dev

# 3. 启动完整桌面应用（Vite + Tauri 原生窗口）
bun run tauri dev
```

开发服务器固定 `http://localhost:1420` 且 `strictPort: true`。若端口被占用，`tauri dev` 会因 Vite 项目锁退出——先关闭同项目的其它 `bun run dev` / `tauri dev` 实例，不要为绕过锁无条件加 `--bypass-lock`。

### 5.3 验证环境就绪

```bash
bun --version              # 期望 1.4.5
rustc --version
bunx tauri info            # 打印 Tauri 环境诊断
```

---

## 6. 开发流程规范

### 6.1 常用命令

| 命令 | 作用 |
|---|---|
| `bun run dev` | 启动 Vite 开发服务器 |
| `bun run tauri dev` | 启动桌面开发应用 |
| `bun run dev:bundled` | 用内置 yt-dlp 启动开发（先 `prepare-ytdlp.ts`） |
| `bun run build` | `tsc` 类型检查 + Vite 生产构建到 `dist/` |
| `bun run tauri build --debug --no-bundle` | Tauri debug 编译，不打安装包 |
| `bun run build:deb <lite\|full\|ytdlp\|ffmpeg>` | 构建指定类型 Linux `.deb` |
| `bun run prepare:ffmpeg` | 准备并校验本机架构 FFmpeg |
| `bun run bench:queue` | 运行队列性能微基准 |

### 6.2 质量门禁（提交前 / PR 必须通过）

前端：

```bash
bun test tests                                  # 前端单元测试
bun run --bun tsc -p scripts/tsconfig.json --noEmit  # 脚本类型检查
bun run build                                   # 前端类型检查 + 构建
git diff --check                                # 无空白错误
```

后端：

```bash
cargo fmt --manifest-path src-tauri/Cargo.toml --all -- --check
cargo test --locked --manifest-path src-tauri/Cargo.toml
cargo clippy --locked --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
```

> CI（`.github/workflows/ci.yml`）在 PR / 推送时自动执行以上全部，并在 Windows x64 / macOS arm64 runner 上做构建与启动 smoke。

### 6.3 代码约定

- **前端**：TypeScript `strict` + `noUnusedLocals`/`noUnusedParameters`；路径别名 `@/*` → `src/*`；组件按 feature 分目录；副作用与状态逻辑放 `use*` hook。
- **后端**：Rust edition 2024；`cargo fmt` 与 `clippy -D warnings` 必须零告警；I/O 写入使用临时文件 + 重命名原子替换；命令入口先 `require_main(window)` 限定主窗口。
- **IPC 契约**：Rust 命令参数为 snake_case，前端 `invoke` 传 camelCase（serde 默认映射），见第 8 节命令清单。
- **持久化安全**：新增落盘字段必须先加入 `storage.ts` 白名单并补回归测试；敏感/超长 URL 一律转 `needsLink`，不得静默丢任务。
- **不做的事**：不注册通用 filesystem/shell 插件；前端不持有可直接打开的输出路径；在线依赖安装/更新在签名就绪前保持默认拒绝。

### 6.4 分支与提交

- 功能开发在特性分支，PR 合入前 CI 全绿。
- 正式发布前更新 `src-tauri/tauri.conf.json` 的 `version`，并确保 git tag 与版本一致（见第 7 节）。

---

## 7. 部署流程说明

### 7.1 本地构建安装包

```bash
# Linux .deb 四种类型
bun run build:deb lite     # 无内置工具
bun run build:deb full     # 内置 yt-dlp + FFmpeg + FFprobe
bun run build:deb ytdlp    # 仅内置 yt-dlp
bun run build:deb ffmpeg   # 仅内置 FFmpeg + FFprobe

# 加 --debug 生成测试包；输出在 src-tauri/target/dist/
bun run build:deb lite -- --debug
```

| 构建类型 | 随包工具 | 包名/版本 |
|---|---|---|
| `lite` | 无 | 与 `full` 相同 Debian 包名与版本，同 Release 的两个附件 |
| `full` | yt-dlp + FFmpeg + FFprobe | 同上 |
| `ytdlp` | 仅 yt-dlp | — |
| `ffmpeg` | 仅 FFmpeg + FFprobe | — |

附件名与包内 `/usr/lib/QT-Hook/edition` 记录构建类型。Lite 与 Full 使用相同包名版本，可作为同一 GitHub Release 的两个附件。

### 7.2 交叉构建内置 yt-dlp

```bash
bun run scripts/prepare-ytdlp.ts <目标三元组>
bun run tauri build --config src-tauri/tauri.sidecar.conf.json --target <目标三元组>
```

内置程序名 `qt-hook-yt-dlp`（Windows 带 `.exe`）。

### 7.3 CI 自动发布（Linux Lite）

`.github/workflows/release.yml` 在 Ubuntu 24.04 的 amd64 与 arm64 原生 runner 上并行构建 Lite `.deb`：安装系统依赖 → 恢复 Cargo 缓存 → 运行测试 → 校验包版本/架构/内容。两架构均成功后，创建含安装包与 `SHA256SUMS` 的 GitHub Release 草稿。带 `-beta` 等预发布后缀的标签标记为 Pre-release。

正式发布步骤：

```bash
# 1. 更新 src-tauri/tauri.conf.json 的 version 并提交
# 2. 推送分支与标签（标签与版本一致）
git push origin main
git tag v0.1.3
git push origin v0.1.3
# 3. 在 GitHub Releases 检查草稿，确认两架构安装包后 Publish release
```

用户下载后可用 `sha256sum --ignore-missing -c SHA256SUMS` 校验。工作流使用内置 `GITHUB_TOKEN`，仓库需启用 Actions 并允许发布任务的 `contents: write` 权限。当前自动发布仅含 Lite；Full 内置 GPL FFmpeg 的分发合规确认后再纳入。

### 7.4 PR CI（验证，不发布）

`.github/workflows/ci.yml`：

- **frontend job**（ubuntu-24.04）：`bun install --frozen-lockfile` → `bun test tests` → 脚本 tsc + `bun run build`。
- **native job**（matrix：linux-x64 / windows-x64 / macos-arm64）：安装平台依赖 → 固定 Rust toolchain → `cargo fmt --check` → 前端构建 → `cargo test --locked` → `cargo clippy -D warnings`；非 Linux 额外构建安装包并做最小安装/启动 smoke，产物上传为 7 天短期 artifact。
- Windows/macOS 仅验证，不改变 Linux 正式发布范围。

---

## 8. IPC 命令清单

前端通过 `@tauri-apps/api/core` 的 `invoke` 调用，命令在 `src-tauri/src/lib.rs` 的 `tauri::generate_handler!` 注册。参数名以 camelCase 传入。

| Command | 模块 | 作用 |
|---|---|---|
| `get_download_preview` | download.rs | 拉取视频元数据（标题/封面/时长/格式） |
| `run_download_queue` | download.rs | 串行执行下载批次，通过 `Channel` 回传进度/结果 |
| `cancel_download` | download.rs | 取消指定任务 |
| `get_download_auth_settings` | download_auth.rs | 读取下载目录/Cookie 来源设置 |
| `save_download_auth_settings` | download_auth.rs | 保存下载认证设置 |
| `reset_download_auth_settings` | download_auth.rs | 重置下载认证设置 |
| `detect_download_browsers` | download_auth.rs | 检测可用浏览器与配置文件 |
| `pick_download_cookie_file` | download_auth.rs | 选择 Cookie 文件 |
| `pick_download_directory` | download_auth.rs | 选择下载目录 |
| `paste_download_link` | download_desktop.rs | 读取剪贴板链接 |
| `get_youtube_cover` | download_desktop.rs | 原生获取封面字节流 |
| `open_download_folder` | download_desktop.rs | 按任务 id 打开已确认输出所在目录 |
| `open_download_directory` | download_desktop.rs | 打开当前下载目录 |
| `get_ytdlp_status` | dependencies.rs | yt-dlp 来源状态 |
| `check_ytdlp_stable_update` | dependencies.rs | 检查 yt-dlp 更新（默认拒绝在线操作） |
| `install_ytdlp_stable` | dependencies.rs | 安装 yt-dlp 稳定版（默认拒绝） |
| `set_ytdlp_channel` | dependencies.rs | 切换 yt-dlp 通道（bundled/stable） |
| `get_dependency_source` | dependencies.rs | 获取依赖来源 |
| `set_dependency_source` | dependencies.rs | 设置依赖来源 |
| `install_ffmpeg` | ffmpeg.rs | 安装 FFmpeg（默认拒绝在线操作） |
| `check_ffmpeg_update` | ffmpeg.rs | 检查 FFmpeg 更新（默认拒绝） |
| `desktop_settings` | desktop.rs | 读取桌面设置快照 |
| `save_desktop_settings` | desktop.rs | 保存桌面设置（代理/托盘/硬件加速等） |
| `set_launch_at_startup` | desktop.rs | 设置开机自启并返回系统实际状态 |
| `test_connection` | desktop.rs | 网络连通性测试，返回毫秒耗时 |
| `save_tray_language` | tray_language.rs | 保存托盘菜单语言 |

调用示例：

```ts
import { invoke } from "@tauri-apps/api/core";

const ms = await invoke<number>("test_connection", {
  allowLocalNetwork: true,
  keepAwake: false,
});
await invoke("open_download_folder", { id: task.id });
```

---

## 9. 常见问题排查指南

| 现象 | 可能原因 | 排查 / 解决 |
|---|---|---|
| `tauri dev` 启动即退出，提示 Vite 锁冲突 | 端口 1420 被同项目其它实例占用 | 关闭已运行的 `bun run dev` / `tauri dev`；不要无条件 `--bypass-lock` |
| Linux 白屏 / 绘制异常 | WebKit GPU 驱动问题 | 终端运行 `tauri-hook --disable-hardware-acceleration`（仅本次启动，强制显示主窗口）；或在设置中开启「禁用硬件加速」后重启 |
| Linux 托盘不可见 | 桌面缺少 StatusNotifier / AppIndicator 服务 | 查看启动日志 `QT-Hook tray unavailable`；确认桌面托盘服务可用；无托盘时窗口仍可运行，但托盘相关选项被禁用 |
| 下载完成后「打开文件夹」失败，提示输出不可用 | 输出文件丢失、被替换或为符号链接；索引指纹复验未通过 | 确认下载目录文件仍在且未被移动/改名；Rust 只信任已确认索引，前端路径不用于恢复权限 |
| 重启后任务链接丢失、要求补录 | URL 含凭据/签名/hash 或超过 8192 字符，按安全策略不落盘 | 正常行为，补录链接即可继续；不要为保留链接而绕过白名单 |
| 切换同分辨率不同格式重启后丢失 | `selectedFormatId` 未匹配有效预览选项 | 仅匹配已知格式 id 的选择会持久化；见 `storage.ts` 的 `knownSelectedFormatId` |
| 前端类型错误 | TS strict / 未用变量 | 先跑 `bun run build`，看第一条错误；检查 `noUnusedLocals` |
| Rust clippy 告警 | 严格门禁 `-D warnings` | 修复告警；未使用依赖会触发 `cargo::unused_dependencies`，应从 `Cargo.toml` 移除 |
| `cargo test` 偶发 `yt_dlp_unavailable` | 高负载下子进程 `spawn()` 瞬时失败（如与前端构建并发） | 单独/串行重跑通常稳定通过；CI 中前端与 Rust 测试分属不同 job 不并发 |
| 连接测试失败 | 代理/DNS/超时/HTTP 状态 | 区分错误类型；检查系统代理与访问 `example.com:443` 能力；关闭「允许本地网络」时会过滤非公网 DNS 解析结果 |
| `bun run build:deb full` 失败 | 缺 `tar`/`xz-utils` 或 FFmpeg 校验不符 | 安装 `tar xz-utils`；核对 `scripts/prepare-ffmpeg.ts` 中的发行标签与 SHA-256 |
| 改动 Rust 代码后前端无变化 | 未重新编译原生端 | 重新 `bun run tauri dev` 或 `tauri build`；Vite 只热更新前端 |

---

## 10. 已知范围与约束

- 设置中的系统集成项（自启、托盘、网络测试）为桌面专属，浏览器预览会禁用。
- 正式发布仅 Linux；Windows/macOS 仅 CI 验证，不扩大发布范围。
- 界面固定深色主题，主方向 `ltr`（含阿拉伯语），避免侧栏与窗口控件镜像。
- 自动启动、托盘、硬件加速的权威状态来自 Rust 与桌面设置文件，不能仅凭 `localStorage` 判断。
- 本仓库不包含 Next.js；工作区规则中关于 `node_modules/next/dist/docs/` 的提示仅适用于另一工作区 `Next-web`，与本项目无关。

---

## 11. 附录：相关参考实现

- 下载编排参考 Youwee：[download.rs](https://github.com/vanloctech/youwee/blob/c315aa60fff3beae52e1308224432e4701bfb267/src-tauri/src/commands/download.rs)
- Firefox 连接设置（自动/直连/手动代理交互）
- Clash Verge Rev 桌面集成（自启与静默启动分离、读取系统实际状态）
- VS Code GPU 排障设置与启动参数
- PowerToys Awake（任务结束恢复系统电源行为）

---

*文档维护：修改架构、命令、存储键或构建流程时，请同步更新本文档对应章节，保持与代码一致。*
