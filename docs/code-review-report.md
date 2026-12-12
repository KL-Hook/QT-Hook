# 代码优化与跨平台兼容性检查报告

- 文档版本：1.0
- 状态：已发布
- 负责人：@KL-Hook
- 检查日期：2026-12-12
- 适用代码：检查时的 QT-Hook 工作区（基于 0.1.3，含 0.1.4 开发改动）
- 检查方式：质量工具实测与静态代码检查

> 本报告保留检查当时的结果，不作为当前状态或发布流程的依据。已落地的变化见[变更记录](changelog/CHANGELOG.md)，现行发布与验收流程见[部署指南](deployment/README.md)和[测试策略](testing/README.md)。

---

## 一、检查范围与方法

| 维度 | 范围 | 方法 |
| --- | --- | --- |
| 代码优化 | `src-tauri/src/*.rs`（13 个文件，约 6857 行）、`src/**/*.{ts,tsx}`、`scripts/*.ts`、配置文件 | 静态扫描 + `clippy` / `tsc` 实测 |
| 跨平台兼容性 | 平台条件编译、路径/换行处理、子进程调用、CI 三平台构建、打包与更新链路 | 静态分析 + CI 配置审查 |
| 功能正确性基线 | Rust + 前端单元测试 | `cargo test` / `bun test` 实测 |

**验证边界（重要）**：本次检查在 **Linux 本机**执行。Windows / macOS 的兼容性结论来自**静态分析与 CI 配置审查**，未在真实 Windows / macOS 机器上运行验证。标注为「静态推断」的条目建议实机复核后再修改。

---

## 二、客观质量门禁结果（实测）

以下为本次实际运行项目自带质量工具的结果，代表**当前代码的真实状态**：

| 检查项 | 命令 | 结果 | 结论 |
| --- | --- | --- | --- |
| Rust 格式 | `cargo fmt --all -- --check` | 无输出 | ✅ 无格式问题 |
| Rust 规范 | `cargo clippy --locked --all-targets -- -D warnings` | 编译通过 | ✅ 0 警告（无未使用导入/变量、无规范问题） |
| Rust 测试 | `cargo test --locked` | **69 passed / 0 failed** | ✅ 全部通过 |
| 前端类型 | `bun run typecheck`（含 scripts/tsconfig） | 无输出 | ✅ 无类型错误 |
| 前端测试 | `bun test tests` | **49 passed / 0 failed**（7 个测试文件） | ✅ 全部通过 |

> 结论：项目当前**无编译级错误、无 clippy 规范告警、无未使用导入/变量导致的失败、测试全绿**。下文列出的均为「可优化点 / 潜在风险」，而非现存故障；现有功能在本机验证为正常。

---

## 三、高优先级问题

### 3.1 已实测确认（可信度高，可直接修复）

| # | 位置 | 类别 | 问题 | 修复方案 |
| --- | --- | --- | --- | --- |
| H1 | `scripts/prepare-ffmpeg.ts:75` | 兼容性 | Windows 下校验 `${name} version `（即 `ffmpeg.exe version `），但 `ffmpeg -version` 实际输出为 `ffmpeg version `，校验必失败，导致 Windows 手动准备 FFmpeg 时报「verification failed」。 | 校验前缀用去除扩展名的程序名：`name.replace(/\.exe$/i, "")`，可执行文件路径仍保留 `.exe`。 |
| H2 | `scripts/bump-version.ts:52-82` | 兼容性 | ① CRLF 工作区中 `Cargo.lock` 行尾含 `\r`，`lines[i] !== 'name = "tauri-hook"'` 严格比较失配；② 逐文件写入，若中途抛错会留下「半更新」状态。 | ① 兼容 LF/CRLF 并保留原换行风格；② 先读取并计算全部变更，全部成功后再统一写入。 |

### 3.2 静态推断（建议实机/复核后修复）

