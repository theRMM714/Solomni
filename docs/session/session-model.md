# 会话模型与上下文压缩

> 定位：会话类型、会话树、回合、转录、工具面、子会话与上下文压缩的唯一权威。
> 效力：规范｜核对：2026-12-21｜依据：`src/units/business/session_model/domain/profile.rs`、`src/units/business/agentloop/domain/assemble.rs`

## 适用与判据
- 会话形态、会话树、回合、工具面、节点子会话、fork 与压缩以本文为准（`docs/session/session-model.md`）。
- 违反由 `src/tests/session/`、`src/tests/tools/` 与 L4 端到端判定。

## 一、形态

- 会话类型只有两种，声明在 `systools/profiles.yaml`：`single`（单机）是一个 agent 直接干活，`agent_visible: true`；`proxy`（代理）把决定权整块交给核心代理，`auto: true`、默认只有人经呈现层能建。
- 创建时把类型解析成 `ServiceSpec` 落进 `meta.yaml` 的 `spec`：`kind` / `name` / `auto` / `tools` / `injected_tools`。之后装配只看这份声明；类型表里没有的 id 建不出来（`src/units/business/session_ops/service/create.rs`）。`tools` 是 `Profile.tools` 的快照，`injected_tools` 是创建者在创建时注入的工具（multi_node 节点子会话得到 `submit_report`）。
- **工具面在创建时确定、整场不变**：`Profile.tools` 的固定工具组 ∪ 工作台策略 `tools()`（独立工作树 `VersionedPolicy` 给 work 全组；共享工作树 `SharedPolicy` 给空）∪ 该 agent 的模块工具与常驻服务的静态声明操作 ∪ `ServiceSpec.injected_tools`。工具面只回答“有没有这个工具”，不按就绪状态筛：未就绪服务的静态声明操作照样在面里。细则见 [tools-and-roles.md](../tools/tools-and-roles.md)。
- 会话树：顶层会话由人建；代理用 `create_session` 建子会话（只收 `agent_visible` 的 `single` 类型），`multi_node` 为每个节点建一个单机子会话。子会话在 `data/session/<父会话>/children/<父名>--<名字>/`，可以任意深度嵌套；`meta.parent` 是归属判据。整棵树共用工作区的同一个共享区 `work/`（工作根 = 沿 `meta.parent` 走到顶）。
- 在世会话只有 `Session::Single` 一种（`src/units/business/turn_state/domain/live.rs`）；单机、代理与节点子会话都是它，走同一套会话机制与同一条轮循环。
- 落盘布局（机制口径，全项目只在这里画全）：

```text
data/session/<会话>/          # 会话盘：只放会话自身的东西
 meta.yaml                   # 身份与选型：spec、agent 名单（名字 / 人设 / 模块 / 模型）、需求、权限覆盖（permission 段）、执行环境声明（sandbox 段）与事实快照（facts 段）、工作区引用（workspace 段）、上下文设置、multi_nodes 快照
 transcript.jsonl            # 事件流水（只追加；fork 只复制到目标行的前缀）
 children/                   # 子会话（代理建子会话、multi_node 节点子会话；可再嵌套）：<父名>--<名字>/

data/workspaces/<工作区>/      # 工作区盘：一个工作区可以挂多棵会话树
 workspace.yaml              # 工作区记录：id / 名字 / 外部根 / 创建时刻（唯一真相）
 work/                       # 共享区**主副本**：用户投喂与成品（默认位置；绑了外部根时不存在）
 .work/                      # 工作区主 work 实例（恒有）：config.yaml + 内容寻址对象、提交记录、单分支头、暂存区、冲突重放状态与锁；本分支根目录是共享区
 .works/<树>/<agent 实例名>/.work/  # 会话 work 实例（每棵树每个 agent 一份）：本分支根目录是各自私沙，上游=工作区主 work
 .uploads/<id>.json / .part  # 可续传上传的元数据与分片暂存：完成 / 放弃后清理，不是共享区内容
 .anchors/<会话>.json         # 消息锚点索引（产品侧）：行号 → 快照提交
 trees/<树>/<agent 实例名>/   # 会话树：一棵树一个根会话，树名就是根会话名；<agent> 是该 agent 的私有沙箱与**工作副本**
```

