# sessions（会话盘资源）

> 定位：`data/session` 这块盘的唯一主人——会话根归谁拼。
> 效力：规范｜核对：2026-12-28｜依据：`src/units/resource/sessions/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)。
> 与 [session/（会话业务）](../session/README.md) 的分工：那边管**会话是什么**（身份、meta、转录语义），本单元只管**那块盘在哪**。

## 管什么 / 不管什么

- 管：会话根（`data/session`，由组合根经 `layout::session` 注入）。
- 不管：会话目录内部布局与文件格式——那一整份只归 `conversation` 的 `FsHistory`（`<根>/<会话>/meta.yaml` + `transcript.jsonl` + `children/`）。共享区、版本库与各 agent 沙箱不属于这块盘：它们按**工作区**落在 `data/workspaces/<工作区>/`（`workspace` 的 `FsWorkspace`）。
- 不管：会话名合不合法（`workspace::api::safe_file_name` 与 `runtime` 的调度）。
- 不管：介质名与路径常量（唯一权威是 `src/units/pure/layout/domain.rs`）。

## 入站契约与状态归属

- 入站面：`api`（`Sessions`）。
- 状态归属：**无内存状态**——会话根是构造时定下的一个值。
- 一个根、两个消费者：转录（`FsHistory`）与工作区适配器（`FsWorkspace`）都从会话根派生；会话目录里不再出现共享区。
- 路径不外泄：`root()` 只由组合根交给 `FsHistory` / `FsWorkspace`；业务 service 只拿到根，不自己碰文件系统（R16）。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`kernel`（只有 `layout` 的路径存在性判定的使用方在组合根）
- 谁在用我：`entry`（组合根装配转录与共享区适配器）

## 一、盘面

| 落点 | 谁写 | 内容 |
| --- | --- | --- |
| `data/session/<会话>/` | `sessions`（建目录的判定）、`conversation` | 会话目录本身 |
| `data/session/<会话>/meta.yaml` | `conversation` 的 `FsHistory` | 会话元信息：身份、父会话、执行环境、`workspace` 引用（工作区 id） |
| `data/session/<会话>/transcript.jsonl` | `conversation` 的 `FsHistory` | 事件流水（只追加） |
| `data/session/<会话>/children/<子会话>/` | `conversation` 的 `FsHistory` | 子会话（任意深度） |
| `data/workspaces/<工作区>/` | `workspace` 的 `FsWorkspace` | 工作区（共享区 / 版本库 / 全部会话树的父目录） |

- 扫描只读：`maintenance` 的存储盘点会统计这棵树的用量（[storage/README.md](../storage/README.md)），只读不写、不删。

## 改动本单元时必须同步

- 新增 / 改动 `Sessions` → 入口装配（[docs/entry/README.md](../entry/README.md)）与 [storage/README.md](../storage/README.md) 的盘点口径。
- 会话目录里出现新的落点（除 `meta.yaml` / `transcript.jsonl` / `children/`）→ 先确认它是不是该归 `workspace`：共享区与沙箱按工作区落盘，不回到会话目录。
- 会话目录内部布局的改动 → [session/session-model.md](../session/session-model.md) 与 [workspace/README.md](../workspace/README.md)（不在本页）。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
