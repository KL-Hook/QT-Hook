<p align="center">
  <img src="docs/images/Logo.png" width="124" alt="QT-Hook 标志">
</p>

<h1 align="center">QT-Hook</h1>

<p align="center">下载视频、提取音频，实时查看系统资源和应用使用时长。</p>
<p align="center">
  <a href="https://github.com/KL-Hook/QT-Hook/releases">查看发行版</a> ·
  <a href="#快速上手">快速上手</a> ·
  <a href="#从源码运行">从源码运行</a> ·
  <a href="https://github.com/KL-Hook/QT-Hook/issues">反馈问题</a>
</p>

![下载页面：选择画质和输出格式，查看下载任务](docs/images/download.png)

## 快速上手

1. 打开 **依赖** 页面，安装 yt-dlp 和 FFmpeg，或选择系统中已有的工具。FFmpeg 工具包包含用于读取媒体信息的 FFprobe。
2. 在 **下载** 页面粘贴 B 站、YouTube 视频链接，点击 **添加**。如果出现选集列表，勾选需要的条目。
3. 选择画质和输出格式。保存视频可选 MP4 或 MKV，也可以切换到音频模式，单独提取音频。
4. 在 **下载设置** 中确认保存目录，点击 **开始下载**。完成后，点击任务旁的文件夹图标即可查看成品。

可选画质取决于视频源和当前账号的访问权限。请仅下载你有权保存的内容。

## 资源监控与应用统计

| [![CPU、内存、磁盘和网络实时曲线](docs/images/monitor.png)](docs/images/monitor.png) | [![应用运行状态与累计使用时长](docs/images/usage.png)](docs/images/usage.png) |
| ----------------------------------------------------------------------- | ---------------------------------------------------------------- |
| 资源监控                                                                    | 应用使用统计                                                           |
| 查看 CPU 使用率、内存占用、磁盘读写和网络收发速率。可切换最近 1、5、15 或 30 分钟的曲线。                    | 按日期查看各应用的累计运行时长，搜索应用，或将不想统计的应用加入排除列表。                            |

## 从源码运行

QT-Hook 使用 Rust 和 Dioxus Desktop 构建。请先安装 [rustup](https://rustup.rs/)、[Dioxus CLI 0.7](https://dioxuslabs.com/learn/0.7/getting_started/) 和对应平台的 WebView 开发依赖。

在仓库根目录执行：

```bash
cd packages/desktop
dx serve --platform desktop
```

在 Debian 或 Ubuntu 上，可在同一目录构建 `.deb` 安装包：

```bash
dx bundle --platform desktop --release --package-types deb
```

开发约定与检查命令见 [AGENTS.md](AGENTS.md)。
