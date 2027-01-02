<!-- docs-template: spec -->
# 状态、落盘与运行时契约
> 定位：状态归谁、什么落盘、日志与提示词册的契约；改布局与改状态前先读本文。
> 效力：规范｜核对：2026-12-28｜依据：`src/units/business/session_model/domain/history.rs`、`crates/kernel/src/kernel/detail/file_log.rs`

## 适用与判据
- 动状态归属、落盘布局、日志埋点或提示词册前读本文；违反由 T0 结构审查（状态归属）与文档审查判定。

## 一、每个状态只有一个家
- 会话身份与历史视图归 `session_model`、转录落盘归 `conversation` 的 `session`、回合运行态归 `turn_state`、一席的会话本体归 `agentloop`、构建状态归 `builds`、空间台账归 `storage`；别的单元读写只能经该单元的 `api`，不直接读对方文件（R1 / R4，判据在 `tests/gates/structure/dependency.js`）。
- **跨层共享的形状有唯一家**（R6）：`kernel` 只托管端口载荷（`ToolOutcome` / `Ask`；`SessionId` 在 `session_model`），不含端口的产品词汇归 `pure` 单元（`exec_model` 的 `Side` / `TargetSpec` / `JobState`）；`kernel` 不解释业务语义、不构造业务决策与面向用户的文案；业务自己的入参 / 出参留在本单元 `api`。
- **持状态的单元只能写自己的状态**；别人的状态只经 `api` 拿（`src/units/business/runtime/service/core.rs` 只持有 `turn_state` / `session_model` / `session_ops` / `lifecycle` 等单元的入站对象并薄转发，不代写它们的状态）。
- 状态归谁的三条判据（有不变式的参与方 / 依赖图上最高的使用方 / owner 的派生值）见 [boundaries.md](../../rules/architecture/boundaries.md)。

## 二、落盘契约
- **转录即状态**：会话内容是只追加的流水；内存与落盘不一致时**以流水为准**。
- **能重建的不落盘**：视图、索引、账本缓存与执行计划是派生物，重启后由真相重建；写盘只写派生不出来的事实。
- **领域读模型也是派生事实**：workspace / registry / modules / 会话历史 / 常驻服务信任与 MCP 连接登记的版本化不可变快照只在内存，磁盘仍是唯一真相，不新增落盘格式；读侧共享同一快照版本，写成功后更新 / 失效并提升版本、失败不动；外部修改经 watcher 窄过滤加周期兜底最终收敛，非法内容稳定窗口后保留 last-good 并暴露领域错误态，写入口带调用方读取时的 `expected_version` 拒绝旧视图覆盖。常驻服务 / 连接外部定义变化只推进定义视图、不自动启停运行实例，运行中旧实例调用被拒并要求显式重启/重连。密钥 vault 不热重载、不自动解密、不更换 DEK：读路径按磁盘内容摘要检测外部修改并立即清掉内存密钥缓存进入失效态（`stale` / 显式重载失败后 `locked`），任何涉密写前核对磁盘摘要，不一致拒绝且绝不用旧信封覆盖外部文件，只有显式 `reload` / 解锁恢复，错误不含密钥值。`/api/state` 与 `/api/domain-state` 每个领域每次请求只取一次同快照不可变视图（`ResidentsStateView` / `VaultStateView`），版本 / 错误 / 数据同源；vault 每请求只做一次外部摘要校验。常驻服务 / MCP 连接视图依赖运行态、模块与 vault，其定义版本（同时用作写 expected_version）不能代表完整视图，因此 `/api/domain-state` 每次下发 `services` / `mcp_connections`，不按 `residents_version` 省略。
- **落盘路径相对根派生**：一律用 `PathBuf` 组件拼接、不写机器绝对路径（R9）；布局名字集中在 `src/units/pure/layout/domain.rs`，不散写字符串。
- **两个根**：安装根 = 随包分发的只读内容（`modules/` 源码、`bin/`、`prompts/`、`agents/`、`locales/`、`guest.yaml`）；数据根 `data/` = 产品全部可变状态（`data/.home` 登记处、`data/state` 台账、`data/logs`、`data/session`、`data/workspaces`、`data/.vm`、`data/modules`、`data/runtimes`）。`data/.home` 这块盘**只有一个主人**：`home` 单元的 `Home` 入站面（清单 / 读 / 原子写 / 私密权限）；内容形态与解码仍在各业务单元。[home/README.md](../home/README.md) `data/session` 同样只有一个主人：`sessions` 单元（会话根 + 存在性），内部布局仍在 `conversation`；共享区、版本库与会话树是**另一块盘** `data/workspaces`，主人是 `workspace` 单元（工作区记录 + 建 / 加入 / 清点 / 删 + 树布局）。[sessions/README.md](../sessions/README.md) [workspace/README.md](../workspace/README.md) `data/.vm` 的**落点拼法**归 `vmstore` 单元（卷 / 锁 / 下载缓存 / 可写层 / 构建状态 / 虚拟根 / 引擎 / 台账 / 回收状态），读写与判据仍在各用盘单元的 detail。[vmstore/README.md](../vmstore/README.md)`data/modules` 与 `data/runtimes` 归 `content` 单元：模块私有区（`data/modules/<id>/userdata`）的确保存在与运行包根 / 槽位（`data/runtimes/<id>/<version>` 的 `package.yaml` + `install.json`，安装隐藏工作区 `.staging` / `.trash` / `.install.lock`）的落点都在它这里；包库扫描归 `catalog::packages`（两层布局，旧平铺拒收），源码树 `modules/<id>` 里不再长数据。[content/README.md](../content/README.md) 安装根里的随包只读内容（`prompts/`、`agents/`、`locales/`）归 `assets` 单元：落点、固定文档清单与读法都在它这里，业务单元不再自己拼目录。[assets/README.md](../assets/README.md) `data/.home/services-trust.yaml` 是常驻服务操作定义与核心级 MCP 连接工具定义的信任记录（`Doc::ServicesTrust`，由 `home` 托管文件、`residents` 负责域模型与 YAML 编解码；存储端口只由 residents 的 service 持有，组合根注入），键 = 模块服务（模块 id → 服务名）与核心级 MCP 连接（连接 id），存完整已批准定义 + 摘要与已拒绝候选摘要；撤销模块信任时清除该模块记录，文档损坏时装配失败并如实报错（fail-closed）。`data/.home/mcp-connections.yaml` 是核心级 MCP 连接登记（`Doc::McpConnections`；`residents` 的 `YamlConnections` 读写），只含传输 / 端点 / 命令 / 认证方式，**密钥只在加密 vault**（`SecretOwner::Connection`），出现 `api_key` 或损坏时装配失败。`data/` 整块由 `.gitignore` 忽略，只留 `data/.gitkeep` 保住投放口；介质名不散写、一块盘一个主、根目录不留旧位置，分别由 `tests/gates/structure/resource-names.js` / `disk-owners.js` / `root-entries.js` 判。
- 含机器路径的内容不进仓库（R9）；对外书写用 `/`，见 [rust-dev.md](../../rules/architecture/rust-dev.md) 的跨平台机制。
- **改布局同次改三处**：`docs/<单元>/unit-map.md`、本文对应节与 [../../AGENTS.md](../../AGENTS.md) 的「文档路由」（R8）。
- **权限与围栏**：策略在 `src/units/business/sandbox/domain/fence.rs`，机制与落点在 `crates/kernel/src/kernel/detail/confine/`；规则见 [../permission/README.md](../permission/README.md)，平台差异见 [../kernel/README.md](../kernel/README.md) 的「围栏落点：必要与可选」。

