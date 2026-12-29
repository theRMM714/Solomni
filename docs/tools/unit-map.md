# 单元地图 · tools

> 定位：tools（工具与围栏）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/business/tools/api.rs`

> 本文是 **tools** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/tools/api.rs` | 入站面：`Tools`（工具总表与保留目录名）、`ToolExec`（执行模块 / `shell` 工具、释放围栏授权）与 `CommandBook`（产品命令面）的用例面与公开类型重导出；同时重导出预算、env、fence、shell 事实与 `ToolNotes` 等纯规则 |
| `src/units/business/tools/service.rs` | `tools` 单元的用例与端口持有者：持工具总表与名字表（`SystemTools`）及 `ProcessRunner` / `FenceHost` / `FenceGate` 三个端口；执行模块工具与 `shell`、释放围栏授权（本文件不碰文件系统） |
| `src/units/business/tools/service/fence.rs` | 围栏裁决（`ToolFenceGate`）：必要落点授不上时问用户、按裁决无围栏跑一次或拒绝；回执文案与停会话在这里 |
| `src/units/business/tools/ports.rs` | 出站端口：工具总表与名字表的加载 `SystoolsSource` 与其数据形态 `SystemTools` |
| `src/units/business/tools/domain/host_exec.rs` | 本机执行策略与执行句柄（含 `ExecKind::FileTools` 的 stdin helper 调用与只给 exe 的只读授予）：`host_policy(tools)` 交出 `HostPolicy`（`decl` 无参数、`check` 禁 `params` / `pins`、`facts` 恒本机、`open` 给 `HostSandbox`），`host_capabilities()` 是本机围栏策略声明的能力清单（`decl` 与 `--print-host-capabilities` 共用这一份；`net_local_ports` 按本机判，落不下去就不声明），`host_sandbox(tools)` 直接给句柄；`HostSandbox` 按 `ExecKind` 分派 `ToolExec::run_shell` / `run_module`，`fence_prep` 从 `kernel::api::process::take_fence_prep` 取（执行端口契约在 `sandbox`，实现留在本单元） |
| `src/units/business/tools/domain/budget.rs` | 重导出 `exec_model` 的 `ResultBudget` / `Continuation` / `cap_result_with`（模型可见的截断只有那一份口径）；`continuation_for(module, tool)` 判续读提示用哪一类（模块与 `shell` 属执行类给命令式，其余按 `Read` 给 offset/limit 提示） |
| `src/units/business/tools/domain/systool.rs` | 工具单元共用的纯规则：参数不符回执 `arg_fault_text`、`ToolOutcome` 重导出、工具说明素材 `ToolNotes` 与 `tool_notes`、`submit_report` 的按声明校验与回执 `report_outcome` |
| `src/units/business/tools/domain/module_tools.rs` | 模块清单 → 工具面：把 `module.yaml` 声明的工具与参数契约转成 `tools` 单元认识的形态（`ToolDecl::schema`），并把静态模块工具与服务操作的参数合并渲染成**一段** |
| `src/units/business/tools/domain/table.rs` | 工具总表的纯数据形态（`SystemTools`）：总表自检（id 非空且无空白）、名字保留名与动作审计格式化；工具面由 `agentloop` 单元的唯一装配机（`src/units/business/agentloop/domain/assemble.rs` 的 `assemble`）按会话创建时固定的四类事实现拼 |
| `src/units/business/tools/domain/fence.rs` | 围栏描述符的派生策略与裁决卡材料（`fence_ask` / 选项 id；描述符与落点判据在 `crates/kernel/src/kernel/contracts/fence.rs`） |
| `src/units/business/tools/domain/env.rs` | 一席的工具运行环境：`member_env`（围栏计划 + 模块变量 + PATH 入口 + 工具链根，宿主档才带基础根；`net` 取会话 `AccessPlan.net`）；包事实以「包根 + PATH 入口」两个值进来 |
| `src/units/business/tools/domain/shell.rs` | 执行类系统工具 `shell` 的纯规则：参数 / timeout 解析、命令长度、共享区执行位提示、回执解析与 `ShellFacts`（退出码 / 状态 / cwd·耗时 / 截断） |
| `src/units/business/tools/detail/yaml_systools.rs` | `SystoolsSource` 的装配输入：从编译期统一命令目录 `CommandBook` 投影 `ToolBook`，再经 `Assets` 拿 `names.yaml` 并解码（名字表落点与读盘在 `assets`，缺文件如实报装配错误） |