- **目录保留名**（`work` / `children` / `.proxy` / `.work` / `.uploads`）的名单在 `systools/names.yaml`；缺省名由后端派生，显式给名字才用它，重名带 `-2` / `-3` 尾号（`src/units/business/runtime/service/action.rs` 的 `derived_session_name` / `unique_work_name`）。
- `meta.yaml` 的 `agents` 是名单的唯一真相；`sandbox` 段是执行环境的唯一真相（策略 id / 定版 `pins` / 不透明 `params`，缺段按默认读回），`facts` 段是它解出来的事实快照。会话级权限层在 `permission.ceiling`（根）/ `permission.narrowing`（子）。约定文档名单在 `context_docs`（工作根持有、子会话沿根继承），建会话时解析出一份具体名单落盘，空 = 不注入。
- **墓碑区**：`data/session/.trash/<名>--<时间戳>/`——删除时 `History::retire` 先把顶层会话目录原子改名进来，同目录 `<句柄>.json` 记「续删账」；后台 `drop_retired` 收尾，启动时 `sweep_retired` 续删。`.trash` 不是会话。
- **工作区是一等实体，外部根是它的属性**：先定工作区（建会话时按外部根复用已有工作区、无根落产品内默认工作区 `default`，也可以显式加入已有工作区）；外部根写进 `workspace.yaml` 的 `root`，会话 meta 只记工作区 id，创建后不可改。`workspace_at` 命中就复用，未命中在交互终端里确认后才以它为外部根新建，非交互回退默认工作区。`.work/`、`.works/`、`.anchors/` 与各 agent 私沙永远留在产品内的工作区目录里。Windows 本机围栏只能授本产品拥有的目录，外部根要选虚拟机档或无沙箱；Windows 之外不受这条限制。
- **是否独立工作树是会话属性**（`SessionMeta.worktree`）：创建时确定，子会话沿父会话继承，创建后不可改。`true` = 独立工作树：共享区只读、必须有文件围栏、工作台策略 `VersionedPolicy` 把 work 全组带进工具面，并有版本驱动；`false` = 共享工作树：共享区可写、可用无沙箱或带围栏、`SharedPolicy` 不带版本工具，工具写入 / 批次结束后自动提交 main。工作区不保存策略，同一工作区可以混合两类会话；围栏需求由 `fence_requirement` 从共享区可写性派生（[workspace/README.md](../workspace/README.md)）。
- **虚拟机档的挂载布局**：起 guest 时把工作区根（`data/workspaces/<工作区>`）与外部工作区根各挂一条稳定挂载，另加模块树根。稳定根按工作区取，不按会话树取。外部根是 UNC / 网络路径时只有虚拟机档支持（guest 内写成 `/solomni-host/unc/<server>/<share>/…`）；版本化工作区的主副本默认不进按次允许集。
- **环境属于顶层工作**：`sandbox`（策略 id / 定版 / 参数 / 风险确认）由人建主会话时必选，创建时解析成本次 `AccessPlan` 写进 `meta.yaml` 的 `access`，整棵子树只读继承；核心代理建子会话时不能自选环境。同一 agent 全树只有一份名单：子会话编辑模块 / 模型时写回这份名单。
- 会话权限是根 ceiling + 子会话逐层 narrowing（`src/units/pure/permission/domain/permission.rs`）；共享区归属单独一层：根写 `workspace.params`、子只能更窄（`src/units/business/workspace/domain/scope.rs`）。
- **共享区是版本化工作区**：独立工作树会话首次使用时把主 work 当前头拉到会话 work 与沙箱；`work_add` 暂存、`work_commit` 提交到会话 work 的本地分支、`work_push` 把同步基线之后的本地提交逐个重放到主 work 并更新共享区，`work_pull` 把上游变化重放到会话 work 而不发布。同步基线是会话 work 自己保存的上次对齐提交；主 work 上的用户“重建历史”不改它，也不要求先处理会话。`work_push_squash` 把基线之后的净改动一次三方合并成主 work 一个新提交，然后让会话 HEAD、工作树与可见历史和主线完全相同并清掉旧本地提交；冲突时主线不动、返回冲突路径。冲突时上游与会话头都不动，crate 把合并结果与冲突标记写进沙箱并在 `crates/work/src/local.rs` 记剩余提交，解决后 `work_add` 冲突路径再重试。共享工作树会话直接写共享区，工具写入 / 批次后由 `SharedDriver` 自动提交 main。用户上传走可续传分片协议（`src/units/business/session_ops/service/views.rs`）。
- 文本、图片、视频与其它二进制都按字节处理（`src/units/business/versions/service.rs`）。
- **会话权限层**只有网络两档：meta.yaml 的 permission.ceiling（根）与 permission.narrowing（子）只写 profile（offline / online），缺省是离线（`PermissionDefaults::default()`）；共享区归属是三态（all / none / 路径数组）+ 黑名单，写在 meta.yaml 的 `workspace.params`。语义见 [docs/permission/README.md](../permission/README.md) 与 [docs/workspace/README.md](../workspace/README.md)。
- **出站网络按会话定**：执行环境策略在创建时把权限档编译进 `AccessPlan.net`（`NetPolicy`），会话工具与 VM guest 网卡都读它；`online` 要求策略声明 `net_public`，否则创建 / 切档 / 编辑被拒。未声明任何网络能力的策略（如完全信任的 `none`）不显示网络档位。独立模块工具、常驻服务与构建没有会话，按显式 `FenceRunPolicy` 跑。Windows 只放行公网出站，不授 private network / loopback（见 [docs/kernel/README.md](../kernel/README.md)）。
- 侧栏**可见**：节点子会话与代理建的子会话挂在父会话下（`meta.parent`），用户可进入查看与发言干预。
- 侧栏顺序是树序，由核心给出（父会话紧跟它的子会话，深度优先、各自按时间倒序）；父会话已被删的子会话如实列在最后。

## 二、回合（轮）

