# 运维手册（operations）

- 用途：面向安装、升级、依赖管理与故障处理，提供可直接执行的操作步骤。
- 维护人：`@KL-Hook`
- 更新周期：每次发版后核对；出现新故障时补充案例。
- 命名：`<topic>-guide.md`，故障记录用 `INC-<日期>-<title>.md`。

## 1. 关键路径

| 项目    | Linux                       | Windows                                          |
| ----- | --------------------------- | ------------------------------------------------ |
| 可执行文件 | `/usr/bin/tauri-hook`       | 安装目录下 `tauri-hook.exe`                           |
| 资源目录  | `/usr/lib/QT-Hook`          | 安装目录                                             |
| 用户数据  | `~/.local/share/top.hook`   | `%APPDATA%/top.hook` 或 `%LOCALAPPDATA%/top.hook` |
| 配置    | `~/.config/top.hook`        | 同用户数据目录体系                                        |
| 托管依赖  | 用户数据下 `dependencies/yt-dlp` | 同左                                               |

## 2. 常用操作

```bash
sudo apt remove qt-hook          # 卸载，保留用户数据
sudo apt purge qt-hook           # 连系统配置一起清除
rm -rf ~/.local/share/top.hook ~/.config/top.hook   # 清理用户数据（可选）
```

删除托管 FFmpeg / yt-dlp 只清理上述依赖目录中的对应文件，不影响系统安装版本。

## 3. 更新通道

- 更新地址：`https://github.com/KL-Hook/QT-Hook/releases/latest/download/latest.json`
- Windows 与 Linux AppImage 支持应用内更新；deb 用户使用 apt 手动升级。
- 更新地址与公钥写死在安装包中：更换仓库或签名密钥都会导致旧版本无法自动更新，必须在运维文档中记录迁移方案。

## 4. 故障处理模板

```markdown
# INC-<日期>-<标题>

- 状态：处理中 / 已解决
- 影响版本 / 平台：
- 现象与报错原文：
- 根因：
- 临时处理：
- 永久修复（PR / 版本）：
- 预防措施：
```

## 5. 文档索引

| 文档 | 说明 | 版本 | 更新日期 |
| -- | -- | -- | ---- |
| 暂无 |    |    |      |
