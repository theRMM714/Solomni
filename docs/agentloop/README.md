# agentloop（单会话运行时）

> 定位：一条 agent 会话的运行时——会话状态与簿记、成员工具面与面装配、回合引擎（`mechanism`）。
> 效力：规范｜核对：2026-12-28｜依据：`src/units/business/agentloop/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [rules/testing.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：单 agent 会话运行时 `AgentSession`——上下文、行 id、回合与回复簿记、压缩、约定文档上下文（名单 / 账本 / 回执）；回合参数 `SessionParams` 与提示拼装。
- 管：成员工具面 `ToolFace` / `MemberTools`，以及工具面的**唯一装配机**（`FaceInput` → `SeatFace`）；`last_shell` 这类按内容日志派生的运行事实；`MemberTools` 持上下文判定面（`ContextHooks`，只有约定文档）。
- 管：回合引擎——发言 / 派发 / 继续 / 压缩入口、轮循环与行构造、工具循环与放行策略、回合端口与结论类型；`run_prepared` 是单 agent 与节点共用的收尾。
- 管：消息回灌（`reply_msgs` / `tool_result_body`）与按转录重建（含工具面与约定文档账本）；行 / 事件算术在 `transcript`（`src/units/business/transcript/domain/content.rs`）。
- 不管：会话身份与声明（元信息、类型表、留档策略在 `src/units/business/session_model/`）。
- 不管：历史落盘（`src/units/business/conversation/session/detail/`）、裁决队列与 multi_node 状态（`src/units/business/turn_state/domain/`）、会话树派生（`src/units/business/conversation/session/service/tree.rs`）、呈现与命令队列（`presentation` / `runtime`）。
- 不管：模型通道与工具机制（在 `llm` / `tools` / `workspace` / `vm` / `residents` 各自端口后）。

## 入站契约与状态归属

- 入站面：`api`——重导出上述形状与函数（其它单元与呈现层只准用这里）。
- 出站端口：无自有端口；引擎按调用方注入的 `Chat` / `Llm` / `Prompt` / `Tools` / `ResidentOps` / `SandboxPolicies` / `BenchPolicies` / `Context` / `CompactChatFactory`（`SessionPorts`）干活。
- 状态归属：`AgentSession` 是**一条会话的运行态**，活在会话表里（`turn` 持有并驱动它）；本单元不持有跨会话状态。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`catalog`、`context`、`exec_model`、`i18n`、`llm`、`prompt`、`receipt`、`registry_model`、`residents`、`sandbox`、`session_model`、`tool_names`、`tools`、`transcript`、`viewdrive`、`workbench`（以及地基 `kernel`）
- 谁在用我：`runtime`、`session_ops`、`turn`、`turn_state`，以及组合根与呈现层

## 一、为什么是独立单元

- 会话单元原有 9.2k 行，其中会话运行时（会话对象 1.1k、工具面 561、面装配 209、回合引擎约 2.6k、核心操作回路 330）与**用例层**（历史落盘、会话树、裁决队、流程面、fork 编排）混在一起：读一条元信息、跑一个回合、写一次历史，全都指向同一个单元，扇出 17。
- 拆出来以后：**运行时**只向下依赖机制单元（模型、工具、工作区、会话模型），**用例**留在会话单元向下调用运行时；`turn` / `session_ops` / `runtime` 不再为了驱动一个回合而拖进历史落盘与裁决队。
- 为什么是 `mechanism` 而不是 `pure`：它按端口驱动 IO（`Chat` / `Tools` / `Vm` / `Workspace`），持有跨回合会话状态，不满足纯单元的「无 IO、无状态、无端口」。
- 为什么不把裁决队一起搬：它要在调用方线程上等待一个答案，并与回合状态一起被 `turn` 释放；搬进运行时会让依赖面横跨「回合状态」，而拒绝与放行属于用例层的职责。

## 改动本单元时必须同步

- 改 `AgentSession` 的字段或簿记方法 → `docs/session/session-model.md`、`src/units/business/turn/`（驱动点）、`src/tests/session/`。
- 改工具面装配（`assemble` / `face_ids`）→ `src/tests/tools/face.rs`、`docs/agentloop/tools-and-roles.md`。
- 改回合引擎的端口或结论类型 → `src/units/business/turn/turn/service/`、`src/tests/tools/`、`docs/session/session-model.md`。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |