# residents（常驻服务）

> 定位：模块声明的常驻外部服务（按行 JSON-RPC 一类，当前 MCP stdio）与核心级 MCP 连接（stdio / Streamable HTTP）的统一管理——拉起、发现工具、用户确认操作定义、调用、停止、按租约回收。
> 效力：规范｜核对：2027-01-02｜依据：`src/units/business/residents/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [rules/testing.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：常驻服务的注册表与运行态（启动 / 停止、崩溃检测、租约回收）、操作发现与调用的统一入口（`api::ResidentOps`）、协议适配器端口（`ports::ServiceAdapter`）、操作定义的用户批准基线与差异裁决（`domain/`、`service.rs`）；以及**核心级 MCP 连接**（登记、stdio / Streamable HTTP 传输、静态 API key 进 vault、工具发现 / 调用、生命周期与同一套操作信任基线）。
- 不管：任何具体协议（模块声明的 MCP stdio 在 `src/units/business/residents/detail/mcp.rs`，核心级连接在 `src/units/business/residents/detail/mcp_connection.rs` / `src/units/business/residents/detail/mcp_protocol.rs` / `src/units/business/residents/detail/mcp_http.rs`，都只由组合根构造）；不做 OAuth、resources / prompts / sampling、MCP Registry 导入，也不把 Node / Python 模块接成网关。
- 不管：进程与围栏机制（在 kernel）。
- 不管：**启停有效值与落盘（归 `modules`）**；模块声明与契约（在 `modules`）；信任文档的文件机制与权限（在 `home`）。

## 入站契约与状态归属

- 入站面：`api`（`ResidentOps` + `ServiceView` / `Operation` / `OperationRecord` / `ApprovalState` / `ServiceDetail` / `OperationChange` / `ServiceState` / `Receipt` + 连接 DTO `ConnectionView` / `ConnectionDetail` / `ConnectionDraft` + 空实现 `NoResidents`）。
- 出站端口：`ServiceAdapter` / `ConnectionAdapter` / `ServiceTrustStore` / `ConnectionStore` / `ConnectionRefs` **只由 `service.rs` 持有**（R12）；适配器的 `ServiceInstance::take_refreshed_operations` 返回三态 `OperationsRefresh`（`NoChange` / `Refreshed` / `Failed`），刷新失败不得当无变化。连接登记落 `data/.home/mcp-connections.yaml`（`YamlConnections`），密钥只落加密 vault（`SecretOwner::Connection`，只允许 `api_key` 字段）。
- 状态归属：运行中的实例（模块服务 key = 模块 / 服务；连接按连接 id 独立），**失败态**（`call` 发现进程已结束 → `Failed`，带如实原因与租约）、操作定义信任记录（已批准基线 + 已拒绝候选摘要，落盘 `data/.home/services-trust.yaml`；连接也记在同一份的 `connections` 段）。会话租约用于回收（`reap`）。启停的**有效值**由 `modules` 给（用户覆盖，否则作者默认；模块停用 ⇒ 它的服务停用），启动前先查它。
- **崩溃检测**：适配器按连接事实回答 `ServiceInstance::is_alive`；下一次 `call` 发现会话已结束（EOF）时，如实标 `Failed`（原因「服务进程已结束」+ 租约）并从运行态摘除。
- **不可用的回执**：`call` 先按 `modules` 的有效值判可用性，再按运行态给**真实原因**——`模块 <m> 已停用` / `已停用（需先启用）` / `进程已结束（上次：…）` / `未启动`。回执交给模型（工具循环把它当工具结果），不靠会话侧缓存或刷新。
- **连接可见面**：`ConnectionView.operations` 只来自**已批准基线**；连接没有静态声明，运行中但未批准 / 待确认的发现绝不进工具面（fail-closed）。连接与模块服务共用操作定义批准 / 待确认 / 已拒绝状态、调用期授权门、刷新冻结与统一裁决通道（`connection_ask`，`kind = service_tools`，选项 id 仍为 `accept` / `keep_old`）。
- **模块服务可见面**：`ServiceView.operations` 是**暴露面**——服务就绪且已有批准基线时是已批准的操作定义；未就绪或无基线时是 `ServiceDecl.operations` 的静态声明；适配器发现但未获批准的定义绝不进这里。`GET /api/state` 的 `services` 只放状态摘要（含 `approval` / `approval_code` / `pending` / `refresh_problem`），完整定义 / 差异按需读 `GET /api/residents/{module}/{name}`。CLI `resident list|start|stop|enable|disable|view|approve|keep_old|call` 是终端入口；核心级连接用 `mcp list|add|rm|view|start|stop|enable|disable|approve|keep_old|call`，Web 在 设置 → MCP 连接 管理（新增 / 编辑 / 启停 / 查看确认 / 删除）：保存启用连接后自动启动并发现，未确认 / 待确认时自动打开确认弹窗；未启用不自动启动并明确提示未启用 / 未启动与待确认；自动启动或读取详情失败时保留已保存事实并给出原因与待确认提示；任何自动流程都绝不自动批准，关闭弹窗保持待确认状态（`unconfirmed` / `pending`）。确认 / 保留后明确提示已建立会话的工具面是创建时快照、不会自动重建会话，新工具需新建 / 重建会话后模型才能使用。Web 列表与 agent 配置的 chips / 选择弹层以显著徽标和警示标出待确认（未确认前模型看不到该连接的工具），并提供「确认工具定义」主操作；CLI `mcp add` 成功后输出下一步（启动 / 查看 / 确认）提示。`GET /api/state` 的 `mcp_connections` 只放状态摘要（持续暴露 `approval` / `approval_code` / `pending`），完整定义按需读 `GET /api/mcp-connections/{id}`；密钥字段永不回显，编辑留空 = 保留原密钥。
- **参数契约**：`Operation.parameters` 是服务给的 **JSON Schema 原样**（MCP 的 `inputSchema`）；核心**不解释、不校验**它——原生通道原样发进工具声明，信封通道渲染成参数说明（名字 / 类型 / 必填 / 缺省 / 可选值 / 说明）。参数错了由服务如实回绝（`isError`）。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`exec_model`、`kernel`
- 谁在用我：`agentloop`、`lifecycle`、`presentation`、`runtime`、`turn_state`

## 一、当前能力与适配器约束

- 生命周期动作 `control_resident`（只给 user）：start / stop / enable / disable / approve / keep_old。
- 会话删除时按租约回收（`reap`）；失败态也按租约清掉。会话改配在按租约撤围栏授权之前也先 `reap`：活着的租约绑定服务不能在被抽掉 ACL 后继续跑。
- 起服务时按 `secrets::resolve` 注入 env；回执经 `secrets::redact` 脱敏。
- 起服务时的围栏：缺省 `permissions.run: fenced`——模块作用域固定授予（模块根递归只读、私有区 `data/modules/<id>/userdata` 可写且带模块数据能力 scope、运行包/工具链根只读、网络断），经 kernel 守门进程与三平台围栏（Linux Landlock+seccomp / macOS Seatbelt / Windows AppContainer+Job Object+ACL 台账）。`permissions.run: full` 是显式例外（不做 OS 围栏）；与 fs/net 互斥。
- 常驻服务没有会话/工作区/调用方 agent 上下文：`fs.read: workspace` 与 `fs.*: agent` 在 `fenced` 服务启动时如实拒收并指出路（`run: full`）；`net: session` 在服务上等价于断网。
- 租约是**授权归属与回收依据**：启动时传入的租约（空 = 进程级）决定 `reap` 回收谁；进程级实例另取一次性唯一围栏租约（`call_lease`）作为 Windows 容器身份与授权归属。停止、崩溃摘除与按租约回收都释放本容器授权（`FenceHost::release_call`）；Unix 上授权随进程树终止而消失。
- 模块动作 `module.<id>.<service>.<op>` 转给 `ResidentOps::call`（管理面动作不带 `AskUser`；会话内工具循环带统一裁决通道的端口）。
- MCP stdio 适配器（`detail::McpAdapter`）：握手 / `tools/list` / `tools/call`；长驻会话走 kernel 的 `SessionHost`；`notifications/tools/list_changed` 先清标志再重列（清单变化与刷新失败都如实交回三态结果，失败保留可重试）。
- 核心级连接适配器（`detail::McpAdapter` 的 `ConnectionAdapter` 实现）：stdio 与 Streamable HTTP 都先按 **2026-07-28** 发 `server/discover`（无 initialize / 会话，每个请求带 `_meta`），现代错误 / 400 才按规范回退旧版 `initialize`（首选 2025-11-25，采用服务回选版本，兼容 2024-11-05）；HTTP 使用核心 `net::client` 出站与 `admit::acquire_outbound` 准入、`Accept` 双格式、JSON / SSE 响应、`MCP-Protocol-Version` / `MCP-Session-Id` 与 `Mcp-Method` / `Mcp-Name` / `Mcp-Param-*`（`x-mcp-header` 标注合法才进清单），每次调用前后主动重列以发现清单变化；stdio 走 kernel `ServiceHost`，显式 `unfenced`（宿主权限，仅启动用户显式配置的本地命令，日志提示），`notifications/tools/list_changed` 驱动刷新。静态 API key 只按配置送 `Authorization: Bearer` 或自定义 header，错误文案与回执脱敏。
- 父死子亡：`SessionHost::open` 走 `procs::guard` → `spawn` → `attach`（Linux `PR_SET_PDEATHSIG` / macOS `--proc-watchdog` / Windows 作业对象）；核心被强杀不留服务进程。守门进程登记进进程账（`purpose = resident`，归属 `resident/<模块>/<服务>`）：会话收掉时注销，挂不上父死子亡时如实记进账，孤儿由启动对账按身份收掉。机制见 [kernel 的「长驻子进程的账与回收」](../kernel/README.md)。
- 模型侧工具面：`ServiceView.operations` 以 `<服务>.<操作>` 进成员工具面（暴露面规则见上）；参数契约原样声明给模型，调用路由到 `ResidentOps::call`。核心级连接只对 `agents.yaml` 里声明了该连接的 agent 暴露 `<连接>.<工具>`（只取已批准基线），调用路由到 `ResidentOps::connection_call`，授权 / 差异卡 / 脱敏 / 失败态与模块服务同一条判据。待确认 / 未批准定义不进入模型提示词或模型可读回执。
- 崩溃检测与 `tools/list_changed` 刷新（三态结果 → 基线比较 → 待确认 / 冻结）。
- 适配器约束：`services.<名>.adapter` 只认组合根注册过的适配器（当前 `mcp`）；未知适配器在服务视图里如实报「未知适配器」并拒收启动。其它协议的适配器属于缺口，见 `tests/gaps.yaml` 的 `module.acp-adapter`。

## 二、操作定义信任（批准基线）

- 连接与模块服务共用本节的摘要 / 差异 / 首次基线必须人工确认 / 拒绝与刷新冻结判据（实现见 `src/units/business/residents/service/connection.rs`）；连接按连接 id 记 `connections`，不做模块启用 / 服务声明检查（改查连接配置的 `enabled`）。
- 连接生命周期（`src/units/business/residents/service/connection.rs`）：`connection_start` 发现工具但不建基线、`connection_stop` 只停实例；`start_enabled` 拉起所有 `enabled` 连接；`reap(lease)` 回收该租约的连接实例与失败态（释放围栏授权）；崩溃按 `Failed(原因)` 标记并拒绝后续调用直到重新启动；`upsert_connection` 更新配置只发布新定义快照，**不自动停 / 重启运行实例**，视图标 `definition_changed`（原因提示待显式重启），旧运行实例的调用 / 确认被拒并要求显式 `connection_start` 重连后才用新定义；`set_connection_enabled(false)` 是显式停用，立即停实例并落盘；删除连接先校验被 agent 引用（`ConnectionRefs`），再停实例、删登记、忘信任记录、清 vault 密钥。`forget_connection` 是幂等的信任清理入口。

- **完整定义**：一个操作 = `name` / `description` / `parameters`（JSON Schema）。**摘要** = 完整定义规范化 JSON 的 SHA-256（`kernel::api::hash::Sha256`）：对象键递归按字典序排序、数组保序、忽略空白与输入键序；数字统一成确定的十进制（整数值写成不带小数点的十进制，`1` 与 `1.0` 等价，`-0.0` 归一为 `0`；非整数取最短往返十进制）。`parameters` 缺省写成 `null`。实现与规则在 `src/units/business/residents/domain/operations.rs`，测试钉住键序 / 数字 / 数组顺序。
- **候选**：当前适配器发现的操作清单（按操作名校验唯一；**重复 / 空操作名是非法候选**，启动直接失败、刷新得到则冻结该服务调用且不能确认）。候选摘要 = 按操作名排序的完整定义数组（规范化 JSON）的 SHA-256。
- **基线**：`(模块 id, 服务名)` 为键，落盘**完整已批准定义 + 摘要**以及**已拒绝候选摘要**；模块版本不参与键——升级后定义相同则沿用基线，不同则待确认。
- **首次基线必须由用户显式确认**：`start` / `enable` / `start_enabled` 只发现并记下当前清单，绝不建立或更新基线。管理面（`control_resident` 的 `approve`、CLI `resident approve`、Web 模块页）把当前发现写入基线并落盘；`start_enabled` 自动拉起且无基线或发现与基线不一致时，操作保持待确认（fail-closed）（`src/units/business/residents/service.rs`）。
- **差异与四类变化**：按操作名比较基线与当前发现 → 新增 / 删除 / 说明或参数变更 / 未变（`OperationChange` 带前后完整定义与摘要）。
- **调用放行条件**：模块启用、服务启用、运行中、操作在当前发现中、当前定义摘要 == 已批准摘要。变更未批准、新增未批准、已删除、刷新验证失败一律拒绝；未受候选影响的操作继续可用。**不把调用方会话快照摘要作为硬校验**：已建立会话里已有该工具名时，批准后即可调用，不要求重建；该会话的说明 / 参数保持创建时快照，新说明只进入后续新建 / 重建会话（`src/units/business/residents/service.rs`）。
- **会话内裁决**：受影响操作在等待 / 未获批准时默认拒绝（不能等回答才拒绝），并经统一裁决通道 `AskUser` 弹出差异卡（`kind = service_tools`，选项 id 稳定为 `accept` / `keep_old`，`detail` 带完整差异）。NoAnswer / Stopped / NoOptions 一律按保留旧清单收场但不落盘；只有用户明确选 `keep_old` 才把候选摘要记为已拒绝并落盘，同一候选不再重复弹卡（手动 `approve` / `resident approve` 仍可重新确认）（`src/units/business/residents/service.rs`）。
- **并发与过期**：同服务提问单飞；提问期间不持有运行锁；回答后按当前状态重判，候选已变则过期答案不写回（不写基线、不写拒绝），必要时对新候选重新询问。
- **刷新时序**：调用前与调用后都检查刷新；启动握手发现走同一套基线比较。刷新失败 / 非法候选 → 冻结该服务的所有调用（不只受影响操作），直到一次成功验证；详情（管理面）如实给出 `refresh_problem`，模型侧回执只说明状态、不回显原因细节或未批准定义。
- **管理面动作**（均 human-only，不开放给 agent；写动作带 `expected_version`；错误态显示变化 / 待应用）：`control_resident` 支持 `start / stop / enable / disable / approve / keep_old`；`resident` 命令支持 `view`（完整定义 / 差异 / 批准状态）与 `approve` / `keep_old`；Web 模块页的「操作定义」入口弹层查看并按需确认；Web 核心级 MCP 连接列表的主操作「确认工具定义」与详情弹窗的「确认当前定义」/「保留旧清单」都只由用户显式点击触发，自动启动后仅打开弹窗，不自动批准。`/api/state` 不携带完整定义。
- **撤销模块信任**：`untrust_module` 停掉该模块的服务并清掉它的服务批准记录（含已拒绝候选摘要）；重新信任后需要重新确认操作定义。
- **定义快照与写冲突（S7）**：常驻服务信任（`services-trust.yaml`）与 MCP 连接登记（`mcp-connections.yaml`）由 `ResidentsService` 持有同一版本化不可变定义快照（数据 / `residents_version` / `residents_error`，并绑定当前模块快照版本）；Home 根窄监听 + 周期对账 + 非法内容稳定窗口：外部合法修改推进版本并收敛到 `/api/state`、`/api/domain-state` 与前端，非法 / 半写保留 last-good、稳定窗口后暴露错误态并停对应写入口，修复后自动清错并推进版本。连接校验依赖模块清单：重建 / 校验使用同一当前模块快照，模块清单错误或连接 id 与模块冲突时进入错误态，不静默沿用旧 valid。
- **所有写带 `expected_version`**：approve / keep_old / 忘模块、连接增删改 / 启停 / 确认均以视图打开时的 `residents_version` 为基线；写前直接从权威盘面读取并校验，外部修改先发布新快照再返回 `version_conflict`，不静默覆盖；CLI 自动注入当前版本（显式传入优先）。外部定义变化**不自动启动 / 停止 / 重启**任何运行中的服务 / 连接；启动 / 调用 / 确认基于权威当前定义，运行实例配置摘要变化时视图标待应用并拒绝旧实例调用，只有显式重载 / 重连触发。错误态阻断对应写入口。Web 读模型消费一次同不可变定义快照视图 `ResidentsStateView`（版本 / 错误 / 服务 / 连接同源；连接 `key_configured` 复用同一请求已取得的 `VaultStateView`，不重复读盘）。
- **损坏的信任文档**：`services-trust.yaml` 解码失败、操作名与定义不一致、摘要与定义不一致 → 装配失败（fail-closed）并如实报错；运行期外部损坏经稳定窗口保留 last-good 并暴露 `residents_error`，写前从权威盘面读盘失败也拒绝写入；保存失败如实报错且不改内存基线。

## 改动本单元时必须同步

- 新增 / 变更适配器端口或信任存储端口 → [rules/testing/doubles.md](../../rules/testing/doubles.md) 的端口矩阵；真实适配器（当前 `mcp`、`yaml_service_trust`）在 `detail/`，只由组合根构造。
- 模块的 `services:` 声明契约见 [rules/specs/module.md](../../rules/specs/module.md)；声明解析在 `workspace`。
- 信任文档的文件名 / 权限在 `src/units/resource/home/domain/doc.rs` 的 `Doc::ServicesTrust`；落盘路径描述见 [home/README.md](../home/README.md) 与 [state.md](../architecture/state.md)。
- 真机演示与回归载体：`modules/mcp-toolbox` + `demo/run-demo-mcp.mjs`（真实模型、真机）；`tests/cross-platform/e2e/` 的 mcp 场景（夹具 + Mock 供应商，进 CI；含运行中改定义与拒绝 / 批准两条路径）。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |