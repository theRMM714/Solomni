# 模块契约（MODULE_SPEC）
> 定位：模块作者与核心之间的全部约定：一个模块长什么样、`module.yaml` 怎么写、字段与拒收条件。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/business/catalog/modules/domain/module.rs`

## 结构
```text
modules/<模块 id>/
  module.yaml      # 模块被识别的唯一条件：一份合法清单
  tools/           # 工具脚本 / 程序（作者自定；相对路径入口从这里声明）
  build/           # 构建产物（回写在这里，由 .gitignore 忽略；agent 看得见产物、看不见工具链）
  README.md        # 作者自述（可选；入口缺失时产品指到这里）
```
- 模块目录是**随包只读的源码**：跨任务私有状态不在这里，落点在数据根的 `data/modules/<id>/userdata`（载入时由产品确保存在）。例外是构建产物：构建的 cwd 就在模块目录，产物落在 `modules/<id>/build`，由 `.gitignore` 忽略——**数据根只放数据**，产物不回写数据根。
- 一个文件夹 = 一个模块；核心只认文本清单，不要求、也不检查模块内部用什么语言。
- 模块与核心之间只有四处文本约定：`module.yaml`、发言信封、回报与验收清单、供应商引用；除此之外双方互不依赖。
- 没有注册、没有继承、没有编译期依赖：没有 SDK、没有基类，一个文件夹就是全部。
- 模块工具的调用约定只有一条：一条启动命令 + 参数 + stdin/stdout 回执。
- 纯提示词：只写 `brief` + `system`，不声明 `tools` / `services`；模型就是执行者。
- 脚本（Python / Node / C++ / …）：`tools.<名>.command` 指向模块自己的程序。
- 现成的提示词包：说明正文进 `system`，脚本做成工具。
- 一个 MCP：一次性工具写 `tools.<名>.command`；长驻服务写 `services.<名>`，由适配器（当前 `mcp`）拉起并长驻。
- 另一个 harness：`command` 指向那个 harness 的命令行，桥由作者自己写。
- 契约只规定命令怎么被拉起、参数怎么传、回执怎么回；模块内部完全自由——能跑通就是合法的模块，跑不通时核心如实报错，不猜测、不兜底。
- 外部可执行文件按 PATH 名写（`python tools/x.py`、`node tools/x.js`、`npx …`）时，它的安装目录被放行、可达。
- 命令里写绝对路径的程序 token 一律不当程序解析，模块目录之外的可执行文件不可达；这类 harness 要放进模块目录，或改用它的 PATH 名（路径模型见 `docs/agentloop/tools-and-roles.md`）。
- 模块目录之外的运行时依赖（缓存、`node_modules`、HOME 下的数据）不可达。
- 模块只拿到基线可达范围（模块目录只读、自己的私有区可写、共享区不可达）；要更多就在 `permissions` 里如实声明（见「五、权限」），声明既不放宽也不收窄基线。
- 模块目录就是发现边界：运行时会向上找的东西要自带在模块目录里，让发现终止在模块根（Node 模块根放一份 `package.json`，或入口用 `.mjs`）。
- 回报与验收都由系统工具承载，模块不参与：执行席做完调 `submit_report` 交回执（它就是这一轮的最终答复），节点与总验收由核心调 `node_verdict` / `checklist`，`fail` 点名要返工的节点 id；声明在 `各单元的 commands.yaml`。
- 模块交付要说明并验证自己的行为边界（正常 / 错误 / 边界、工具协议契约、资源清理与跨平台假设、观察面与交付前检查清单），细则见 `rules/testing/module-delivery.md`。
- 制作：建文件夹写 `module.yaml`（`id` / `version` / `brief` / `system`；只有真需要外部程序时才写 `tools`）→ 脚本放进文件夹并确认能独立运行（参数走 stdin JSON、结果走 stdout）→ 按交付清单整理测试证据 → 放入 `modules/`；通用的文本读写 / 搜索 / 改写由 shell 里的 `solomni filetools` 提供，模块不用自己造。

## 一、顶层字段
| 字段 | 类型 | 必填 | 默认 | 说明 |
| --- | --- | --- | --- | --- |
| `id` | 字符串 | 是 | - | 全局唯一，= 文件夹名；不得占用产品命令词 |
| `version` | 字符串 | 是 | - | 模块自己的版本（如 `0.1.0`）：做展示，也是第三方模块安装信任的绑定键；不参与依赖或兼容判定 |
| `brief` | 字符串 | 是 | - | 能力简述（两三句）；选人的唯一依据 |
| `system` | 字符串 | 是 | - | 工具用法：参数 / 路径 / 输入输出 / 错误 / 前置条件；纯提示词模块写行为约束 |
| `enabled` | 布尔 | 否 | `true` | 作者默认启用状态；用户覆盖落 `data/.home/` 下的 `modules.yaml` |
| `runtimes` | 字符串数组 | 否 | `[]` | 工具需要的运行能力名；只写能力名，版本由用户定 |
| `tools` | 映射 | 否 | 空 | 模块工具表：工具名 → 声明 |
| `services` | 映射 | 否 | 空 | 常驻服务表：服务名 → 声明 |
| `config` | 映射 | 否 | 无 | 配置表单：分组 / 字段 / 类型 / 默认值 / 秘密字段标识（见「六、配置」） |
| `build` | 映射 | 否 | 无 | 构建方法；有它时 `command` 必填 |
| `permissions` | 映射 | 否 | 无 | 执行期要求；缺省 = 围栏档 + 网络随会话 + 基线可达范围（见「五、权限」） |
- `id` 与文件夹名一致且全局唯一；不一致 = 非法，核心拒收并说明原因。
- `id` 是产品命令词或动作 id 前缀（保留词与命令目录合起来算，见 `docs/agentloop/tools-and-roles.md`）时拒收：那种模块词在 shell 里与命令撞车，`solomni modules` 会显示拒收原因。
- `version` 必填、非空、不含空白与控制字符；格式与大小由作者定，核心不校验 semver、不据此判断兼容。它是给人和 `--version` 看的；对第三方模块，它同时是安装信任的绑定键（见「安装信任」）。
- `brief` 只说"能干什么"，不承诺具体能力。
- `system` 写工具用法；有 `tools` / `services` 的模块只写怎么用（参数、路径、输入输出、错误、前置条件），能力摘要写在 `brief`，不写"你负责 / 你是 / 你的职责 / 管辖边界"这类职责与人格描述。
- 纯提示词模块没有工具可描述，`system` 写它要求模型遵守的行为约束，同样避免把 agent 人格化。
- 不要在 `system` 里复述身份或工具面规则——它们由核心按会话固定事实注入，写了多余，也会随规则改动而漂。
- `system` 与 `params.*.desc` 里**不写工具名**（`work_push`、`submit_report`，以及本模块自己的服务操作名如 `toolbox.now`）：工具名只允许出现在由「本回合可调面」派生的段里（工具卡、`tool_help`、模块工具参数）。写死名字会漏到拿不到它的那一席（不同会话模式的固定工具组不同、共享工作树会话不发工作台工具、缺运行包的模块不进面），提示词与实际可调面就对不上；要说做法就写"用本回合工具里的工作台工具"这类不点名的指代。随包模块已按此改写，改模块时照这几个样本对齐：`modules/harvest/module.yaml`、`modules/indexer/module.yaml`、`modules/render/module.yaml`、`modules/mcp-toolbox/module.yaml`、`modules/web_search/module.yaml`。
- `runtimes` 只声明能力名（`python` / `node` / `bash` / `cc`……），格式不合法或重复 = 拒收并说明原因；两档的就绪判据见 `docs/vm/README.md`。
- 声明不构成保证：命令仍是模块作者的自由文本，能力没装载、命令跑不起来都如实报错，不静默兜底；唯一的例外是相对路径入口——它是模块内产物，建会话前会先查它到底在不在。
- `userdata/` 是模块私有的跨任务状态区（缓存 / 记忆 / 配置）：**落点在数据根的 `data/modules/<id>/userdata`，不在模块目录里**；数据不出工作区；载入模块时确保它存在（产品唯一的自动写盘，幂等）；建不了不阻断加载、如实标注——这一席就拿不到私有可写落点。
- 一次工作的产物写该 agent 的沙箱（工作副本），再经 `work_add` 暂存、`work_commit` 记进会话分支、`work_push` 发布到共享区；文本、图片、视频与二进制都按字节处理（内容流式读写、不整份进上下文；单文件有上限，超限会明确拒绝）；冲突按 `work_push` 回执手动解决（`work_add` 冲突路径后续推）；产物不要塞进 `userdata/`。
- 模块损坏或 yaml 非法 → 不进清单，菜单少一项，永不崩溃。

## 二、模块工具（`tools`）
| 字段 | 类型 | 必填 | 默认 | 说明 |
| --- | --- | --- | --- | --- |
| `<工具名>` | 映射 | 否 | 空 | 工具名 → 声明；不得占用系统工具保留名 |
| `command` | 字符串 | 是 | - | 启动命令；工作目录 = 模块根目录；首个 token 决定入口形态 |
| `desc` | 字符串 | 否 | 空 | 给模型看的一句话 |
| `params` | 映射 | 否 | 无 | 参数契约；不写 = 核心不校验，`args` 原样交给工具，文本入口只收整段 JSON |
| `parallel` | 布尔 | 否 | `false` | 声明可并发（缺省 false = 独占串行） |
- `command` 必填，空 = 拒收；命令里的路径统一写 `/`（跨平台）。
- 首个 token 决定入口形态：相对路径（含 `/` 或 `\`，如 `build/indexer`、`./tools/run.sh`）= 模块内的产物，模块目录下必须存在且能直接执行（unix 要求可执行位）——不在场时建会话就拒绝，并指到模块自己的 README。
- 裸名（`python` / `node` / `indexer`）走 PATH 与 `runtimes` 能力；绝对路径不由模块目录判。
- 占用系统工具保留名（`shell` / `submit_report` / `tool_search` / `tool_help` / `tool_call`）= 拒收；系统工具属核心，调用不写 `module`。
- 工具身份是（模块 id, 工具名）这一对：不同模块可以声明同名工具，调用时写明 `module` 就各归各模块。
- 省略 `module` 时，只有该 agent 恰好一个模块才替它定，否则如实报错并列出可用的 `模块.工具`。
- 模块不发言，agent 发言：模块被装进哪个 agent，就以那个 agent 的名义说话；一个 agent 装多个模块时，工具卡按模块分组并用 `brief` 做组说明（每个工具一行摘要），各模块的 `system` 只在该模块工具的 `tool_help` 里按需返回，不再常驻身份块。
- `parallel`（缺省 false = 独占串行）：只该给只读、无副作用的工具写 true；同一模块被多个 agent 共用时，未声明 `parallel` 的调用在模块内跨 agent 串行（保护模块自己的私有区），声明了的只读调用可并发；不同模块、系统工具与各 agent 的沙箱写入不受影响；声明即承诺，把有副作用的工具写成可并发，后果由模块作者承担。
- 调用：agent 发 `tool` 信封；参数是 JSON 对象，经 stdin 送入工具进程（不进命令行，杜绝注入）。
- 编码：stdin 与 stdout 统一 UTF-8（由核心为子进程强制）。
- 放行：核心只执行本模块 `tools` 里声明过的工具；表外一律拒绝并把可用清单发回（清单与调用面见 `docs/agentloop/tools-and-roles.md`）。
- 参数：声明了 `params` 就按它校验；不符时不启动进程，回执说清哪个参数不合，并把该工具的签名原样发回。
- 参数声明可选 `positional`（序号，1 起）、`rest`（吃光剩余位置词，只能有一个且不写序号）、`values`（枚举）。不写 `positional` 的参数只能用 `--名字 值` 给；`rest` 不写时多出来的位置词直接报错。声明是唯一事实：shell、TUI、Web 表单与模型看到的是同一份，用法串、补全与校验都由它派生（契约见 [工具与命令面](../../docs/agentloop/tools-and-roles.md)）。
- 回注：stdout/stderr（截断后）作为 `[工具结果]` 消息发回 agent，继续生成直到最终答复；单轮里的工具调用没有次数上限。
- 工具面：每次调用都用会话创建时固定的工具组（模式工具组 ∪ 工作台策略工具组 ∪ 模块工具 ∪ 注入协议工具）；工具面不随回合或角色变，不存在只在一轮里才发的工具。
- 独立入口：声明的 `tools`（与 `services`）就是模块不经 agent 可直接跑的入口——CLI 的 `solomni tool <模块 id>.<工具名> [参数]`（`solomni <模块 id>` 看模块手册、`--schema` 看参数）、`resident …` 与 Web 的模块面板走同一份动作目录；工具同时是动作表里的一条动作（id = `module.<模块 id>.<工具名>`）。
- 产品外直跑：`solomni module-run [--module <目录>] list` 看工具、`solomni module-run [--module <目录>] <工具> --help` 看由 `params` 派生的用法、`solomni module-run [--module <目录>] <工具> [参数…]` 把参数 JSON 经 stdin 交给工具的 `command`。省略 `--module` 时从当前目录向上找最近的 `module.yaml`。这条入口只读清单，不取产品根、不读设置、信任或秘密 vault，也不起服务或 LLM；工具以当前用户权限在模块根里运行（无围栏），stdout/stderr 与退出码原样透传。参数声明与 stdin JSON 契约仍与产品内调用同一套。
- 直接调用仍按本模块 `params` 校验；可选 `workspace` 给一份工作目录（缺省 = 模块自己的私有区 `data/modules/<id>/userdata`），围栏与 agent 会话同一口径。
- 只写 `system`、不声明任何入口（`tools` / `services`）的纯提示词模块仍把 `brief` + `system` 注入身份块，并在列表里如实标注「只能经 agent 使用」；没有额外的独立入口声明节——声明了哪个工具，就是能直跑哪个（动作表见 `docs/agentloop/tools-and-roles.md`）。
- 模块工具的入参若会落到私有区，语义由模块作者校验；围栏只保证不越出私有区。
- 工具看到的路径：可读写的是该 agent 的私有沙箱（工作副本，永远全权）；模块目录对 agent 的 shell / 文件命令永久只读（围栏只给只读）——agent 只有模块的使用权；模块工具 / 服务进程可写自己的私有区（`data/modules/<id>/userdata`）；版本化工作区的共享主副本不进围栏，独立工作树会话改动经 `work_add` / `work_commit` / `work_push` 发布，冲突按回执手动解决；共享工作树会话的共享区就是可写工作树。

## 三、工具参数（`params`）
| 字段 | 类型 | 必填 | 默认 | 说明 |
| --- | --- | --- | --- | --- |
| `type` | 字符串 | 是 | - | `string` / `integer` / `number` / `boolean` / `array` / `object` |
| `required` | 布尔 | 否 | `false` | 缺了就是参数错（核心拒收，不启动进程） |
| `desc` | 字符串 | 否 | 空 | 给模型看的一句话 |
- 参数类型只认六种；整数与数字分开判定，不做 `1 == 1.0` 的宽容。
- 写了 `params` 就由核心按它校验，并渲染进 agent 的系统提示；不写 = 不校验、`args` 原样交给工具。
- 契约写在清单里，不写进代码。

## 四、常驻服务（`services`）
| 字段 | 类型 | 必填 | 默认 | 说明 |
| --- | --- | --- | --- | --- |
| `<服务名>` | 映射 | 否 | 空 | 服务名 → 声明 |
| `adapter` | 字符串 | 是 | - | 组合根注册的适配器名（当前 `mcp`：stdio 长驻会话）；未知 = 拒收并列出可用名 |
| `command` | 字符串 | 是 | - | 启动命令；工作目录 = 模块根目录 |
| `desc` | 字符串 | 否 | 空 | 给模型 / 用户看的一句话 |
| `enabled` | 布尔 | 否 | `false` | 没经用户同意不起外部常驻进程 |
| `operations` | 映射 | 否 | 空 | 服务操作的静态声明：操作名 → `{ desc, parameters? }`；`desc` 必写，`parameters` 是该操作的 JSON Schema，原样给模型；未就绪 / 无基线时作为暴露面，就绪且已有批准基线后以已批准定义为准 |
- `adapter` 与 `command` 必写（空 = 拒收）。`operations` 的每个操作带 `desc`；空操作名 / 空说明 = 拒收。
- **暴露面**：`operations` 里声明的操作不论服务当前是停用 / 未启动 / 启动失败都会进入工具面（静态声明是受模块信任的清单内容）；工具面只回答「有没有这个工具」，调用时服务没就绪由回执如实拒绝。服务就绪后：**没有用户批准基线时仍用静态声明**（适配器发现但未获批准的定义不进模型提示词 / 回执）；**已有批准基线时暴露已批准的操作定义**。适配器发现的新增 / 变更 / 删除要经用户确认才成为新基线。
- **操作定义信任**：完整定义 = `name` / `description` / `parameters`（JSON Schema），规范化 JSON 的 SHA-256 为摘要（对象键递归排序、数组保序、忽略空白与键序；整数与整数值浮点等价，如 `1` 与 `1.0`）。首次基线必须由用户显式确认并落 `data/.home/services-trust.yaml`（键 = 模块 id → 服务名；存完整已批准定义 + 摘要与已拒绝候选摘要）；`start_enabled` / `start` / `enable` 只发现，不建立或更新基线，开机拉起且无基线或发现与基线不一致时保持待确认（fail-closed）。模块版本升级后定义相同可沿用基线，不同则待确认；撤销模块信任时清除该模块记录；重复 / 空操作名是非法候选（fail-closed）。
- **调用放行**：模块启用、服务启用、运行中、操作在当前发现中、当前定义摘要 == 已批准摘要；变更未批准 / 新增未批准 / 已删除 / 刷新验证失败一律拒绝，未受候选影响的操作继续可用。已建立会话里已有同名工具时批准后即可调用（不要求重建），其说明 / 参数保持创建时快照，新说明在新建 / 重建会话后生效。差异经统一裁决通道（`service_tools`，选项 id `accept` / `keep_old`）；无人回答 / 停止 / 无选项按保留旧清单收场且不落盘，只有明确选保留旧清单才记住该候选摘要。管理面入口（`control_resident` 的 `approve` / `keep_old`、CLI `resident view|approve|keep_old`、Web 模块页）均为 human-only。细则见 [residents/README.md](../../docs/residents/README.md)。
- 常驻服务默认与模块工具同档（`permissions.run` 缺省 = `fenced`）：服务进程经本机围栏起，固定授予为模块目录只读、自己的私有区可写、运行包/工具链只读，网络断；要宿主权限或联网必须显式写 `run: full`（见「五、权限」；样本见 `modules/mcp-toolbox/module.yaml`）。
- 安装第三方模块时按清单真实档位展示服务运行方式（围栏 / 宿主权限），不暗示 `fenced` 服务能被宿主代码绕开边界。
- 核心只校验语法，不解释适配器名与 `options`；注册表匹配在常驻服务能力。
- 模块停用（`module.yaml` 的 `enabled`）⇒ 它的服务一律有效地停用。

## 五、权限（`permissions`）
| 字段 | 类型 | 必填 | 默认 | 说明 |
| --- | --- | --- | --- | --- |
| `run` | 字符串 | 否 | `fenced` | `fenced` = 经围栏（会话内走会话围栏；常驻服务走模块作用域固定围栏）；`full` = 宿主权限，不经围栏、不写容器 SID |
| `fs.read` | 字符串数组 | 否 | `[]` | 额外要读的域：`module` / `agent` / `workspace` |
| `fs.write` | 字符串数组 | 否 | `[]` | 额外要写的域：`agent` / `module`；`workspace` 一律拒收 |
| `net` | 字符串 | 否 | `session` | `session` = 随会话；`off` = 断网（只能收窄） |
- 缺省什么都不用写：不写 `permissions` = 围栏档、网络随会话、只有基线可达范围。
- 声明只**如实说明**要求，既不替模块争取更多，也不收窄基线：写 `fs.read: [module]` 不会让它失去写自己私有区的能力。
- 基线可达范围：模块目录递归只读、自己的私有区（`data/modules/<id>/userdata`）可写、共享区不可达、PATH 上的解释器与运行包可用（见「结构」）。
- 常驻服务的可达范围同样是基线：它没有会话 / 工作区上下文，因此 `fs.read: workspace` 与 `fs.*: agent` 在 `fenced` 服务上没有对象——启动时如实拒收并指出路（显式 `run: full`）；`net` 在服务上恒为断网（`session` 等价于 `off`）。
- `run: full` 与 `fs` / `net` 互斥（同时写 = 拒收）：宿主权限之下没有路径域，也没有可收的网络边界。
- `run: full` 的落地：那个模块的工具调用直接以宿主权限起子进程——不 prepare 围栏、不写容器 SID。虚拟机档给不了宿主权限，调用如实拒收并指向本机执行环境，不静默降级成「围栏里跑」。
- 常驻服务同一份权限面：缺省 `fenced`（不写 `permissions` 也是围栏档）；`run: full` 只是显式例外（宿主权限，需用户信任时可见）。
- `fs.read: workspace` = 共享区只读：只在会话内模块工具的那一次调用里授一次；写共享区仍走 `work_commit` / `work_push`。
- `net: off` 只作用于声明它的那个模块的调用：会话放行网络时，它的那次调用照样断网。
- 校验在扫描期：词表外的值、重复项、互斥冲突、写 `workspace` 都拒收并说明原因；服务的 `fs.*: agent` / `fs.read: workspace` 在启动期按「无常驻服务上下文」拒绝（见上）。

## 六、配置（`config`）
模块可以声明一份**由用户经设置填写、由核心保存**的配置；Web / CLI 按声明渲染表单，值按字段分两条存储。

| 字段 | 类型 | 必填 | 默认 | 说明 |
| --- | --- | --- | --- | --- |
| `version` | 整数 | 否 | `1` | 声明版本；只认 1，对不上拒收（不做迁移） |
| `groups` | 数组 | 是 | - | 分组（保序）；每组要有 `label` 与非空 `fields` |
| `groups[].key` | 字符串 | 否 | 空 | 分组稳定标识；同一模块内唯一 |
| `groups[].label` | 字符串 | 是 | - | 给人看的分组标题 |
| `groups[].desc` | 字符串 | 否 | 空 | 分组说明 |
| `groups[].fields[]` | 数组 | 是 | - | 字段（保序），形状见下表 |

| 字段 | 类型 | 必填 | 默认 | 说明 |
| --- | --- | --- | --- | --- |
| `key` | 字符串 | 是 | - | 稳定字段名（`config.json` 的键）；小写字母开头，只含小写字母、数字与下划线；同一模块内唯一 |
| `label` | 字符串 | 是 | - | 给人看的短标签（不是 key） |
| `desc` | 字符串 | 否 | 空 | 字段说明 |
| `type` | 字符串 | 是 | - | `string` / `integer` / `number` / `boolean` / `enum` / `list` |
| `required` | 布尔 | 否 | `false` | 必填：保存不拦，模块调用时据此报缺 |
| `default` | 任意 | 否 | 无 | 缺省值，必须符合类型；秘密字段禁止 |
| `secret` | 布尔 | 否 | `false` | 秘密字段：值落 `.home` 的 `secrets.vault`，按 `env` 注入；不进 `config.json`、永不回显 |
| `env` | 字符串 | secret 时是 | - | 注入的环境变量名；同一模块内唯一 |
| `min` / `max` | 数字 | 否 | 无 | 数值上下界（integer / number） |
| `max_items` | 整数 | 否 | 无 | 数组上限（list / 多选 enum），>= 1 |
| `validate` | 字符串 | 否 | 无 | 值校验器；v1 只认 `url`（string） |
| `values` | 字符串数组 | enum 时是 | - | 枚举候选；非空、去重 |
| `multiple` | 布尔 | 否 | `false` | 枚举多选（enum 专用）；值存字符串数组 |
| `items` | 字符串 | list 时是 | - | 数组元素类型；v1 只认 `string` |
| `show_if` | 映射 | 否 | 无 | `{field, equals}`：引用的单选枚举 / 布尔 / 字符串字段等于该值时才显示；只影响呈现，值照样保存 |

- **存储分流**：非秘密字段写 `data/modules/<id>/userdata/config.json`（`{version, values}`，只存与缺省值不同的项，临时文件 + rename 原子写）；秘密字段写 `data/.home/` 的加密 `secrets.vault`（keychain 主 key / 恢复口令；Locked 时拒绝涉密操作），由核心按模块注入 `env`。
- 秘密字段只支持 `string` / `list`；不能有 `default` / `values` / `multiple`。多 key 用 `list`，注入时编码成 JSON 数组（一个 env 承载），脱敏按元素逐个掩。
- 值不进提示词、转录、日志、模块工作区与命令行；回执只给“已配置”，不回显。
- `config.json` 是**用户所有、核心写、模块只读**；模块自己的可变状态另放（如 `state.json`），不要回写 `config.json`。
- 模块工具进程的 `HOME` = 该模块私有区（`data/modules/<id>/userdata`），读进程 HOME 下的 `config.json`；每次调用现读，不缓存。shell 的 `HOME` 仍是 agent 私有沙箱。agent 的 shell / 文件命令对模块私有区只读（围栏只给只读）：**非秘密字段对 agent 可见**，秘密字段不要放进去。
- 保存只校验类型 / 枚举 / 范围 / URL；可选 string 的全空白、list / 多选 enum 的空数组 = 未设置：保存时清掉覆盖并回落缺省，`validate` 不再拒空。必填不拦保存（允许先存半张，调用时再报缺）。
- `show_if` 只认单层条件；不提供表达式、map / 判别联合与嵌套 object。
- 通道密钥永不接触模块：只存在于登记处与核心的出站调用里，模块只持 id 引用。

## 七、构建段（`build`）
| 字段 | 类型 | 必填 | 默认 | 说明 |
| --- | --- | --- | --- | --- |
| `command` | 字符串 | 是 | - | 构建命令；工作目录 = 模块根 |
| `needs` | 字符串数组 | 否 | `[]` | 构建期能力名 = 目标环境 PATH 上的可执行文件名 |
| `net` | 布尔 | 否 | `false` | 构建期要不要出站网络 |
- 有 `build` 时 `command` 必填（空 = 拒收）；`needs` 里的能力名格式同 `runtimes`，非法或重复 = 拒收。
- 构建命令写成模块内的脚本：unix 放 `tools/build`（要执行位），Windows 放 `tools/build.cmd`，两个文件并排，各自的壳自己找得到。
- 系统（不是 agent）在目标环境里跑 `command`：创建会话前对名单里入口不在场的模块自动补编，手动入口是 `solomni --build=<模块 id>`。手动构建是用户点名的显式动作，待信任的第三方模块也可以先构建（构建不把模块交给 agent）。
- 成败以产物为准：命令退出码只当快速失败信号；零退出但入口不在场同样算失败。
- `net` 缺省 false；要下载依赖的构建显式声明。
- 构建围栏、缓存、失败判定与跨平台写法的完整口径见 `docs/builds/README.md`。

## 示例
- 最小可用清单（只写 `brief` + `system`，不声明任何工具）：
```yaml
id: research
version: 0.1.0
brief: >-
  调研、对比与选型。只说明能干什么，不列具体能力。
