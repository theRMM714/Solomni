# 提示词册（prompts/）

> 本文是**提示词册结构与键清单的唯一权威**：每份文件里有什么键、每个键干什么。
> 规则（谁写、占位符、缺键报错、什么不进册子）见本文「三、册子规则」；
> "哪个会话类型用哪份提示词、拿哪些工具"见 [tools-and-roles.md](../tools/tools-and-roles.md) 的「工具、会话类型与工具面」；
> 模块自己的能力摘要（`brief`）与工具用法（`system`）见 [MODULE_SPEC.md](../../MODULE_SPEC.md)。

册子按用途分三个目录：`shared/`（会话不变量与通用段）、`roles/`（按会话类型的身份段，当前是代理）、`ops/`（核心操作自带的段，由需求方连同工具 id 直接发一次请求）；目录只决定可读性，语义仍按**顶层键合并**。目录枚举与读盘归 `assets`（`prompts/` 的唯一主人），加载经 `PromptSource` 端口（`units/business/prompt/ports.rs`，实现在 `units/business/prompt/detail/yaml_prompts.rs`），
`{{key}}` 渲染与"缺键即报错"在 `units/business/prompt/domain/prompt.rs`（纯逻辑，不读文件）。
键的完整清单就是下面这张表——**本表由结构审查的 docsTruth 门禁（`tests/gates/structure/docsTruth.js`）与盘上的册子双向比对**（gate id 见 `node run-tests.js --list`）：加了键没改表、表里的键已不存在，都是硬失败。

## 一、结构与键

| 文件 | 键 | 用途 |
| --- | --- | --- |
| `shared/mechanisms.yaml` | `mechanisms[].kinds` / `mechanisms[].text` | **机制说明按会话类型分发**：一个回合把**适用该类型**的条目按声明顺序拼起来，进入稳定前缀的工具使用说明块（见「四、稳定前缀」）。`kinds` 匹配的是 `ServiceSpec.kind`（声明在 `systools/profiles.yaml`）——对应关系全在数据里，代码只做匹配（`CoreTexts::mechanisms_for`）。文本只讲做法与边界，**不写工具名**（见「三、册子规则」） |
| `shared/tools.yaml` | `envs[]` / `env_shared[]`（每条自带判定与文本） | **工作环境按事实分发**：每条用 `when` 闭集判定（键间全部命中、同键多值任一命中）——`sandbox`（host / vm）、`os`（linux / windows / macos）、`shared`（direct / versioned）、`channel`（native / envelope）、`has_tool`（这一回合的面里全部有它）、`modules`（none / some）。`envs` 是平台块（装载时校验本机三平台 + 三种 guest os 全覆盖），`env_shared` 是共享区模式片段（同一平台下会变的事实单列，直写档不会被说成只读）。文本变量：work_name / agent / work_root / sandbox_root / module_roots / path_rules / interpreter——`interpreter` 是宿主实际选中的解释器与版本（`kernel::api::process::host_shell_description(unfenced)` 探测；Windows 围栏档回退 5.1，无沙箱档可用 Store 的 pwsh 7 执行别名），虚拟机档给的是 **guest 内路径**；路径规矩只有一处（`texts.yaml` 的 `path_rules`，`env_block` 用它渲染后插进每个环境块） |
| | `patch_guide` / `patch_transport_native` / `patch_transport_envelope` | 自由格式补丁的**语法**（每块以 `*** End File` 收尾、SEARCH 要整行一致、一次可多块、整体原子）与**两种互斥的传输说明**：原生写进 `body` 参数，信封通道把补丁正文跟在信封之后。现在不进稳定前缀，由 `tool_help("patch")` 按当前模式返回（`guide` + `transport`） |
| | `tool_calling_envelope` / `tool_calling_native` / `tool_calling_shell_only` | 工具使用说明**三套，互斥**：标准原生（核心 + `tool_search` / `tool_help` / `tool_call`）、shell-only（同一套人读 `solomni` CLI：按 allowed 派生的命令卡、`--schema` 参数契约与 `--help` 文本）、手写信封；由 `ToolMode` 决定在工具使用说明块注入哪套 |
| `shared/texts.yaml` | `module_tool_params_header` | `tool_notes.module_tool_params` 素材的小标题（模块工具与常驻服务参数合并成一段）；稳定前缀不再用它，参数走 `tool_help` |
| | `path_rules` / `module_rules` / `tools_this_turn` / `compact_prompt` | **指令段**（进入模型上下文，但属于"模型被要求做什么"）：路径写法、模块共用的路径/发布/userdata 规矩（身份块只含纯提示词模块时注入一次）、工具卡标题（`{{tools}}` 按能力面分组渲染）、压缩回合指令 |
| `shared/agent.yaml` | `agent.system` / `agent.chara` | agent 身份骨架（人设块 + 纯提示词模块的 `brief` / `system` + 工作环境；**机制说明、调用约定与工具清单都不在这里**：工具卡与工具使用说明是后面的稳定前缀块，见「四、稳定前缀」）。`system` 的变量只有 agent / chara_block / modules / env；有 `tools` / `services` 的模块不注入身份块，`brief` 成工具卡摘要、`system` 进 `tool_help`。`chara` 是独立人设段（变量 chara，空人设不插入空标题） |
| `roles/proxy.yaml` | `proxy.system` | 代理会话的身份提示词（在用户授予的任务级授权范围内代用户决定与转达；工具面由会话的固定工具组与模块决定）。代理会话**不是 agent**：它的身份块渲染这一段（`{{env}}` 与 agent 身份同一份口径，由 `agentloop::domain::session::prompt::seat_system` 选择），不是模块能力包；机制说明（`mechanisms.proxy`）在工具使用说明块里，工具卡与声明的口径同 agent（见「四、稳定前缀」） |

