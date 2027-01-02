# 单元地图 · session

> 定位：session（会话）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/business/conversation/session/api.rs`

> 本文是 **session** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/conversation/session/detail/fs_history.rs` | `HistoryStore` 的落盘实现：`meta.yaml` + `transcript.jsonl`；子会话落在父会话的 `children/` 下；`retire` 把顶层目录改名进 `.trash` 墓碑（列表/按名查找跳过它），`drop_retired` / `retired` 收尾与续删，`retired_note` / `set_retired_note` 续删账；`find` 只作权威定位的路径提示（命中先 stat meta.yaml，没命中全树扫）；`meta()` / `load()` / `lineage()` 直接读盘；写路径提交磁盘成功后才把增量效果交给 `HistoryModel`（失败不改读模型）；查询委托 `HistoryModel` 的共享快照 |
| `src/units/business/conversation/session/detail/history_model.rs` | 会话域读模型：版本化共享不可变快照（有效条目、已解析 meta、done、损坏条目与错误；整体 `version` 与只跟踪公共 `list` / `damaged` 输出的 `catalog_version`）、全量按目录一次遍历同时产出有效与损坏、路径明确单会话 meta/transcript（含内核原子写临时名与已知目录普通元数据忽略）的局部重载（meta 复用稳定窗口/pending/damaged 规则、transcript 仅读有界尾部）、结构目录/children/未知路径/未知临时文件/漏 hint/周期/溢出全量兜底、周期节拍以最近真实全量构建为基准不被局部构建推迟、并发未命中 singleflight 与写发布 generation 复核、构建期间 hint 不丢失（路径队列上限 256）、写后增量更新/失效；转录 `done` 的写入更新与 16 KiB 有界尾部恢复；只读 IO 面可注入替身供计数验收 |
| `src/units/business/conversation/session/api.rs` | 入站面：`HistoryOps` / `History` 与会话事实、事件词汇、落盘手柄与会话树派生的重导出；一个身份装配材料随装配机在 `agentloop::api` |
| `src/units/business/conversation/session/service.rs` | 用例与端口持有者：历史落盘端口只在这里（R12）；`History::snapshot` / `list` 透传给 `HistoryStore`；增量落盘手柄 `Persister` 与事件收编 `record_events`（核心操作回路在 `agentloop`） |
| `src/units/business/conversation/session/service/tree.rs` | 会话树派生：子树、工作根、配置归属、树级装配 meta、guest 作用域与租约、树序与扁平模块 |
| `src/units/business/conversation/session/ports.rs` | 出站端口：`HistoryStore`（会话历史的读写、删除、共享不可变快照 `snapshot`（含损坏条目）与墓碑 `retire` / `drop_retired` / `retired`） |