- 一个回合 = 对一条会话发起一次生成：用户发言（`say`）、核心派发任务（`dispatch_task`）或上下文继续（`continue_reply`）。回合是唯一入口；CLI / Web 只是点火（`src/units/business/turn/turn/service/generation.rs`）。
- 回合内按轮推进：一轮 = 一次模型调用及其发出的工具调用。模型不再发起工具调用即收尾。模型调用次数没有上限，直到模型给出最终答复或用户中断 / 停止（`src/units/business/agentloop/engine/round.rs`）。
- 每轮跑完就形成这一轮的转录行并同时进入事件台与落盘；流式增量不落盘。单 agent、代理与节点子会话走同一条轮循环（`src/units/business/agentloop/engine/round.rs`）。
- **每条回复返回结束即报上下文用量**：轮循环在 `chat.complete` 返回（流式结束）后、解析与工具执行之前，把这一次调用的 `done.usage` 交给用量回调（`UsageSink`，`src/units/business/agentloop/engine/round.rs`）；一次模型调用发一条 `usage` 事件（同一次回复里多个工具调用只发一次，`line` 是该回复首行的行 id），经 `sink` 落盘并推送。工具轮的 `on_round` 在工具执行（`run_batch`）之后才跑，不能作为用量上报点；`driver.rs` 也不再在回合末按 Round 累加（用例 `src/tests/api/usage.rs::usage_is_reported_per_call_at_stream_end_before_tools_run`、`one_reply_with_many_tool_calls_reports_and_counts_once`）。
- 用户发言直接压入一条用户消息；派发任务由核心注入一条派发行；`continue_reply` 不替用户发言。

### 系统消息

- 系统注入的东西（压缩边界、约定文档注入、工具说明这类不是用户说的、也不是模型说的内容）必须有系统消息这一种转录行（`src/units/business/transcript/domain/events.rs`）：`system: true` 结构化落档，呈现层据此换样式，不靠匹配文本。
- **注入行不属于任何模型回复**：`AgentSession::note_system` / `note_task` 用它自己的行 id 当 `reply`——fork 到注入行只复制到它自己。
- **约定文档注入**（`AgentSession::note_context_doc`）：建会话时按 `meta.context_docs` 的顺序从共享区主副本读出每份文档，注入成会话最前面的几行；正文在上下文里是 user 角色（请求至少要有一条 user），界面按系统行渲染。
- 回合边界按名单向现状收敛，只追加不改已发出的行（`src/units/business/agentloop/engine/driver.rs` 的 `sync_context_docs`）：名单里有、账本里没有就注入；两边都有且变了就追加摘要回执；名单里没有就停止跟踪。账本不落盘，重建时按转录还原（`src/tests/session/lifecycle.rs`）。
- **内容类系统提示是另一种行：`kind: "notice"`**。它只给人看、不进模型上下文，有会话内稳定 id（`AgentSession::note_notice`）。
- **派发行**是系统行里的一种（`system: true` + `task: true`）：界面上是系统行，上下文里以 user 角色转发（派活要走一次含 user 的请求）。
- 不是所有提示都行化：过程性提示、工具层确认与基础设施故障保留为瞬时 `Notice` 事件（不写 `transcript.jsonl`、刷新后不出现）。

### 会话与推 / 落

- **推是一处、无条件的**；**留不留由会话种类定**（判定只有一处：`persist_policy_for`，`src/units/business/session_model/domain/persist.rs`）：

| 会话种类 | 推 | 落（判定只有一处：`persist_policy_for`） |
| --- | --- | --- |
| 单机 / 代理 / 节点子会话 | 定稿行 + 短暂事件 | **留**：逐轮的正文 / 工具 / 思维链——那是模型上下文的一部分 |
| **系统会话**（sid 以 `#` 开头） | 同上 | **不留**：一次性动作，重启后本来就该是空的；不进会话表 |

- 短暂事件（`Delta` 增量 / `Working` 运行态 / `ToolCall` 实时工具卡）任何会话都不落，只给在场的前端看。
- **上下文用量是独立事件**：`usage` 记最近一次模型调用的 prompt / completion / total、当时的窗口与是否精确；每条完整回复返回结束就发一条（不等整个回合收尾），不落成转录行、不进模型上下文，随会话流水落盘。`SessionView.context` 只对有持续对话的 `Session::Single`，生成中照旧省略（界面靠 `usage` 事件逐次更新）。
- **没报 usage 时逐次估算**：完整回复的 `done.usage` 为空时按本次发送视图（消息 + 回复正文）字符 ÷ 4 估一份、标 `exact:false` 后同样逐次上报；估算不进累计。中断 / 失败的调用不重报旧值（不产生新的完整用量就既不更新 `last_usage` 也不发 `usage` 事件；被停的调用若供应商仍报回了真实 usage 则照常记一次）。
- **累计花费是 meta 事实**：`SessionMeta.usage_totals`（calls / prompt / completion / cache_read / cache_creation）跨回合、跨压缩累加供应商精确报回的用量，**一次模型调用只记一次**（含压缩调用；同一次回复的多个工具调用共用一份，不按工具行重复）；字符估算不进账。生成中 `sessions[].usage_totals` 读 meta 累计加这次生成已发生的增量（`Turn::live_usage`，工作线程逐次记入会话的共享 `usage_delta`），会话交回核心时并进 meta 并摘掉增量——回合末与 meta 一致、不重复计（用例 `src/tests/api/usage.rs::usage_totals_grows_during_generation_then_matches_meta_at_turn_end`）。
- **shell 状态也是快照**：`SessionView.shell` 取最近一次 shell 的运行槽；重建 / 回放按转录派生（`last_shell`）。
- **裁决卡与回答**按上表落盘：`DecisionCard` / `DecisionAnswer` 留，系统会话不留；会话内一次只问一条（`src/units/business/turn_state/domain/decisions.rs`）。
- **会话表由后端给**：`GET /api/history/{name}` 一次给全盘上转录 + 事件台上它之外的尾巴，并给出头部序号当水位（见 [contracts.md](../presentation/contracts.md)）。
- **行身份是结构化字段**：`speaker` / `verb` / `kind` / `reply` / `system` / `task` / `tool` / `payload`。`LineView::render()` 是字段到文本的唯一拼法；呈现层按 `kind` 换样式，不解析文本。
- **助手原文是回复级事实**：`LineView.raw` 每条回复只落一份，挂在该回复首行；工具行只记 `args` / `output` / `severity` / `notes`。

