# context（上下文管理）

> 定位：约定文档的变化判定与摘要——只看当前工作树内容，不依赖版本库。
> 效力：规范｜核对：2026-12-26｜依据：`src/units/business/context/api.rs`

## 管什么 / 不管什么

- 管：约定文档相对上次记录的变化判定（`DocState`：`Same` / `Changed { sha256, size, text, complete, diff }` / `Gone`）与行级差异摘要。
- 管：`Context` / `ContextHooks` 端口与 `ContextRoots`（这一席的共享工作树根）、入站形状 `DocState`。
- 不管：版本库、提交、分支、对齐（在 `versions`）；文件读写与工具执行（`solomni filetools` / `tools`）；消息发送、压缩与转录（`agentloop`）；行级差异算法（产品无关的 `solomni-diff` 在 `crates/diff`）。
- **只管约定文档**：agent 的文件读写经 `filetools_*` 工具（或 `solomni filetools` CLI），写入以整文件版本作严格 CAS（`FS_STALE`）；本单元不保存任何文件读取状态。

## 入站契约与状态归属

- 入站面：`api::Context`（按工作树根造视图）、`api::ContextHooks`（只有 `doc_state(rel, known, old, cap)`）、`api::ContextRoots`（共享工作树根）、`api::DocState`。
- 出站端口：`ports::ContentReader`（当前内容 `FileContent`）。组合根注入 `detail::content::FsContentReader`；测试用内存替身。
- 状态归属：本单元不持久化状态；约定文档账本（名单 + 指纹 / 正文）归 `agentloop` 的会话上下文（`src/units/business/agentloop/domain/session/context_docs.rs`）。
- **判定只看当前工作树**：读的是共享工作树根下的相对路径，不读取版本库历史对象。
- **摘要只给完整可读的文本**：`Changed` 带整份 `sha256`、`size`、上限内 `text` 与是否 `complete`；旧正文与完整新正文都在时才算行级 diff，截断或非文本不给 diff。

## 依赖图位置（由源码的 `::api` 引用推导）

- 用到：产品无关的 `solomni-diff`（行级差异 `diff_text` / `render_hunks`，直接依赖 `crates/diff`）与 `kernel`（内容指纹、相对路径拼接与 `within` 校验）。
- 谁在用我：`agentloop`（回合边界的约定文档同步）、`turn_state` / `runtime`（持有与注入）、`entry`（组合根装配）。

## 改动本单元时必须同步

- `docs/session/session-model.md` → 约定文档的注入 / 变化 / 删除口径与压缩后重注入。
- `docs/agentloop/README.md` → `context` 的持有与调用点（`sync_context_docs`）。
- `tests/specs/context.yaml` → 行为用例与模块路径。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
