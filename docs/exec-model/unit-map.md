# 单元地图 · exec_model

> 定位：exec_model（执行与作业模型）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/pure/exec_model/api.rs`

> 本文是 **exec_model** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/pure/exec_model/api.rs` | 入站面：重导出 `Side` / `TargetSpec` / `JobState` / `FixKind` / `Fix` / `FixStep` / `Fixer` / `Requirement` / `Readiness` / `Machine`，以及回执预算 `ResultBudget` / `Continuation` / `cap_result` / `cap_result_with` / `MAX_RESULT_CHARS` / `MIN_RESULT_CHARS` 与动作审计 `action_audit`（其它单元与呈现层只准用这里） |
| `src/units/pure/exec_model/domain/audit.rs` | 动作审计记录 `action_audit`：人经呈现层的动作与模型经工具调用共用的格式化 |
| `src/units/pure/exec_model/domain/budget.rs` | 送回模型前的回执预算：`ResultBudget`（`full` / `for_batch` / `pressure` / `exhausted`）、`Continuation`（`Command` / `Read`）、`cap_result_with`（head+tail 截断并留说明）与 16k / 1k 上下限；纯逻辑，不做 IO |
| `src/units/pure/exec_model/domain.rs` | 纯定义的入口：声明 `audit` / `budget` / `exec_selection` / `job` / `need` 五个概念子模块 |
| `src/units/pure/exec_model/domain/exec_selection.rs` | `Side`（`host` / `guest` 哪一侧）与 `TargetSpec`（侧 + 客机名 + 能力定版；由执行环境事实派生，不落盘） |
| `src/units/pure/exec_model/domain/handler.rs` | `ToolHandler`（owns / run）与 `ToolCtx`（这一席是谁、提交锚在哪一行）：工具认领契约 |
| `src/units/pure/exec_model/domain/job.rs` | `JobState`：长任务进度快照（`running` / `seq` / `lines` / `error`） |
| `src/units/pure/exec_model/domain/need.rs` | 前置条件与补齐的统一形状：`Requirement`（`id` / `label` / `met` / `detail` / `fix`）、`Fix`（`kind` = download / choose / host_setting / none；`summary` / `deps` / `consent`）、`Readiness`、`Machine`（含未登记策略的 `absent`）、`FixStep`（补齐清单一步）与 `Fixer`（`plan` / `start`） |