| # | 位置 | 类别 | 问题 | 修复方案 |
| --- | --- | --- | --- | --- |
| H3 | `src-tauri/src/download.rs:1568-1622` | 兼容性 | B 站番剧/空间/视频 API 使用的 `PlaylistClient` 未经过 `network::apply_proxy`，代理设置对这些请求被绕过（仅 yt-dlp 回退路径走了代理）。 | 客户端构建时接收代理配置并调用 `apply_proxy`；代理变更时重建或按配置缓存客户端。 |
| H4 | `src-tauri/src/release.rs:62-70` | 兼容性 | Windows 下 `atomic_commit` 先 `remove_file` 再重命名，第二步失败会丢失旧文件，且替换窗口期目标不存在，与「原子」语义不符。 | 使用支持覆盖的替换原语；目录更新采用「备份→替换→失败回滚」。 |
| H5 | `src-tauri/src/ffmpeg.rs:24-37` | 兼容性 | FFmpeg 资产选择只有 Windows / aarch64 / 默认 Linux 分支，macOS 会落入 Linux 分支，下载后无法执行。 | 增加 macOS 专用资产与哈希；若暂不支持 macOS 托管安装，条件编译禁用该命令并明确返回「不支持」，仅允许系统 FFmpeg。 |
| H6 | `.github/workflows/ci.yml:143-222` + `tauri.release.conf.json` | 兼容性 | 普通 push/PR 也启用 `createUpdaterArtifacts` 并强制要求 `.sig`，而 fork PR 读不到签名 secrets，外部贡献者 CI 必红。 | 普通 PR 只构建未签名包；仅 tag/发布任务启用 updater 产物、注入私钥并校验签名。 |
| H7 | `tauri.conf.json:66-75` + `ci.yml:327-337` | 兼容性 | deb/AppImage/Flatpak 共用 updater，但 manifest 的 `linux-x86_64` 恒为 AppImage。deb 更新器会按 deb 处理 AppImage 而失败；Flatpak 只读运行时也无法用 AppImage 替换。 | 仅对 AppImage 启用内置更新；deb/Flatpak 引导用各自包管理器更新。 |
| H8 | `ci.yml:241-245,313-345` + `tauri.conf.json:66-75` | 兼容性 | macOS 仅构建 DMG、未生成/上传 updater 签名，manifest 无 `darwin-*`；且 DMG 用 ad-hoc 签名、无公证，Gatekeeper 可能拦截（尤其 Apple Silicon）。 | ① 若支持 mac 更新：发布 `.app.tar.gz`+`.sig` 并补 darwin 映射；否则 mac 禁用更新入口。② 发布用 Developer ID 签名 + `notarytool` 公证。 |
| H9 | `src/features/updates/UpdateSection.tsx:53-76` + `App.tsx:92-98` | 优化 | 更新状态存于 `UpdateSection`，离开设置页即卸载，下载进度/结果丢失，返回后可能重复发起。 | 将更新状态机提升到 `App` 或常驻 hook，页面卸载仅取消 UI 订阅，不丢失原生操作状态。 |
| H10 | `src/features/downloads/DownloadPage.tsx:57-66` + `queue.ts:6` | 优化 | 队列上限 1000 项，所有任务直接挂载 `TaskCard`，进度更新重建整组元素，DOM 与协调成本高。 | 引入窗口化/虚拟列表，仅挂载视口附近任务；筛选/全选仍基于完整数据。 |

---

## 四、中优先级优化项

### Rust 后端

