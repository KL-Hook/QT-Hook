# 架构设计（architecture）

- 用途：描述系统分层、模块职责、数据流与关键技术选型，帮助新成员快速定位代码。
- 维护人：`@KL-Hook` / 后端负责人
- 更新周期：模块增删、依赖升级、数据流变化时**随代码 PR 同步更新**。
- 命名：`<module>-design.md`

## 编写要求

- 架构图与代码路径一一对应，图中模块必须能在仓库中找到目录或文件。
- 数据流写清“谁发起、经过哪些模块、落到哪里”，而不是只画方框。
- 记录约束与取舍（例如 MSI 版本号限制、Linux 仅 AppImage 支持自动更新）。
- 重大取舍同时新增一条 ADR 到 `../decisions/`。

## 当前架构速览

- 前端：`src/`（React 19 + TypeScript + Vite），按 `features/<功能>/` 划分。
- 后端：`src-tauri/src/`，命令在 `lib.rs` 注册，核心模块：
  - `download.rs`：下载编排与子进程进度
  - `dependencies.rs` / `ffmpeg.rs`：依赖来源解析、下载与校验
  - `release.rs`：带 SHA-256 校验的资产下载
  - `network.rs`、`desktop.rs`、`tray.rs`：网络与桌面集成
- 通信：Tauri IPC `invoke` + `Channel` 推送进度。
- 更新：GitHub Releases + `latest.json`，签名校验，配置见 `src-tauri/tauri.conf.json`。

## 文档模板

```markdown
# <模块> 架构设计

- 文档版本：1.0
- 状态：草稿
- 负责人：
- 适用应用版本：
- 关联代码：

## 1. 背景与目标
## 2. 总体结构（图 + 代码路径）
## 3. 模块职责与边界
## 4. 核心数据流 / 时序
## 5. 关键设计与约束
## 6. 失败与降级策略
## 7. 平台差异
## 8. 修订记录
```

## 文档索引

| 文档 | 说明 | 版本 | 更新日期 |
| --- | --- | --- | --- |
| 暂无 | | | |