system: >-
  扫描目录，把文本资料抽成语料清单：递归、跳过隐藏目录与读不了的文件，回执只给统计与产物路径。
  路径按【工作环境】给出的写法；产物写沙箱，共享区只读时按「暂存 → 提交到会话分支 → 发布到主线」发布。
```
- 带工具、参数、服务、配置与构建的清单：
```yaml
id: research
version: 0.1.0
enabled: true
brief: >-
  调研、对比与选型。只说明能干什么，不列具体能力。
system: >-
  扫描目录抽成语料清单；要看现场就先跑一次扫描，产物写沙箱。
  参数契约由下面各工具的 `params` 渲染，这里只说做法与边界，不点参数名。
runtimes: [python]
build:
  command: tools/build
  needs: [gcc]
  net: false
tools:
  scan:
    command: python tools/scan.py
    desc: 扫描目录
    parallel: true
    params:
      root:
        type: string
        required: true
        desc: 要扫描的根目录
      out:
        type: string
        required: true
        desc: 结果写到哪里
  build:
    command: build/indexer build
permissions:
  # 常驻服务缺省是 fenced（模块目录只读、私有区可写、断网）；要宿主权限或联网才显式写 run: full（与 fs/net 互斥）。
  run: full
services:
  fs:
    adapter: mcp
    command: npx -y @modelcontextprotocol/server-filesystem
    desc: 访问本地文件系统
    enabled: false
