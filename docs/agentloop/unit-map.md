# 单元地图 · agentloop

> 定位：agentloop（单会话运行时）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/business/agentloop/api.rs`

> 本文是 **agentloop** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/agentloop.rs` | 单元根：声明 `api` / `domain` / `engine` 三个入口 |
| `src/units/business/agentloop/api.rs` | 入站面：重导出会话对象与回合事实、面装配与整场装配（含 `SessionPorts` 与 single / proxy 入口）、工具面解释与消息回灌 |
| `src/units/business/agentloop/domain.rs` | 定义入口：声明 `assemble` / `assembly` / `explain` / `member_tools` / `policy` / `ports` / `reply` / `session` 八个概念子模块 |
| `src/units/business/agentloop/domain/session.rs` | 单 agent 会话运行时：上下文、行 id、回合与回复簿记、压缩、约定文档上下文（名单 / 账本 / 回执） |
| `src/units/business/agentloop/domain/session/context_docs.rs` | 约定文档上下文：名单（意图）与账本（现状）两份事实、`DocAction` 收敛判据（注入 / 判变化 / 停止跟踪）、头部注入行与变化 / 删除回执 |
| `src/units/business/agentloop/domain/session/prompt.rs` | 系统提示拼装：agent 身份与代理会话身份两条入口、模块提示、回合参数、环境块 |
| `src/units/business/agentloop/domain/member_tools.rs` | 成员工具面：会话创建时定下的工具 id、`ToolFace`、上下文判定面（`ContextHooks`）与执行面句柄 `exec`；工作台策略与它给的回合钩子 `driver`；shell 状态槽与按内容日志派生最近一次 shell（`last_shell`） |
| `src/units/business/agentloop/domain/assemble.rs` | 工具面的**唯一装配机**：`assemble(FaceInput) -> SeatFace` 用 `face_ids` 把模式工具组、工作台策略 `tools()`、模块工具与 `injected_tools` 选进面；`service_ops_of` 把常驻服务视图的 `operations`（含未就绪的静态声明）并入，`serviced_tools` 拼服务参数行；同时按 `policy.plan` 配执行者与回合钩子 |
| `src/units/business/agentloop/domain/explain.rs` | 工具面的解释（纯函数，不碰 IO、不执行）：与装配共用 `face_ids` 与服务操作派生，列出 `mode_tools` / `policy_tools` / `injected_tools` / `declared`（按当前 `mode` 投影）/ 能力面、每个 id 的授权判定与理由、孤儿 id 与文本点名了面外工具（`leaks`）；给 `session explain` 与人读诊断用 |
| `src/units/business/agentloop/domain/policy.rs` | 授权端口：`Policy::decide`、无额外规则的默认实现 `DefaultPolicy`（在放行面里 `Allow`，否则 `Deny`）、`ToolRequest { tool, allowed }`、`verdict_of` / `granted_note` 与 `default_policy`；职责与「在不在场」分开 |
| `src/units/business/agentloop/domain/assembly.rs` | 一席的整场装配：参数对象 `MemberEnvParts` / `MemberSpec` / `SingleSpec` / `RebuildSpec` / `ProxySpec`，`member_tools` 造工具面活对象（**只在本单元内构造与持有**）、`open_exec` 按声明与事实从 `SandboxPolicies` 开执行句柄，以及 `single_session` / `rebuild_single` / `proxy_session` 三个在世形态入口 |
| `src/units/business/agentloop/domain/ports.rs` | 装配一席的端口参数对象 `SessionPorts`（llm / 日志 / 提示词册 / 工具总表 / 工具执行 / 执行环境策略表 / 常驻服务 / 工作台策略表 / 上下文判定 / 压缩通道）；与装配机同单元，否则 `mechanism` 内成环 |
| `src/units/business/agentloop/domain/reply.rs` | 消息回灌：一次模型回复与工具结果 → 发给模型的消息序列（实时与重建的唯一来源） |
| `src/units/business/agentloop/engine.rs` | 引擎门面：声明 `decls` / `driver` / `feedback` / `io` / `round` / `tools` 六个子模块 |
| `src/units/business/agentloop/engine/driver.rs` | 单回合驱动：在一条 `AgentSession` 上跑发言 / 派发 / 继续 / 压缩（取消与短暂事件出口按形参传） |
| `src/units/business/agentloop/engine/decls.rs` | 工具声明面的值类型与 `tool_decls` 装配（`round` 与 `tools` 共用一份） |
| `src/units/business/agentloop/engine/feedback.rs` | 工具拒绝回执与可用清单（`available_tools` / `refuse` / `deny`） |
| `src/units/business/agentloop/engine/io.rs` | 回合 IO 与结论：`TurnIo`（调用参数 / 裁决队 / 提问端口）与 `MemberTurn` / `CompactedTurn` |
| `src/units/business/agentloop/engine/round.rs` | 轮循环与行构造：请求装配 `assemble`、`converse_with`、`build_round_lines`（唯一构造函数）、轮 / 回复词汇 |
| `src/units/business/agentloop/detail/shell_control.rs` | shell-only 的会话工具门：私有目录 shim、队列轮询、用完整工具面执行；按实际执行目标的 OS 选前缀并用 guest 视图路径，本机档把 `solomni filetools` 直通真实可执行文件 |
| `src/units/business/agentloop/detail/shell_control/windows.rs` | PowerShell 语法的 shim 入口：Windows 宿主与 Windows guest 共用；本机档 `solomni filetools` 直通真实可执行文件，其余走 Python shim |
| `src/units/business/agentloop/detail/shell_control/unix.rs` | POSIX shell 语法的 shim 入口：Linux / macOS 宿主与 guest 共用；本机档 `solomni filetools` 直通真实可执行文件，其余走 Python shim |
| `src/units/business/agentloop/detail/shell_control/solomni.py` | shell-only 的 Python shim：参数转 JSON、请求/响应队列 |
| `src/units/business/agentloop/engine/tools.rs` | 成员回合的工具循环：能力面在场（`face_has`）→ `Policy`（只看能力面）→ 元工具就地分派 / 回报 / `shell` / `filetools_*` / 核心自有 `ToolHandler` / 模块外部工具 → 并发调度 → 回填；`shell` 与模块命令都经 `Sandbox::precheck` / `run`，引擎不按执行环境分叉；批末采纳经工作台策略给的 `BenchDriver::after_batch`（只有共享工作树驱动实现），引擎不认识版本库 |
