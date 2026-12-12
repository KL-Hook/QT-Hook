# 测试策略（testing）

- 用途：定义测试范围、执行命令与验收用例，保证改动可回归。
- 维护人：`@KL-Hook`
- 更新周期：功能迭代时补充用例；测试命令变化时即时更新。

## 1. 测试层级

| 层级 | 命令 | 覆盖重点 |
| --- | --- | --- |
| Rust 单元测试 | `cd src-tauri && cargo test --locked` | 依赖解析、版本探测、权限位、下载校验 |
| 静态检查 | `cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings` | 风格与潜在缺陷 |
| 前端类型 | `bun run typecheck` | IPC 类型与组件 props |
| 前端测试 | `bun test tests` | 状态与工具函数 |
| 构建冒烟 | `bun run tauri build -- --locked` | 配置有效性与产物生成 |
| 手工验收 | 见用例模板 | 下载、依赖安装、自动更新、卸载 |

## 2. 平台验收矩阵

- Windows：依赖来源切换、FFmpeg 安装与识别、视频下载、应用内更新。
- Linux：deb 安装/卸载、AppImage 更新、FFmpeg 执行权限。
- macOS：构建与启动冒烟。

## 3. 用例模板

```markdown
# 用例：<标题>

- 用例编号：TC-<模块>-<序号>
- 适用版本 / 平台：
- 前置条件：
- 操作步骤：
- 预期结果：
- 实际结果：
- 关联缺陷：
```

## 4. 文档索引

| 文档 | 说明 | 版本 | 更新日期 |
| --- | --- | --- | --- |
| 暂无 | | | |
