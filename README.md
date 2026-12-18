# QT-Hook

独立的 Dioxus Desktop 0.7 桌面端。当前仅提供窗口、应用标识与路由入口，尚未接入旧版业务。

工作空间包含 `packages/desktop`（应用入口）和 `packages/ui`（共享组件）。使用 rustup 安装项目指定的 Rust 工具链，并准备 Dioxus CLI 0.7 与系统 WebView 开发依赖。

从仓库根目录启动：

```bash
cd packages/desktop
dx serve --platform desktop
```

开发约定和检查命令见 [AGENTS.md](AGENTS.md)。