## 三、谁驱动谁（实现形态）

- 核心线程持有会话表（`Turn`，`src/units/business/turn_state/domain/live.rs`）；会话状态只被一个线程碰。生成期间会话本体被取出交给工作线程（`single_generation` / `node_generation`），核心线程留「生成中」标记；生成结束由 `run_prepared` 交回 `put_single`。所有状态变更仍只发生在核心线程上。
- 一次生成 = 一个工作线程 + 事件台：逐轮流式增量、工具调用实时卡、定稿转录行；最末推 `Working { agent: None }` 收尾。`/api/state` 的 `running` 是对账副本（`src/units/business/turn/turn/service/generation/single.rs`）。
- 节点子会话的收尾先交回多节点调度（`multi_child_done`）；不是多节点节点且父是代理会话时，往父会话写一条子会话结束通知并唤醒父会话（`notify_proxy_of_child`）。子会话的正文不推给代理父会话：核心拿通知后用 `read_session_messages` 主动倒查。
- 代理会话的工具动作经队列桥回核心线程执行（`ProxyHost`，生产宿主是 `src/units/business/runtime/service/bridge.rs` 的队列桥）。
- **裁决通道**：任何需要用户裁决的 yes/no 走同一条 `kernel::Ask` 通道与同一份队列（`src/units/business/turn_state/domain/decisions.rs`）：形状是卡（id + 信封 + 消息 + 选项集）；同一会话一次只问一条；回答只有一条命令（动作 `answer_card`，按选项 id 校验）；卡片、回答与整队作废都落盘，重启按转录重建。
- 关卡只认卡与选项 id，不解释业务含义；发起方自己收场。没有默认项（`AskOutcome` 只有 `Chosen` / `NoAnswer` / `Stopped` / `NoOptions`）；没人答就是没放行。
- 工具层的提问（如围栏装不上）走 `kernel::ports::AskUser` 的 `wait` 时序（阻塞等一个选项）；会话停止时整队作废、等待方按「停止 = 拒绝」解开。
- **落盘的运行态**（`meta.yaml` 的 `run` 段）：`active` / `stopped` / `archived`。`stopped` 拒绝派发与唤醒，启用是显式的恢复动作（不产生模型调用）；`archived` 从列表收起、拒绝派发与唤醒，恢复归档翻回 `active`，不唤醒。判据只有一处：`SessionMeta::dispatch_refusal`（`src/units/business/session_model/domain/history.rs`）。
- 中断 ≠ 停止：中断只取消在跑的生成、作废等裁决的队，运行态保持 `active`；停止先把整棵子树落成 `stopped`，再中断正在跑的生成。
- **停止要取消在途请求**：LLM 出站适配器等待响应 / 下一个数据块时轮询取消位；生成循环在解析载荷、执行任何工具之前再检查一次取消。
- **模型调用超时分三层**：连接 10 秒；首响应 / 首个数据块用 `llm_timeout_secs`；流已出数据后两个数据块之间最多等 120 秒。
- **调用失败不是模型的回复**：`Completion.error` 与正文分离，上层据此发 `Notice` 并中断本轮（不落转录行），会话保持可继续。

## 四、转录、行与事件

