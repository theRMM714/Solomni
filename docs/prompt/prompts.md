# 提示词册（prompts/）

> 本文是**提示词册结构与键清单的唯一权威**：每份文件里有什么键、每个键干什么。
> 规则（谁写、占位符、缺键报错、什么不进册子）见本文「三、册子规则」；
> "哪个参与者用哪份提示词、拿哪些工具"见 [tools-and-roles.md](../tools/tools-and-roles.md) 的「参与者与机制动作」；
> 模块自己的能力摘要（`brief`）与工具用法（`system`）见 [MODULE_SPEC.md](../../MODULE_SPEC.md)。

册子按用途分三个目录：`shared/`（会话不变量与通用段）、`roles/`（参与者的身份段）、`ops/`（核心操作自带的段，由需求方连同工具 id 直接发一次请求）；目录只决定可读性，语义仍按**顶层键合并**。目录枚举与读盘归 `assets`（`prompts/` 的唯一主人），加载经 `PromptSource` 端口（`units/business/prompt/ports.rs`，实现在 `units/business/prompt/detail/yaml_prompts.rs`），
`{{key}}` 渲染与"缺键即报错"在 `units/business/prompt/domain/prompt.rs`（纯逻辑，不读文件）。
键的完整清单就是下面这张表——**本表由结构审查的 docsTruth 门禁（`tests/gates/structure/docsTruth.js`）与盘上的册子双向比对**（gate id 见 `node run-tests.js --list`）：加了键没改表、表里的键已不存在，都是硬失败。

## 一、结构与键

| 文件 | 键 | 用途 |
| --- | --- | --- |
| `shared/mechanisms.yaml` | `mechanisms[].seats` / `mechanisms[].text` | **机制说明按适用参与者分发**：一个回合把**适用该参与者**的条目按声明顺序拼起来，落在历史之后的回合事实块里（见「四、三块注入」）。`seats` 匹配的是**参与者 id**（声明在 `systools/loops.yaml` 的 `roles`）——对应关系全在数据里，代码只做匹配（`CoreTexts::mechanisms_for`）；哪个段由哪些参与者位出演由同一份 yaml 的 `loops` 报。文本只讲做法与边界，**不写工具名**（见「三、册子规则」） |
| `shared/protocol.yaml` | `chat_protocol` | 讨论约定（讨论席与执行席一起注入，可自由演化） |
| `shared/tools.yaml` | `envs[]` / `env_shared[]`（每条自带判定与文本） | **工作环境按事实分发**：每条用 `when` 闭集判定（键间全部命中、同键多值任一命中）——`sandbox`（host / vm）、`os`（linux / windows / macos）、`shared`（direct / versioned）、`channel`（native / envelope）、`has_tool`（这一回合的面里全部有它）、`modules`（none / some）。`envs` 是平台块（装载时校验本机三平台 + 三种 guest os 全覆盖），`env_shared` 是共享区模式片段（同一平台下会变的事实单列，直写档不会被说成只读）。文本变量：work_name / agent / work_root / sandbox_root / module_roots / path_rules——虚拟机档给的是 **guest 内路径**；路径规矩只有一处（`texts.yaml` 的 `path_rules`，`env_block` 用它渲染后插进每个环境块） |
| | `patch_guide` / `patch_transport_native` / `patch_transport_envelope` | 自由格式补丁的**语法**（每块以 `*** End File` 收尾、SEARCH 要整行一致、一次可多块、整体原子）与**两种互斥的传输说明**：原生写进 `body` 参数，信封通道把补丁正文跟在信封之后；注入时只取与本回合通道一致的那一段 |
| | `tool_calling_envelope` / `tool_calling_native` / `tool_calling_shell_only` | 工具调用约定**三套，互斥**：标准原生、shell-only、手写信封；由模型形态决定注入哪套 |
| `shared/texts.yaml` | `module_tool_params_header` | 模块工具参数段的小标题（静态模块工具或已就绪服务操作声明了 `params` 时出现；两类参数合并成一段，标题只出现一次） |
| | `path_rules` / `module_rules` / `tools_this_turn` / `compact_prompt` / `discuss_reminder` | **指令段**（进入模型上下文，但属于"模型被要求做什么"）：路径写法、模块共用的路径/发布/userdata 规矩（身份块含模块时只注入一次）、本回合工具说明块标题（信封通道列全部工具；原生通道只保留 patch 语法与传输说明）、压缩回合指令、讨论轮次里"上一轮没表态"的提醒 |
| `shared/agent.yaml` | `agent.system` / `agent.chara` | agent 身份骨架（人设块 + 模块 `brief` 能力行 + `system` 工具用法 + 工作环境 + 调用约定；**机制说明与工具清单都不在这里**：工具清单在恒定的 L1 块、机制说明在历史之后的回合事实块，见「四、三块注入」）。`system` 的变量：agent / chara_block / modules / env / tool_calling；`chara` 是独立人设段（变量 chara，空人设不插入空标题） |
| `roles/discussant.yaml` | `discuss.opener` / `discuss.step` / `discuss.autonomy_note` | 讨论首轮、轮转、小组自裁说明 |
| `roles/executor.yaml` | `execute.user` | 执行任务 |
| `roles/proxy.yaml` | `proxy.system` | 代理会话的身份提示词（在用户授予的任务级授权范围内代用户决定与转达；工具面由 `open_commands` 投影）。代理会话**不是 agent**：它的身份块渲染这一段（`{{env}}` / `{{tool_calling}}` 与 agent 身份同一份口径，见参与者位身份块 `agentloop::domain::session::prompt::seat_system`），不是模块能力包；机制说明（`mechanisms.proxy`）同样在尾部的回合事实块里，工具清单在恒定工具块（见「四、三块注入」） |
| `shared/summarize.yaml` | `summarize.system` / `summarize.user` | **讨论收尾的总结**：讨论段的产物（`user` 的变量：transcript）。**不占参与者位、不给工具**：讨论收敛后由协作单元直接发一次普通生成请求，落成转录一条 `[总结]` 与一条 `summary` 事件（`collab::pump`） |
| `ops/planning.yaml` | `synthesize.*` | 整理方案 |
| | `node_review.*` | 节点验收（产出"节点 id — 负责人"表与结论） |
| | `slate.*` | 名单（推荐 / 代拟同一条协议）：`mode_single` / `mode_collab` 是编排形态的两种说法，`system` / `user` 是载荷说明与清单 |
| | `verdict.*` | 判定用户那一句是否明确（明确才开工 / 放行，`collab::judge_clear`） |
| | `review.system` / `review.user` | 总验收与推进 |

