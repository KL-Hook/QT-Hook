# 开发规范（development）

- 用途：统一环境、代码风格、分支与提交约定，降低协作成本。
- 维护人：`@KL-Hook`
- 更新周期：每季度评审，或工具链升级时即时更新。

## 1. 环境要求

- Bun、Rust stable（edition 2024）、Tauri CLI（`bun run tauri`）。
- Linux 构建需要 webkit2gtk / gtk 等系统依赖，详见根 README。
- 前端包管理只用 Bun，锁文件 `bun.lock`；后端锁文件 `Cargo.lock`，两者都必须提交。

## 2. 代码风格

- Rust：必须通过 `cargo fmt --check`、`cargo clippy --locked --all-targets -- -D warnings`。
- 前端：TypeScript `strict`，通过 `bun run typecheck`。
- 不写无关注释、不引入未使用的抽象；注释与提交信息使用中文或英文保持全仓库一致。

## 3. 分支模型

- `main`：默认分支，保持可构建、可发布。
- 日常开发使用短期分支：`feat/<topic>`、`fix/<topic>`、`chore/<topic>`、`docs/<topic>`。
- 通过 Pull Request 合并，合并后删除分支；不使用长期并行的 develop 分支。

## 4. 提交信息（Conventional Commits）

```text
feat: 新增功能
fix: 修复缺陷
chore: 构建、版本、依赖等杂项
docs: 文档
refactor / perf / test / ci: 按需使用
```

示例：`fix: resolve managed FFmpeg path mismatch on Windows`

## 5. 提交前检查清单

```bash
cd src-tauri && cargo fmt --check && cargo clippy --locked --all-targets -- -D warnings && cargo test --locked
cd .. && bun run typecheck && bun test tests
```

- 涉及发布行为时，核对 5 处版本号一致：`tauri.conf.json`、`package.json`、`Cargo.toml`、`Cargo.lock`、根 README。
- 不在仓库提交私钥、token、构建产物或本机绝对路径之外的个人信息。

## 6. 文档索引

| 文档 | 说明 | 版本 | 更新日期 |
| --- | --- | --- | --- |
| [project-handbook.md](project-handbook.md) | 项目开发手册：架构、模块、构建与调试细节 | 1.0 | 2026-12-11 |