- **转录就是会话状态**：会话内容 = 转录里的行；内存与落盘不一致时以流水为准。转录只追加；fork 只把到目标消息为止的前缀复制进新会话，原会话不动。
- **行 id 稳定**：一轮模型调用 = 一条行，工具调用自成一条行；id 在会话内单调、回放可复现，永不复用。
- 行上带 `reply`（= 该回复第一行的 id）：重建时按它把同一次回复的工具行归成一组。
- **流式增量是短暂事件**：`delta` / `tool_call` 不落盘，历史只记定稿后的行；行上的判定走结构化字段（如降级的 `degraded: true`），呈现层不匹配行文本。
- **工具调用形态**（`ToolMode`：`envelope` 手写信封 / `native` 原生调用）是登记处的事实（`models.yaml` 的 `tools`），不钉在会话里：每次生成前重新解析，变了就就地刷新系统提示并给用户一句通知；两套形态互斥。
- 一次回复在上下文里是「一条助手消息 + N 条结果」，由唯一的构造函数 `session::api::reply_msgs` 按当前形态产出。
- **工具声明里的 `parallel` 决定并发**（缺省 false = 独占）：一次回复里连续的可并发调用合成一批并发跑，其余各自独占；工具行、结果消息与账本合并一律按原始调用顺序（`src/units/business/agentloop/domain/session.rs`）。
- **观察账本**（`systool::Observations`）是进程内状态，不落盘：记本次会话读过 / 由核心写过哪些文件、当时的内容指纹与覆盖行区间，并随工具行进 `ToolCallView.observations`。它是**先读后改门禁**的依据（`context` 的 `SessionWriteGate`）：已存在的文件整份覆盖要求当前上下文里有这一版的全文覆盖，单处 `edit` 要求有这一版，`replace_all` 要求全文；新建文件不要求先读。
- **shell-only 的内置读写走同一本账**：`solomni tool run read/edit/write/patch` 在 shim 的临时 worker 里执行，批前观察快照沿 `run_shell → shell_control::run` 传给写门禁，执行结束后把 worker 新增的观察并回外层账本；同一次 shell 里 `read` 后立刻 `edit` 仍不授权（模型还没看到读结果），下一次调用才看得到。
- **只认产生调用之前已发出的行**：同批并行调用互不授权；压缩按 `up_to` 丢弃事实；按落盘重建的会话从转录里压缩点之后的观察事实重建账本。
- **覆盖面按行记**：完整读 = `Full`；`offset` / `limit` 截过的读 = 看到的那段行区间；成功 `write` / `patch Add` 记 `Full`，成功 `edit` / `patch Update` 只记改动行（相邻 / 重叠区间合并）。版本是整份内容 SHA-256，变了就过期（`src/units/business/tools/api.rs` 的 `ObservationFact`；用例 `src/tests/tools/gate.rs` 与 `src/tests/workspace/work.rs`）。
- **检查与落盘在同一把锁里**：`SysIo::mutate` 在按路径的跨进程文件锁里重读当前内容、再比一次版本，对不上就整份拒绝并返回 `FS_STALE_VERSION` / `FS_ALREADY_EXISTS`（`src/units/business/tools/detail/sys_io.rs`）。`patch` 的多文件改动走 `transact`，先全部校验 / 暂存再发布，任一文件失败就回滚。
- **证据边界**：当前工作树里已存在的文件要求当前版本的观察；新文件不要求先读。不透明写者（shell 直写 / 模块工具）写的文件不进观察账本，它们改过的路径会过期；shell-only 里经 `solomni tool run` 的内置读写仍按上面的正常观察入账。
- 会话的旁路配置记录（`{"type":"config"}`）只在编辑提交时追加，不进模型上下文，回放与状态派生跳过它。
- 执行计划本身从不落盘（含真实路径，只在运行时派生）；围栏与网络要求由会话的 `AccessPlan` 落在会话元数据里，执行计划每次按它重新派生。

## 五、工具面：创建时确定，不随回合改变

- 同一个会话的工具面由会话事实在创建时定下，整场不变：`Profile.tools` ∪ 工作台策略 `tools()` ∪ 该 agent 的模块工具与常驻服务的静态声明操作 ∪ `ServiceSpec.injected_tools`（`src/units/business/agentloop/domain/assemble.rs`）。它只回答“有没有这个工具”，不按就绪状态筛：`ServiceView.operations` 来自 `ServiceDecl.operations` 静态声明，服务未就绪也在面里；调用失败由回执说明。
- **面分两份，各有各的读者**：**能力面**（`ToolFace.allowed`）是授权、拒绝回执、工具卡、`tool_call` 网关与 CLI 工具门读的唯一判据，整场不变；**声明面**（`ToolFace.declared`）是 `declared_for(ToolMode, allowed)` 从能力面投影出的原生 `tools[]` 子集（standard = 11 个核心，shell-only = 仅 shell，envelope = 空）。换模式只重投影声明，不动能力面（`src/tests/tools/face.rs` 的 `tool_blocks_and_decls_list_only_this_turns_face`）。
- 每回合的稳定前缀是三块：**L0 身份块**、**工具卡**（`messages[1]`，按 `allowed` 分组列 id + 摘要）、**工具使用说明**（`messages[2]`，机制 + 按 `ToolMode` 的调用约定）。**整本工具总表不进提示词**；参数 schema 只由 `tools[]` 或 `tool_help` 给，模块 `system` / patch 指南也从 `tool_help` 按需取；历史尾部不再放派生块（细则见 [tools-and-roles.md](../tools/tools-and-roles.md) 与 [prompts.md](../prompt/prompts.md) 的「稳定前缀」）。
- **工具面只有一个投影入口**：`src/units/business/agentloop/domain/assemble.rs` 的 `face_ids` 从命令目录、已装模块与静态服务操作里选出 id；`assemble` 把它包成 `SeatFace`。会话类型 `kind` 只决定机制提示词（`mechanisms.kinds`）与代理身份，不决定工具面；整场不变。
- **派发三类工具同一条路径**：这一回合的工具面里，系统工具走 `ToolExec::run_builtin`，模块工具走 `dispatch_external`，核心自有工具（代理工具等）问注入的 `ToolHandler` 谁认领它——三类同一条路径（`crates/kernel/src/kernel/ports.rs` 的 `ToolHandler`，见 [architecture/README.md](../architecture/README.md)）。
- **多节点节点子会话的 `submit_report` 不是会话类型的固定工具**：它只在 `multi_node` 建节点子会话时经 `ServiceSpec.injected_tools` 注入（见六）。

