# QT-Hook 开发约定

- 工作前检查 `git status --short`，保留现有改动。未经明确要求不提交、推送、打标签或发布。旧版 tauri-hook 仅作迁移参考。
- 采用 Rust 2024、Dioxus Desktop 0.7 和 Router。使用 `#[component]`、`Signal`、`use_signal`、`use_memo`，不用旧版 `cx`、`Scope`、`use_state`。参考 [Dioxus 0.7 文档](https://dioxuslabs.com/learn/0.7)。
- `packages/desktop` 负责应用入口、窗口、路由和页面组装；`packages/ui` 仅放通用组件，不反向依赖桌面包。业务模块按需提取为独立 Rust 库，不依赖 Dioxus。
- 耗时操作不阻塞 UI 线程，后台服务生命周期独立于页面。异步等待前释放锁与信号借用，避免订阅整个应用状态。
- 工作空间集中管理依赖、版本和 lint；变更依赖时由 Cargo 更新锁文件。业务错误通过 Result 传递，避免 unwrap、expect 和敏感日志。
- 单个源码文件不超过 600 行。拆分时每次只移动一组函数及其测试，运行 `cargo test --workspace --locked`，核对 `git diff -M`。
- 在 `packages/desktop` 运行 `dx serve --platform desktop`。窗口显示、路由和退出行为需实际运行验证。

在仓库根目录依次执行，失败即停：

```bash
cargo fmt --all -- --check
cargo check --workspace --locked
cargo test --workspace --locked
cargo clippy --workspace --locked --all-targets -- -D warnings
git diff --check
```
