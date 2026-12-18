# 单元地图 · lifecycle

> 定位：lifecycle（会话历史生命周期）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-11-28｜依据：`src/units/business/lifecycle/api.rs`

> 本文是 **lifecycle** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../architecture/direction.md)，业务边界判据见 [boundaries.md](../architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

> 它是**会话历史生命周期的唯一落点**：历史列表与只读打开、删除的报账与收尾、改需求后的会话重建都只在这里实现。
> 它**不持会话状态、不持端口**：会话本体与运行态归 `turn`，登记处与探针按次经 `RebuildDeps` 传入。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/lifecycle.rs` | 单元入口与公开面 |
| `src/units/business/lifecycle/api.rs` | 入站面：`RebuildDeps`（登记处与探针按次传入）；删除收尾对象与撤权回调经这里转出 |
| `src/units/business/lifecycle/service.rs` | 方法族入口：`Lifecycle` 的六个入站面与构造（组合根专用，不新建实现） |
| `src/units/business/lifecycle/service/restore.rs` | `restore_session`：按当前内容日志重建并放回会话，新行续号取全量最大 id + 1 |
| `src/units/business/lifecycle/service/history.rs` | 历史列出 / 只读打开 / 删除四段：`delete_plan`（调用方线程读盘）、`delete_detach`（核心线程内存账）、`retire_plan` 墓碑、`delete_tail` → `spawn_delete` 后台 `SessionDelete::run`（先停 guest 再删墓碑条目）、`sweep_retired` 启动续删、`FenceRelease` 后台撤权 |