### 四之一、会话参数与对话分开

- 一个 agent 会话里有两类东西，**不放同一个地方**：

| | 是什么 | 放哪 | 何时进请求 |
| --- | --- | --- | --- |
| **会话参数** | 身份（agent 名 + 纯提示词模块能力包）、工作环境（本环境写法的根目录） | `SessionParams`（结构化字段） | **每次调用现渲染**成身份块；工具卡与使用说明由 `MemberTools` 按同一会话事实现渲染 |
| **对话** | 用户说了什么、模型答了什么、调了什么工具 | `dialogue: Vec<Msg>` | 原样带上 |

- 请求由唯一一处装配（`engine::assemble`）：`[身份][工具卡][工具使用说明][对话…][本回合提示]`，另附独立 `tools[]`（声明面）。参数是派生的（登记处 + 提示词册 + 工作区路径）；把它渲染成“第 0 条消息”存进会话，就等于让参数冒充对话。`assemble` 返回的 `Assembled.dialogue` 记下对话区间，`prompt_log` 折叠只用这个区间（不再按总长反推）。
- 分开之后：新会话 / fork 从头组装对话；压缩只算对话的字符数；改形态只改参数里的一格，下一回合自然生效；“回放与实时产出同样的消息”只约束对话本身——对话是事实，参数是派生。

## 六、节点执行只有一条管道

- 一个节点的执行回合是核心的能力，不是前端的能力：核心把任务提示词作为派发行注入该 agent 的子会话（`note_task` / `dispatch_task`），再由生成线程跑该会话；CLI 与 Web 只是各自点火（`spawn_detached_node` / `node_generation`，`src/units/business/turn/turn/service/generation.rs`）。
- **`multi_node` 是普通工具**：声明在 `src/units/business/agentloop/cli_commands.yaml`，实现在 `src/units/business/turn/turn/service/multi.rs`，状态在 `src/units/business/turn_state/domain/multi.rs`。参数 `nodes: [{id, agent, task, deps}]`：`id` 唯一、`deps` 在表内且无环；调用立即为每个节点建一个单机子会话（`parent` = 发起会话、`node` = 节点 id、`injected_tools = [submit_report]`），返回「已启动」后本会话可照常做别的事。
- 调度：无依赖的节点立即派发；依赖全部 `Done` 的节点被解锁并派发；任一依赖 `Failed` 的 Pending 节点标为 `Failed`，note 写「依赖 X 失败，未执行」。每个节点一个独立子会话，依赖满足的节点可以并发。
- **`submit_report` 只给节点子会话**（声明也在 `src/units/business/agentloop/cli_commands.yaml`，参数 `summary` / `changes` / `open`）。节点收尾的摘要取它最后一次 `submit_report` 的工具输出（`node_note`）；没有提交就退回最后一条转录行，仍没有则为「（该节点没有产出）」。
- **全部结算时通知父会话**：全部成功发「[多节点执行完成] 全部 N 个节点已交付：」；存在失败发「[多节点执行结束] 全部 N 个节点已结算：X 成功，Y 失败：」。两种通知都逐节点列出 id、agent 与 note（失败路径标「（成功）」「（失败）」），并唤醒父会话处理。
- **持久化恢复**：发起 `multi_node` 的父会话 `SessionMeta.multi_nodes` 存 JSON 快照（运行号 → `MultiRun`，只存未结算的运行）；每次节点状态推进后 `save_multi_snapshot` 写回 `meta.yaml`。进程重启时 `Handle::spawn` 调 `resume_multi_nodes`：读全部会话的 `multi_nodes` 快照，把中断的 `Running` 节点改回 `Pending`，重建子会话映射与运行号，再 `advance_run` 重新派发就绪节点、补发未发的通知。

## 七、消息锚点与 fork

- 转录只追加，行 id 永不复用；没有历史回退入口。工作区主 work 的新提交来自会话 work 的 `work_push` / `work_push_squash`、共享工作树自动提交与用户投喂；用户还可以从工作区菜单显式“重建历史”，把共享区主线当前连续历史折叠成一个新提交。消息级 fork 取代回退，只新建会话、不改动原会话。
- **消息锚点**：顶层独立工作树会话在生成完成后按本轮最后一行（以及本轮最后一条用户行）记录一条锚点，锚点用 `snapshot` 把当前可见工作副本拍成不可变提交并记进工作区 `.anchors/<会话>.json`；锚点不移动任何分支头。
- **fork**：`fork_session` 复制到目标消息为止的转录前缀与会话配置；有工作树时在新会话的树里建一份 work（`fork_from` 复制历史并检出锚点快照，上游 = 主 work），原会话与原主 work 都不动；没有工作树时只复制消息前缀与会话状态。只支持顶层单 agent 会话。

## 八、上下文压缩

> **压缩改的是"发给模型什么"，不是"留下什么"。转录永远完整，旧内容用户照样能查看。**

