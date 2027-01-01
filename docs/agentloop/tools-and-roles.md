# 工具、agent 与工具面

> 定位：工具面、agent 配置与机制提示、授权判定与 multi_node 节点子会话的唯一权威。
> 效力：规范｜核对：2026-12-29｜依据：`src/units/business/agentloop/domain/assemble.rs`、`agents/presets.yaml`、`prompts/shared/mechanisms.yaml`

## 适用与判据
- 工具面的来源、agent 预设与机制提示、越权判定与节点子会话以本文为准（`docs/agentloop/tools-and-roles.md`）。
- 模块工具在各自 `module.yaml` 声明（`rules/specs/module.md`）；`filetools` 是独立工具，命令声明在 `src/units/business/filetools/commands.yaml`。
- 违反由 T0 结构审查与 `src/tests/detail/` 的装配用例判定。

## 一、一份命令目录与字段

- 工具与命令**是什么**统一在 `各单元的 commands.yaml`（一句话说明、参数契约、能不能并发、`human` / `agent` / `engine` / `cli` 投影）；`agent: true` 或 `engine: true` 的条目进入 agent 工具总表，其中只有 `agent: true` 是用户 agent 可自由组合的系统工具目录；`cli` 路径投影成 CLI 资源 / 动作。
- **唯一命令目录**：`各单元的 commands.yaml` 统一声明产品命令、动作、系统工具与编排命令；`human: true` 是人类表面（CLI / Web / 动作分发），`agent: true` 是用户 agent 可选用/模型可用的 agent 表面，`engine: true` 是引擎或工作台策略注入的工具（`work_*` / `compact` / `submit_report`，不进入用户可选目录）；三种表面可以并存，但不代表任何人/agent 都能绕过权限。`human` 与 `agent` 必须逐条显式声明；`engine` 缺省 false。`cli` 路径在 `cli` 字段里，模块工具与常驻服务的静态声明操作按模块并入同一目录。人、Web、TUI 与 Agent 不再各持一份名单；Agent 这一侧的工具面由该会话创建时定下的固定集合给出（见二）。
- **执行边界写在声明里**：每条命令声明 `boundary`：`in_process`（宿主可信进程内：核心线程 / 引擎 / UI / boot）、`fenced_process`（必须经受围子进程：`shell` 走 shell 执行面，`filetools_*` 走同一个 exe 的 stdin-JSON helper；两者共用 `FencePlan`）、`host_cli`（只由宿主 CLI 根前适配，不进工具面：独立 work CLI）。工具调度按这份声明选执行面，不再按 `shell` 名字猜；`agent: true` / `engine: true` 与 `host_cli` 的冲突在装配期拒绝（`tests::commands::command_boundaries_are_declared_and_match_the_execution_surface`）。
- **工具面没有全局开关**：不存在跨会话的开放清单。某个工具是否进入这条会话的 Agent 工具面，只看该会话的固定工具组、工作台策略、该 agent 的模块工具与创建者注入（见二）；执行环境边界仍由权限 / 围栏端口决定。

- 声明形状、参数契约、是否进入工具总表与 CLI 投影均以 `各单元的 commands.yaml` 为准，本文不复述条目样例。

- **命令目录只说"这个工具长什么样"**：没有 `capability` / `publish` / `callers` / `effect` / `reach` / `scope`。谁能在 Agent 工具面调用由会话的固定工具面决定，执行环境边界由权限 / 围栏端口决定。
- **没有逐次确认的工具卡**：一般工具调用不产生裁决卡；需要人定夺的是围栏这类工具层提问。
- **工具描述只描述自身**：`agent: true` / `engine: true` 工具条目的 `brief` / `desc` 不点名其它命令 / 工具 id，不写编排步骤或冲突处置（判据：`src/tests/detail/prompt.rs` 的 `tool_descriptions_only_name_themselves`）；编排提示写在身份说明或任务提示词里。
- **`filetools` 是独立工具，不是内置工具**：其命令在 `src/units/business/filetools/commands.yaml` 声明（`human: true`、`agent: true`、`boundary: fenced_process`），`standard` / `proxy` 预设的工具面都含 `filetools_*`，不占系统工具保留名；根前 CLI `solomni filetools` 用同一份声明。`grep` 的默认过滤属于该入口自己的契约，不是工作区 `.workignore` 的检索面。
- 参数不合法 → **如实拒绝并落工具行**。

### 内置预设、用户 agent 与机制提示

```yaml
# agents/presets.yaml（随包只读）
base: standard
presets:
  - id: standard
    name: 标准
    note: 标准工作 agent（默认）。
    tools: [...]
  - id: proxy
    name: 代理
    note: 带会话工具的核心代理。
    tools: [..., create_session, catalog_agents, ...]
```

- 内置预设只有 `standard` / `proxy`：只读、不可改、不可删，不写入用户 `agents.yaml`；用户 agent 仍写在 `data/.home/agents.yaml`，其 `tools` 是用户从 `commands.yaml` 的 `agent: true` 目录里选出的完整清单，**没有缺省继承**（空 = 不开放系统工具）。
- 创建会话时选择已存/内置 agent（`agent` 字段）或人类内联临时 agent（`agents` 字段，可带完整 `tools` 清单）；持久 agent 取登记处的 `tools`，内联临时 agent 取请求里的 `tools`（空也按无工具），解析成 `ServiceSpec` 快照（`tools` / `injected_tools`）落进 `meta.yaml`。人类 `session create` 与 agent `create_session` 是同一用例的两种声明表面；后者只接受标准预设 + 模块的内联临时 agent，权限 / 执行环境 / 工作区 / 工作树 / 约定文档全部继承调用者会话，不接受 `tools`。
- agent 侧任何会创建临时 agent 的功能（`create_session`、`multi_node` 节点）都只从 `standard` 基座 + 自选模块派生，不继承调用方或登记处 agent 的系统工具；`multi_node` 节点子会话注入 `submit_report`。
- 机制说明按工具面事实选择 `prompts/shared/mechanisms.yaml` 的 `when.has_tool`（带会话工具时给带会话工具的说明）；代码不按预设名分支。

## 二、可用工具面（创建时合成）