> 运行时回执**不在册子**：工具回执与参数/补丁错误在 `tools`，信封不合法的修法在 `llm`，围栏/进程收尾在 `kernel`，模块分派与轮次标注在 `collab`，清单行在 `registry` / `modules` / `tools`，`@` 引用说明在 `prompt/domain/refs.rs`。**路径校验与权限拒绝由 workspace 代码直接返回。**

> `solo` 与 `executor` 共用 `roles/executor.yaml` 的身份段；两者的工具面由同一份 `open_commands` 投影，
> 不再由参与者位自动分发工具（例如 `submit_report` 要先用开放配置开通）。参与者位的差异只在机制说明与授权策略。
>
> `ops/` 下的段属于**核心操作**（整理方案 / 节点验收 / 名单 / 判定 / 总验收）：调用点（`collab`、`slate`）自己带提示词段
> 与工具 id 发一次请求，不占参与者位（`agentloop::core_op` 的面 = 该工具 + 只读核实面）。

## 二、怎么被装载、怎么被取用

- `PromptSource` 端口（`units/business/prompt/ports.rs`，实现在 `detail/yaml_prompts.rs`）按文件装配成
  `Prompts`：各文件的**顶层键合并**成 `core:` 的内容（键在两份文件里重复 = 装配错误，不静默覆盖）；
- **册子只由 `prompt` 单元持有一次**（`units/business/prompt/service.rs`）：组合根 `prompt::service::load()` 得到
  `Arc<dyn Prompt>`，协调业务持它、协作会话与它**共享同一份**；
- **别的单元不点字段路径**，取用只有一条路：**按名字取一段**——`Prompt::text(Segment::…)`（原文）
  或 `Prompt::render(Segment::…, vars)`（渲染）；名字表是 `units/business/prompt/domain/prompt.rs` 的 `Segment`——
  **加一段提示词 = 册子加键 + 这里加变体**（缺了编译不过）。运行时回执不由本单元返回。
- 渲染（`{{key}}` 替换、缺键 / 缺变量即报错）在 `units/business/prompt/domain/prompt.rs`（纯逻辑，不读文件）；
- **工具总表与角色表不在这份册子里**：`systools/commands.yaml`（工具是什么）与 `systools/loops.yaml`（身份有什么、哪一段要哪些角色）
  由 `units/business/tools/detail/yaml_systools.rs` 的 `YamlSystools` 装配成 `SystemTools`，**与册子分开注入**——
  挂进册子会让提示词反过来依赖工具，两边成环（见 [direction.md](../architecture/direction.md)）；
- **组装（哪一回合发哪几段）留在各业务**：身份块归 `session`、工具说明归 `tools`、清单文本归 `registry` / `workspace`
  ——prompt 只给"段"，不替它们拼（否则它反过来要认识会话与工具）。

## 三、册子规则

