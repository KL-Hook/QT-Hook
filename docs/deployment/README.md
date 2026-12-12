# 部署指南（deployment）

- 用途：记录构建、打包、签名与发布的完整流程，保证任何人都能复现一次发布。
- 维护人：发布负责人 / `@KL-Hook`
- 更新周期：**每次发版前核对**，CI 或 Tauri 配置变更时即时更新。

## 1. 构建矩阵

| 平台 | 目标 | 产物 | 说明 |
| --- | --- | --- | --- |
| Linux | x86_64 | `.deb`、`.AppImage`、`.flatpak` | 自动更新仅支持 AppImage |
| Windows | x86_64-pc-windows-msvc | NSIS `.exe`、MSI `.msi` | 自动更新产物使用 NSIS |
| macOS | aarch64 / x86_64 | `.dmg` | 两种架构分别发布，不进入自动更新 |

可执行文件名固定为 `tauri-hook`（`mainBinaryName`），产品名为 `QT-Hook`。

## 2. 常用命令

```bash
bun run tauri build -- --locked
bun run tauri build --bundles deb,appimage --no-sign -- --locked
bun run tauri build --ci --target x86_64-pc-windows-msvc --bundles nsis,msi --no-sign -- --locked
bun run build:deb lite|full|ytdlp|ffmpeg
```

## 3. 版本与发布规则

- 版本使用 `X.Y.Z`，可选单段数字预发布后缀 `-N`（`0..65535`，无前导零）。
- 用 `bun run version:bump <版本> --dry-run` 检查，再去掉 `--dry-run` 同步 `tauri.conf.json`、`package.json`、`Cargo.toml`、`Cargo.lock`。脚本发现四处旧版本不一致会停止，先修正版本来源再重跑。
- 只推当前版本 tag，禁止 `git push --tags`。tag 名必须为 `v<版本>`，且必须指向本次构建的提交（支持附注标签）。
- 正式发布不要勾选 prerelease，否则 `releases/latest` 不会指向它。
- CI 使用 Secrets 中的 `TAURI_SIGNING_PRIVATE_KEY` 生成 `.sig` 与 `latest.json`，私钥不得入库。

## 4. CI 触发方式

工作流为 `.github/workflows/ci.yml`（Desktop CI and release），**普通分支 push 与 Pull Request 不触发**。

| 触发方式 | 构建 | 签名 | Release 草稿 |
| --- | --- | --- | --- |
| 推送 `v*` 标签 | 是 | 是 | 是 |
| 网页手动触发并填 `release_tag` | 是 | 是 | 是 |
| 网页手动触发、留空 `release_tag` | 是 | 否 | 否（纯 CI） |

### 4.1 用 tag 命令发布

```bash
git tag v0.1.5
git push origin v0.1.5
```

标签推送到远端即自动触发，无需其他操作。只推当前版本 tag，禁止 `git push --tags`。

### 4.2 在 GitHub 网页手动发布

1. 确认远端已有目标 tag；手动发布不会创建或移动标签。
2. 进入 **Actions → Desktop CI and release → Run workflow**。
3. 选择 tag 指向的提交对应的 ref，在 `release_tag` 填入该 tag。若选分支，分支本次触发的提交必须与 tag 指向的提交相同。
4. 只做 CI 检查时，将 `release_tag` 留空即可；即使选择的是 tag，也不会签名或创建草稿。

两条路径共用同一套版本号、`latest.json` 与附件上传逻辑，标签统一取 `${{ inputs.release_tag || github.ref_name }}`。

### 4.3 没有生成草稿时的排查

| 现象 | 原因 |
| --- | --- |
| release 显示 skipped | `native` 矩阵中任一平台失败，`needs` 未满足；先修复对应平台 |
| 前端检查直接失败 | 四处版本不一致、版本格式不受支持，或 tag 缺失、名称不匹配、指向其他提交 |
| 发布时提示 tag 校验失败 | 前置检查后远端 tag 被删除；恢复正确的 tag 再重跑 |
| 提示 Release 已发布 | 同名 Release 已正式发布，脚本拒绝覆盖 |
| 前一次运行被取消 | 同一 ref 上重复触发纯 CI 会取消旧运行；同一发版标签的运行串行执行，不取消进行中的发布 |

同名**草稿**已存在时不会重复创建，只覆盖上传附件。

## 5. 发布检查单

1. 测试与 clippy 全部通过。
2. 版本号一致，`cargo metadata --locked` 无锁文件过期错误。
3. 推送 main，再按 4.1 推送当前版本 tag，或按 4.2 在网页手动触发，等待 CI 生成 Release 草稿。
4. 检查产物齐全：安装包、`.sig`、`latest.json`、SHA256SUMS。
5. 发布草稿，验证 `latest.json` 的 `version` 与下载 URL。
6. 用旧版本实测一次“检查更新”。
7. 更新 `../changelog/CHANGELOG.md`。

## 6. 文档索引

| 文档 | 说明 |
| --- | --- |
| [测试策略](../testing/README.md) | 本地检查与平台验收 |
| [变更记录](../changelog/CHANGELOG.md) | 未发布变更与历史版本 |