```text
本会话工具面 = dedupe(
  agent 工具面                      # 内置预设的固定清单 / 用户 agent 保存的 tools 清单 / 人类内联临时 agent 请求里的 tools；创建时快照为 ServiceSpec.tools，整场不变
  ∪ 工作台策略 tools()              # 独立工作树：work 全组；共享工作树：空（engine: true，用户不可选）
  ∪ 该 agent 的模块工具             # 已装模块的 <模块>.<工具> 与常驻服务暴露面操作（就绪且有批准基线 = 已批准定义；否则静态声明）
  ∪ 该 agent 的连接工具             # 成员 MCP 连接已批准基线的 <连接>.<工具>（只取已批准基线；未批准发现不进面）
  ∪ ServiceSpec.injected_tools      # 创建者注入（multi_node 节点子会话：submit_report）
)
能力面 allowed = 这个集合（整场不变）；声明面 declared = 按 ToolMode 从能力面投影（见下）
```

| 层 | 提供什么 | 判据 |
| --- | --- | --- |
| agent 工具面 | 内置预设（`standard` / `proxy`）的固定清单；用户 agent 保存的完整 `tools`（来自 `commands.yaml` 的 `agent: true`，**没有缺省继承**）；人类内联临时 agent 请求里的完整 `tools`（空 = 无系统工具）。创建时写成 `ServiceSpec.tools` 快照（改登记处不影响已建会话）：`standard` 为 `shell` / `multi_node` / `filetools_*` + `tool_search` / `tool_help` / `tool_call`；`proxy` 额外带 `catalog_agents` / `create_session` / `send_session_message` / `observe_session` / `read_session_messages` / `control_session` / `list_sessions`。agent 侧 `create_session` 与 `multi_node` 节点只从标准预设 + 模块派生，`submit_report` 不在固定工具组里、由 `multi_node` 注入 | `agents/presets.yaml`、`data/.home/agents.yaml`、`src/units/business/catalog/registry/commands.yaml` 与 `src/units/business/session_model/domain/spec.rs` |
| 工作台策略工具 | `VersionedPolicy::tools()`：只读版本组（`work_status` / `work_log` / `work_show` / `work_diff`）+ 写版本组（`work_add` / `work_commit` / `work_push` / `work_push_squash` / `work_ignore` / `work_pull` / `work_sync` / `work_restore`）；`SharedPolicy` 不给。用户动作 `work_history_targets` / `work_history_page` / `work_history_squash` 不在策略工具组里，agent 不能作为工具调用，shell 的受控 work 端点也拒绝历史重建 | `src/units/business/versions/service/policies.rs` |
| 模块工具 | 该 agent 已装模块的 `<模块>.<工具>`，以及该模块的常驻服务操作 `<模块>.<服务>.<操作>`（暴露面：服务就绪且已有用户批准基线时是已批准定义；未就绪或没有基线时是 `ServiceDecl.operations` 静态声明；未批准发现不进面） | `module.yaml`、`residents` 的 `ResidentOps::services()` 与 `src/units/business/agentloop/domain/assemble.rs` 的 `service_ops_of` / `serviced_tools` |
| MCP 连接工具 | 该 agent 成员连接（`agents.yaml` 的 `connections`）已批准基线里的工具，id = `<连接>.<工具>`；未启动 / 未批准基线 / 刷新冻结时不进面，连接 id 与模块 id 冲突时不覆盖模块 | `mcp-connections.yaml`、`agents.yaml`、`residents` 的 `ResidentOps::connections()` 与 `src/units/business/agentloop/domain/assemble.rs` 的 `connection_ops_of` / `add_connection_tables` |
| 创建者注入 | `ServiceSpec.injected_tools`：`multi_node` 建节点子会话时注入 `submit_report` | `src/units/business/turn/turn/service/multi.rs` |

