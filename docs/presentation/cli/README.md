# cli（终端转录中心）

> 定位：argv → 入站面 → 渲染事件流。
> 效力：规范｜核对：2026-12-28｜依据：`src/presentation/cli.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../../rules/architecture/boundaries.md)，测试规范见 [TESTING.md](../../../rules/testing.md)。

## 管什么 / 不管什么

- 管：终端转录中心——argv → 入站面 → 渲染事件流；`split_names` 与空登记处的引导文案是它自己的传输侧的事。
- 管：一行输入的归属看前缀（`src/presentation/cli.rs`）——`/` 开头是命令（`/help` 看手册、`/exit` 退出、`/web` 转界面，参数补全只在这里生效；主提示里输入 `/` 时输入框下方实时列出匹配的命令与一句说明，↑↓ 选行、Tab 补全选中项、Esc 先收菜单、Enter 直接发送，菜单尺寸随匹配条数变化），`//` 转义成以字面斜杠开头的一句消息，空行不发任何东西，连按两次 Ctrl+C 离开提示符（会话不停），其余整行发给核心代理：顶层还没有会话时先开一条核心代理会话，把它当第一句。命令在命令行上的同一份入口见 `src/presentation/cli/shell.rs`。
- 管：Ctrl+C 按场景分流——`src/presentation/cli/term.rs` 的读行分「读到一行 / 输入到尽头 / 按了 Ctrl+C」三态，`src/presentation/signal.rs` 装进程级处理器：会话里连按两次才离开提示符（会话照跑）；一问一答（确认、裁决卡、附言）按一下 = 这一问不答了（裁决卡等同空行「先不答」，卡留着）；转录中心按一下退出产品；agent 干活时没人读键盘，第一次 Ctrl+C 由处理器接住、停掉这一轮（撤回答 + 作废等待中的裁决，不停会话），没人取走再按一次才放行默认终止。
- 管：启动目录定工作区根，建会话先复用——从哪个目录启动就把那个目录当工作区根候选（`src/presentation/cli.rs` 的 `startup_workspace` 经 `SessionOps::ambient_workspace` 走 `ambient` 阶梯：执行环境侧、可达、是目录、不与产品根互含，不探可写）；建会话时先按这个根查已有工作区（`SessionOps::workspace_at`），命中就复用并明示「复用工作区「名字」（工作台：策略）」；未命中先在交互终端里问一次是否信任并创建（默认 N，非交互不自动绑定、回退默认工作区），答 y 才以它为外部根新建。判定不过（启动目录就是产品根 / 不可达 / 不是目录）或 `--no-workspace` 关掉自动绑定时根为空，会话落产品内**默认工作区**（固定 id `default`，所有无根会话共享同一个，首建定策略、之后复用）并打印原因。
- 管：建会话的问卷先工作区后执行环境，一次提交（`src/presentation/cli/flows.rs` 的 `prepare_session`）——再按工作树开关（`--no-version-control` = 共享工作树，否则独立工作树；无沙箱自动为共享工作树）选执行环境（`sandbox_choice`）：候选由后端 `sandbox_choices(root, worktree)` 按机器就绪 × 外部根 × 围栏需求×能力匹配判逐档可用性，不合配的标不可用并给原因，预选第一个可用档，回车接受、Ctrl+C 取消。命令行 `--sandbox <id>`（或 `--no-sandbox` = `none` 并自动确认风险）跳过提问但仍校验需求匹配，不合如实拒；非交互没给旗标就拒绝并列出可选策略。整个问卷零副作用，取消就整份丢弃（已输入的文本留在历史里可找回），提交是一次 `create_session`（复用传工作区 id，新建传根，均带 `worktree`），失败由后端整体回滚。独立工作树要求带文件围栏的执行环境；共享工作树无沙箱与带围栏都能配，规则由 `fence_requirement`（`shared_writable` 派生）与执行环境能力位匹配、与 Web 创建向导同源。
- 管：终端呈现本身——TTY 与档位判定、raw mode 的开关与恢复、冰青字标启动页、**全屏转录区**与底部输入框（行编辑、历史、宽字符宽度）；交互提示随 raw mode 配对开关终端括号粘贴，粘贴内容整段入输入框，换行序列（`\r\n`、`\r`、`\n`）各折成一个空格、不在换行处提交（panic 恢复也关闭）。交互模式进入备用屏：转录区按滚动位置显示（PgUp/PgDn 按可视区翻页、Ctrl+Home / Ctrl+End 回顶 / 回底、鼠标滚轮；↑↓ 仍是输入历史；回看时新输出不抢位置，状态行显示「回看 N 行 · 有新输出」，Ctrl+End 回底后恢复跟随末尾），底部固定输入框与状态行；命令的人读输出同样走转录区（`write_out` / `outln!`），不直接写 stdout——否则会被下一帧擦掉（`/help` 之类必须看得见）；非 TTY 仍走原样的 stdout / stderr，脚本口径不变；尺寸变化按新行列重排（逻辑行保留、物理行重建），退出时恢复原屏。菜单、提示行与降级仍与内联版一致（放不下先砍菜单可见行数，输入行任何窗口高度下都留在屏上）。非 TTY（管道）保持逐行输入与原样输出，脚本口径不变。
- 管：五档降级——真彩 / 256 / 16 色档自动取色，`NO_COLOR` 或 `--plain` 无色，`TERM=dumb` 把画框与状态字形退回 ASCII（`+-|` 与 `v/x/*/>`），`--no-anim` 让生成态停在静态帧；启动页如实打印当前档位。
- 管：交互模式的转录渲染——角色行与正文缩进、工具行（标签 + 参数摘要 + 成败）、验收清单与交付结论、裁决卡边框、生成态 spinner 与耗时、上下文用量写回状态行；同一批 `SessionEvent` 在非 TTY 下仍走原样文本。
- 管：独立入口注册表（`src/presentation/cli/standalone.rs` + `solomni-cli` crate）——`module-run` / `version` / `help` 等不取产品根、不装配 core 的一级词登记在同一个 `StandaloneBook`；work 与 filetools 都不走 standalone 表：work 的 17 条 CLI 命令声明在 `src/units/business/versions/commands.yaml`，`main` 的 `work_cli_dispatch` 根前解析、TUI 走 handler；filetools 它的 9 条命令在 `src/units/business/filetools/commands.yaml`，`main` 用 `cli::filetools_cli_dispatch` 根前轻量适配、TUI 走 handler 注册表（见 [tools-and-roles.md](../../tools/tools-and-roles.md) 的「文件工具」）；`main.rs` 只在取根前按首词一次性分派，顶层帮助 / `is_known_top` / `help_for_words` 同读这张表，不再在 main/catalog 里散写入口名。沙箱里检测到 HOME 下 `.work` 里的 `endpoint.json` 时仍走产品受控端点（`src/entry/work_endpoint.rs`）；实现与命令清单见 `crates/work/README.md`。 `version` 也登记在这张表里（文本仍取 `catalog::version_text()`）；它已离开产品命令表，TUI 的本地 `/version` 留在 `shell::run_words`。 `help` 也登记在这张表里：`solomni help` 的静态目录与 topic 详情不取产品根；TUI 本地 `/help` 复用 `help_words`（带 topic 时仍可借 Faces 查模块/工具门），菜单与一级补全继续列 `/help`。
- 管：module 直跑器 `solomni module-run [--module <目录>] list` / `<工具> --help` / `<工具> [参数…]`（`src/presentation/cli/module_run.rs`）——只读 `module.yaml`（省略 `--module` 时从当前目录向上找），参数仍从 `params` 声明派生并校验，JSON 经 stdin 交给工具的 `command`，stdout/stderr/退出码原样透传；当前用户权限，无围栏、无秘密 vault、无产品根/设置/服务/LLM。它经 `standalone.rs` 登记进同一个 `StandaloneBook`。
- 管：虚拟机档会话的只读诊断入口——`diagnose <会话>` 造一次 `guest_diagnose` 动作（`caller = user`），把动作返回的结构化 JSON（guest 进程表 / CPU 汇总 / 内存 / 负载 / 挂载）原样打印；与 `work` / `resident` / 模块工具同类，不做业务判断。
- 管：工具面的解释入口——`session explain <会话> [--agent <名>] [--loop <段>] [--role <角色>]` 造一次 `explain_tools` 动作，把报告（开放配置、声明面与放行面、每个 id 的授权判定与理由、孤儿 id、文本点名了面外工具）打印成可读行文；`--json` 打原始报告。只读诊断，不改会话状态。
- 管：命令与模块工具同一条入口（`src/presentation/cli/shell.rs`）——命令行一次性调用与转录中心提示符都先把词表落到声明上（`Op` 的 `parse`），再按执行者交给业务面（转录相 core 的 handler 表在 `src/presentation/cli/handlers.rs` 固定登记：专门 handler 优先，其余 `tool: true` 命令接 runtime 动作分发；`shell.rs` 不再写按命令 id 的长 match）；声明里的 `runtime` 决定这次调用要不要常驻运行时（`none` 的一次性命令不占视图盘、不起存储自动任务、不拉常驻服务、不碰围栏授权；`services` 才进会话 / 服务 / 模块工具），`modules` 是模块清单（版本、启停、拒收原因），`<模块>` 是模块手册（版本、状态、`system` 原文、工具表），`<模块> <工具> --help` 是工具手册，`<模块> --version` 是模块版本（工具没有自己的版本）；`tool` / `tools` 进命令表后同样由 help、补全、菜单与未知命令建议覆盖；`workspace list|create|delete` 是工作区的显式管理入口（删除要就地确认，非交互加 `--force`），复用 `create_workspace` / `delete_workspace` 动作。
- 管：CLI 入口与独立入口——产品命令不再标 `entry`：按 `phase`（boot / core）与 `runtime` 分类即可；不取产品根、不装配 core 的一级词登记在 `solomni-cli` crate 的 `StandaloneBook`（本体适配在 `src/presentation/cli/standalone.rs`）。`module-run` / `version` / `help` 等由这张表认领；`work` 不走这张表，它的命令声明与根前适配归 `work_cli_*` / `work_cli_dispatch`（不读取产品根、设置、工具链、台账或服务）；顶层帮助、`is_known_top` 与 `help_for_words` 同读这张表，入口名不散写在 main/catalog 里。沙箱里检测到 HOME 下 `.work` 里的 `endpoint.json` 时改走产品受控端点（由 `src/entry/work_endpoint.rs` 提供）；端点不解析产品根，命令按会话共享区权限在宿主执行。实现与命令清单见 `crates/work/README.md`。
- 管：启动相命令的最后一公里——`--doctor` / `--provision` / `--gc` / `--storage` / `--build` / `--setup` 的操作数与回执排版（`src/presentation/cli/boot.rs`）；执行与确认门槛在 `system` 单元（见 [docs/system](../../system/README.md)）。`--setup` 写用户 shell rc 前的一问由本层组装：`SOLOMNI_SETUP_YES=1/0` 显式定档，否则交给入口的 `Ask`（转录中心有人可问，命令行直跑按没确认走回执指引）；Windows 的注册表写法不消费它。写入成果（`bin` shim、用户 PATH / shell rc、围栏机器级预授）要新开终端才生效。
- 管：启动相命令的**第二个入口**——同一条命令在终端转录中心的提示符里也能跑（`--doctor`、`--gc<空格>--category=logs`），跑完回提示符、不退出进程；缺 `--yes` 时就地一问（先给预览再问），有会话在跑时写操作只给预览、不执行；`--json` 与 `--root` 在这里没有意义（前者提示后忽略，后者报错、退出码 2）——歧义判据见 `src/presentation/cli.rs` 的 `run_boot`。
- 管：机器回执——`--json` 让命令只输出一段 JSON（语义仍是执行回执）；`--schema` 则只输出该命令的结构化契约（同一份命令表派生的 `id` / usage / summary / 参数表含类型·必填·缺省·枚举·位置 / JSON Schema / 退出码），**不执行**；返回的 JSON 也带 `help` 字段（该命令的文本帮助），所以 `--help --schema` 同给时也只输出这一份 JSON、不混流。`--schema` 的叶子与 `--help` 同出这一份 `Op`。启动相命令的字段逐命令写在 `各单元的 commands.yaml` 的 `json`（`solomni <命令> --help` 里给出同一份说明），失败时 stderr 是一行 `{"error","code","domain"}`、退出码不变；转录相命令（`modules`、模块手册与工具、`work` …）按声明输出结构化 JSON。**启动期的事实行（工具链 / 围栏 / 进程 / 便携 / 沙箱授权）交互时进转录区、非交互走 stderr**，stdout 只留命令结果，所以 `solomni --json …` 可以整段进管道与 `JSON.parse`。这些启动期事实行只在交互转录中心、Web 与不带命令的启动时打印；命令行点名一次性命令（`tools` / `modules` / `work` …）时静默，避免污染列表命令与脚本回执（`src/presentation/cli.rs` 的 `Boot` 与 `src/main.rs`）。**诊断日志另按级别分流**：文件全收，终端默认只放 `warn` / `error`，`--verbose` 降到 `debug`。
- 不管：不做业务判断、不持状态、不落盘；**永不接触端口对象，也拿不到 `Core` 本身**（`src/presentation/cli.rs`）；启动相命令的语义也不在这里——`boot.rs` 只把参数翻成单元调用。

