# 单元地图 · context

> 定位：context（上下文管理）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-15｜依据：`src/units/business/context/api.rs`

> 本文是 **context** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../architecture/direction.md)，业务边界判据见 [boundaries.md](../architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/context.rs` | 单元根：目的 / 管 / 不管 / 联动与 `api` / `domain` / `ports` / `service` / `detail` 的 mod 声明 |
| `src/units/business/context/api.rs` | 入站契约：`Context` / `ContextHooks`、`ContextRoots`、`ReadVerdict`、`DocState`、行窗口指纹函数；重导出判定所需的 `workbench` 形状 |
| `src/units/business/context/domain.rs` | 纯定义入口：声明 `freshness` 子模块 |
| `src/units/business/context/domain/freshness.rs` | 行窗口存在性判定与 `ReadVerdict` 派生（按内容，不看行号） |
| `src/units/business/context/ports.rs` | 内容读取端口：`FileContent` 与 `ContentReader` |
| `src/units/business/context/service.rs` | 用例实现：按内容判定过期、写入门禁 `SessionWriteGate`、约定文档 `doc_state` 与视图 |
| `src/units/business/context/detail.rs` | 落盘实现入口：声明 `content` |
| `src/units/business/context/detail/content.rs` | `FsContentReader`：只读、越界校验、流式整份指纹、上限内正文 |
