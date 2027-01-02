# 单元地图 · runtime

> 定位：runtime（顶层编排）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/business/runtime/api.rs`

> 本文是 **runtime** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**（表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

> 它与别的单元**平级**：只经各单元的 `api` 编排，**不持任何别人的端口**（R12）。
> 它拥有的是**没有任何参与方拥有**的那部分不变式：命令队列、门面与命令分发、跨会话编排；会话在世表、运行态、回合推进、事件台与落盘归 `turn`。
> 「工作是什么样」的用例（建工作两段、改配、视图、运行报告、guest 生命周期、建议与激活）在 `session_ops`（见 [../session-ops/unit-map.md](../session-ops/unit-map.md)），本单元只留应用编排与同名薄转发。
> 「历史生命周期」的用例（历史列表与只读打开、删除的报账与收尾、改需求后的会话重建）在 `lifecycle`（见 [../lifecycle/unit-map.md](../lifecycle/unit-map.md)），本单元只给时机。
> 「核心代理工具」的工具面（六工具的载荷、授权判据、幂等账与 `ProxyHandler`）与宿主契约 `ProxyHost` 在 `proxy`（见 [../proxy/unit-map.md](../proxy/unit-map.md)），本单元只留队列桥 `ProxyBridge` 与它的装配。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/runtime.rs` | 单元入口与公开面 |
| `src/units/business/runtime/api.rs` | 入站契约：`RuntimeOps`（启用 / 改需求 / 停止）、`CommandOps`（命令目录与分发）、`LogOps` 与动作词汇（`Caller` / `CommandCall` / `ActionView` / `CommandResult`）；另有内核词汇 `i18n` / `Note` / `Severity` 的转出（呈现层因此不必依赖 kernel）；`CliActionHost` / `cli_action_handler` 是未专门注册的 `human` / `agent` / `engine` 表面命令共用的 CLI 动作 handler（呈现层只适配命令面、语言与输出 sink），`action_and_print` / `print_receipt` 从 runtime 单元统一给出回执判断；别处单元的形状不再经这里转出 |
| `src/units/business/runtime/cli_commands.rs` | CLI 一次性命令的 runtime handler：`CliCommandHost` 把呈现层的 Faces 收窄为所需入站面；diagnose / explain / prompts / secret / resident / config / workspace / session tree / session list 等 handler 与 `register_command_handlers`；以及 `register_action_handlers`（把所有 `human` / `agent` / `engine` 表面且无专门 handler 的命令接 `cli_action_handler`） |
| `src/units/business/runtime/cli_commands/resident.rs` | `resident` CLI 面板：列清单、启停 / 开关、查看完整定义与差异、确认 / 保留旧清单、调用操作（共享父模块的取参与输出原语） |
| `src/units/business/runtime/cli_registry.rs` | 登记处资源的 CLI 一次性命令 flow：provider / agent / model / core 的列、看、写与动作面调用 |
| `src/units/business/runtime/cli_packages.rs` | 运行包管理的一次性 CLI handler：`runtime list` / `install` / `remove` 的预览、`--yes` 与 JSON/人读回执 |
| `src/units/business/runtime/service.rs` | 子模块声明与共用 import（各单元 `api` 的类型、压缩工厂、动作词汇）；不含任何用例身体 |
| `src/units/business/runtime/service/packages.rs` | 运行包管理用例 `RuntimePackageService`：列已装（Library + install.json）、安装/卸载预览与执行、占用判定（活会话 / 常驻服务 / requires 闭包） |
| `src/units/business/runtime/service/core.rs` | 核心本体 `Core`：注入面字段、21 参构造 `Core::new`、访问器（`registry` / `registry_mut` / `log_handle` / `tools_handle` / …）、`registry_write`、`sync_compact_choice`，以及一批同名薄转发（含 `ambient_workspace`、`reveal_workspace_root`） |
| `src/units/business/runtime/service/jobs.rs` | 生成中作业的取消表（`JobRegistry`）：同一会话每次生成各持一面旗；停止置位全部、摘旗按身份 |
| `src/units/business/runtime/service/handle.rs` | 核心手柄 `Handle`：`spawn` 把 `Core` 搬进 `kernel` 的 `Actor`（线程名 `solomni-core`）、`call` / `publish` / `record_notice` / `events` / `allow_tool_cards`，以及 `TurnHost` 的宿主侧实现 |
| `src/units/business/runtime/service/contracts.rs` | 各入站契约在 `Handle` 上的实现：`SessionOps` / `TurnOps` / `RuntimeOps` / `RegistryOps`（含用户 agent 工具目录 `agent_tools`）/ `HistoryOps`（`list` / `snapshot` / `open` / `delete`）/ `ModulesOps` / `LogOps`，每方法一行 `self.call(...)` 或一行转发 |
| `src/units/business/runtime/service/activation.rs` | 长步骤两段式的调用方线程侧：补编 `ensure_built`、guest 启动租约 `run_guest_boot` / `ensure_guest`、启用会话 `activate_session` |
| `src/units/business/runtime/service/control.rs` | 会话子树控制：`stop_tree` 级联停止与 `void_gates` 作废等待中的裁决 |
| `src/units/business/runtime/service/bridge.rs` | 代理工具的队列桥 `ProxyBridge`（实现 `proxy` 的 `ProxyHost`）、`Core` 的 `proxy_*` 视图族与 `inject_proxy_handler` |
| `src/units/business/runtime/service/action.rs` | 命令分发主干：`base64_decode`、`authorize_action` / `audit_action` / `execute_action` 的分派与 `CommandOps` 实现，人的写版本动作两段式分派（调用线程 `WorkOps` + 核心占位），以及建会话载荷的核心两步（`prepare_session` / `commit_session`）、工作区台账臂（`rename_workspace` / `rebind_workspace_root` / `reveal_workspace_root`） |
| `src/units/business/runtime/service/action/resident.rs` | 常驻服务动作 `control_resident`：start / stop / enable / disable / approve / keep_old 的分发与结果形状（human-only） |
| `src/units/business/runtime/service/action/local_cli.rs` | 产品本地 CLI 命令的 CommandOps 适配：`filetools_*` 与 `work_cli_*` 的 Role 守卫、单元 api 调用与回执形状 |
| `src/units/business/runtime/service/action/session.rs` | 建会话、控会话与只读视图动作：`create_session_call` / `control_session_call`（含代理归档/恢复的调用线程 meta 读写）/ `build_new_session` / `read_session_view_action`（`session_tree` / `session_list` / `list_sessions`）；`WorkWriteHold` 写入占位 RAII |
| `src/units/business/runtime/service/action/module.rs` | 模块工具动作：可用性判定、授权、清单解析与执行（`run_module_action`） |
| `src/units/business/runtime/service/action/registry.rs` | 登记处动作与设置：`execute_registry` / `apply_settings` / `probe_json`，以及探测回包的纯逻辑 `probe_view` 与其单测 |
| `src/units/business/runtime/service/env.rs` | guest 诊断的编排：`prepare_guest_diagnose` 定位会话的 guest 租约并交接给调用方线程（诊断本身在 `vm` 的 `GuestDiagnose`） |
| `src/units/business/runtime/service/compact.rs` | 压缩通道工厂 `CompactRuntime`：全局设置指向的压缩模型解析与更新 |