> 运行时回执**不在册子**：工具回执与参数/补丁错误在 `tools`，信封不合法的修法在 `llm`，围栏/进程收尾在 `kernel`，清单行在 `registry` / `modules` / `tools`，`@` 引用说明在 `prompt/domain/refs.rs`。**路径校验与权限拒绝由 workspace 代码直接返回。**

## 二、怎么被装载、怎么被取用

- `PromptSource` 端口（`units/business/prompt/ports.rs`，实现在 `detail/yaml_prompts.rs`）按文件装配成
  `Prompts`：各文件的**顶层键合并**成 `core:` 的内容（键在两份文件里重复 = 装配错误，不静默覆盖）；
- **册子只由 `prompt` 单元持有一次**（`units/business/prompt/service.rs`）：组合根 `prompt::service::load()` 得到
  `Arc<dyn Prompt>`，各业务共享同一份；
- **别的单元不点字段路径**，取用只有一条路：**按名字取一段**——`Prompt::text(Segment::…)`（原文）
  或 `Prompt::render(Segment::…, vars)`（渲染）；名字表是 `units/business/prompt/domain/prompt.rs` 的 `Segment`——
  **加一段提示词 = 册子加键 + 这里加变体**（缺了编译不过）。运行时回执不由本单元返回。
- 渲染（`{{key}}` 替换、缺键 / 缺变量即报错）在 `units/business/prompt/domain/prompt.rs`（纯逻辑，不读文件）；
- **工具总表与会话类型表不在这份册子里**：`各单元的 cli_commands.yaml`（工具是什么）与 `systools/profiles.yaml`（会话类型 id、是否交给核心代理、固定工具组）
  由 `units/business/tools/detail/yaml_systools.rs` 的 `YamlSystools` 装配成 `SystemTools`，**与册子分开注入**——
  挂进册子会让提示词反过来依赖工具，两边成环（见 [direction.md](../architecture/direction.md)）；
