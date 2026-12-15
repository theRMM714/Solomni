# 单元地图 · tools

> 定位：tools（工具与围栏）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-10｜依据：`src/units/business/tools/api.rs`

> 本文是 **tools** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../architecture/direction.md)，业务边界判据见 [boundaries.md](../architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/tools/api.rs` | 入站面：`Tools`（工具总表与保留目录名）、`ToolExec`（执行模块 / 内置 / shell 工具、释放围栏授权）与 `CommandBook`（产品命令面）的用例面与公开类型重导出；写入门禁只以契约相认（`workbench::api::WriteGate`，实现在 `context` 的 `SessionWriteGate`） |
| `src/units/business/tools/service.rs` | `tools` 单元的用例与端口持有者：持工具总表与名字表（`SystemTools`）及 `SysIo` / `ProcessRunner` / `FenceHost` / `FenceGate` 四个端口 |
| `src/units/business/tools/service/fence.rs` | 围栏裁决（`ToolFenceGate`）：必要落点授不上时问用户、按裁决无围栏跑一次或拒绝；回执文案与停会话在这里 |
| `src/units/business/tools/ports.rs` | 出站端口：名字表与命令目录的加载 `SystoolsSource` 与内置文件工具的读写 `SysIo`（含整份读 `FileRead`、按行窗口读 `FilePage` / `read_page`、`DirEntry`、目录遍历 `walk` 与 `WalkOpts` / `WalkEntry`、流式按行扫 `scan_lines` 与 `ScanSummary`、配置类小文件 `read_small`、写盘的 `Expect` / `Mutation` / `WriteReceipt` / `WriteFault` 数据形态） |
| `src/units/business/tools/service/grep.rs` | 内置 `grep` 的匹配与输出编排：模式编译（正则 / 字面、忽略大小写）、glob 过滤、目录遍历后的目标收敛（含逐项读权限）、逐文件流式扫描与上下文拼行、命中 / 文件 / 二进制 / 无读权限计数、回执与截断说明 |
| `src/units/business/tools/service/systool.rs` | 内置工具的执行编排：解析入参 → 按声明校验 → 沙箱寻址 → 先读后改门禁（patch 按整批一次快照）→ 经 `SysIo::mutate` / `transact` 落盘（锁内版本 CAS、原子替换、跨文件回滚）→ 产出观察事实（规则在 `src/units/business/tools/domain/systool.rs` 与 `src/units/business/tools/domain/patch.rs`）；`GREP` 分发到 `src/units/business/tools/service/grep.rs` |
| `src/units/business/tools/service/clone.rs` | 内置 `work_clone` 的执行：把共享工作树忠实快照进私有沙箱 `.clone/<label>`（含未跟踪依赖、不应用过滤规则）、paths 子集与逐项读权限收口、克隆后至少留 15% 磁盘余量的守卫、写时复制优先回退全量、clean 永久删除（不登记回收、不可找回）；纯文件系统快照，不产生提交 / 基线 / refs |
| `src/units/business/tools/domain/host_exec.rs` | 本机执行策略与执行句柄：`host_policy(tools)` 交出 `HostPolicy`（`decl` 无参数、`check` 禁 `params` / `pins`、`facts` 恒本机、`open` 给 `HostSandbox`），`host_capabilities()` 是本机围栏策略声明的能力清单（`decl` 与 `--print-host-capabilities` 共用这一份；`net_local_ports` 按本机判，落不下去就不声明），`host_sandbox(tools)` 直接给句柄；`HostSandbox` 按 `ExecKind` 分派 `ToolExec::run_shell` / `run_module`，`fence_prep` 从 `kernel::api::process::take_fence_prep` 取（执行端口契约在 `sandbox`，实现留在本单元） |
| `src/units/business/tools/domain/budget.rs` | 只剩重导出与一处派生：`ResultBudget` / `Continuation` / `cap_result_with` 本体在 `src/units/pure/exec_model/domain/budget.rs`（模型可见的截断只有那一份口径）；本文件的 `continuation_for(module, tool)` 判续读提示用哪一类（执行类判定取 `pure::tool_names::is_exec`；模块与执行类给命令式、文件类给 read 的 offset/limit） |
| `src/units/business/tools/domain/systool.rs` | 内置文件工具与回报的纯规则：参数校验、观察账本（`Observations`）、回执文案与 `ToolOutcome`、参数错误文本（`arg_fault_text`）、预算上限（`MAX_*`）、补丁声明（`patch_decl`）与工具说明（`tool_notes`）；**人的命令面** `HUMAN_ACTIONS` 与 `is_human_action`（只服务呈现层，不是授权）。保留名常量与内置 / 执行 / 自由格式判定在 `pure::tool_names`，本文件经其 api 取所需常量 |
| `src/units/business/tools/domain/patch.rs` | 补丁通道（patch 工具）的纯逻辑：解析自由格式的改动文本并在文件内容上按整行应用 |
| `src/units/business/tools/domain/schema.rs` | 工具参数契约：解析、校验与渲染声明在文本层的参数 schema（内置工具在 `systools/commands.yaml`，模块工具在 `module.yaml`）；一条工具只有说明、参数与能否并发，**不含能力、发布与调用者** |
| `src/units/business/tools/domain/module_tools.rs` | 模块清单 → 工具面：把 `module.yaml` 声明的工具与参数契约转成 `tools` 单元认识的形态，并把静态模块工具与已就绪服务操作的参数合并渲染成**一段** |
| `src/units/business/tools/domain/commands.rs` | 唯一命令目录的纯数据形态（`Command` / `CommandBook` / `Phase`）：读 `systools/commands.yaml`（产品命令、动作与工具的 `tool: true` 条目、`internal` 内部协议段），做骨架校验并投影成 `Op` 与 `ToolBook`；只管声明，不管执行 |
| `src/units/business/tools/domain/op.rs` | 命令与动作的统一形状 `Op`（分组、相位、执行者、确认门槛、参数 schema、回执）与文本入口的全部派生：`parse` 把词法转成参数 JSON、`usage` 出写法、`complete` 出补全、`problems` 判自洽；一份声明供 CLI 手册、TUI 命令、Web 表单与模型工具声明共用 |
| `src/units/business/tools/domain/table.rs` | 工具总表的纯数据形态（`SystemTools`）：总表自检（id 非空且无空白）与动作审计格式化；工具面由 `agentloop` 单元的唯一装配机（src/units/business/agentloop/domain/assemble.rs 的 `assemble`）按**会话类型挂的来源**现拼 |
| `src/units/business/tools/domain/fence.rs` | 围栏描述符的派生策略与裁决卡材料（`fence_ask` / 选项 id；描述符与落点判据在 `crates/kernel/src/kernel/contracts/fence.rs`） |
| `src/units/business/tools/domain/env.rs` | 一席的工具运行环境：`member_env`（围栏计划 + 模块变量 + PATH 入口 + 工具链根，宿主档才带基础根；`net` 取会话 `AccessPlan.net`）；包事实以「包根 + PATH 入口」两个值进来 |
| `src/units/business/tools/domain/shell.rs` | 执行类系统工具 shell 的纯规则：参数 / timeout 解析、命令长度、共享区执行位提示、回执解析（退出码 / 状态 / cwd·耗时） |
| `src/units/business/tools/detail/sys_io.rs` | `SysIo` 端口的磁盘实现：纯 Rust 直接读写（严格 UTF-8、非法字节如实标注、写时建父目录）；按行窗口读流式扫完整份算行数与哈希；目录遍历走 `ignore::WalkBuilder`（不跟链接、按路径排序、规则剪枝），流式按行扫用 `BufReader` 且不受整份读上限约束；写盘在跨进程路径锁内做版本 CAS（锁目录由组合根注入，缺省退回进程内锁），临时文件 + 原子替换发布，`transact` 先校验/暂存再发布并在失败时回滚已发布文件 |
| `src/units/business/tools/detail/yaml_systools.rs` | `SystoolsSource` 的装配输入：从编译期统一命令目录 `CommandBook` 投影 `ToolBook`，再经 `Assets` 拿 `names.yaml` 并解码（名字表落点与读盘在 `assets`，缺文件如实报装配错误） |
