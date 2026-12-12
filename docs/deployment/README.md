# 部署指南（deployment）

- 用途：记录构建、打包、签名与发布的完整流程，保证任何人都能复现一次发布。
- 维护人：发布负责人 / `@KL-Hook`
- 更新周期：**每次发版前核对**，CI 或 Tauri 配置变更时即时更新。

## 1. 构建矩阵

| 平台 | 目标 | 产物 | 说明 |
| --- | --- | --- | --- |
| Linux | x86_64 | `QT-Hook_<ver>_amd64.deb`、`QT-Hook_<ver>_amd64.AppImage` | 自动更新仅支持 AppImage |
| Windows | x86_64-pc-windows-msvc | NSIS `.exe`、MSI `.msi` | 需在 Windows runner 构建 |
| macOS | aarch64 / x86_64 | `.dmg` | 仅构建与冒烟，不进入自动更新 |

可执行文件名固定为 `tauri-hook`（`mainBinaryName`），产品名为 `QT-Hook`。

## 2. 常用命令

```bash
bun run tauri build -- --locked
bun run tauri build --bundles deb,appimage --no-sign -- --locked
bun run tauri build --ci --target x86_64-pc-windows-msvc --bundles nsis,msi --no-sign -- --locked
bun run build:deb lite|full|ytdlp|ffmpeg
```

## 3. 版本与发布规则

- MSI 要求预发布标识为纯数字且不超过 65535，因此使用 `0.1.3` 这类正式版本号发布。
- 发布前同步 5 处版本：`tauri.conf.json`、`package.json`、`Cargo.toml`、`Cargo.lock`、根 README。
- tag 必须等于 `v$version`，例如 `v0.1.3`；只推当前版本 tag，禁止 `git push --tags`。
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
git tag v0.1.4
git push origin v0.1.4
```

标签推送到远端即自动触发，无需其他操作。只推当前版本 tag，禁止 `git push --tags`。

### 4.2 在 GitHub 网页手动发布

1. 先在仓库创建同名 tag（例如 `v0.1.4`），发布脚本的 `gh release create --verify-tag` 要求 tag 已存在。
2. 进入 **Actions → Desktop CI and release → Run workflow**。
3. 选择分支，在 `release_tag` 填入 `v0.1.4` 后运行。
4. 只做 CI 检查时，将 `release_tag` 留空即可。

两条路径共用同一套版本号、`latest.json` 与附件上传逻辑，标签统一取 `${{ inputs.release_tag || github.ref_name }}`。

### 4.3 没有生成草稿时的排查

| 现象 | 原因 |
| --- | --- |
| release 显示 skipped | `native` 矩阵中任一平台失败，`needs` 未满足；先修复对应平台 |
| 前端检查直接失败 | `release_tag` 与 `src-tauri/tauri.conf.json` 的 `version` 不一致 |
| 构建完成后发布步骤失败 | 手动触发时 tag 未提前创建，`--verify-tag` 校验不通过 |
| 提示 Release 已发布 | 同名 Release 已正式发布，脚本拒绝覆盖 |
| 前一次运行被取消 | 同一分支重复触发，`concurrency` 会取消进行中的运行 |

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

| 文档 | 说明 | 版本 | 更新日期 |
| --- | --- | --- | --- |
| 暂无 | | | |