- **组装（哪一回合发哪几段）留在各业务**：身份块归 `session`、工具说明归 `tools`、清单文本归 `registry` / `workspace`
  ——prompt 只给"段"，不替它们拼（否则它反过来要认识会话与工具）。

## 三、册子规则

- **只写册子，不写代码**：所有发给 LLM 的指令、身份、协议、环境提示词一律写入本目录，禁止硬编码；运行时回执不在此列。
- **缺了就报错**：缺文件 / 缺键 / 缺变量都让装配或渲染失败，禁止静默兜底文案；占位符写作 `{{key}}`（渲染器见「二、怎么被装载、怎么被取用」）。
- **一份册子，一个持有者**：只由 `prompt` 单元持有一次并以 `Arc` 共享；别的单元按名字取段，不点字段路径（`Prompt::text` / `render` + `Segment`）。
- **按"谁做决定"分归属**：说话人身份这类结构化字段、只给用户看的呈现文案、运行时回执都不进册子——回执由产生它的模块返回（路径 / 权限拒绝归 workspace，工具回执归 tools，信封与围栏标注归 llm / kernel，清单行归 registry / modules / tools）。
- **不变量段不写工具名**：`shared/` 的环境块、身份骨架、协议与机制说明只描述平台事实与做法（"用本回合工具里的工作台工具"），不点名任何工具 id；工具名只允许出现在由本会话能力面派生的段（工具卡、`tool_help`）里。例外：`tool_search` / `tool_help` / `tool_call` 三个元工具由 `systools/profiles.yaml` 固定纳入 `single` 与 `proxy`，工具使用说明必须点名它们，`src/tests/detail/prompt.rs` 的 `shared_segments_never_name_a_tool` 对 `is_meta(id)` 放行。
- **工具描述只描述自身**：`各单元的 cli_commands.yaml` 中 `tool: true` 条目的 `brief` / `desc` 只写该工具的输入、行为与效果；不点名其它命令/工具 id，也不写编排顺序、冲突处置或"先用 X 再 Y"之类的用法提示。工具面怎么组合、先做什么再做什么写在身份说明（`prompts/shared/mechanisms.yaml`、`prompts/shared/tools.yaml`、`prompts/shared/texts.yaml`）或身份 / 任务提示词里；`src/tests/detail/prompt.rs` 的 `tool_descriptions_only_name_themselves` 按词边界拦下工具描述里出现的其它命令 id，`explain_tools` 的 `leaks` 继续检查文本与当前面的偏差。
- **仓库里没有机器路径**：路径占位符由协调业务在运行时替换成真实根目录后才交给 agent。

## 四、稳定前缀：身份 → 工具卡 → 工具使用说明

一次模型调用的系统侧有三块稳定前缀，**分工固定**，都在历史之前（拼接处只有一处：`src/units/business/agentloop/engine/round.rs` 的 `assemble`）：

| 块 | 位置 | 内容 | 变不变 |
| --- | --- | --- | --- |
| **L0 身份块** | `messages[0]` | 身份段（`agent.system` / `proxy.system`）+ 人设 + 纯提示词模块（无 `tools` / `services`）的 `brief` / `system` + 工作环境块（按事实分发） | 整场会话不变；只有会话事实（平台、共享区模式、占位模块）变才变 |
| **工具卡** | `messages[1]` | 会话能力面（`ToolFace.allowed`）按组列：标准 / 信封是 `id — 一句话摘要`；shell-only 是从命令目录派生的**只含必填参数的 `solomni <CLI>` 完整形态**、摘要与 `必填参数：` 提示（无必填参数的工具只留主行；不再逐命令重复 `--schema`；隐藏标准专用元工具）。组摘要用命令目录的 `group` / `brief` 与模块 `brief` | 整场会话不变：可调能力面不随 `ToolMode` 变 |
| **工具使用说明** | `messages[2]` | 该席的机制说明（`prompt.mechanism(kind)`）+ 按 `ToolMode` 取一条 `tool_calling_*`：原生 / 信封教 `tool_search` → `tool_help` → `tool_call`，shell-only 教用同一套 `solomni` CLI：先按命令卡选命令，再以 `--schema` / `--help` 查契约（二选一；整段 JSON 优先 `--args-file`——Windows PowerShell 5.1 会剥 `--args-json` 的内嵌双引号），`--json` 仍只改变执行回执 | 只有 `kind` / `ToolMode` 变才变，仍在稳定前缀 |

