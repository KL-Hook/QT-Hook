# 接口文档（api）

- 用途：记录前端与 Rust 后端之间的 IPC 契约，供联调、排错与回归测试使用。
- 维护人：后端负责人 / `@KL-Hook`
- 更新周期：命令、参数、返回值或事件变更时，与代码**同 PR 更新**。
- 命名：`ipc-<module>.md`

## 编写要求

- 命令名与 `src-tauri/src/lib.rs` 中注册名保持一致。
- 参数与返回值写明字段名、类型、是否可选，以及序列化命名（camelCase / snake_case）。
- 进度类接口必须记录 `Channel` 事件的全部阶段与含义。
- 明确错误文本或错误分类，前端依赖错误内容做提示时尤其重要。
- 涉及权限的接口，注明对应的 capability 配置。

## 文档模板

```markdown
# IPC：<模块>

- 文档版本：1.0
- 适用应用版本：
- 关联代码：src-tauri/src/<module>.rs

## 命令：<command_name>

- 前端调用：invoke("<command_name>", args)
- 权限 / capability：
- 参数：

| 字段 | 类型 | 必填 | 说明 |
| --- | --- | --- | --- |

- 返回：
- 事件（如有）：
- 错误与处理：
- 示例：
```

## 文档索引

| 文档 | 说明 | 版本 | 更新日期 |
| --- | --- | --- | --- |
| 暂无 | 可先整理 `dependencies`、`download`、`open_external` | | |