- **工具面只回答“有没有这个工具”**：不按就绪状态筛。`ServiceView.operations` 是常驻服务的**暴露面**：服务就绪且已有用户显式确认的批准基线时是已批准的操作定义；未就绪（stopped / disabled / failed）或没有基线时是 `ServiceDecl.operations` 的静态声明；适配器发现但未获批准的定义绝不进面。
- **连接工具与常驻服务共用一条基线与裁决通道**：连接成员按 `<连接>.<工具>` 路由到 `ResidentOps::connection_call`；只暴露已批准基线的工具，定义变更 / 刷新失败 / 待确认时按同一差异卡（`service_tools`，`accept` / `keep_old`）与冻结判据处理；模型与会话拿到的是统一裁决通道的回答，不另开弹卡路径。细则见 [residents/README.md](../residents/README.md)。
- **管理面显著提示未确认连接**：Web 的 MCP 连接列表、agent 配置的连接 chips 与连接选择弹层都标记未确认 / 待确认连接；所选成员含未确认项时汇总提示「N 个 MCP 连接工具定义待确认，模型看不到其工具」，MCP 列表与 agent / 会话配置提供直达确认弹窗的入口（关闭弹窗不会自动批准）。添加或保存启用的 MCP 连接后 Web 自动启动并打开确认弹窗，未启用 / 自动启动失败则明确提示待确认；确认或保留后提示已建立会话的工具面是创建时快照、不会自动重建会话，需新建 / 重建会话后模型才能看到并使用这些工具。会话创建向导的 agent 卡保留同样的待确认警示；CLI `mcp add` 成功时补下一步（启动 / 查看 / 确认）提示。
- **常驻服务的批准是调用期可用性授权，不是工具面热更新**：待确认 / 未批准定义不进入模型提示词或模型可读回执；调用放行 = 模块启用、服务启用、运行中、操作在当前发现中、当前定义摘要 == 已批准摘要（刷新验证失败 / 已删除 / 新增未批准 / 变更未批准一律拒绝；未受候选影响的操作继续可用）。已建立会话里已有同名工具时，批准后即可调用、不要求重建；该会话的说明与参数仍是创建时快照，新说明在新建 / 重建会话后生效。首次基线必须由用户显式确认（`start_enabled` 不建立基线）；变更经统一裁决通道弹差异卡（`service_tools`，`accept` / `keep_old`），无人回答 / 停止 / 无选项按保留旧清单收场且不落盘。细则见 [residents/README.md](../residents/README.md)。
- **工具面在创建时确定、整场不变**：没有换席，也不按回合重算；换一个 agent 就换一份 agent 工具面，那是创建时事实而不是授权收窄。
- **装配不做解析**：面里只有 id，执行时按 id 找实现（元工具 / 回报 / `shell` / 模块 / 核心自有工具），找不到如实回执。
- **能力面与声明面分开**：`ToolFace.allowed` 是能力面（授权、拒绝回执、工具卡、`tool_call` 网关与 CLI 工具门读它，整场不变）；`ToolFace.declared` 只按 `ToolMode` 从能力面投影（`declared_for`：standard = 5 个核心工具 `shell` / `submit_report` / `tool_search` / `tool_help` / `tool_call`，按能力面存在才声明；shell-only = 仅 `shell`；envelope = 空），只进请求体的独立 `tools[]` 字段。换模式只重投影 declared，不改 allowed（`src/tests/tools/face.rs`）。
- **为什么 `shell` 可以在面里**：独立工作树里围栏恒为「私有沙箱 rw + 模块目录只读」，版本化工作区的主副本永不进容器；共享工作树里私有沙箱就是共享工作树、shell 靠围栏 confine 在其中读写（`src/units/business/sandbox/domain/fence.rs`）。
- **注入口径（唯一）**：**总表不进提示词**。稳定前缀依次是 `messages[0]` 身份（身份 / 环境 / 纯提示词模块）、`messages[1]` 工具卡（按 `ToolFace.allowed` 分组，由能力面与 `commands.yaml` / `module.yaml` 派生 `id — 一句话摘要`；shell-only 形态同样由目录派生）、`messages[2]` 工具使用说明（`mechanism` + 按 `ToolMode` 取一条 `tool_calling_*`）；之后才是对话与本回合提示。参数 schema 由独立 `tools[]`（`declared` 投影）或 `tool_help` 给（查用法入口 `--help` / `--schema`），模块 `system` 也从 `tool_help` 按需取；历史尾部不再追加任何派生块。细则见 [prompts.md](../prompt/prompts.md) 的「稳定前缀」。
- **回执预算（唯一）**：所有工具回执（`shell` / 模块工具 / 元工具 / 核心操作等）送回模型前受两级预算。第一级是单条静态上限 16k 字符（开头约 1/4、结尾约 3/4）。第二级按本批剩余上下文收紧：`ResultBudget` 取 `min(16k, (窗口 - 已用 - reserve) × 4 × 50% / 本批调用数)`，`reserve = min(2000 token, 窗口 / 10)`；算出的每条上限低于 1000 字符即视为上下文枯竭，整批预检失败、任何工具都不执行。实现唯一在 `src/units/pure/exec_model/domain/budget.rs`；截断加 `result.truncated` 与 `result.truncated.context` 两条 `Note`。
- **装配只有一处**：`src/units/business/agentloop/domain/assemble.rs` 按上述会话事实与模块 / 服务表投影工具；工作台策略只接执行者与回合钩子，提示词与原生声明都读同一份 `SeatFace`。
- **multi_node 是普通工具**：由 agent 工具面带进面；调用时为每个节点建普通子会话（标准基座 + 所选 agent 的模块，不继承登记处自定义系统工具）并注入 `submit_report`，按 `deps` 解锁，全部完成后通知主会话。它不是一个 agent 预设，也不改变本会话的工具面。

## 三、越权校验

- **工具面固定，授权只看放行面**：
    - 面里的 id 才可能执行；不在能力面里的调用在派发前被如实拒绝（未知工具 / 这一席没有工具），不产生副作用、不当表态。
    - 执行前 `Policy::decide` 只回答“在不在这一回合的放行面”：默认 `DefaultPolicy` 在放行面里就 `Allow`，否则 `Deny` 并列出能调的 id（`src/units/business/agentloop/domain/policy.rs`）。
    - 默认策略没有按 agent 预设的额外授权规则。
    - 代码里没有“哪个角色能调哪个工具”的固定名单；要换一组工具，改该 agent 的工具面（创建时快照）或模块。
- **授权请求的形状**：`ToolRequest` 只有 `tool` 与 `allowed`；`Policy::decide` 返回 `Allow` 或 `Deny`（理由进回执）。
- **拒绝的消息带上下文**：放行面拒绝列出这一刻能调的 id（`policy.rs` 的 `verdict_of` / `granted_note`）。
- **引擎每次调用都过一遍授权**：`src/units/business/agentloop/engine/tools.rs` 的 `run_branch` 先按能力面判在场（`face_has`），再问 `Policy`，然后才进入元工具 / 回报 / `shell` / 模块 / 核心自有工具等分派分支；`tool_search` / `tool_help` 只读，`tool_call` 展开成真实工具后走同一条路径。授权拒绝不产生副作用、不当表态。
- **原生模式与信封模式走同一个校验点**；两者**互斥但等价**——等价性一破，回放就与实时不一致。
- 越权调用 → **如实拒绝 + 落工具行**（用户要能看到“它越权了”）。
- 工具声明的自洽由命令簿的 `problems()` 检查 id 非空且无空白；`src/tests/detail/prompt.rs` 锁住机制册只按已声明的 `when.has_tool` 过滤。
- 结构审计只比文件与文档结构，不解析这些声明；改工具表要跑全量入口（或至少 `src/tests/detail/` 的用例）。
- 可解释性的约束见「九、工具面解释」。

## 四、命令契约与分发（一份目录，多条适配器）