### 谁压

- **agent 自己压**：核心把该会话的被总结前缀发给总结模型（默认就是该 agent 的模型），只给一个工具 `compact`，提示它写下 summary。保留段与之后的新内容不参与这次总结。

### 怎么落档

- 压缩记录是一条转录行：`kind = compacted`，正文 = 摘要，`payload.up_to` = 第一行保留行的 id；发送视图变成 `[system] + [摘要] + 第 up_to 行起原样保留的内容 + 之后的新内容`；`up_to` 之前的内容不再发给 agent，但仍完整留在转录里。重启按最后一条压缩记录行重建。
- **压缩带走的约定文档要补回来**：`compact_session` 落地后按账本把记录行早于本次压缩点的文档重新注入（`AgentSession::reinject_context_docs`），新行排在压缩记录行之后。正文取自账本（变化回执那一步已把盘上最新内容记进去），所以重注入不再读盘。这些补写的行必须与压缩记录行同批落盘与推流（`CompactedTurn.extra`）；用例 `src/tests/session/lifecycle.rs::compaction_reinjects_context_docs`。
- 多次压缩 = 滚动摘要：第二次压缩的输入是「上一份摘要 + 它之后、本次切分点之前的内容」，输出一份新摘要；发送视图里永远只有最后一条压缩记录行生效。

### 触发

| 方式 | 说明 |
| --- | --- |
| 自动 | 每个回合开始、注入本轮输入之后：`say` / `continue_reply` / `dispatch_task`。看最近一次调用的 token（优先供应商回的 `usage` 的 total；拿不到按字符估算，界面标注“估算”）；超过 `模型窗口 × compact_at_percent` 就先压一次 |
| 手动 | 状态栏「工具」菜单的「压缩上下文」；输入框整段恰好是 `/compact` 时执行 |
| **不可自助** | agent 不能在普通回合自己调 `compact`：压缩只由系统阈值或用户发起 |

- 本轮新注入的用户消息 / 派发任务原样保留，不会被压进摘要；更早的内容才进摘要。

### 设置

- `models.yaml`：每个模型可声明 `context`（窗口大小）；填 0 / 留空 = 用户不填，自动压缩按 128K 兜底。`settings.yaml`：
  - `compact_at_percent`（默认 70）：上下文用到窗口的百分之多少就自动压（0 = 关）；
  - `compact_keep_percent`（默认 15）：压缩时至少保留最近多少内容（占窗口 %；0 = 只留摘要）；
  - `compact_model`（默认空）：空 = 会话同模型；非空 = 登记处里的模型 id。
- 它是全局设置，只在压缩触发时解析（不按回合、不刷新会话）；窗口装不下被总结前缀时如实报错。

### 压不动就如实说

- agent 没给出摘要（没调工具 / 调用失败）→ 记一条通知（「压缩没成功：…」）并继续用完整上下文；没有可压缩内容 → 手动给提示、自动静默跳过，不空转模型。
- 不静默降级、不假装压过。

### 通用性

- 压缩是所有 `Session::Single` 会话通用的能力：single、proxy 与节点子会话都适用；代理会话也是一条持续对话（窗口取核心默认模型），压缩与状态栏用量同一套。

### 过期读取的占位符

> **读过的内容被改了，就别再拿旧内容当事实。** 与压缩同属"改发送视图、不动转录"。

- **读事实随工具行落盘**：成功的非截断 `read` 在工具行的观察事实里记「覆盖区间 + 读来源」与读到的那段行窗口摘要（`read_window`；摘要哈希的正是展示的那些行，不按 offset 二次切片）；发送视图用的读事实由 `ObservationFact::read_facts` 派生。空文件、越界段、`lossy` 与单行截断都不产生读事实。读事实在**该工具行定稿时**进本轮台账，每次模型调用前重算发送视图——同回合内先读后被改，下一次调用就看到占位符。
- **开关与保底都是落盘事实**：`meta.context_freshness`（默认关）与 `meta.freshness_keep_percent`（默认 80，范围 0–90）；两个值都写在**工作根** meta 上、子会话沿根继承——建会话的实时路径与重建都读根 meta，子 spec 自带的 `context_freshness` / `context_docs` 不生效（避免落一份、重建又读另一份）。
- **判定按内容，结论分三态**：整份指纹相同 = `SameVersion`；路径在当前工作树里已不在 = `Changed`；否则按读事实里的行窗口摘要在当前正文里找同样内容的连续行窗口——找到 = `Shifted`，找不到 = `Changed`（`src/units/business/context/domain/freshness.rs` 与 `src/units/business/context/service.rs`）。
- **两个消费者对 `Shifted` 取不同答案**：占位符只换 `Changed`；写门禁只认 `SameVersion`。这仍由 `context` 统一提供事实与判决，调用方各自取不同结论（`src/units/business/context/service.rs`）。
- **过期只换那一条工具结果**：整条换成 `[已过期：<path> 第a-b、c-d行，读取后文件已修改；需要时重新 read]`；同一条工具结果里的多段读按消息归并成一个占位符。按正文定位消息，正文找不到就跳过。
- **保底 = 只替换前缀之后**：先按字符数（≈4 字符 / token）估出发送视图总量，前 `freshness_keep_percent`% 的消息原样保留、只替换其后的过期读。
- **省得不够就不换**：一次替换省下的正文不到 8000 字符（≈2K tokens）时整次回退、原样发送。判定失败、没有工作区、开关关、省得不够，都原样发送——不静默丢内容。
- **两边都判，对照物各是各的**：读事实里的 `worktree` 为空 = 读的是主副本，由 `context` 对照共享工作树根；非空且等于本席私沙标识 = 对照该会话的私有工作树根。
- **shell / 模块工具改的也算**：它们写的是自己的沙箱、不自动进观察账本，所以沙箱里的读会被它们改过期；主副本要等 `work_push` / `work_push_squash` 才变。
- **入口**：会话配置的「上下文」区与创建向导的同两项都走 `set_context_freshness`，参数 `{session_id, on, keep_percent}`；作用在工作根、生成中拒绝切换，在建会话时给定则随创建一起落 meta。`SessionView.freshness_keep_percent` / `freshness_stats` 是同一份事实的快照。