| 位置 | 类别 | 问题 | 建议 |
| --- | --- | --- | --- |
| `download.rs:2067-2154` | 优化 | 缺 FFmpeg 时仅拦截音频/MKV，MP4/WebM 的 `format_id`、字幕、元数据选项被静默丢弃。 | 集中计算 `needs_ffmpeg`（音频/MKV/精确 format/字幕/元数据），缺失时返回 `ffmpeg_required`，不静默降级。 |
| `ffmpeg.rs:108-223`、`release.rs:26-50` | 优化 | 下载后在异步执行器上同步解压/写盘，阻塞其他 IPC。 | 校验、解压、复制、探测移入 `spawn_blocking`；文件写入用异步或专用阻塞线程。 |
| `release.rs:57-59`、`ffmpeg.rs:202-221` | 优化 | 临时归档用 `keep` 转持久，失败路径泄漏大文件。 | 用 RAII/TempPath 守卫，成功才解除清理。 |
| `dependencies.rs:477-536` 等 | 兼容性 | 系统 FFmpeg 仅验 `ffmpeg -version`，未验同目录 `ffprobe`，拆分安装会被误判可用。 | Ready 前同时探测配套 ffprobe。 |
| `dependencies.rs:176-221` | 优化 | 更新检查与安装重复实现客户端构建/元数据/校验逻辑。 | 抽取「获取并校验固定 yt-dlp 资产」共享辅助函数。 |
| `dependencies.rs:425-558` | 优化 | 系统来源串行探测无总时间预算，损坏/挂起二进制拉长状态请求。 | 设统一截止时间，按路径缓存探测结果。 |
| `download_desktop.rs:141-179` | 优化 | 每完成任务全量序列化索引并 fsync，淘汰时重复序列化 VecDeque。 | 复用内存索引，批量/按需持久化。 |
| `download.rs:1197-1226` | 优化 | `run_bounded` 按批次等待最慢任务，存在队头阻塞；`JoinError` 直接 panic。 | 改为「完成一个补一个」；Join 错误转结果错误并降级为 warning。 |
| `release.rs:1-2` | 优化 | 模块级 `allow(dead_code)` 屏蔽整文件死代码诊断。 | 移除模块级豁免，逐项窄范围标注；测试专用辅助移入测试模块。 |

### 前端

| 位置 | 类别 | 问题 | 建议 |
| --- | --- | --- | --- |
| `useDownloadComposer.ts:49-196` | 优化 | 去重/容量检查基于渲染闭包中的 `queue`，与追加非原子，并发下可能重复或超限。 | 用 `useReducer`/统一队列事务，基于最新状态原子完成校验+追加。 |
| `useDownloadComposer.ts:185-196`、`PlaylistDialog` | 优化 | 播放列表添加失败仅设弹窗外 `linkError`，弹窗内无反馈。 | 弹窗内增加自身错误状态。 |
| `useDependencies.ts:113,156` | 优化 | 每个原生进度事件直接 `setState`，相同百分比也触发整页重渲染。 | 复用事件合并（50ms/rAF），跳过相同阶段+百分比。 |
| `DependenciesPage.tsx:28,180-188` | 优化 | `locked` 未含 `checkingFfmpegUpdate`，FFmpeg 更新检查可重复/并发。 | 纳入统一互斥，并用 ref 防重入。 |
| `queue.ts:82-85`、`useDownloadRunner.ts:70-78` | 优化 | 预览筛选未排除 `submitted`/`running`，下载中仍可能重复预览。 | 排除已提交/运行中任务。 |
| `TaskThumbnail.tsx:37-42` vs `playlist.ts:49-58` | 优化 | 时长格式化两处重复且行为不一致（3661s 一处显示 `61:01`，另一处 `1:01:01`）。 | 提取共享时长格式化函数并统一规则，补边界测试。 |
| `settings/model.ts:98-100` | 优化 | 恢复设置时空字幕语言被替换为默认值，重启后行为改变。 | 仅字段缺失/类型错误时用默认值，保留合法空串。 |
| `useAppearance.ts:21-24`、`languages.ts:22` | 兼容性 | 已支持阿拉伯语，但根节点恒为 `ltr`，无 RTL。 | 按语言设置 `dir`，检查侧栏/弹窗方向样式。 |
| `TaskThumbnail.tsx:35-46` + `tauri.conf.json:32-38` | 兼容性 | 预览允许任意媒体站缩略图，但生产 CSP 仅放行少数域，其他站缩略图被拦截。 | 缩略图域做明确白名单，或统一走原生源获取。 |
| `components/ui/sidebar.tsx:59-92` | 兼容性 | 仅写 `document.cookie` 且无读取逻辑，Tauri 自定义协议下 Cookie 持久化不可靠。 | 改用带异常保护的 `localStorage` 懒初始化。 |
| `languages.ts:28-46` | 兼容性 | 裸 `zh` 不匹配任何项回退英文。 | 裸 `zh` 默认映射 `zh-Hans`，补大小写/下划线测试。 |
| `playlist.ts:65-68`、`PlaylistDialog.tsx:113-115` | 优化 | 跨页告警不去重且用文本作 key，可能重复 key。 | 按文本稳定去重或提供稳定 ID。 |