- **唯一命令目录是参数契约的唯一真相**：`各单元的 commands.yaml` 声明产品命令、动作、系统工具与编排命令；`agent: true` 或 `engine: true` 的条目投影 agent `ToolBook`，`cli` 路径投影 CLI，脚本与交互流按资源分组解析。模块工具与常驻服务操作动态并入同一目录，不另建第二套清单。
- **执行一处**：`CommandOps::execute`（`src/units/business/runtime/service/action.rs`）完成参数校验 → 分发 → 审计；不再按 `Caller` 身份拒绝，也不存在 `HUMAN_ACTIONS` 名单或 `human` 参数标记。
- **多个适配器**：CLI / TUI 把词表解析成 `CommandCall`；Web 用 `GET /api/commands` 与 `POST /api/commands/{id}`；Agent 工具循环按该会话的固定工具面调用，经 `CommandHandler` 在生成线程调用同一个 `CommandCall`（动作体在调用线程执行，只有需要改核心状态的部分经 `Handle` 进入核心队列）。
- **工具面不靠全局开放清单**：哪些命令进入某会话的 Agent 工具面只看该会话的 agent 工具面快照、工作台策略 `tools()`、该 agent 的模块工具与 `ServiceSpec.injected_tools`。登记处、密钥、安装与系统维护等动作不在任何 agent 工具面或模块工具表里，因此不进 Agent 工具面；人仍可调用。
- **结果形态**：`CommandResult` 保留 `Done(payload)` / `Advanced(事件头)` / `Replayed(events)`；审计分账（呈现侧进运行日志，模型侧进可回放转录工具行）。
- **登记处与密钥动作**：登记处、密钥与设置类动作在统一命令目录里；`api_key` 只进登记处。它们不在任何 agent 工具面或模块工具表里，因此不进 Agent 工具面，人仍可调用。
- **版本工具**：版本控制的一级资源是独立 `solomni work`（子命令与参数见对应 `commands.yaml` 及派生 `--help`）；产品内的 `work_*` 作为工具存在，快照 / 克隆类子命令是独立 work CLI，不在工具面。用户历史工作树清单、分页与重建是 Web 动作，不在 agent 白名单。`work_*` 是否进入某会话的工具面由工作台策略 `tools()` 决定（独立工作树有整组，共享工作树没有），处理器由工作台策略 `plan` 挂载。
- **guest 诊断 / 请求记录 / 工具面解释 / 常驻服务控制 / 模块配置 / 隐秘字段**：都是同一目录里的命令；当前不在任何 agent 工具面里，因此不进 Agent 工具面；人经呈现层或 CLI 可调用。guest 诊断只读诊断虚拟机档 guest；请求记录读最近真实请求结构；工具面解释重算工具面报告；常驻服务控制管理常驻服务生命周期，并确认 / 保留操作定义（`approve` / `keep_old`，human-only；`resident view` 查看完整定义与差异）；MCP 连接管理（`mcp` 资源命令与动作 `upsert_mcp_connection` / `remove_mcp_connection` / `control_mcp_connection`，human-only）维护连接登记、密钥边界、启停与确认操作定义。
- **模块工具与常驻服务操作**：静态模块工具与常驻服务的暴露面操作进入同一目录（id = `module.<模块id>.<工具名>` / `module.<模块id>.<服务>.<操作>`）；人经呈现层或 CLI 调用，Agent 经该会话工具面调用，共用 `Executor` 与围栏。常驻服务操作的调用方会话路径带统一裁决通道（`AskUser`），管理面 / CLI 路径不带（只如实拒绝、等显式 `approve` / `keep_old`）。
- **MCP 连接工具**：只对 `agents.yaml` 里声明了该连接的 agent 以 `<连接>.<工具>` 暴露（`connections` 成员清单）；调用经 `ResidentOps::connection_call` 与统一裁决通道，回执脱敏、失败标 `ok=false`；连接工具面不进入人类 CLI 命令目录（连接管理走 `mcp` 资源命令）。
- **读取与视图**：会话配置 / 文件清单 / 历史仍是读接口，事实只有事件台一条来路；会话树与顶层会话清单的只读投影由命令目录承载（`session_tree` / `session_list` 只给人，`list_sessions` 是 agent 工具且只回调用者所在树）。

## 五、执行类系统工具：shell

- `src/units/business/shell/commands.yaml` 的 `shell` 是唯一的执行类系统工具，参数里没有任何范围旋钮；它不新建执行机制：host 走 kernel 的 `ProcessRunner`，VM 走 guest helper。
- 参数、默认值与回执结构以该命令声明及其派生 `--help` / `--schema` / `tool_help` 为准。cwd 固定私有沙箱；无交互 stdin / TTY；输出超限由回执预算统一收口。
- 截断由唯一的回执预算在送回模型前施加（`src/units/pure/exec_model/domain/budget.rs`）；结构化状态与 cwd·耗时说明不随正文被切；调用是否真的跑过以结构化状态为准，不解析正文。
- 回放只读结构化事实：`last_shell` 从内容日志 `Content` 取最后一条带命令的 shell 工具行的 `shell` 事实（cwd / 耗时毫秒 / 围栏准备 / 退出码 / 状态 / 是否截断），不解析回执正文；没有结构化事实的行跳过，派生快照标 `historical`（`src/units/business/agentloop/domain/member_tools.rs`）。
- **授予固定，调用参数里没有范围旋钮**：每次调用的围栏都一样——私有沙箱 rw、模块目录 / 基础与项目工具链 ro、net 按会话档位（offline 恒 false）；版本化工作区的主副本永不进容器（先由工作树工具检出到当前沙箱；跑测试可用快照类 work CLI 拷一份含未跟踪依赖的忠实快照）；共享工作树里私有沙箱就是共享工作树、整棵可写。命令声明里若有显式例外，其契约以 `commands.yaml` 为准，不改变围栏范围策略。
- profile：只有 offline / online 两档；`online` 要求所选执行环境声明 `net_public`，否则创建 / 切档 / 编辑被拒。带围栏的执行环境要求围栏真强制（`allow_degraded=false`），装不上就拒绝；只有创建时显式选 `none` 并确认风险的会话不做 OS 围栏。
- 平台：Linux / macOS 的 shell 工具优先 `bash -c`（PATH 上有 bash 时），否则 `sh -c`；宿主环境块直接报告实际选中的解释器与版本（探测）；Windows 用 PowerShell：围栏档从 PATH 候选里取第一个真身（项目内按需补齐的 portable pwsh 7 在 PATH 最前；容器 PATH 也把它前置，避免 MSIX 应用执行别名遮蔽），无沙箱档也允许 Store 的 pwsh 7 执行别名；围栏档只有别名或没有 pwsh 时回退 Windows PowerShell 5.1，环境块会说明只有 MSIX 别名的原因。VM Linux guest 在 `/usr/bin/bash` 存在时用 `bash -c`，否则 `/bin/sh -c`。`/bin/sh` 在 Debian 仍是 dash：`sh` 脚本、shebang 与 `npm run` 的默认 script-shell 仍走 sh。实际解释器与 `SHELL` / `npm_config_script_shell` 一致。围栏基线：本机 Linux / macOS 的只读基线只对 `/dev/null` 例外给写权。
- 状态：最近一次 shell 在会话状态栏出 chip；数据来自 `SessionView.shell`，不替代转录里的工具行。重建 / 回放的会话按转录派生（`historical`）。
- **工具是否可用只看该会话的固定工具面**：`standard` 与 `proxy` 预设都列了 `shell`；节点子会话用标准基座 + 所选 agent 的模块，不继承父会话或登记处 agent 的自定义系统工具。工具面没有另按角色发放的名单。
- 路径：shell 不接受模型给的 path 参数，不适用「七、路径模型」的寻址表；边界是围栏。隐私：shell 不注入模块的隐秘字段；模块私有区不在它的 rw 里。

