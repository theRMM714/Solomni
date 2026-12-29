# 单元地图 · shell

> 定位：shell（shell 资源）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-29｜依据：`src/units/business/shell/api.rs`

> 本文是 **shell** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/shell.rs` | 单元根：声明 `api` 与 `domain` |
| `src/units/business/shell/api.rs` | 入站面：参数解析、结构化事实、命令声明（`commands()`） |
| `src/units/business/shell/domain.rs` | 纯领域分区入口（`shell`） |
| `src/units/business/shell/domain/shell.rs` | `shell` 参数 / timeout / 命令长度解析、`ShellCall`、`ShellFacts` 与回执稳定码派生 |
| `src/units/business/shell/commands.yaml` | `shell` 工具的命令声明（参数契约与 `agent: true`） |