- **只写册子，不写代码**：所有发给 LLM 的指令、身份、协议、环境提示词一律写入本目录，禁止硬编码；运行时回执不在此列。
- **缺了就报错**：缺文件 / 缺键 / 缺变量都让装配或渲染失败，禁止静默兜底文案；占位符写作 `{{key}}`（渲染器见「二、怎么被装载、怎么被取用」）。
- **一份册子，一个持有者**：只由 `prompt` 单元持有一次并以 `Arc` 共享；别的单元按名字取段，不点字段路径（`Prompt::text` / `render` + `Segment`）。
- **按"谁做决定"分归属**：说话人身份这类结构化字段、只给用户看的呈现文案、运行时回执都不进册子——回执由产生它的模块返回（路径 / 权限拒绝归 workspace，工具回执归 tools，信封与围栏标注归 llm / kernel，清单行归 registry / modules / tools）。
- **不变量段不写工具名**：`shared/` 的环境块、身份骨架、协议与机制说明只描述平台事实与做法（"用本回合工具里的工作台工具"），不点名任何工具 id；工具名只允许出现在由本回合可调面派生的段（工具块、补丁指南、模块工具参数）。否则这些段落会被发给拿不到那个工具的那一席（`src/tests/detail/prompt.rs` 的 `shared_segments_never_name_a_tool` 锁死）。
- **工具描述只描述自身**：`systools/commands.yaml` 中 `tool: true` 条目的 `brief` / `desc` 只写该工具的输入、行为与效果；不点名其它命令/工具 id，也不写编排顺序、冲突处置或"先用 X 再 Y"之类的用法提示。工具面怎么组合、先做什么再做什么写在身份说明（`prompts/shared/mechanisms.yaml`、`prompts/shared/tools.yaml`、`prompts/shared/texts.yaml`）或角色/任务提示词（`prompts/roles/`）里；`src/tests/detail/prompt.rs` 的 `tool_descriptions_only_name_themselves` 按词边界拦下工具描述里出现的其它命令 id，`explain_tools` 的 `leaks` 继续检查文本与当前面的偏差。
- **仓库里没有机器路径**：路径占位符由协调业务在运行时替换成真实根目录后才交给 agent。

## 四、三块注入（L0 / L1 / 尾部回合事实块）

一次模型调用的系统侧有三块，**分工固定**（拼接处只有一处：`src/units/business/agentloop/engine/round.rs` 的 `assemble`）：

| 块 | 位置 | 内容 | 变不变 |
| --- | --- | --- | --- |
| **L0 身份块** | `messages[0]` | 身份段（`agent.system` / `proxy.system`）+ 人设 + 模块 `brief` / `system` + 工作环境块（按事实分发）+ 调用约定 | 整场会话不变：只有会话事实（平台、共享区模式、通道、装的模块）变才变 |
| **L1 恒定工具块** | `messages[1]` | **声明面**的工具写法：信封通道逐条列工具与参数，原生通道只留补丁语法 / 传输说明与模块工具参数 | 整场会话不变（读声明面，不读当席的放行面） |
| **回合事实块** | 历史**之后**、本回合提示之前 | 这一席在流程里怎么运转（按参与者取 `mechanisms`）+ 这一席**真能调**哪些工具（放行面 id） | 随席变——但它在尾部，变一次只多几十字符 |

- 为什么这么分：**KV / prompt 缓存是位置绑定的前缀缓存**，工具声明与 `messages[1]` 都在整段对话之前，任一处变一个字节，已发出的对话全部重付。实测（已登记通道 `dsv4.11017`，见 PR #198）：换 `messages[1]` 的文本或改 `tools` 数组任意一处，15.3k token 的前缀命中率从 99.6% 掉到 0%–7.5%；在尾部追加两条消息命中率仍 99.6%。所以「谁恒定」不是排版偏好，是成本判据：**凡是要进请求体前缀的，只准放会话级恒定的事实**；随席变的（机制说明、当席放行面）一律走尾部派生，不入转录、不占对话位置。
- 事实只有一份：L1 的清单来自**声明面**（`SeatFace.declared`，段 `deny` 不减它），回合事实块的名单来自**放行面**（`SeatFace.allowed`），机制段按参与者 id 取；三者都不手写工具名（见「三、册子规则」）。声明恒定后「这一席调不动」由授权层判（`agentloop::domain::policy::verdict_of` 按放行面拒），回执点名当前段 / 参与者位并列出这一刻能调的 id。
- 对账：`explain_tools` 的 `leaks` 用 `Prompt::audit_texts`（L0 的四条静态段 + 该参与者的机制段）与装上的模块 `brief` / `system` 对照面，报出"文本点了名、面里却没有"的 id（`src/units/business/agentloop/domain/explain.rs`）。
- 矩阵：`src/tests/tools/face.rs` 的 `prompt_matrix_never_names_a_tool_outside_the_face` 在**会话类型 × 沙箱档（本机 / 虚拟机）× 共享区档（versioned / plain）× 模块（无 / `render`）× 通道（原生 / 信封）**的每一格上装面、渲身份块与工具块，断言 L0 零工具 id、L1 按词提到的 id 都在**声明面**里、环境块按档位说"唯一树"或"主副本"；面本身由开放的 `*` 填充，不再断言按来源或段自动发哪些工具。回合事实块的口径另由同文件的 `tool_blocks_and_decls_list_only_this_turns_face` 钉住（机制说明在回合事实块里、不在恒定块里）。
- 恒定性的口径：`the_declaration_face_survives_a_narrower_seat` 断言放行面收窄后**请求体的工具声明逐字节不变**（替身记下每条声明的名字 + 说明 + 参数 Schema），且头部系统段（L0 + L1）跨席逐字节相同、回合事实块落在历史之后。
