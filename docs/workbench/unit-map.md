# 单元地图 · workbench

> 定位：workbench（工作台契约）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-26｜依据：`src/units/business/workbench/api.rs`

> 本文是 **workbench** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../architecture/direction.md)，业务边界判据见 [boundaries.md](../architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/workbench.rs` | 单元根：只写目的 / 管 / 不管 / 联动与 `api` / `domain` 的 mod 声明 |
| `src/units/business/workbench/api.rs` | 入站面：工作面形状（`Area` / `Bench` / `ModuleAccess` / `Benches`）、寻址根与用量（`WorkRoots` / `WorkFiles` / `AreaUsage` / `WorkUsage` / `safe_file_name`）、过滤名单（`filter` 一族）、行级差异（`DiffSign` / `DiffLine` / `Hunk` / `diff_text` / `render_hunks`）、工作台策略装配（`BenchPolicy` / `FenceRequirement` / `SharedAccess` / `BenchPolicies` / `Policies` / `BenchPlan` / `BenchDriver` / `PlanRequest` / `BatchDone` / `SHARED_TOOLS` / `VERSION_READ_TOOLS` / `VERSIONS_CAP` / `VERSIONED_POLICY` / `PLAIN_POLICY` / `policy_for_worktree` / `supports_versions`） |
| `src/units/business/workbench/domain.rs` | 纯定义的入口：声明 `area` / `bench` / `benches` / `filter` / `line_diff` / `policy` / `roots` 七个概念子模块 |
| `src/units/business/workbench/domain/line_diff.rs` | 行级差异的共享纯算法与形状：`DiffSign` / `DiffLine` / `Hunk`、`diff_text` 与统一差异渲染 `render_hunks`（版本差异与约定文档摘要共用） |
| `src/units/business/workbench/domain/area.rs` | `Area`：一席看到的路径先归到哪一区（共享 / 私有 / 模块）；形状进契约单元，具体布局由 `workspace` 铺 |
| `src/units/business/workbench/domain/bench.rs` | 一席工作面 `Bench`：三个根（共享 / 私有 / 模块）、权限面、共享区归属 `SharedScope`、路径翻译器与过滤规则路径；纯寻址与可读写判定（`resolve` / `can_read` / `can_write` / 拒写文案）、相对路径与根清单；不认识版本库 |
| `src/units/business/workbench/domain/benches.rs` | 一次工作的全部工作面 `Benches`（共享区根 / 会话根 / 每席一份 `Bench` / 路径翻译器），按 agent 取 |
| `src/units/business/workbench/domain/filter.rs` | 工作区过滤的唯一名单与匹配规则：`.workignore` 的文件名与播种内容、把规则文本编译成与 git 同引擎的匹配器（`Rules`）、按相对路径判定忽略（命中的目录连带整棵子树）与规则校验；内容面（导入 / 未跟踪清单 / 提交与同步展开 / 工作区树遍历）经它取规则；`solomni filetools grep` 不读 `.workignore`（只遵守 `.gitignore` / `.ignore`） |
| `src/units/business/workbench/domain/roots.rs` | 寻址根与用量（`WorkRoots` / `WorkFiles` / `AreaUsage` / `WorkUsage`）与文件名净化 `safe_file_name` |
| `src/units/business/workbench/domain/policy.rs` | 工作台策略契约：`BenchPolicy`（id / 能力位 / 围栏需求 `fence_requirement()` → `FenceRequirement{required, shared}`（`SharedAccess`，由 `shared_writable` 派生） / `plan` / `tools` / `import_root`）、`BenchPlan`（执行者、回合钩子 `BenchDriver`）、`PlanRequest`、`BatchDone`、`BenchDriver::after_batch`（共享工作树批末自动提交）、`BenchPolicies` / `Policies`、`SHARED_TOOLS` / `VERSION_READ_TOOLS` / `VERSIONS_CAP` / `policy_for_worktree` / `supports_versions`；实现都在 `versions`（`versioned` 与 `plain`） |
