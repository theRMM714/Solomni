# residents（常驻服务）

> 定位：模块声明的常驻外部服务（按行 JSON-RPC 一类，当前 MCP stdio）的统一管理——拉起、发现操作、调用、停止、按租约回收。
> 效力：规范｜核对：2026-12-28｜依据：`src/units/business/residents/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [rules/testing.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：常驻服务的注册表与运行态（启动 / 停止、崩溃检测、租约回收）、操作发现与调用的统一入口（`api::ResidentOps`）、协议适配器端口（`ports::ServiceAdapter`）。
- 不管：任何具体协议（当前 MCP stdio 在 `src/units/business/residents/detail/mcp.rs`，只由组合根构造）。
- 不管：进程与围栏机制（在 kernel）。
- 不管：**启停有效值与落盘（归 `modules`）**；模块声明与契约（在 `modules`）。

## 入站契约与状态归属

- 入站面：`api`（`ResidentOps` + `ServiceView` / `Operation` / `ServiceState` / `Receipt` + 空实现 `NoResidents`）。
- 出站端口：`ServiceAdapter` **只由 `service.rs` 持有**（R12）。
- 状态归属：运行中的实例（key = 模块 / 服务）、**失败态**（`call` 发现进程已结束 → `Failed`，带如实原因与租约）；会话租约用于回收（`reap`）。启停的**有效值**由 `modules` 给（用户覆盖，否则作者默认；模块停用 ⇒ 它的服务停用），启动前先查它。
- **崩溃检测**：适配器按连接事实回答 `ServiceInstance::is_alive`；下一次 `call` 发现会话已结束（EOF）时，如实标 `Failed`（原因「服务进程已结束」+ 租约）并从运行态摘除。
- **不可用的回执**：`call` 先按 `modules` 的有效值判可用性，再按运行态给**真实原因**——`模块 <m> 已停用` / `已停用（需先启用）` / `进程已结束（上次：…）` / `未启动`。回执交给模型（工具循环把它当工具结果），不靠会话侧缓存或刷新。
- **操作清单变化**：服务报告 `notifications/tools/list_changed` 时适配器交回新清单（`take_refreshed_operations`），运行态就地刷新，下一次装配的工具面随之反映。
- **可见面**：`ServiceView.operations` 进模型工具面（原生声明 + 信封清单）——未就绪时来自 `ServiceDecl.operations` 静态声明，就绪后来自适配器发现的清单；`GET /api/commands` 对 user 可见同一批动作，CLI `resident list|start|stop|enable|disable|call` 是终端入口。
- **参数契约**：`Operation.parameters` 是服务给的 **JSON Schema 原样**（MCP 的 `inputSchema`）；核心**不解释、不校验**它——原生通道原样发进工具声明，信封通道渲染成参数说明（名字 / 类型 / 必填 / 缺省 / 可选值 / 说明）。参数错了由服务如实回绝（`isError`）。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`exec_model`、`kernel`
- 谁在用我：`agentloop`、`lifecycle`、`presentation`、`runtime`、`turn_state`

## 一、当前能力与适配器约束

- 生命周期动作 `control_resident`（只给 user）：start / stop / enable / disable。
- 会话删除时按租约回收（`reap`）；失败态也按租约清掉。会话改配在按租约撤围栏授权之前也先 `reap`：活着的租约绑定服务不能在被抽掉 ACL 后继续跑。
- 起服务时按 `secrets::resolve` 注入 env；回执经 `secrets::redact` 脱敏。
- 起服务时的围栏：缺省 `permissions.run: fenced`——模块作用域固定授予（模块根递归只读、私有区 `data/modules/<id>/userdata` 可写且带模块数据能力 scope、运行包/工具链根只读、网络断），经 kernel 守门进程与三平台围栏（Linux Landlock+seccomp / macOS Seatbelt / Windows AppContainer+Job Object+ACL 台账）。`permissions.run: full` 是显式例外（不做 OS 围栏）；与 fs/net 互斥。
- 常驻服务没有会话/工作区/调用方 agent 上下文：`fs.read: workspace` 与 `fs.*: agent` 在 `fenced` 服务启动时如实拒收并指出路（`run: full`）；`net: session` 在服务上等价于断网。
- 租约是**授权归属与回收依据**：启动时传入的租约（空 = 进程级）决定 `reap` 回收谁；进程级实例另取一次性唯一围栏租约（`call_lease`）作为 Windows 容器身份与授权归属。停止、崩溃摘除与按租约回收都释放本容器授权（`FenceHost::release_call`）；Unix 上授权随进程树终止而消失。
- 模块动作 `module.<id>.<service>.<op>` 转给 `ResidentOps::call`。
- MCP stdio 适配器（`detail::McpAdapter`）：握手 / `tools/list` / `tools/call`；长驻会话走 kernel 的 `SessionHost`。
- 父死子亡：`SessionHost::open` 走 `procs::guard` → `spawn` → `attach`（Linux `PR_SET_PDEATHSIG` / macOS `--proc-watchdog` / Windows 作业对象）；核心被强杀不留服务进程。守门进程登记进进程账（`purpose = resident`，归属 `resident/<模块>/<服务>`）：会话收掉时注销，挂不上父死子亡时如实记进账，孤儿由启动对账按身份收掉。机制见 [kernel 的「长驻子进程的账与回收」](../kernel/README.md)。
- 模型侧工具面：`ServiceView.operations` 以 `<服务>.<操作>` 进成员工具面（未就绪也进，声明来自 `ServiceDecl.operations`；就绪后以适配器发现为准），**参数契约原样声明**给模型，调用路由到 `ResidentOps::call`。
- 崩溃检测与 `tools/list_changed` 刷新。
- 适配器约束：`services.<名>.adapter` 只认组合根注册过的适配器（当前 `mcp`）；未知适配器在服务视图里如实报「未知适配器」并拒收启动。其它协议的适配器属于缺口，见 `tests/gaps.yaml` 的 `module.acp-adapter`。

## 改动本单元时必须同步

- 新增 / 变更适配器端口 → [rules/testing/doubles.md](../../rules/testing/doubles.md) 的端口矩阵；真实适配器（当前 `mcp`）在 `detail/`，只由组合根构造。
- 模块的 `services:` 声明契约见 [rules/specs/module.md](../../rules/specs/module.md)；声明解析在 `workspace`。
- 真机演示与回归载体：`modules/mcp-toolbox` + `demo/run-demo-mcp.mjs`（真实模型、真机）；`tests/cross-platform/e2e/` 的 mcp 场景（夹具 + Mock 供应商，进 CI）。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
