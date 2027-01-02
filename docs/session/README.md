# session（会话）

> 定位：会话用例与编排——历史落盘、会话树与一席的装配（单会话运行时在 `agentloop`，裁决队与 multi_node 运行记录在 `turn_state`）。
> 效力：规范｜核对：2026-12-28｜依据：`src/units/business/conversation/session/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [rules/testing.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：会话历史的落盘与读写（实现 `turn_state` 的两个端口面 `History` / `HistoryOps`）、会话树派生（子树 / 工作根 / 配置归属 / guest 租约）。meta 读取 / 解析失败的会话目录不进入列表，由 `damaged()` 带着相对历史根的 `meta.yaml` 路径与原始错误文案列出（`/api/state` 的 `history_damaged` 消费它）。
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
- 内置 agent 预设（`agents/presets.yaml`，由 `src/units/business/catalog/registry/detail/yaml_presets.rs` 读入）一改 → 提示词册子的机制条目（`prompts/shared/mechanisms.yaml`，按 `when.has_tool` 过滤）同跟；内置预设只读，agent 的 `create_session` 只接受内联临时 agent。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
| [`session-model.md`](session-model.md) | 主 / 子会话、回合、发言标记、fork、上下文压缩 |
