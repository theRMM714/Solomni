# 单元地图 · turn_state

> 定位：turn_state（回合状态与裁决机制）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/business/turn_state/api.rs`

> 表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)。
> 单元根 `src/units/business/turn_state.rs` 与 `domain.rs` 是骨架，不入本表。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/turn_state/api.rs` | 入站面：转出 `Turn` / `Session`、裁决队、流程契约与工厂、`session_ask`、`History` / `HistoryOps` 两个端口面（含共享快照 `snapshot()` 及其中的损坏会话条目）；`domain` 不出单元，装配一席的 `SessionPorts` 随装配机在 `agentloop` |
| `src/units/business/turn_state/domain/ask.rs` | 裁决通道的回合侧实现：`AskUser`（推一条问题并阻塞等一个选项 id；空选项集回 `NoOptions` + `Notice`、不自停会话；没人答回 `NoAnswer` + `Notice`；停止 / 关闭按「拒绝」解开）与 `AskDesk` 的实现 `DeskFace`（`later` / `pending` / `head` / `drop_head` 四个窄方法转发给裁决队） |
| `src/units/business/turn_state/domain/decisions.rs` | 裁决队：队里存 `kernel::Ask`（`Entry { id, ask, slot }`），两个入口——`later` 不阻塞、可重建（沿用原卡号）与 `wait` 阻塞、线程绑定（不重建）；先来后到、队首可见可答、回答校验（卡号是队首 + 选项属于该卡）、整队作废（停止 = 拒绝）把等待方解开；对外出 `Gates` 与出队票 `GateTicket { option, note, ask }` |
| `src/units/business/turn_state/domain/live.rs` | 在世表与运行态：`Session` 两种形态（单 agent / 一个流程槽）、`TurnState`（运行态、工作台版本写入占位、创建占位、裁决通道表、shell 活进程槽） |
| `src/units/business/turn_state/domain/multi.rs` | multi_node 工具的运行状态：可序列化的 `MultiBook` / `MultiRun` / `MultiNode` / `MultiStatus`（Pending / Running / Done / Failed），子会话反查；父会话 meta 存快照 |
| `src/units/business/turn_state/domain/turn.rs` | 会话本体 `Turn`：持状态与端口，转发全部状态访问器，交出 `session_ports`，给 `running_refusal` / `work_write_refusal` 与写版本占位的唯一实现 |
