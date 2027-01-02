# session（会话）

> 定位：会话用例与编排——历史落盘、会话树与一席的装配（单会话运行时在 `agentloop`，裁决队与 multi_node 运行记录在 `turn_state`）。
> 效力：规范｜核对：2026-12-28｜依据：`src/units/business/conversation/session/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [rules/testing.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：会话历史的落盘与读写（实现 `turn_state` 的两个端口面 `History` / `HistoryOps`）、会话树派生（子树 / 工作根 / 配置归属 / guest 租约）。查询侧由 `FsHistory` 背后的 `HistoryModel` 维护**版本化共享不可变快照**：首次/全量对账一次目录遍历同时产出有效条目、损坏条目与按名索引的已解析 meta；路径明确的单会话 `meta.yaml` / `transcript.jsonl` 文件事件（含内核原子写临时名 `.<目标>.solomni-<pid>-<n>.tmp` 归到目标文件）走局部重载（meta 只重读并解析该会话并复用坏 meta 稳定窗口 / pending / damaged 规则，transcript 只读该会话有界尾部更新 done，未变会话不重读不解析）；已知会话目录的普通元数据事件不触发全量，增删改 / 重命名目录、children 结构变化、未知路径/未知临时文件、周期 / 漏 hint / 溢出与错误仍全量构建兜底。周期全量节拍只由最近一次真实全量构建推进，持续局部 hint 不会无限推迟全量对账。与内核原子临时名同形状的外部写无法在路径上区分，按性能边界仍走局部候选并重读目标内容（不绕过内容事实）；其它外部临时名走全量。`list()` / `snapshot()` 同源（损坏条目也在快照里）且并发未命中合并；快照带整体 `version` 与只跟踪公共 `list` / `damaged` 输出的 `catalog_version`，`/api/state` 与 `/api/session-state` 的 `history_version`、会话视图、历史载荷都取同一份快照。meta 读取 / 解析失败的会话目录不进入列表，由快照的 `damaged` 条目带着相对历史根的 `meta.yaml` 路径与原始错误文案列出；坏 meta 在稳定窗口（默认 1s）内不误报——半写期间保留旧有效记录，持续失败稳定后才进入损坏列表，日志按状态变化记一次。
- **权威与缓存的分界**：`meta()` / `load()` / `lineage()` 与所有写路径（`create` / `save_meta` / `append` / `replace` / `delete` / `retire`）在动作前按盘面权威读取/定位，不拿展示快照做授权或写前提；写路径只在磁盘提交成功后更新或失效读模型并提升版本，失败不改内存。`session_views` 对同一会话只消费一次已加载记录（权限链、用量、工作区、工作树、父会话、context_docs 等都来自快照记录），不再逐个调用 `history.meta()`；工作区信息每请求只取一次共享快照并按 id 查表，不按会话重复检查根失联。
- **外部修改与恢复边界**：进程外对会话目录的修改由 `kernel::api::watch` 的路径感知 `WatchHint` 提示标脏（只表示“可能变了”，不是事实；结构事件带结构标志与路径，目录/children/未知路径全量兜底；无路径、周期、溢出与错误为全量信号）+ 周期对账 + 读取时校验收敛；监视器不可用、报错或溢出时降级为更短的周期对账。构建期间到达的 hint 不丢失，并发写路径 `apply` 已发布时旧构建丢弃重试，版本不回退。`done` 不再由 `list()` 整份扫描转录：内部 `append` / `replace` 写路径直接更新；首次加载与外部修改恢复最多只读转录尾部 16 KiB（`ended` 在尾部之外的历史遗留/外部改写不在保证内）。
- 不管：`data/session` 这块盘本身归 [`sessions` 单元](../sessions/README.md)（会话根 + 存在性）；本单元只在它给的根下写 `meta.yaml` / `transcript.jsonl` / `children/`。
- 不管：不实现单会话运行时（会话对象、回合引擎、工具面与身份装配在 `agentloop`）、不持裁决队与 multi_node 运行记录（在 `turn_state`）、不编排跨会话（`runtime`）、不实现工具机制（`tools`）、不声明会话身份（元信息 / 类型表在 `session_model`，本单元只按声明装配）。

## 入站契约与状态归属

- 入站面：本单元的 `api` 只出落盘手柄与会话树派生（身份装配随装配机在 `agentloop::api`）；`History` / `HistoryOps` 两个**端口面在 `turn_state::api` 定义**，本单元的 `service.rs` 与 `runtime` 的队列代理各实现一侧。
- 事件与运行态：行与事件词汇；**运行态** `RunState`（`active` / `stopped` / `archived`）落盘在 `meta.run`。
- 出站端口：`HistoryStore` **只由 `service.rs` 持有**（R12）。
- 状态归属：会话历史由本单元唯一持有；**一条会话的运行态**（上下文、行 id、回合与回复簿记）由 `agentloop` 的会话对象持有，本单元只持有它的入口。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`agentloop`、`catalog`、`exec_model`、`kernel`、`llm`、`prompt`、`registry_model`、`session_model`、`tools`、`transcript`、`turn_state`
- 谁在用我：`lifecycle`、`runtime`、`turn`、`session_ops`

## 改动本单元时必须同步

- 一条会话的运行时（`src/units/business/agentloop/domain/session.rs`）或回合引擎（`src/units/business/agentloop/engine/`）一改 → 装配入口（`src/units/business/agentloop/domain/assembly.rs`，在 `agentloop`）与驱动（`src/units/business/turn/`）同跟。
- 行与事件词汇（`src/units/business/transcript/domain/events.rs`、`LineView` 字段）一改 → `runtime` 的视图、`cli` / `web` 渲染、`src/tests/session/` 全跟。
- 会话读模型与变更提示的契约（快照字段、稳定窗口、转录尾部边界、`kernel::api::watch` 的唯一归属）一改 → `docs/architecture/io.md`、[`unit-map.md`](unit-map.md) 与 `src/tests/detail/history.rs` 同跟。
- 内置 agent 预设（`agents/presets.yaml`，由 `src/units/business/catalog/registry/detail/yaml_presets.rs` 读入）一改 → 提示词册子的机制条目（`prompts/shared/mechanisms.yaml`，按 `when.has_tool` 过滤）同跟；内置预设只读，agent 的 `create_session` 只接受内联临时 agent。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
| [`session-model.md`](session-model.md) | 主 / 子会话、回合、发言标记、fork、上下文压缩 |
