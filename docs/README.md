# QT-Hook 文档中心

本目录是项目开发文档的统一入口。代码行为以仓库源码为准，本目录负责沉淀**为什么这样做、如何协作、如何发布与运维**。

- 项目：QT-Hook（Tauri 2 + Rust + React/TypeScript）
- 仓库：`https://github.com/KL-Hook/QT-Hook`
- 默认维护人：`@KL-Hook`（项目 Owner，可按目录在各自 README 中覆盖）

- 搭建环境、理解模块：先读[项目指南](project-guide.md)，遇到代码细节再查[开发手册](development/project-handbook.md)。
- 验证改动：按[测试策略](testing/README.md)运行本地检查和平台验收。
- 发版或更新：以[部署指南](deployment/README.md)为准；对外变更记在[变更记录](changelog/CHANGELOG.md)。

## 1. 目录结构

```text
docs/
├── README.md              # 本文件：目录说明、命名规范、版本管理、协作流程
├── project-guide.md       # 一站式项目文档（新接入开发者首选）
├── requirements/          # 需求说明（PRD、用户场景、验收标准）
├── architecture/          # 架构设计（模块划分、数据流、技术选型）
├── decisions/             # 架构决策记录 ADR（重要取舍的留痕）
├── development/           # 开发规范（环境、代码风格、分支与提交、PR）
├── api/                   # 接口文档（Tauri IPC 命令、事件、数据结构）
├── deployment/            # 部署指南（构建矩阵、打包、签名、发布）
├── operations/            # 运维手册（更新通道、依赖、卸载、故障排查）
├── testing/               # 测试策略与用例
├── security/              # 安全规范（密钥、校验、外部调用边界）
├── changelog/             # 变更记录（每版本发布说明）
└── archive/               # 归档目录（废弃文档，按需创建）
```

## 2. 各目录职责

| 目录 | 用途 | 维护人 | 更新周期 |
| --- | --- | --- | --- |
| `requirements/` | 记录要做什么、为什么做、如何验收 | 需求提出人 + Owner | 每个迭代/需求变更时 |
| `architecture/` | 描述系统结构、模块边界与数据流 | Owner / 后端负责人 | 结构或依赖变化时即时更新 |
| `decisions/` | 记录重大技术决策及备选方案 | 决策参与人 | 每次重大决策时新增，不回写旧结论 |
| `development/` | 统一开发环境、风格、分支与提交约定 | Owner | 每季度评审，或工具链升级时 |
| `api/` | 前后端 IPC 契约，供联调与排错使用 | 后端负责人 | 命令/参数/事件变更时同步 PR |
| `deployment/` | 构建、打包、签名与发布流程 | 发布负责人 | 每次发版前核对 |
| `operations/` | 安装、升级、依赖、卸载与故障处理 | 运维/Owner | 每次发版后核对 |
| `testing/` | 测试范围、命令与验收用例 | 测试/Owner | 功能迭代时补充 |
| `security/` | 密钥、签名校验与外部输入边界 | Owner | 每季度评审，或安全事件后立即 |
| `changelog/` | 面向用户的版本变更记录 | 发布负责人 | 每次发版必须更新 |

## 3. 文档命名规范

- 目录：小写英文，单词用 `-` 连接（kebab-case）。
- 文件：一律 `.md`，文件名用英文 kebab-case，标题可用中文。
- 特殊文档按类型加前缀，保证可排序、可检索：

| 类型 | 命名规则 | 示例 |
| --- | --- | --- |
| 需求文档 | `PRD-<feature>.md` | `PRD-batch-download.md` |
| 架构文档 | `<module>-design.md` | `ffmpeg-dependency-design.md` |
| 架构决策 | `ADR-<四位序号>-<title>.md` | `ADR-0001-use-github-releases-for-updates.md` |
| 接口文档 | `ipc-<module>.md` | `ipc-dependencies.md` |
| 故障记录 | `INC-<日期>-<title>.md` | `INC-2026-12-11-ffmpeg-path-mismatch.md` |
| 指南/手册 | `<topic>-guide.md` | `packaging-guide.md` |

- 禁止出现 `final`、`new`、`v2最终版` 等无法追溯的命名；版本信息写入文档头，而非文件名。
- 图片等附件放在同目录 `assets/` 下，引用相对路径。

## 4. 文档头与版本管理

每篇文档必须在开头保留元信息块：

```markdown
# 文档标题

- 文档版本：1.0
- 状态：草稿 / 评审中 / 已发布 / 已废弃
- 负责人：@KL-Hook
- 创建日期：2026-12-11
- 最近更新：2026-12-11
- 关联代码 / PR / Issue：
```

版本规则：

- 文档版本采用 `主版本.次版本`：结构性重写升主版本，内容补充升次版本。
- 文档版本与应用版本**相互独立**，但 `deployment/`、`api/`、`operations/` 必须在文档头注明“适用应用版本”。
- 所有修改通过 Git 提交与 PR 评审，禁止只存在于本地或聊天中的“最新版”。
- 重大修改在文末“修订记录”追加一行：日期、版本、作者、变更摘要。
- 失效文档不删除：状态改为“已废弃”，写明替代文档，并移入 `archive/`。

## 5. 协作流程

1. 新增或修改文档，与相关代码改动放在**同一个 PR**，避免文档与实现脱节。
2. PR 至少经过一次评审；单人项目使用自审清单：命令可执行、路径真实存在、版本号一致。
3. 合并后由目录维护人更新该目录 README 的“文档索引”。
4. 每次发布必须完成三项：`changelog` 更新、`deployment` 核对、`api` 同步。
5. 每季度清理一次：过期文档归档、失效链接修复、索引补齐。
