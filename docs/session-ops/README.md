# session_ops（会话用例）

> 定位：会话用例——建工作的两段、改配、档案与视图、模型视图、运行报告、guest 生命周期、建议与激活。
> 效力：规范｜核对：2026-12-28｜依据：`src/units/business/session_ops/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [TESTING.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：**建工作的两段**——`prepare_work`（核心：校验、占名、备工作区、解模块、出计划）与 `commit_work`（核心：装配会话、准入、开场事实）；中间那段慢步骤（`GuestBoot`）在调用方线程上跑，失败由 `abort_work` 撤销，占名与空目录都不留。
- 管：**改配**——`session_config` / `prepare_edit` / `commit_edit` / `set_permission_profile`：权限档、思考档、约定文档名单与围栏撤权。
- 管：**工作形态的落盘形状**——`SessionSpec` / `SessionOpened` / `SessionMeta` 的装配顺序、通道解析（`src/units/business/session_ops/service/create.rs` 的 `resolve_channels`）、工作区声明解析（同文件的 `resolve_workspace_decl`，落到 `session_model::api::WorkspaceDecl`）与工作名校验（`domain::validate_work_name`）。
- 管：**视图**——`SessionView`（在世会话 × 历史的并集与继续判据）、`FilesView`、工作日志与提交历史。
- 管：**消息锚点与 fork**——生成完成后给顶层独立工作树单会话按本轮所有新消息行记锚点（`Anchor`），由 `versions::work_anchor_lines` 拍工作副本与暂存区；`fork_source` / `finish_fork` 复制消息前缀并用锚点建新分支/检出，原会话不动；锚点失败只记日志，不阻塞生成。
- 管：**工作台 IO 边界**——`WorkOpsService` 同时实现 `AnchorOps` 与 `WorkOps`（`api.rs`）：生成收尾锚点在生成收尾线程执行，受控 work CLI 与只读工作台查询（状态 / 差异 / 历史 / 提交展开）在调用线程执行；核心线程只做生成态判定与短状态变更。写工作台动作仍在 `SessionOpsService` 里经 `&Turn` 做生成态拒绝。
- 管：**模型视图**——思考片段、树上可用思考档与按根设置（`ThinkingView` / `thinking_view_for_root`）；单次调用的通道参数 `llm_opts` / `llm_opts_for` 判据在 turn（`src/units/business/turn/turn/service/model.rs`），本单元只转调。
- 管：**运行报告**——包库可用版本、缺失清单、执行环境视图（`RuntimeReport` / `SandboxChoices`：可按策略 id 列出可选的执行环境策略）与权限视图（`PermissionView`）。
- 管：**guest 生命周期**——`GuestBoot` / `EditGuest` / `GuestDiagnose` 的起停诊断两段式（单次销毁的 `GuestStop` 归 `vm`），以及稳定根的判据（`stable_roots` / `check_stable_roots`）。
- 管：**建议与激活**——`activation_build_request` / `prepare_activation` / `commit_activation` 启用历史会话的两段。
- 不管：命令队列与生成驱动——谁在什么时候取走会话、生成完怎么放回，由 `runtime` 决定（本单元只提供用例方法）。
- 不管：会话本体（`turn` 的 `AgentSession`）、在世表与运行态（`turn_state`）、落盘与转录（`session`）、沙箱与工作区机制（`workspace`）、虚拟机实现（`vm`）与执行计划派生（`catalog` 的 `packages`）。
- 不管：登记处与探针本体——`&dyn Registry` / `&dyn HostProbe` 由调用方按次传入，`SessionOpsService` 不持有它们（R12）。

## 入站契约与状态归属

- 入站面：`api` 的 DTO（`SessionSpec` / `SessionOpened` / `SessionTypeView`（会话类型表给界面的那份）/ `SessionConfig` / `SessionEdit` / `SessionView` / `ContinueView` / `FilesView` / `RuntimeReport` / `SandboxChoices` / `PermissionView` / `ThinkingView` / `AgentSuggestion` / `ConfigAgent` / `SessionTypeView`）与 guest 三类（`GuestBoot` / `GuestStop` / `EditGuest` / `GuestDiagnose`）；`session_ops` 自己的 `SessionOps`、`turn` 的 `TurnOps` 与 `runtime` 的 `RuntimeOps` 签名直接用这些类型。
- 状态归属：`SessionOpsService` 只持各单元的入站面（`root` / `history` / `workspace` / `versions` / `vm` / `packages` / `provision` / `modules` / `llm` / `tools` / `prompt` / `systools` / `log` / `flows`）与两张策略表（`sandbox` 的 `SandboxPolicies`、`workbench` 的 `BenchPolicies`），**不自持会话状态**：会话在世表、运行态与裁决队都在 `turn`，经形参 `&Turn` / `&mut Turn` 读写；`registry` / `probe` 同样按次传入。
- 两段式的中间产物（`PreparedSession` / `PendingSession` / `PreparedEdit` / `PreparedActivation`）只在本单元内流转，不在 `api` 出现。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`agentloop`、`catalog`、`conversation`、`exec_model`、`kernel`、`llm`、`permission`、`prompt`、`provision`、`registry_model`、`sandbox`、`session_model`、`tools`、`transcript`、`turn_state`、`versions`、`vm`、`vmstore`、`workbench`、`workspace`
- 谁在用我：`presentation`、`runtime`
- **不引用 `runtime`**：两者同为 `usecase`，`runtime` 已向下指向 `session_ops`，反向引用会成环（`units.yaml`）。

## 一、两段式：准备与提交

- `prepare_*` 只做毫秒级的状态变换与占名（占名 `turn.mark_starting` 由调用方前后配对），慢步骤（起 guest、装运行包）由 `GuestBoot::run` 在调用方线程上跑。
- `commit_*` 落盘、装配会话、开场事实；中途失败由 `abort_work` 撤销，已建的空工作区目录一起清掉。
- 两段之间的对象是不透明结果（`PreparedSession` / `PreparedEdit` / `PreparedActivation`），调用方只能原样交给 `commit_*` 或 `abort_*`（判据在 `src/units/business/session_ops/service/create.rs` 的 `abort_work` 与 `src/units/business/session_ops/service/config.rs` 的 `commit_edit`：中间结果不提供读取口）。

## 改动本单元时必须同步

- `src/units/business/session_ops/api.rs` 的 DTO → `runtime` 的 `api.rs` 签名、`src/presentation/` 的视图消费方、`src/tests/routes.rs` 的路由表都要一起改。
- `src/units/business/session_ops/service/views.rs` → `SessionView` 的继续判据与文件视图是行为契约：改判据必须同改 `src/tests/api/session.rs`、`src/tests/routes.rs`、`src/tests/runtime/proxy.rs` 的断言。
- `src/units/business/session_ops/service/create.rs` → 建工作的顺序、日志 key 与失败撤销是行为契约：改一处必须同改 `src/tests/runtime.rs`、`src/tests/api/compaction.rs`、`src/tests/session/lifecycle.rs` 的断言与 e2e 的建工作旅程。
- `src/units/business/session_ops/service/guest_job.rs` → 稳定根判据与 guest 规格是行为契约：改一处必须同改 e2e 的 `vm` 旅程段（`tests/cross-platform/e2e/driver.js`）与虚拟根产物的真机探针（`tests/linux/probes/guest_image.rs`）。
- `src/units/business/session_ops/domain.rs` → 纯判据（`merge_into_one` / `session_started` / `validate_work_name`）不碰入站面、不读盘、不发事件：行为由 e2e 的建工作旅程覆盖（具体实现的用例已移除）。
- `src/units/business/turn/turn/service/facts.rs` 的 `Turn::build_single`（装配落 `src/units/business/agentloop/domain/assembly.rs`）→ 本单元 `commit_work` 的唯一装配入口：改签名必须同改这里、[`docs/turn/unit-map.md`](../turn/unit-map.md) 的对应行与 `Turn` 的用例。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
