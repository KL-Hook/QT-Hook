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

## 4. 发布检查单

1. 测试与 clippy 全部通过。
2. 版本号一致，`cargo metadata --locked` 无锁文件过期错误。
3. 推送 main 与新 tag，等待 CI 生成 Release 草稿。
4. 检查产物齐全：安装包、`.sig`、`latest.json`、SHA256SUMS。
5. 发布草稿，验证 `latest.json` 的 `version` 与下载 URL。
6. 用旧版本实测一次“检查更新”。
7. 更新 `../changelog/CHANGELOG.md`。

## 5. 文档索引

| 文档 | 说明 | 版本 | 更新日期 |
| --- | --- | --- | --- |
| 暂无 | | | |
