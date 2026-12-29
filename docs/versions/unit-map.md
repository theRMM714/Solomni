# 单元地图 · versions

> 定位：versions（版本化工作区）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/business/versions/api.rs`

> 本文是 **versions** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

> 版本控制语义（配置、单分支实例、对象库、提交、三方合并、冲突续做、上游同步、快照与 fork）在独立 crate
> [`crates/work`](../../crates/work/README.md)；本单元只做**产品寻址与会话适配**，不持版本库存储。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/versions/api.rs` | 入站面：`Versions`（`work_*` 用例的产品签名，含流式文件源 `work_commit_user_file`）与共享视图 DTO，重导出 `solomni-work` 的 `MAX_ASSET_BYTES` / `CHUNK_BYTES`；另导出 `WorkHandler` / `work_handlers` 与两种工作台策略（`versioned_policy` / `shared_policy`） |
| `src/units/business/versions/ports.rs` | 出站端口：`WorkAux`（锚点索引读写、按树清点会话 work 目录）与 `AnchorEntry`；由 detail 实现并注入 `VersionService` |
| `src/units/business/versions/detail.rs` | 产品版本机制实现的模块根：锚点索引与会话 work 清单的文件适配 `FsWorkAux` |
| `src/units/business/versions/detail/anchors.rs` | `WorkAux` 的落盘实现：读写工作区 `.anchors/<session>.json`、列出 `.works/<树>/<agent>/.work` |
| `src/units/business/versions/domain.rs` | 产品纯逻辑模块根：`types` 与 `work_tools` |
| `src/units/business/versions/domain/types.rs` | 产品版本入站面的 DTO 形状：`Change` / `CommitRequest` / `WorkStatus` / 差异 / 推送 / 拉取 / 同步 / 恢复 / 冲突视图 |
| `src/units/business/versions/domain/work_tools.rs` | 全部 `work_*` 工具名、参数解析与回执渲染（双 face 共用，不碰版本语义） |
| `src/units/business/versions/service.rs` | 产品适配器：`VersionService` 持 `Workspace`、`solomni-work::WorkService` 与 `WorkAux` 端口；把树/agent/session 映射到主 work 与会话 work（沙箱根、`.works/<树>/<agent>/.work`、上游=主 work），实现 `Versions` 全部方法（`work_commit_user_file` 把上传暂存文件流式写进共享区并提交）；锚点索引落在工作区 `.anchors/<session>.json`；`ScopedBackend` 是受控端点 CLI 的共享区权限壳（读 / 提交 / 路径范围 / 禁用 init 与改上游） |
| `src/units/business/versions/service/driver.rs` | 共享工作树回合边界：工具写入/批次后调 `work_auto_commit` 记入主 work |
| `src/units/business/versions/service/policies.rs` | 两种工作树的工作台策略实现：`versioned`（共享区只读、围栏必填、挂版本工具）与 `plain`（共享区可写、挂自动提交驱动）；工具可见性由会话模式工具组与工作台策略的 `tools()` 决定 |
| `src/units/business/versions/work_cli.rs` | 独立 work CLI 的产品执行层：work_cli_* 的统一参数驱动 run_parsed/dispatch，调 WorkService，给出文本/JSON 回执 |
| `src/units/business/versions/work_cli_schema.rs` | 独立 work CLI 执行层的 schema/help 辅助（work_cli.rs 的 --schema/--help 分支） |
| `src/units/business/versions/service/work_tools.rs` | 成员侧 `work_*` 工具执行者：参数解析、路径权限收口与回执转交；`work_handlers` 按策略给出的工具名单现取执行者 |