## 六、节点子会话与 submit_report

- **`multi_node` 是普通工具**：声明在 `src/units/business/turn/commands.yaml`，实现在 `src/units/business/turn/turn/service/multi.rs`，状态在 `src/units/business/turn_state/domain/multi.rs`。节点表与依赖关系的校验（唯一 id、依赖可解析且无环、agent 可解析）以该命令声明及其派生 `tool_help` 为准。
- 调用立即为每个节点建一个普通 agent 子会话（`parent` = 发起会话、`node` = 节点 id）；`spec.injected_tools = ["submit_report"]`。无依赖的节点立即派发；依赖全部 `Done` 的节点解锁并派发；任一依赖 `Failed` 的 Pending 节点直接标 `Failed`（注明依赖失败、未执行）。每个节点一个独立子会话，依赖满足的节点可并发。
- **`submit_report` 只注入节点子会话**：声明在 `src/units/business/turn/commands.yaml`，参数契约以该声明为准；它就是这一轮的最终答复。普通 `standard` / `proxy` 会话的工具面没有它。节点收尾的产出摘要取最后一次 `submit_report` 的工具输出（`node_note`）；没提交就退回最后一条转录行，仍没有则为「（该节点没有产出）」。
- **全部结算时通知父会话**：区分全部成功与存在失败两种汇总通知，逐节点列出 id、agent 与 note（失败路径标明成功 / 失败），并以一条用户消息唤醒父会话继续处理。
- **父会话的 `meta.multi_nodes` 存 JSON 快照**：只存未结算的运行（运行号 → `MultiRun`），每次节点状态推进后 `save_multi_snapshot` 写回 `meta.yaml`。`Handle::spawn` 启动时调 `resume_multi_nodes`：读全部会话的 `multi_nodes` 快照，把中断的 `Running` 节点改回 `Pending`，重建子会话映射与运行号，再 `advance_run` 重新派发就绪节点、补发未发的通知（`src/units/business/runtime/service/handle.rs`、`src/units/business/turn/turn/service/multi.rs`）。
- 节点子会话的收尾先交回多节点调度（`multi_child_done`）；不是多节点节点且父是代理会话时，改为往父会话写子会话结束通知并唤醒父会话（`notify_proxy_of_child`）。

## 七、路径模型：提示词里的本环境写法与文件工具边界

- 仓库里（代码、提示词册、`module.yaml`、文档）一律只用**占位符**，运行时由核心取真实目录替换进提示词——仓库永不出现机器路径（布局见 [session-model.md](../session/session-model.md) 一）：

- **一种写法，一处说明**：
  - 模型侧按「本环境」的绝对路径工作：本机档是宿主路径，虚拟机档是 guest 内路径（路径桥渲染）；用户 `@` 引用改写出来的也是这同一种写法（见下「用户也能引用」）。
  - 规矩只在提示词册的 `path_rules` 里说一次（见 [prompts.md](../prompt/prompts.md)）；`@` 引用的说明在 `src/units/business/prompt/domain/refs.rs`。
  - 虚拟机档的 guest 写法由核心在交给模块工具前译回宿主路径（`kernel::ports::PathCodec`）。
  - **提示词里的路径规矩不是 `solomni filetools` 的输入校验**：`filetools` 的路径参数形态与解析规则以 `src/units/business/filetools/commands.yaml` 及其派生 `--help` 为准；它不设允许根表，可达边界由 `filetools_*` 工具的 `FencePlan` 给（本机档：与 shell 同一个 plan；模型 toolcall 走受围 helper 子进程）。
  - 两档同一口径：版本化工作区的共享主副本不进 shell 围栏；发布到共享区的版本工具流程以各单元 `commands.yaml` 为准；共享工作树共享区就是可写工作树（shell 的 `home`）；虚拟机档只是把同一个范围翻成 guest 写法再交给 guest helper。

| 占位符 | 运行时替换为 | 说明 |
| --- | --- | --- |
| `{{work_root}}` | 本次工作的共享区根：工作区默认的 `data/workspaces/<工作区>/work/`，工作区绑了外部根时是该目录的绝对路径（版本化工作区是主副本，共享工作树是唯一工作树）；虚拟机档由路径桥渲染成 guest 内写法 | 版本化工作区：主副本不进围栏；要读它先用工作树工具检出到当前沙箱，写入经版本工具的提交 / 发布流程（见对应 `commands.yaml`）；共享工作树：整棵可写（shell 的 `home`） |
| `{{sandbox_root}}` | 该 agent 私有沙箱 `data/workspaces/<工作区>/trees/<树>/<agent实例名>/` 的绝对路径 | 只有它自己（永远全权）；也是 shell 的 cwd |
| `{{module_roots}}` | 该 agent 使用的模块目录的绝对路径（只读表头 + 一行一个；无模块时给「成员模块目录：无」） | 只有使用该模块的 agent；模块目录与 `userdata/` 对 shell / 文件命令只读（围栏只给只读），模块工具 / 服务进程可写自己的私有区 |

