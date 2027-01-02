# 单元地图 · session_ops

> 定位：session_ops（会话用例）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/business/session_ops/api.rs`

> 本文是 **work** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

> 它是**工作用例的唯一落点**：建工作的两段、改配、视图、模型视图、运行报告、guest 生命周期、建议与激活都只在这里实现。
> 它**不持会话状态、不持端口**：会话在世表 / 运行态 / 裁决队归 `turn`，登记处与探针按次由 `runtime` 以形参传入。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/session_ops.rs` | 单元入口与公开面 |
| `src/units/business/session_ops/api.rs` | 入站 DTO 与 guest 三类：`SessionSpec` / `SessionOpened` / `SessionTypeView` / 视图与报告、`GuestBoot` / `EditGuest` / `GuestDiagnose`、两段式中间结果 `PreparedActivation` / `ReadyActivation` |
| `src/units/business/session_ops/domain.rs` | 建工作的纯逻辑：工作名校验、模块去重、单会话合并、工作形态文案、开场事实判定 |
| `src/units/business/session_ops/service.rs` | 工作方法族的入口：`SessionOpsService` 的入站面与两段结果（`PreparedSession` / `PendingSession` / `PreparedEdit`）、模块声明的能力表、运行包重建判据 |
| `src/units/business/session_ops/service/anchor.rs` | 消息锚点的 fork 侧：`fork_source` / `finish_fork` / `anchor_at` 校验源会话、复制转录前缀并让版本库为新会话铺锚点分支/检出 |
| `src/units/business/session_ops/service/work_ops.rs` | 工作台 IO 面：生成收尾锚点、只读版本查询（状态 / 差异 / 历史 / 提交展开）、人的写版本动作与受控 work CLI；`runtime` 在调用/生成线程直接持可克隆句柄，不占核心命令队列 |
| `src/units/business/session_ops/service/create.rs` | 建工作两段与 guest 启动：占名、备工作区、装通道、起 guest、失败撤销；代理会话的创建与启动目录收成外部工作区的 `ambient_workspace` 也在这一处 |
| `src/units/business/session_ops/service/place.rs` | 创建落点与回滚：`Place` / `Discard` / `Rollback`、按名字落一个工作区（`land_workspace`）、解析落点（`resolve_place`：子会话沿父链继承、顶层加入已有工作区或新建）；靠写访问控制项成立的围栏在这里拒绝外部共享区（`fences_owned_targets` / `refuse_external_root`）；工作区改名 / 换根（`rename_workspace` / `rebind_workspace_root`）从这里转发到工作区台账 |
| `src/units/business/session_ops/service/config.rs` | 会话配置读写：配置视图、改配两段、权限档提交、围栏撤权、配置记录落盘 |
| `src/units/business/session_ops/service/views.rs` | 会话与文件视图：在世会话 × 历史的并集、继续判据、会话树与顶层会话只读投影（`session_tree` / `session_list`）；`session_views` 接收调用方的同一份 `HistorySnapshot`（列表 / 损坏条目 / 会话视图同源，权限链、用量、工作区、工作树、父会话、约定文档都从快照记录取），可按 `sid` 只组装一条，不再逐个调用 `history.meta()` 或自行取快照；每请求只取一次工作区共享快照并按 id 查表，不按会话重复检查工作区根失联；执行环境就绪与能力在同请求内按 (策略, 目标) / 策略缓存，避免每会话重复探测；文件视图、可续传上传协议（`upload_begin` / `upload_chunk` / `upload_status` / `upload_finish` / `upload_abort`，暂存在工作区 `.uploads/`，元数据 + 分片可恢复）、日志、提交恢复、工作区视图（含外部根失联标记 `root_missing`）、共享根寻址 `shared_root`（在文件夹显示用） |
| `src/units/business/session_ops/service/model.rs` | 调用参数与思考档：流式与预算取值、思考片段、树上可用思考档、按根设置；思考视图支持从共享快照取工作根与子树模型（`thinking_view_for_root_snapshot`） |
| `src/units/business/session_ops/service/report.rs` | 运行包报告与执行环境视图（`SandboxChoices` 按策略 id 列可选）：模块声明的能力、包库可用版本、缺失清单、权限视图；平台 / 库判定与计划派生在 `catalog` 的 `packages`（`run_plan`），本文件只留 `plan_for_meta_with` 取会话与名册后转调 |
| `src/units/business/session_ops/service/host.rs` | 宿主工具路径：QEMU / virtiofsd / smbd 与共享工具选择（用 kernel 平台事实 `IS_WINDOWS`） |
| `src/units/business/session_ops/service/guest_job.rs` | 起停 guest 的两段式：核心准备参数（`GuestBoot` / `GuestDiagnose`），调用方线程执行；稳定根判据（`stable_roots` / `check_stable_roots`）也在这里 |
| `src/units/business/session_ops/service/activation.rs` | 会话启用与激活两段：构建请求、准备与提交；按转录重建与准入转调 `turn`（`ensure_session` / `resume_subtree`） |
