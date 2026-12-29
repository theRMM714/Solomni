# turn（回合驱动）

> 定位：回合驱动的唯一实现——会话准入与派发闸、按需重建、一席事实的取用、回合推进、生成线程与 multi_node 编排、事件台与逐轮落盘手柄。
> 效力：规范｜核对：2026-12-28｜依据：`src/units/business/turn/turn/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [TESTING.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：**会话准入**——`admit` 先落盘再进在世表，`ensure_session` 不在世就按转录重建，`dispatch_gate` 按运行态拒绝派发，`resume_subtree` 把停掉的子树拉回运行态（`src/units/business/turn/turn/service/admit.rs`）。
- 管：**按需重建**——`rebuild_session` 按落盘事件与元数据重建 single / proxy 会话，`workspace_binding_of` 做加载复检，`replay_dialogue` 还原对话与压缩边界，`build_proxy` 装配代理会话（`src/units/business/turn/turn/service/rebuild.rs`）。
- 管：**一席事实的取用**——沙箱清单、权限面、工具环境与上下文预算（`src/units/business/turn/turn/service/facts.rs`）；事实都经各单元的 `api` 取，本单元不持端口。
- 管：**回合推进**——`single_say` / `continue_flow` / `identity_block` / `compact_plan` / `note_system`，以及生成前的工具形态刷新、前缀事件与 `Prepared`（`src/units/business/turn/turn/service/turn.rs`）。
- 管：**生成驱动**——单 agent、节点与压缩生成，`single.rs` 的公共收尾 `run_prepared`，以及 `spawn_detached_node` / `spawn_detached_continue` / `spawn_detached_proxy` 三个脱离调用方的点火器；线程名 `solomni-*` 是行为契约的一部分。
- 管：**multi_node 编排**（`src/units/business/turn/turn/service/multi.rs`）——节点图校验后为每个节点建普通 single 子会话并注入 `submit_report`，按 `deps` 解锁、失败向下游传播并汇总、全部结算时通知主会话；运行快照在父会话 meta 的 `multi_nodes`，启动时修复 Running 节点并重新派发。
- 管：**事件台** `EventBus`（`src/units/business/turn/turn/service/bus.rs`）——核心独占生产、按会话与序号增量取，重置快照后按会话重放；结构不出单元，只经 `EventFeed`（读）与 `Events`（写）两端。
- 管：**逐轮落盘手柄与运行态口径**（`src/units/business/turn/turn/service/history.rs`）——事件收编、`Persister` 取用与 `set_subtree_run`；落盘实现与目录布局归 `conversation::session`。
- 管：**调用参数与思考片段**（`src/units/business/turn/turn/service/model.rs`）——流式开关、超时、按登记处取思考等级；建会话与回合推进共用这一份判据。
- 不管：**在世表、运行态与创建占位、裁决队、multi_node 运行记录形状**——归 `turn_state`（`Turn` / `Session` / `Gates` / `MultiBook`），本单元只经它的 `api` 读写。
- 不管：**单 agent 会话对象与一席的装配**——`AgentSession`、工具面与 single / proxy 构造归 `agentloop`；本单元取完事实、组 `MemberSpec` 后经 `Turn::build_single` 转调。
- 不管：**落盘与命令队列**——转录的读写归 `conversation::session`（`Persister` / `History`），谁在什么时候调生成入口、命令怎么排队由宿主 `runtime` 决定。
- 不管：登记处本身——工具模式、上下文预算与核心默认模型经调用方传进来的 `&dyn Registry` 现取。

## 入站契约与状态归属

- 入站面（命令）：`api::TurnOps`——`say` / `continue_flow` / `answer_card` / `open_queue` / `compact` / `is_running`；宿主（`runtime` 的 `Handle`）实现它。
- 入站面（宿主端口）：`api::TurnHost`——取放状态、事件台、guest 起停、裁决队与提问端口、生成登记、线程点火、multi_node 通知；`api::session_ask` 是提问端口工厂。
- 入站面（生成与事件台）：`api::single_generation` / `api::compact`，`api::spawn_detached_*` 三个点火器，以及 `api::EventBus` 的读写两端与 `api::EventLine`。
- 入站面（重建）：`api::replay_dialogue`、`api::PROXY_PRIVATE_DIR` / `api::SPEAKER`（代理会话的私有目录名与说话人，只有一处）。
- 状态归属：**事件台是它唯一自持的内存状态**（上限一万条、保留五千条）；会话在世表、运行态、创建占位与 multi_node 快照在 `turn_state`，转录在 `conversation::session`。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`agentloop`（`AgentSession` / `ShellSlot` / `SessionPorts`）、`catalog`（`modules` 的 `Module` / `Roster`、`packages` 的 `PackagePlan`、`registry` 的 `Registry`、`secrets` 的 `SecretOps`）、`conversation`（转录与落盘手柄）、`exec_model`、`kernel`（`SessionId` / `Log` / `HostProbe`）、`llm`、`permission`、`prompt`、`registry_model`、`session_model`（`SessionMeta` / `RunState`）、`tools`、`transcript`、`turn_state`（`Turn` / `Gates` / `MultiNode` / `MultiRun`）、`vm`、`workspace`；本单元内的子业务直接调用，不经 `api`
- 谁在用我：`entry`、`presentation`、`runtime`、`session_ops`

## 一、取出与放回

- 生成开始时取走会话对象（`Turn::take_single`）并标运行态：核心表里只留「它在跑」这个事实，长步骤因此不占队列。
- 生成在工作线程上推进，事件经 `EventBus` 外送、逐轮经 `Persister` 落盘；结束时放回（`put_single`）并撤运行态。**取放的时机仍由调用方决定**，生成期间的取 / 交经 `TurnHost::core` 回核心线程，好让别的命令照常排队。
- 会话进表前先落盘（`admit`）：名字即目录，落盘失败就不进表；再开时 `ensure_session` 从落盘重建，不保留进程内影子。

## 改动本单元时必须同步

- `src/units/business/runtime/service/core.rs` → `turn` 字段是唯一读写口（访问器在 `turn_state` 的 `Turn` 上，runtime 只转调）：增删访问器必须同改调用点与 [`unit-map.md`](unit-map.md)。
- `src/units/business/turn/turn/service.rs` → 分区声明；加删除模块必须同改本页与 [`unit-map.md`](unit-map.md)（T0 与磁盘双向比对）。
- `src/units/business/agentloop/domain/assembly.rs` → 装配顺序、条件与错误文案是行为契约（`build_single` 的形参变化必须同改 `src/units/business/session_ops/service/create.rs`）：改判据必须同改 `src/tests/tools/shell.rs`、`src/tests/runtime.rs` 的断言。
- `src/units/business/turn/turn/service/facts.rs` → 沙箱 / 权限 / 工作区授权 / 工具环境 / 预算的取数判据只有这一处。
- `src/units/business/turn/turn/service/admit.rs` → 准入、按需重建、派发闸与子树续跑的唯一实现：改语义必须同改 `src/tests/session/turn.rs` 的用例。
- `src/units/business/turn/turn/service/multi.rs` → multi_node 的调度、失败传播、快照与恢复契约：改语义必须同改 `src/tests/tools/multi_node.rs` 与 `src/units/business/turn_state/domain/multi.rs`。
- `src/units/business/turn/turn/service/turn.rs` → 回合推进的行为契约（事件顺序、拒绝与提示文案）：改一处必须同改 `src/tests/runtime.rs` 的断言。
- `src/units/business/turn/turn/service/generation.rs` → 生成线程的线程名、事件外送与失败回调是行为契约：改一处必须同改 `src/tests/api/events.rs`、`src/tests/runtime.rs`、`src/tests/api/compaction.rs` 的断言。
- `src/units/business/turn/turn/api.rs` 的 `TurnHost` → 新加入口必须同改 `runtime` 的 `impl TurnHost for Handle`。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
