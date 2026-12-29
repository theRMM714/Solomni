# 单元地图 · sessions

> 定位：sessions（会话盘资源）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/resource/sessions/api.rs`

> 本文是 **sessions** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/resource/sessions.rs` | 单元根：只声明 api / service |
| `src/units/resource/sessions/api.rs` | 入站面：`Sessions`（会话根） |
| `src/units/resource/sessions/service.rs` | 用例：持有并返回会话根 |