### 脚本 / CI / 配置

| 位置 | 类别 | 问题 | 建议 |
| --- | --- | --- | --- |
| `prepare-ffmpeg.ts:26,67` | 兼容性 | Windows 资产是 zip，LICENSE 却恒用 `-xJf`（xz），依赖 tar 宽松处理。 | 按资产类型分支：zip 用 `-xOf`，tar.xz 用 `-xJOf`。 |
| `prepare-ffmpeg.ts:5,58-75`、`prepare-ytdlp.ts` | 兼容性 | 交叉准备时直接执行目标平台二进制，宿主无法运行会失败。 | 区分宿主/目标三元组，交叉准备只下载校验解包，执行验证放原生 runner。 |
| `package.json:18-19` + `prepare-ytdlp.ts` | 兼容性 | `build:bundled` 先准备宿主 yt-dlp，交叉 `--target` 时 sidecar 架构不符。 | 包装脚本统一解析 target 并同时传递；不支持交叉时显式拒绝。 |
| `ci.yml:46-55` + `bump-version.ts` | 优化 | tag 仅与 `tauri.conf.json` 比对，未核对 package/Cargo 多处。 | tag 检查断言多处版本一致且等于标签。 |
| `ci.yml:163-202` | 兼容性 | Flatpak 仅 tag/手动构建，PR 不验证重打包逻辑。 | PR/定期任务常态执行 Flatpak 检查，缓存 GNOME runtime。 |
| `ci.yml:78-94,153-162` | 兼容性 | Linux 资产名 `QT-Hook-Linux.*` 不带架构，ARM 用户易误下。 | 资产名加架构；若支持 ARM，加 aarch64 runner 与 `linux-aarch64` 映射。 |
| `build-deb.ts:25,37-64` | 优化 | 非 lite profile 把随机 `mkdtemp` 路径写入配置，Cargo 缓存复用失效。 | 用按 target/profile 的持久稳定路径。 |

---

## 五、低优先级与风格建议

- 两个 `prepare-*.ts` 的下载、哈希、临时文件逻辑可提取共享。
- `src-tauri/Cargo.toml:4-5` 占位描述/作者信息可完善。
- 前端 `lib/i18n/downloads.ts:27-34` 存在未使用文案键，`DownloadComposer.tsx:11` 的 `formats = mediaFormats` 别名可去。
- Rust 少量多级路径写在单个 `join` 字符串、若干可避免的 `clone`/字符串分配，可随相关改动整理。

---

## 六、功能一致性验证说明

- 本次为**检查 + 报告**，**未修改任何源代码**，因此现有功能保持原状。
- 当前功能正确性已由实测基线证明：`cargo test` 69 通过、`bun test` 49 通过、`clippy`/`tsc` 零告警。
- 报告中所有优化/修复方案均以「**不改变外部可感知行为**」为原则设计；其中标注「静态推断」的跨平台项，建议在对应平台实机复核后再实施。
- 若进入实施阶段，建议流程：先记录上述测试基线 → 单项小步修改 → 每步复跑 `cargo clippy/test` 与 `bun typecheck/test` → 跨平台项在 CI 三平台矩阵验证，确保修改前后功能逻辑一致。

---

## 七、优先级行动建议

1. **立即修复（已实测、低风险）**：H1（Windows FFmpeg 校验）、H2（版本脚本 CRLF/半更新）。
2. **发布链路优先（影响可安装/可更新）**：H6（fork PR secrets）、H7（deb/Flatpak 更新）、H8（mac 更新与公证）。
3. **正确性优先**：H3（B 站代理）、H4（Windows 原子替换）、H5（mac FFmpeg 资产）、`needs_ffmpeg` 集中判断。
4. **体验/性能**：H9（更新状态提升）、H10（列表虚拟化）、时长格式化统一、依赖进度事件合并。
5. **测试补强**：为 `useDownloadRunner`/`useDownloadComposer`/更新页卸载/RTL/系统语言/空字幕恢复补交互测试；为「无 FFmpeg + 精确格式」「代理模式」补参数与网络行为测试。
