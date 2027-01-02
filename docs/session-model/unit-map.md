# 单元地图 · session_model

> 定位：session_model（会话身份与声明）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/business/session_model/api.rs`

> 本文是 **session_model** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/session_model.rs` | 单元根：声明 `api` 与 `domain` |
| `src/units/business/session_model/api.rs` | 入站面：重导出元信息、历史视图、`ServiceSpec` 工具面快照、裁决通道端口与留档策略（其它单元与呈现层只准用这里） |
| `src/units/business/session_model/domain.rs` | 定义入口：声明 `access`、`history`、`spec`、`persist`、`workspace` 五个概念子模块 |
| `src/units/business/session_model/domain/history.rs` | 会话元信息 `SessionMeta`、运行态 `RunState`、累计用量 `UsageTotals`、工作台声明 `WorkspaceDecl`、历史视图 `HistoryView` 与损坏会话条目 `DamagedHistoryView` |
| `src/units/business/session_model/domain/spec.rs` | 工具面快照 `ServiceSpec { tools, injected_tools }` |
| `src/units/business/session_model/domain/workspace.rs` | 工作区声明 `WorkspaceDecl`（工作区 id + 不透明参数，id 必填）：会话只说在哪个工作区与参数，`params` 原样搬值、不解释字段；是否独立工作树是会话自己的 `SessionMeta.worktree`，不在这里 |
| `src/units/business/session_model/domain/access.rs` | 权限链派生 `permissions`：缺省档位 → 根 ceiling → 每层 narrowing，子会话只能更窄；不整包收设置，只收 `PermissionDefaults` |
| `src/units/business/session_model/domain/persist.rs` | 留档策略：哪种会话留档、哪些事件算定稿（`PersistPolicy`）、系统会话识别与拟名单会话号 |