- **边界由围栏与 guest 承担**：没有 core 层的「系统文件工具允许根」校验；`filetools_*` 工具与 shell 命令能到哪由 `FencePlan`（`src/units/business/sandbox/domain/fence.rs`）与平台围栏决定；model toolcall 的 filetools 不经核心线程读盘，而经 `ExecKind::FileTools` 起受围 helper。虚拟机档仍经 guest helper 的 Landlock 调 guest-tools 的 solomni-mini（参数以 filetools / guest 声明为准，`src/units/business/vm/domain/policy.rs`）。模块工具的入参不查路径表，同样由围栏 / guest 边界约束。
- **共享区归属约束版本工具**：`SharedScope`（三态 all / none / 路径数组 + 黑名单）约束版本写工具的提交路径（`src/units/business/versions/service/work_tools.rs`），不约束 shell 里的 `solomni filetools`（按围栏可达范围）；私有沙箱不受共享区路径范围限制。[docs/permission/README.md](../permission/README.md)。
- **编码与文本边界**：`solomni filetools` 的文本命令按严格 UTF-8 处理文本（`crates/filetools/src/read.rs`、`crates/filetools/src/api.rs`）；`work_*` 工具与版本库按字节处理。内容按块流式读写、不整份进上下文；超大文件的分块清单形态与具体上限以 `src/units/business/filetools/commands.yaml` 和对应 work 声明为准。
- **二进制内容由模块工具或用户投喂产出**：`solomni filetools` 的文本命令只处理 UTF-8 文本，不是二进制通道；产出后的暂存、提交与发布走版本工具（契约见对应 `commands.yaml`）。
- **用户也能引用**：输入框里用 `@` 挑文件，按共享区 / 私有沙箱两种范围引用（语法以 `src/units/business/prompt/domain/refs.rs` 与提示词为准）；核心按本环境的写法渲染成绝对路径之后才进转录与上下文；引用别人的私有沙箱时如实说明无权读取，且不泄漏对方的真实路径。

## 八、提示词按工具面事实与模块分配

```text
prompts/
  shared/  agent.yaml（agent 身份）、mechanisms.yaml（按 `when.has_tool` 的机制说明）、tools.yaml（工具约定）、texts.yaml（文案兜底）
  roles/   已删除：代理身份来自内置预设的 chara
```

- 每份文件里具体有哪些键、每个键干什么：[prompts.md](../prompt/prompts.md)。
- **所有 agent 走同一份身份段**：`prompts/shared/agent.yaml`；内置 `proxy` 预设只通过 `chara` 提供代理身份，不另设身份提示词或分支。
- **机制说明按工具面事实匹配**：`prompts/shared/mechanisms.yaml` 的 `when.has_tool` 对上这一回合的工具面（`CoreTexts::mechanisms_for`）才注入；只为讲形态与边界，不写工具名。
- **身份必须可派生**：每回合从会话 meta 与 `SessionParams` 现渲染；`seat_system` 决定是否用代理身份段。`TurnRun`（`src/units/business/agentloop/domain/session/prompt.rs`）只有 `identity`。
- **节点子会话同样是普通 agent 会话**：没有专属类型或角色；差别只是 `ServiceSpec.injected_tools` 多出 `submit_report`，工具面因此多一个工具。
- **普通单机会话没有回报工具**：没有 `submit_report` 的消费者；那是 `multi_node` 为节点子会话注入、并由节点收尾读取的工具（见六）。

## 九、工具面解释与诊断

- **工具面能被问出来**：`explain_tools` 按会话 meta 的会话事实重算一份报告（`src/units/business/agentloop/domain/explain.rs`）：agent、工作区、模式 / 策略 / 注入工具、能力面与按当前模式投影的声明面、能力面每个 id 的授权判定与理由、面里但没有形状的孤儿 id、文本点名了面外工具的 `leaks`、`notes`。参数契约见 `src/units/business/session_ops/commands.yaml`。
- **解释与装配同源**：报告与装配共用 `face_ids` 投影与 `verdict_of` 判定，所以解释不会与真实放行不一致。
- **拒绝也说得清上下文**：越权（`note_unauthorized`）与未知工具（`check_call`）的回执写明当时的 agent 预设、这一回合的面里实际有哪些 id（`src/units/business/agentloop/engine/tools.rs`）。
- `leaks` 用这一会话的静态提示词文本（身份段、按工具面取的机制段与装上的模块 `brief` / `system`）对照面，按词边界找“点了名、面里却没有”的 id（`Prompt::audit_texts`）。
- CLI 入口与输出选项以 `src/units/business/session_ops/commands.yaml` 及派生 `--help` 为准；`explain_tools` 动作本身也返回同一份报告。

## 十、边界

- 边界处置按表约定：工具调用、建会话、停止 / 归档与 fork 均按此收口。

| 场景 | 约定 |
| --- | --- |
| 工具调用 | 先按能力面判在场（`face_has`），再问 `DefaultPolicy`（只看能力面），然后才进入元工具 / 回报 / `shell` / 模块 / 核心自有工具等分派分支；元工具走同一授权，`tool_call` 展开成真实工具再执行；越权调用如实拒绝并落工具行 |
| 建会话 = 建 + 写开头 + 开工 | 同一用例的两种声明表面：**人经呈现层**（`session_create`）给会话名、已存/内置 agent 或内联临时 agent、沙箱与工作区配置；**agent**（`create_session`）只接受标准预设 + 模块的内联临时 agent（不能带系统工具），权限 / 执行环境 / 工作区 / 工作树 / 约定文档全部继承调用者会话，建好就开工。后续补充 / 返工 / 代答走会话消息动作，代答必须给出那张卡上的选项 id |
| 历史态的启用 / 继续 / 恢复归档 | 历史态（只读历史与 `stopped`）只给这一状态下有用的那一个动作：归档态给「恢复归档」（翻回 `active`，不唤醒）；`stopped` 与其余给「启用会话」（从盘上重建、确保 guest、解冻整棵子树，不跑模型）。停着不给「继续」——派发会被闸拒。启用后会话视图报告有断点时，才显示上下文动作“继续”，走会话控制动作的继续分支；它不替用户发言（末条已是用户发言就直接问模型）；代理不显示 |
| 代理工具的生命周期 | 中断 = 取消整棵子树在跑的生成、作废等裁决的队，不动运行态；停止 = 先整棵子树落成 `stopped`（拦住派发与唤醒）再中断；继续 = 解冻（`stopped` → `active`）并接着走；归档 = 整棵子树标成 `archived`、从列表收起，不是终态；恢复 = 翻回 `active`，不唤醒、不产生模型调用。都不改写历史 |
| 代理代答子会话的裁决卡 | 核心只在能给出选项 id 时替用户代答；给不出选项 id 就不作代答，不替用户猜 |
| 代理看子会话正文 | 不转发：核心拿子会话结束 / 停在门上的通知后，用会话消息读取动作主动倒查最新消息 |
| fork | 只新建目标会话并复制消息前缀与会话配置；有工作树时创建新分支、检出快照并复制暂存区；原会话与 `main` 不动，子会话不自动 fork |
| 系统工具调用 | 与模块工具同路径：工具行 + `[工具结果]`，可审计、可回放 |

