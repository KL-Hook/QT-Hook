# 变更记录（CHANGELOG）

- 文档版本：2.0
- 状态：已发布
- 负责人：@KL-Hook
- 创建日期：2026-12-11
- 最近更新：2026-12-12
- 适用应用版本：0.1.5
- 关联代码：仓库 `KL-Hook/QT-Hook`

本文件记录 QT-Hook 各版本的用户可感知变更。格式遵循 [Keep a Changelog](https://keepachangelog.com/zh-CN/1.1.0/)，版本号遵循 [SemVer](https://semver.org/lang/zh-CN/)。

**维护约定**：
- 每次发版必须更新本文件，并与代码改动放在同一 PR。
- 尚未发布的变更记入 `未发布（Unreleased）`，发版时再移动到对应版本号下并补发布日期。
- 条目面向「用户 / 开发者可感知的变化」，不记录纯内部重构；每条写清**具体内容、影响范围、注意事项**。

## 变更分类说明

| 分类 | 含义 |
| --- | --- |
| 新增功能 | 引入此前没有的能力、界面或命令 |
| 功能优化 | 对已有能力的行为、性能、体验改进（非缺陷修复） |
| 问题修复 | 修复缺陷、异常或错误行为 |
| 破坏性变更 | 导致旧用法 / 旧版本不再兼容的变更，升级需额外操作 |
| 其他变更 | 文档、构建、发布流程、依赖与兼容性说明等 |

---

## [未发布（Unreleased）]

暂无。

## [0.1.5] - 2026-12-12

### 新增功能

- **工具管理**：支持安装、卸载和配置工具。

- **播放列表 / 合集批量下载**：下载页新增播放列表解析与导入能力，支持粘贴播放列表、合集或 UP 主空间链接，预览条目后批量加入队列。
  - 影响范围：前端新增 `PlaylistDialog.tsx`、`playlist.ts`，后端 `download.rs` 新增 `get_playlist_preview` 等命令（在 `lib.rs` 注册）。
  - 注意事项：替代原「批量链接对话框」（`BatchLinksDialog.tsx` 已移除），批量入口统一走播放列表流程。

- **Windows 安装界面多语言**：NSIS 安装器（`-setup.exe`）启动时提供语言选择，默认简体中文，可切换繁体中文 / 英文；MSI 安装包按系统区域设置自动显示中文或英文。
  - 影响范围：`src-tauri/tauri.conf.json` 的 `bundle.windows`（`nsis.languages`、`wix.language`）。
  - 注意事项：仅影响新构建的安装包，已安装的旧包界面语言不变。

- **版本号一键同步脚本**：新增 `bun run version:bump <版本号>`，同步更新 `package.json`、`tauri.conf.json`、`Cargo.toml`、`Cargo.lock` 中的版本号；支持 `--dry-run` 预览。
  - 影响范围：新增 `scripts/bump-version.ts`，`package.json` 增加 `version:bump` 命令。
  - 注意事项：同版本可重复执行；四处版本不一致会停止，且会预检 MSI 的数字后缀限制。CI 要求标签名和其指向的提交均与本次构建匹配。

### 功能优化

- **托管依赖安装**：合并重复的下载进度，未知总大小时仅发送一次不定进度；下载完毕后才进入摘要校验。FFmpeg 解压与可执行文件检测移到阻塞线程，yt-dlp 在替换现有文件前先验证候选程序。

- **下载进度事件合并**：高频进度事件在前端按时间窗口合并（`eventCoalescer.ts`），降低大队列下的界面重渲染频率。
  - 影响范围：下载队列进度显示；新增 `tests/download-event-coalescer.test.ts`。

- **合集补全有界并发**：B 站合集完整列表抓取采用有界并发（上限 4），降低触发平台限流（HTTP 412）的概率；抓取失败的合集保留已获取的部分条目，并在界面提示警告。
  - 影响范围：播放列表导入的完整性与稳定性；新增 `tests/download-playlist.test.ts`。

- **下载队列列表**：媒体预览最多同时运行 3 个请求，失效请求结束后才释放槽位；批量清晰度只应用于允许修改的选中任务。

- **UP 主合集与系列分页**：后续页复用短期内存快照，减少重复抓取；返回首页重新解析，普通投稿列表不变。

### 问题修复

- **队列恢复与暂停**：新版队列记录损坏时，可从仍存在的旧版记录迁移；暂停后的状态以当前下载批次的事件为准，避免迟到的暂停响应覆盖已重新启动的任务。

- **下载产物区分与完整性**：新下载文件名包含请求质量与实际格式，减少不同画质互相命中同名文件的情况；分片重试耗尽时任务失败，不再静默跳过缺失分片。既有文件不改名，旧模板的断点文件不会自动迁移。

- **播放列表请求竞态**：修复关闭弹窗或发起新请求后，旧请求响应回写导致的列表错乱。
  - 影响范围：播放列表预览与导入。

---

## [0.1.3] - 2026-12-11

- 提交：`72c6177`（chore: initial import QT-Hook 0.1.3）· 新仓库 [`KL-Hook/QT-Hook`](https://github.com/KL-Hook/QT-Hook) · tag `v0.1.3`

### 破坏性变更

- **应用内更新地址迁移**：更新源从旧仓库迁移至 `KL-Hook/QT-Hook`，更新地址与签名公钥写死在安装包内。
  - 影响范围：**0.1.2 及更早版本的应用内自动更新**。
  - 注意事项：这些旧版本无法自动检测到新版本，需**手动下载并安装一次 0.1.3 或更高版本**，之后即可恢复应用内自动更新。deb 与 dmg 用户本就走手动安装，不受影响。

### 其他变更

- **源码与发布仓库统一迁移**至 `KL-Hook/QT-Hook`。
  - 影响范围：源码克隆地址、Release 下载地址、文档中的仓库链接。
- **仓库重建为无历史根提交**，移除开发过程文档。
  - 影响范围：0.1.3 之前的 Git 提交历史不再可追溯；本次发布对应提交 `chore: initial import QT-Hook 0.1.3`，tag `v0.1.3`。

---

## [0.1.2] - 2026-12-11

- 提交：`5451ec3`（fix: resolve managed FFmpeg path mismatch on Windows）· 旧仓库 [`KL-Hook/tauri-hook`](https://github.com/KL-Hook/tauri-hook) · tag `v0.1.2`

### 问题修复

- **Windows 托管 FFmpeg 路径不一致**：修复安装目录与读取目录不一致导致的「找不到符合设置的单文件」错误。
  - 影响范围：Windows 平台使用「托管（稳定版）」来源的 FFmpeg。
- **兼容旧安装位置**：保留对旧版 FFmpeg 安装位置的识别。
  - 注意事项：已安装过 FFmpeg 的用户升级后**无需重装**，可平滑过渡。

---

## [0.1.1] - 2026-12-11

- 提交：`4f9ac4e`（feat: add auto-update and fix cross-platform dependency handling）· 旧仓库 [`KL-Hook/tauri-hook`](https://github.com/KL-Hook/tauri-hook) · tag `v0.1.1`
- 本版为**首个正式版本**，累积此前 `0.1.0-beta` 预发布阶段的视频下载、依赖管理、任务管理、多语言等核心能力。

### 新增功能

- **应用内自动更新**：设置页新增「检查更新 → 下载安装 → 重启」能力。
  - 影响范围：Windows（NSIS）与 Linux AppImage。
  - 注意事项：基于 GitHub Releases + `latest.json` 清单与签名校验；deb 用户请用 `apt` 手动升级，dmg 用户请替换应用程序。

### 问题修复

- **Linux 托管 FFmpeg 安装失败**：修复解压后缺少执行权限导致的安装失败。
  - 影响范围：Linux 平台托管 FFmpeg。
- **Windows 系统 FFmpeg 无法识别**：修复因强制要求同目录存在 `ffprobe` 而无法识别系统 FFmpeg 的问题。
  - 影响范围：Windows 平台使用「系统」来源的 FFmpeg。
- **依赖下载反馈异常**：修复依赖下载缺少进度反馈，以及未安装完成却显示版本号的问题。
  - 影响范围：依赖管理界面的状态展示。
- **移除 Content-Length 误报校验**：不再依据 `Content-Length` 做下载完整性判断，避免误报。
  - 注意事项：完整性仍由 **SHA-256** 校验保障，安全性不降低。

### 功能优化

- **系统依赖路径改为 GitHub 链接**：依赖获取路径统一指向 GitHub 发布地址。
  - 影响范围：依赖下载与更新。

### 其他变更

- **版本号改为数字形式**：采用 `0.1.1` 这类纯数字版本号。
  - 影响范围：Windows MSI 打包。
  - 注意事项：MSI 要求版本号为数字形式（预发布标识须为纯数字且 ≤ 65535）。
- **产品名统一为 QT-Hook**：统一各处的应用展示名称。
  - 影响范围：安装包、窗口标题、产品标识。

---

## 版本链接

- [未发布（Unreleased）](https://github.com/KL-Hook/QT-Hook/compare/v0.1.3...HEAD)
- [0.1.3](https://github.com/KL-Hook/QT-Hook/releases/tag/v0.1.3)（新仓库 `KL-Hook/QT-Hook`）
- [0.1.2](https://github.com/KL-Hook/tauri-hook/releases/tag/v0.1.2)（旧仓库 `KL-Hook/tauri-hook`，含 Release）
- [0.1.1](https://github.com/KL-Hook/tauri-hook/releases/tag/v0.1.1)（旧仓库 `KL-Hook/tauri-hook`）

## 历史与溯源

- **0.1.1 – 0.1.2**：开发于旧仓库 [`KL-Hook/tauri-hook`](https://github.com/KL-Hook/tauri-hook)，含 `0.1.0-beta` 系列预发布；完整提交历史（2026-12-07 `Initial commit` → 2026-12-11 `v0.1.2`，共 26 个提交）保留在该仓库，可逐条追溯。
- **0.1.3 起**：迁移至新仓库 [`KL-Hook/QT-Hook`](https://github.com/KL-Hook/QT-Hook)，重建为无历史根提交（`72c6177`）。旧仓库历史**未并入**新仓库，仍完整保留于 `KL-Hook/tauri-hook`，其 `v0.1.1` / `v0.1.2` 标签与 `v0.1.2` Release 均可访问。