## 入站契约与状态归属

- 入站面：只依赖**入站面**（各单元的 `::api`）；`Faces`（`src/presentation/faces.rs`）是它与核心之间的唯一通道。
- 入口：`src/main.rs` 调 `presentation::cli::run(faces, presentation::web::DEFAULT_PORT, plain, anim, startup, no_version_control, sandbox, system)`（`startup` 是组合根算好一次的启动目录工作区：`Startup { workspace, skip }`；`sandbox` 是这次启动的执行环境策略 id）；`web [端口]` 子命令把控制权交给 Web 渠道（同一份 `Faces`）。`system` 由组合根注入，与启动相共用同一份 provision / storage 端口——两套实例会互相看不见对方的清理作业。
- 旗语：`--root <dir>`、`--web`、`--port <n>`、`--plain`、`--no-anim`、`--verbose`、`--no-workspace`、`--no-version-control`、`--sandbox <id>`、`--no-sandbox`、`--json`、`--schema`、`-h/--help`、`-v/--version` 由 `argv.rs` 统一解析（`--x v` 与 `--x=v` 等价；未知旗语给编辑距离建议）；全局旗语与启动命令的先后无关（`--doctor --root <dir>` 与 `--root <dir> --doctor` 等价），命令自己的参数按原顺序留在操作数里交给声明解析器；命令手册、写法、Tab 补全、未知命令建议与参数校验都由 `各单元的 commands.yaml` 这一张表派生——表经 tools 能力的 `CommandBook` 编译进二进制（`include_str!`，无产品根也能 `--help`），`crates/cli/src/op.rs` 做解析与派生，`catalog.rs` 只做排版；补全与建议覆盖两相（启动相给 `--名字` 写法，与提示符里的写法一致）。新增或改命令 = 改这张表（名字、别名、分组、`phase`、执行者、`runtime`、一句话说明、确认门槛、参数声明）；分派按执行者：`system` 在 `src/presentation/cli/boot.rs`（启动相，装配核心之前），`core` / `ui` 在 `src/presentation/cli/shell.rs`（装配之后，命令行与提示符共用）；声明自洽由 `src/entry/assembly_boot.rs` 的 `command_ops()` 在装配期硬失败；`tool` / `tools` 同在这张表里，`help <topic>` 装配后统一路由到命令 / 模块 / 模块工具 / 工具门，内部协议旗语在表的 `internal` 段、只在 `--help --all` 披露，分派词与 argv 旗语由反向门禁对账（`src/tests/commands.rs`）。
- 终端日志：组合根的 `TerminalLog` 把过阈值的 `Log` 事件格式化为 `[级别] 来源: 文案`，交给 `write_diagnostic_line`；交互进转录区、非交互写 stderr。是否上终端由组合根套的 `ThresholdLog` 决定：默认只放 `warn` / `error`，`--verbose` 降到 `debug`；文件日志始终全量（见 [kernel 的运行日志](../../kernel/README.md)）。
- 状态归属：不持状态、不落盘；会话与业务状态都在核心，本层只读 `Faces` 回报。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`runtime`、`session_ops`、`turn`、`modules`（经 `Faces` 字段）、`registry`、`system`（启动相命令）
- 谁在用我：（无）

## 改动本单元时必须同步

- 入站契约（`Faces` 各面的方法与事件）一改 → 本处渲染与 `src/tests/cli.rs`。
- 测试缺口：本单元是适配器、不是业务单元，没有独立的缺口账；缺口记在 `tests/gaps.yaml`；格式见 [rules/testing/gaps-acceptance.md](../../../rules/testing/gaps-acceptance.md) 的「缺口账」。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