## 十一、当前状态

- **共享区是版本化工作区**：主副本 `work/` 对 agent 只读，agent 只写自己的沙箱（工作副本）；共享工作树会话的共享区就是可写工作树。
- `fork_session` 从某条消息的消息锚点 fork 新会话：复制消息前缀与会话配置；有独立工作树时建新分支、检出快照并复制暂存区，无工作树时只复制前缀与状态；只支持顶层单 agent 会话。锚点与参数契约见对应 `commands.yaml`。
- 版本工具由工作台策略带进工具面：`VersionedPolicy::tools()` 给只读版本组与写版本组（清单见 `src/units/business/versions/service/policies.rs` 与对应 `commands.yaml`）；`SharedPolicy::tools()` 为空。写版本工具只发布会话相对同步基线的已提交净改动；成功后会话与主线同 head、同可见历史且旧本地提交清掉。用户历史工作树清单、分页与重建是 Web 动作，不在 agent 工具面；通用 work CLI 里的历史重建即使经 shell 调受控后端也被 `ScopedBackend` 拒绝。人的写版本动作在整棵工作树生成中拒绝。
- **快照走 work CLI，不属于工具面**：快照类子命令把 upstream 分支的当前工作树（含未跟踪的 `node_modules` / `target` / `.venv` 与点文件，不剪 `.workignore`）忠实拷进当前 work 的克隆目录；全量上界估算后要留磁盘余量，清理类动作永久删除该副本；不写提交 / 基线 / refs，不碰 upstream，没设 upstream 就报错。子命令、旗标与目录布局以 work 单元 `commands.yaml` 及派生 `--help` 为准。标准模式可用 `shell` 调它，shell-only 的工具卡按 allowed 派生同一条 CLI。
- 冲突按文件级三方比较判定，整次暂停并逐条点名，不做自动合并；版本发布 / 拉取逐提交重放时冲突：上游与会话头都不动，工作副本写冲突标记，`crates/work/src/local.rs` 保留剩余提交与冲突树；执行席把最终结果写进工作副本、只暂存冲突路径，再继续。
- 文本、图片、视频与其它二进制都按字节处理；提交详情与文件预览给 hash、大小与扩展名媒体类型提示；超大文件走分块清单，超过上限时提交 / 上传明确拒绝（阈值与清单形态以对应 `commands.yaml` 为准）。
- 用户投喂是同一条提交路径里的权威提交（作者 = user）。用户在 Web 会话状态栏看提交历史、提交详情与文本预览；历史弹层先列当前会话树的工作树（主线 + 各 agent work，带当前 head 与最后提交），点选某一棵才按页读它自己的提交，顶部可“切换工作树”；两边分别显示总条数、总页数、页码窗口、页码输入跳转与每页条数选择，不带旧“加载更早”游标。共享区提交日志与卡片预览只读主线。**共享工作树（plain）会话也都能只读查看**（只拒绝版本写动作），终端里用独立 `solomni work` 资源查看当前 work（子命令与旗标见其派生帮助）；工作区操作菜单的“重建历史…”仅用户可点，把共享区主 work 的整条历史重建为一个提交。
- **工具面**由会话事实固定（agent 预设工具面 ∪ 工作台策略 `tools()` ∪ 模块工具 ∪ `injected_tools`）：`allowed` 是能力面，`declared` 按 `ToolMode` 投影，不按就绪状态筛；默认授权只看能力面；越权调用如实拒绝并落工具行。
- **节点子会话**：`multi_node` 是普通工具；每个节点一个普通 agent 子会话并注入 `submit_report`；父会话 `meta.multi_nodes` 存 JSON 快照，重启后按它重新派发 `Running` 节点并补发未完成的汇总通知。
- 代理会话复用通用成员循环（没有“代理专用”分支）；工具动作经队列桥回核心线程执行。
- 呈现面：Web 建工作向导含代理类型，会话状态栏显示上下文用量与共享区提交；上下文卡片的累计行读 meta 的 `usage_totals`；约定文档名单在创建向导与会话配置两处设（契约见对应 `commands.yaml`）；CLI 有常驻与密钥入口，版本资源经独立 `solomni work` 资源访问。

## 十二、联动

- 模块工具的声明与执行见 [rules/specs/module.md](../../rules/specs/module.md)；
- 会话、围栏与并发模型见 [architecture/README.md](../architecture/README.md)；
- 呈现层入站契约见 [contracts.md](../presentation/contracts.md)；
- 会话模型与节点子会话的调度、恢复见 [session-model.md](../session/session-model.md)；
- 测试层级与缺口账见 [rules/testing.md](../../rules/testing.md)。

## 十三、工具进程边界

- 模块工具与 `shell` 都从**守门进程**里跑：外层 `env_clear`，只注入 `fence_env` 与该模块的隐秘字段；超时以各命令声明为准，到点连根杀树；可达范围按平台围栏强制；能力等级在启动报告里如实给出（机制见 [docs/kernel/README.md](../kernel/README.md) 的「工具进程与守门协议」）。
- 模块作者仍应把工具写成只碰自己工作区的样子；围栏是兜底，不是许可。

## 十四、产品命令面