- **两份面，两个读者**：`ToolFace.allowed` 是**能力面**（授权、拒绝回执、工具卡、`tool_call` 网关、CLI 工具门都读它，**不随模式收窄**；shell-only 在它上面按 `is_meta` 隐藏标准专用的 `tool_search` / `tool_help` / `tool_call`，显示与执行用同一过滤）；`ToolFace.declared` 是**原生声明面**，由 `declared_for(ToolMode, allowed)` 从能力面投影：`standard` = 11 个核心工具（`read` / `list` / `grep` / `write` / `edit` / `patch` / `delete` / `shell` / `tool_search` / `tool_help` / `tool_call`），`shell-only` = 仅 `shell`，`envelope` = 空。只有 `declared` 进请求体的独立 `tools[]` 字段（完整 schema）。
- **按需发现**：未进 `tools[]` 的能力只在工具卡里有 id + 摘要；模型 `tool_search`（按 id / group / 摘要 / 参数说明搜）→ `tool_help`（返回该 id 的说明、参数 schema；模块用法取 `module.system`，补丁返回 `guide` 与按当前模式的 `transport`）→ `tool_call`（`{"id":"...","args":{...}}`）。`tool_call` 在调度前展开成真实能力：工具行记真实 id，授权与并发性仍按真实工具算。三个元工具本身也是本会话能力面里的 id。
- **按模式换投影**：`ToolMode` 被探测改掉的下一回合只重算 `declared`（及 `tools[]`）、工具卡与 shell-only 的 CLI 视面，`allowed` 不动；`Session::set_tool_mode` 同步重投影，环境块的 `has_tool` 读能力面。声明变会让 `tools[]` 前缀重付，但这是模式切换的必然成本。
- **没有尾部回合事实块**：旧实现把机制说明 + 「这一回合能调哪些 id」放在历史之后（`seat_note`）并为前缀缓存背书；本版用稳定前缀里的工具卡 + 使用说明取代它，已删除尾注。`assemble` 用 `Assembled.dialogue` 当场记下对话区间，`prompt_log` 只折叠这段（`prompt_history_fold_starts_at_the_first_dialogue_message`）。
- **为什么仍在最前面**：KV / prompt 缓存是位置绑定的前缀缓存。三个块只依赖会话级恒定事实（身份、能力面、kind、mode），整场不变；随模式变的只有 `declared` / `tools[]`，切换模式时本来就要换一套完整声明。
- **事实只有一份**：工具卡与 `tool_help`/`tool_call` 的判据都是 `allowed`；`declared` 只由 `declared_for` 生成。工具卡里的摘要来自命令目录 `brief` 或模块 `manifest`；`tool_help` 的参数 schema 与原生声明同源，patch 长指南不再重复出现在系统块里。
- **对账与矩阵**：`explain_tools` 的 `leaks` 用 `Prompt::audit_texts`（身份 / 使用说明 / 机制段）与装上的模块文本对照能力面，报出“文本点了名、面里却没有”的 id；`prompt_matrix_never_names_a_tool_outside_the_face` 在会话类型 × 沙箱档 × 共享区档 × 模块 × 通道的每一格上断言 L0 零工具 id、工具卡 / 使用说明提到的 id ⊆ 能力面、standard 的 `tools[]` 只含声明的核心；`tool_blocks_and_decls_list_only_this_turns_face` 钉新的三模式契约；`declaration_face_is_mode_projection_and_prefix_is_stable` 钉前缀跨回合逐字形同及“不再在尾部注工具说明”。
