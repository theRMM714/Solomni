# 单元地图 · presentation/cli

> 定位：presentation/cli（终端呈现）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/presentation/cli.rs`

> 本文是 **presentation/cli** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/presentation/cli.rs` | 终端转录中心入口：启动页 → 提示符（前缀定归属：`/` 开头交 `shell`，其余开或接核心代理会话）→ 会话流；启动目录收成外部工作区（`startup_workspace` → `SessionOps::ambient_workspace`，`--no-workspace` 关闭）；启动相命令在提示符里也走这里（`run_boot`：拒 `--root`、忽略 `--json`、就地确认、有会话在跑时只预览）；`write_diagnostic_line`（组合根的日志终端 sink 交来的文本：交互写转录区、非交互写 stderr）；`filetools_cli_dispatch`（`solomni filetools …` 的根前轻量 CLI：按 filetools 单元 commands 声明解析并调其 api，不取根、不装配 core）；`work_cli_dispatch`（`solomni work …`：按 versions 的 `work_cli_*` commands 声明解析并调 work CLI 执行桥，不取根、不装配 core）；不做业务判断、不持状态 |
| `src/presentation/cli/commands.rs` | 终端共享薄助手：`text(args, …)` 取参、`receipt_lang` / `act_and_print` 的终端侧语言与输出适配（业务命令 handler 已迁到 runtime 的 `cli_commands.rs`） |
| `src/presentation/cli/handlers.rs` | 呈现层的 handler 宿主适配：`CliContext` 实现 runtime 的 `CliActionHost` / `CliCommandHost`（命令面、语言、输出、只读入站面与 view 行）；承接 `proxy` 终端会话流的 UI handler；组合根的注册表（`src/entry/cli_handlers.rs`）构造它后由 `shell.rs` 按 `Op.id` 查表；filetools 的 handler 也在这里（`filetools_handler`）；work CLI 的 handler 是 `work_cli_handler` |
| `src/presentation/cli/shell.rs` | 词表先落到声明上（`--json` / `--help` / `--version` / `--schema` 摘取、模块三级手册与 `help <topic>` 路由；shell-only 命令卡使用同一目录派生的人读 CLI 前缀）；`Executor::Core` / `Executor::Ui` 的参数校验后都查组合根传入的固定 handler 注册表（Ui 的 `modules` / `rescan` / `web` / `exit` 也由注册表分派，`dispatch_ui` 的 id match 已删）；`tool` / `tools` / `tool_show` 仍走前置工具门；命令行一次性调用与转录中心提示符共用 |
| `src/presentation/cli/standalone.rs` | 独立入口注册表的本体适配：把 `module-run` / `version` / `help` 等不取产品根、不装配 core 的一级词登记进 `solomni-cli` 的 `StandaloneBook`（一级词 / 一句话 / 自己的帮助 / 自己的分派）；`main.rs` 的取根前分派、`catalog.rs` 的顶层帮助、`is_known_top` 与 `help_for_words` 同读 `book()`；入口名不再散写在 main/catalog 里 |
| `src/presentation/cli/module_run.rs` | 模块直跑器 `solomni module-run [--module <目录>] list` / `<工具> --help` / `<工具> [参数…]`：只读 `module.yaml`（省略 `--module` 时向上找）、复用 `shell::tool_op` / `tool_args` 从声明派生用法与校验；JSON 经 stdin 送工具的 `command`，只经 `kernel::api::process::run_shell_to_end` 在当前用户权限下跑，不做围栏/秘密 vault/设置/服务；stdout/stderr 与退出码原样透传 |
| `src/presentation/cli/tooling.rs` | 统一工具门 `solomni tool run <id>` / `tool list` / `tool show`：只认模块工具与人可直调的动作（不再执行内置 / 文件工具）；模块动作与人类动作转发、canonical id 与 schema；用法串从 `tool` / `tools` 两条命令的声明派生 |
| `src/presentation/cli/view.rs` | 渲染原语：启动页事实行、状态行、花名册、菜单（取自命令目录）；交互模式富渲染（角色行、工具行、验收/交付、上下文用量）；工具面解释的可读行文（`explain_lines`）；非 TTY 保持原样文本 |
| `src/presentation/cli/catalog.rs` | 命令手册的排版：把 `各单元的 commands.yaml`（经 `OpBook` 的 `Op`）投影成手册、实时菜单（`/` 前缀）、Tab 补全与未知命令建议（两相都算，启动相给 `--名字`，写法由参数声明派生）；不持有一份自己的命令清单，`--schema` 的结构化契约也从同一份 `Op` 派生；`--help --all` 的内部协议段取自命令表的 `internal` 段，手册里给出模块 / 工具门导引 |
| `src/presentation/cli/boot.rs` | 启动相命令的执行：把操作数与命令名翻成系统维护用例的一次调用，排版回执与退出码，写操作就地确认（`Ask`：命令行用 `NeverAsk`、转录中心用终端问答）；便携维护 `setup` 的模式名在这里翻成 `SetupMode`；不解析命令表、不做业务判断 |
| `src/presentation/cli/argv.rs` | 全局旗语的唯一解析器（含 `--json` / `--schema` / `--no-anim` / `--verbose` / `--no-workspace` / `--no-version-control` / `--sandbox` / `--no-sandbox`）：`--x v` 与 `--x=v` 等价、内部协议旗语原样透传、未知旗语给编辑距离建议 |
| `src/presentation/cli/gate.rs` | 交互回合：跟读事件流、裁决卡问答、等安静与动作回显；建会话动作的入参收成 `SessionAsk`（名字 / 已存或内置 agent / 内联临时 agent / 任务 / 执行环境策略 / 复用的工作区 id / 新建的外部根 / 是否独立工作树），绑定与校验都在后端 |
| `src/presentation/cli/flows.rs` | 会话流：单 agent / 代理 / 供应商 / 模型 / 核心设置；建会话前 `prepare_session` 先按启动根查复用（`workspace_at`），再按工作树开关与围栏需求匹配选执行环境（预选第一个可用档），问卷零副作用、取消整份丢弃，提交一次 `create_session`；并提示复用 / 新建 / 落默认工作区 |
| `src/presentation/cli/term.rs` | 终端呈现：TTY 与档位判定、raw mode 与括号粘贴的配对开关、启动页、全屏转录区与底部输入框、滚动状态与 resize、跨线程可读的 `screen_active`（后台日志选转录区还是 stderr）、事件到按键的翻译（含鼠标滚轮与 Ctrl+Home/End）、非交互回退；帧渲染拆到 `src/presentation/cli/term/frame.rs` |
| `src/presentation/cli/term/frame.rs` | 全屏输入框的帧渲染：输入框 / 菜单开窗 / 提示行 / 状态行（回看时显示滚动位置与「有新输出」）与测试用的字节级渲染 |
| `src/presentation/cli/term/tests.rs` | 终端呈现的用例：帧的换行落点、帧高与窗口、菜单开窗、resize 记账、按键翻译与降级（`#[cfg(test)] mod tests;` 指向） |
| `src/presentation/cli/theme.rs` | 档位判定（真彩 / 256 / 16 / 无色）与冰青语义 token 上色 |
| `src/presentation/cli/width.rs` | 显示宽度：东亚宽字符 2 格、按列截断不劈开宽字符 |
| `src/presentation/cli/tests.rs` | 终端转录中心的用例：命令手册、转录提示符、模块清单与启动相命令的逐段断言（`#[cfg(test)] mod tests;` 指向） |
| `src/presentation/cli/view/tests.rs` | 终端渲染的用例与替身：startup/roster/menu/富与纯转录/工具行的逐行断言（`#[cfg(test)] mod tests;` 指向） |