config:
  version: 1
  groups:
    - key: auth
      label: 认证
      fields:
        - key: github_token
          label: GitHub 令牌
          type: string
          secret: true
          env: GITHUB_TOKEN
    - key: scan
      label: 扫描
      fields:
        - key: follow_links
          label: 跟随符号链接
          type: boolean
          default: false
```

## 校验与拒收
- 文件夹内没有合法 `module.yaml`，或 yaml 解析失败 → 该文件夹不是模块，不进清单，菜单少一项，永不崩溃。
- `id` 与文件夹名不一致，或全局不唯一。
- `tools` 占用系统工具保留名，或某个工具没写 `command`。
- 相对路径入口在模块目录下不存在、或不能直接执行（unix 无可执行位）→ 建会话拒绝，并指到模块自己的 README。
- `tools.<名>.params` 的 `type` 不在六种之内。
- `runtimes` 里的能力名不合法（小写字母或数字开头，其余小写字母、数字、`-` `_` `.`，长度 1..=64）或重复。
- `services.<名>` 缺 `adapter` 或 `command`；`adapter` 不在注册表里时，使用前如实报错并列出可用名。
- `secrets.<名>` 缺 `env`，或字段名为空。
- `build.command` 为空，`build.needs` 里的能力名不合法或重复。
- 调用表外工具 → 拒绝并把可用清单发回。
- 参数与 `params` 不符 → 不启动进程，回执说清哪个参数不合，并附该工具的签名。
- 省略 `module` 且该 agent 不止一个模块 → 报错并列出可用的 `模块.工具`。
- 选定执行档位里缺能力 → 该模块的工具不执行并如实说明缺哪个能力（其它模块照常）。
- 核心只校验，不纠正：非法清单拒收并说明原因。
- 随包模块（安装包自带）直接可用；用户放进 `modules/` 的第三方模块默认不可用，只出现在待信任清单，不进入 agent 工具面、建会话与常驻服务。
- 信任绑定 `id` 与 `version`；模块版本变化后回到待信任，需要重新确认。
- 撤销信任会停用该模块的常驻服务，不删除 `modules/` 目录，也不清已构建产物；随包模块不得撤销信任。
- 手动构建 `solomni --build=<模块 id>` 是用户显式动作，可在信任之前执行；它不把模块交给 agent。
- 安装界面对第三方模块展示来源、版本、运行能力、工具、服务与构建能力，并按清单真实档位说明服务运行方式：缺省 `fenced`（围栏中运行：模块目录只读、私有区可写、默认断网）；显式 `permissions.run: full` 才标明宿主权限（`full-trust`，不经围栏）。

## 路由
- 构建的执行、缓存、失败归因与目标环境 → `docs/builds/README.md`
- 工具执行、路径模型、权限围栏与回报 / 验收 → `docs/agentloop/tools-and-roles.md`、`docs/permission/README.md`
- 运行包契约与执行档位 → `rules/specs/runtime.md`、`docs/vm/README.md`
- 供应商 / 模型 / agent / 设置登记处字段 → `rules/specs/registry.md`
- 模块测试交付、测试层级与缺口账 → `rules/testing/module-delivery.md`、`rules/testing.md`
- 模块公地清单与加载 → `docs/modules/README.md`
- 分层、依赖方向与业务边界 → `docs/architecture.md`