## 九、思考强度（会话级）

- **一个工作一个值**：写在 SessionMeta.thinking（工作根持有）；子会话沿 `meta.parent` 共享同一个档位，不各存一份。
- **作用范围**：只作用于对话生成——单 agent 的发言、代理会话的核心对话、节点子会话的回合。
- **解析**：会话档（`SessionMeta.thinking`）优先，其次模型的 `thinking.default`；都没有 = 不发思考参数。
- 模型没登记会话选的档 = 切换时拒绝并列出模型，生成时同样如实报错（不静默降级）。
- **入口**：状态栏的「思考」chip 与配置页的同一选择器都走 `set_thinking`；生成中拒绝切换。写在工作根 meta 上，切换后整棵子树的会话从内存丢掉、下一次访问按新档重建。
- **界面只列可用档**：状态栏与配置页只列这组模型都登记了的档；没选过档时直接选中这组模型的共同默认档。各模型默认不同时显示「各模型默认 / 未设置」，并保留一个「跟随默认」状态项。
- **改登记处**：映射从 `models.yaml` 现解析；下一次生成就用新映射。删掉一个仍被旧会话选中的档，那条会话的下一次生成会报「模型未登记该档」，由用户换档——不自动替代。

## 十、边界语义

- 边界处置按情形约定：删主会话级联、停止代理会话按编排归属一起停、节点子会话按父会话归属管理。

| 情形 | 语义 |
| --- | --- |
| 同一个 agent 的多个节点 | 每个节点一个独立子会话；依赖满足即派发，可并发 |
| 不同 agent 的节点 | 同上：各自子在子会话里跑，可并发 |
| 删主会话 | 级联：按 `meta.parent` 收集整棵子树 → `delete_detach`（核心线程）移出内存 → `retire_plan` 把顶层会话目录原子改名进 `data/session/.trash` → 后台 `spawn_delete` 先停 guest 再 `drop_retired` 删墓碑、撤树（私沙、`.works/<树>`、`.anchors/<树>.json`）与按租约撤围栏授权；删除请求立即回执，启动时 `sweep_retired` 续删残留；子树里任一节点在生成中则整体拒绝 |
| 删 agent 会话 | 不允许用户单独删：`HistoryOps::delete` 如实拒绝（由核心管理，删父会话会一起删掉）；内部的 `History::delete` 仍是纯存储机制 |
| 停止主会话 | 不启新节点；已在跑的节点子会话各自停 |
| 停止**代理会话** | 相关会话一起停（按编排归属级联）：用户点的那一下就是“全停” |
| 用户进 agent 会话说句话 | 正常单 agent 一轮；下一次生成带着这段 |
| 生成中的控制按钮 | 「继续」在核心调用 / 模型输出阶段变成「中止」——用户要能随时停，而不是只能等 |
| 代理子会话的裁决卡 | 代理用 `send_session_message(kind=user_reply, reply=<选项 id>)` 代答；给不出选项 id 就不作代答 |
| fork | 只新建目标会话并复制消息前缀与会话配置；有工作树时创建新分支、检出快照并复制暂存区；原会话与 `main` 不动，子会话不自动 fork |

## 十一、联动

- 系统工具、会话类型与工具面、节点子会话：见 [tools-and-roles.md](../tools/tools-and-roles.md)
- 产品视角：见 [PRODUCT.md](../../PRODUCT.md)
- 持久化、工作区与版本：[workspace/README.md](../workspace/README.md)

## 检查
- 会话与 fork → `src/tests/session/`。
- 回合与并发 → `src/tests/runtime.rs`。
- 压缩 → `src/tests/api/compaction.rs`。
- 工具面与节点子会话 → `src/tests/tools/face.rs`、`src/tests/tools/multi_node.rs`。

## 路由
- 工具、会话类型与工具面：[../tools/tools-and-roles.md](../tools/tools-and-roles.md)
- 呈现层契约：[../presentation/contracts.md](../presentation/contracts.md)
- 权限语义：[../permission/README.md](../permission/README.md)
- 架构约束：[../architecture/README.md](../architecture/README.md)
- 产品行为：[../../PRODUCT.md](../../PRODUCT.md)