- **命令目录是命令面的唯一声明**：`各单元的 commands.yaml` 写每条命令 / 工具 / 动作的名字、别名、资源分组（`cli` 路径）、`phase`、执行者、说明与参数契约；`crates/cli/src/op.rs` 投影成 `Op` 书，手册、菜单、Tab 补全、未知命令建议、文本解析与分层 `--help` 都是它的派生。
- **一份表**：命令与工具共用同一份编译期目录，读表在 `crates/cli/src/commands.rs`（`CommandBook`），文本 → JSON 的解析与校验只在 `crates/cli/src/op.rs` 一处（`parse` / `usage` / `complete`）；命令面不拥有行为——执行者三分：`system` 交 `src/presentation/cli/boot.rs`，`core` 与 `ui` 交 `src/presentation/cli/shell.rs`。
- **编译进二进制**：表用 `include_str!` 编进来，`solomni --help` 在任何目录下都可用；工具总表同样来自这份编译期目录，没有第二份运行时读盘的 yaml。
- **声明自洽在装配期硬失败**：相位与执行者必须配对、位置序号唯一、`rest` 不再写序号、可选值只给字符串——任一条不成立，`src/entry/assembly_boot.rs` 的 `command_ops()` 逐条报错并退出非零。
- **调用面不止命令**：模块工具与命令共用同一套词法与回执；模块清单、查看参数、执行模块工具与模块手册都由统一命令目录投影（用法以 `--help` / `--schema` 为准）。模块工具的调用与 agent 侧同一个 `CommandCall`（id = `module.<模块 id>.<工具名>`）。工作区命令是独立资源；文件工具是独立资源 `solomni filetools`（见「十五、文件工具」）。
- 内部协议旗语（守门子进程、探针、路由目录、围栏台账）不进命令面：它们在 `各单元的 commands.yaml` 的 `internal` 段声明，由帮助的完整视图披露；`src/presentation/cli/argv.rs` 的透传 / 吞下名单与 `src/entry/args.rs`、`src/guard.rs` 的分派由 `src/tests/commands.rs` 的反向门禁与声明对账。

## 十五、文件工具（`solomni filetools`）

- **同一份命令，也是 agent 工具**：`solomni filetools` 由产品 `filetools` 单元在 `src/units/business/filetools/commands.yaml` 声明（`human: true`、`agent: true`、`boundary: fenced_process`）；文件操作实现是 `crates/filetools` 的类型化 API（`crates/filetools/src/api.rs`）。`main` 的 `filetools_cli_dispatch` 在取根前用同一份 commands 声明解析（不取产品根、不装配 core）。模型既可用 shell 调 `solomni filetools`，也可直接调 `filetools_*` 工具：后者用同一份参数 schema 校验，经 `ExecKind::FileTools` 起受围 helper 子进程，与 shell 共用 `FencePlan`，不在核心线程读盘；帮助文案由统一命令目录投影。
- **用法唯一事实源**：命令清单、参数、格式、回执与退出码均以 `src/units/business/filetools/commands.yaml` 及其派生 `--help` / `--schema` / `tool_help` 为准；本文不复述。
- **写类命令的事务**：所有写类命令经 `solomni-fs` 的 `transact_with`（锁内校验 → 暂存 → 一次发布；失败整体回滚，`crates/filetools/src/ops.rs`）；多文件写入与双路径写入共用一笔事务。`solomni-filetools` 不依赖产品单元；锁空间先装的产品锁目录优先，未装配时用系统临时目录下的 `solomni-filetools/locks`。
- **路径与编码边界**：不设核心层允许根表，能到哪由执行它的 `FencePlan` 决定（直调工具时与 shell 同一 plan）；路径解析、编码与文本格式契约属于该命令声明与 `crates/filetools`，不在本文复述。
- **`grep` 的过滤契约**属于该入口自己的声明，不是工作区 `.workignore` 的检索面。
- **shell-only 的统一入口**：shell-only 会话里 `solomni` 是会话级函数前缀（`src/units/business/agentloop/detail/shell_control/unix.rs` / `src/units/business/agentloop/detail/shell_control/windows.rs`），本机档全部经 shim 队列（按【本会话工具卡】）；`filetools` 由 CLI 门经 `run_one` 交给 `ExecKind::FileTools` 受围 helper 执行，不再直通宿主可执行文件，也不向 shell 围栏暴露宿主 exe。虚拟机档的 `filetools` 仍由 guest 侧的 `solomni-mini` 本地执行。
- **人类动作入口与 agent toolcall 分路**：`filetools_*` 已是 `human: true` 与 `agent: true` 的人类动作 / agent 工具目录条目（`src/presentation/cli/tooling.rs` 经 `Caller::User` 的 CommandOps）；agent 的 toolcall 不走这个入口，走受围的 `ExecKind::FileTools`。`shell` 直接由 shell 工具 / 终端跑，不占保留名。
- **差异引擎独立成 crate**：行级差异（Myers 最短编辑脚本、hunk 归并、统一差异渲染、无末尾换行标记）在 `crates/diff`（`solomni-diff`），不依赖产品单元、文件系统或 IO；`solomni-filetools` 的 `diff` 与写前预览、`solomni-work` 的工作区差异与产品 `context` 的约定文档摘要共用这一份，`solomni-diff` 被允许用于任何需要文本差异的调用方。

## 检查
- 工具声明与机制册的自洽 → `src/tests/detail/`（命令簿 `problems()` 管声明自身；机制册 `when.has_tool` 必须落在工具命名空间里）。
- 命令表与两处分派的一致性 → `src/tests/commands.rs`（另含表自检与手册行文）。
- 工具面与越权 → `src/tests/tools/` 与 `src/tests/api/`；节点子会话 → `src/tests/tools/multi_node.rs`。

## 路由
- 系统工具门户：[../../docs/systool.md](../systool.md)
- 模块契约：[../../rules/specs/module.md](../../rules/specs/module.md)
- 会话模型：[../session/session-model.md](../session/session-model.md)
- 架构约束：[../architecture/README.md](../architecture/README.md)
- 呈现层契约：[../presentation/contracts.md](../presentation/contracts.md)
- 产品行为：[../../docs/product.md](../product.md)
- 测试规范：[../../rules/testing.md](../../rules/testing.md)