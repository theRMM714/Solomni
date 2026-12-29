# 单元地图 · tool_names

> 定位：tool_names（系统工具保留名）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/pure/tool_names/api.rs`

> 本文是 **tool_names** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/pure/tool_names/api.rs` | 入站面：五个保留名常量与 `is_builtin` / `is_meta` / `names` / `refuse` 的重导出 |
| `src/units/pure/tool_names/domain/names.rs` | 保留名常量与可穷举纯谓词：内置（仅 `submit_report`）/ 执行类（`shell`）/ 元工具（`tool_search` / `tool_help` / `tool_call`）判定、保留名清单与越权拒绝回执（`ToolOutcome` 取自 `kernel::api::types`）；内联穷举测试 |