## 三、运行日志（`Log` 端口）
 - 业务只调用 `Log`（`debug` / `info` / `warn` / `error`），机制与落盘在 `crates/kernel/src/kernel/detail/file_log.rs`；组合根注入唯一实例：文件 sink 收全部级别，终端 sink 经 `ThresholdLog` 默认只收 `warn` / `error`（`--verbose` 降到 `debug`）。
- **关键节点必须埋点**：通道降级、HTTP 失败、会话动作失败、装配失败、工具执行异常——出问题时**看日志定因**，不靠推理猜（`crates/kernel/src/kernel/detail/file_log.rs`）。
- 按运行分文件、目录与不入库规则见 [../kernel/README.md](../kernel/README.md) 的「运行日志」。

## 四、提示词册（`prompts/`）
- **所有发给 LLM 的指令、身份、协议、环境提示词一律写入 `prompts/`**，禁止硬编码进代码；改文案只改册子。占位符 `{{key}}` 在调用现场替换，缺文件 / 缺键 / 缺变量**报错暴露**，禁止静默兜底（`src/units/business/prompt/domain/prompt.rs`）。
- **册子只由 `prompt` 单元持有一次**（`Arc` 共享）；别的单元**按名字取段**（`Prompt::text` / `render` + `Segment`），不点字段路径；"哪个回合发哪几段"的组装留在各业务。
- **不进册子的两类**：行身份是结构化字段（认 `LineView` 的 `speaker` / `verb` / `kind`，不认文案）；只给用户看的呈现层文案（各类 `Notice`、工具轨迹行的成败字样、面向界面 / CLI 的 `Err`）。
- 运行时回执**按产生它的模块归属**：判断标准是"谁做决定谁拥有文案"，不是"进上下文就进册子"。
- 键清单与册子规则：[../prompt/prompts.md](../prompt/prompts.md)。

## 检查
- 状态归属与跨单元只走 api → `tests/gates/structure/dependency.js`。
- 布局名字不散写 → `tests/gates/structure/resource-names.js`；一块盘的调用点只许主人单元与组合根 → `tests/gates/structure/disk-owners.js`；布局常量在 `src/units/pure/layout/domain.rs`。
- 文档与布局同步 → `node run-tests.js --audit=docs`、`node tests/docs-sync.mjs`。

## 路由
- 会话目录布局、转录与行结构、fork 与压缩：[../session/session-model.md](../session/session-model.md)
- 共享区与版本化工作区：[../workspace/README.md](../workspace/README.md)
- 落盘机制、进程台账与回收、围栏落点、运行日志细则：[../kernel/README.md](../kernel/README.md)
- 登记处四份 yaml：[../../rules/specs/registry.md](../../rules/specs/registry.md)
- 核心级 MCP 连接登记与生命周期：[../residents/README.md](../residents/README.md)
- 提示词键表：[../prompt/prompts.md](../prompt/prompts.md)
