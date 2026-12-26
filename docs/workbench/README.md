# workbench（工作台契约）

> 定位：一个会话「在哪儿干活」的契约——工作面形状与寻址、过滤名单、行级差异与工作台策略契约都在本单元；实现在 `workspace` / `versions`。
> 效力：规范｜核对：2026-12-26｜依据：`src/units/business/workbench/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../architecture/direction.md)，业务边界判据见 [boundaries.md](../architecture/boundaries.md)，测试规范见 [TESTING.md](../../TESTING.md)。

## 管什么 / 不管什么

- 管：**地址与区域**——`Area`（共享 / 私有 / 模块）：一席看到的路径先归到区；切分结构而不认识具体布局策略。
- 管：**工作面** `Bench`（一席的寻址根、权限面、共享区归属 `SharedScope`、路径翻译器与过滤规则路径）与 **一次工作的全部工作面** `Benches`（共享区根 / 会话根 / 每席一份 / 路径翻译器）；布局由 `workspace` 铺，本单元只说形状与语义。
- 管：**过滤名单**——`.workignore` 的文件名与播种内容、与 git 同引擎的匹配器 `Rules`、按相对路径判定忽略与规则校验（`src/units/business/workbench/domain/filter.rs`）。
- 管：**行级差异**——`DiffSign` / `DiffLine` / `Hunk`、`diff_text` 与 `render_hunks`（`versions` 的工作区差异与 `context` 的约定文档摘要共用这一份算法）。
- 管：**会话工作台策略的内部契约**——`BenchPolicy` / `BenchPolicies` / `Policies` 按会话的 `worktree` 开关取一套策略（`VERSIONED_POLICY` / `PLAIN_POLICY`），`BenchPlan`（执行者、回合钩子 `BenchDriver`）、`PlanRequest`、`BatchDone`、共享区版本化写动作的整组名单 `SHARED_TOOLS`、只读版本组 `VERSION_READ_TOOLS` 与能力位 `VERSIONS_CAP`；工具面取它 `tools()` 给出的工作台工具组（再由 `face_ids` 与模式工具、模块工具求并）。
- 不管：**怎么铺**（`workspace` 的布局策略）、**怎么版本化**（`versions` 的策略与 `solomni-work`）、**怎么起进程**（`sandbox` 的策略与其实现 `vm`）。
- 不管：**谁被授权**（`session_model` 的规则链与授权端口 `Policy`）、**哪个策略接进来**（组合根拼 `Policies`）、**工具执行**（在 `tools` / `agentloop`）。
- **不含文件写入规则**：文件写入走 `solomni filetools` 的整文件版本 CAS；工作台只留工作面、过滤、行级差异与策略契约（[session-model.md](../session/session-model.md) 四）。

## 入站契约与状态归属

- 入站面：`api`——`Area` / `Bench` / `ModuleAccess` / `Benches` / `WorkRoots` / `WorkFiles` / `AreaUsage` / `WorkUsage` / `safe_file_name` / `WORKIGNORE` / `WORKIGNORE_SEED` / `Rules` / `check_rule` / `MAX_RULE_*` / 行级差异（`DiffSign` / `DiffLine` / `Hunk` / `diff_text` / `render_hunks`） / `BenchPolicy` / `FenceRequirement` / `SharedAccess` / `BenchPolicies` / `Policies` / `BenchPlan` / `BenchDriver` / `PlanRequest` / `BatchDone` / `SHARED_TOOLS` / `VERSION_READ_TOOLS` / `VERSIONS_CAP` / `VERSIONED_POLICY` / `PLAIN_POLICY` / `policy_for_worktree` / `supports_versions`。
- 本单元**无状态、无 IO**：只有形状与 trait；策略与实现都在别的单元（`src/units/business/versions/service/policies.rs`、`workspace`、`src/units/business/tools/domain/fence.rs`）。
- **寻址判定仍在，文件工具不再经它**：`Bench::resolve` / `can_read` / `can_write` 仍是工作台契约与测试对象；模型侧的文件读写改由 shell 里的 `solomni filetools` 完成，可达边界由 shell 的围栏（本机档）或 guest 边界（虚拟机档）承担（`src/units/business/tools/domain/fence.rs`）。
- 为什么单独成一个单元：`tools` 派生围栏与环境要认工作面，`agentloop` 要持 `Bench` 与策略，`context` 与 `versions` 共用行级差异，`versions` 与 `workspace` 要实现策略与布局；放在 `mechanism` 的独立契约单元后，各方都只指向它。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：（无——只依赖 `kernel` 与 `pure`）。
- 谁在用我：`tools`（围栏与环境派生取一席的根与共享区归属）、`agentloop`（装配期持 `Bench`、按策略 `plan` 拿执行者与回合钩子、回执挂到批末采纳）、`context`（行级差异算约定文档摘要）、`versions`（版本差异复用行级算法、过滤规则与两种工作树策略）、`workspace`（组装 `Benches`）、`session_ops` / `turn` / `turn_state` / `runtime`（流程里带 `Benches`、按会话工作树取能力位）。

## 改动本单元时必须同步

- `docs/session/session-model.md` → 工具面、工作台策略与文件工具的版本契约口径。
- `docs/context/README.md` → 约定文档摘要只复用行级差异。
- `docs/versions/README.md` → `BenchDriver` 只有 `after_batch`（共享工作树自动提交 main）；独立工作树没有回合钩子。
- `docs/workspace/README.md` → 工作区不保存策略；工作树开关属于会话。
- `docs/tools/tools-and-roles.md` → 工具处理器由策略挂载，工具面由策略 `tools()` 与模式 / 模块工具组共同决定、不硬编码 `work_*`。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
