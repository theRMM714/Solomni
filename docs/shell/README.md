# shell（shell 资源）

> 定位：一次性 `shell` 工具的资源单元——参数校验、结构化事实与命令声明。产品无关执行库在 `crates/shell`（`solomni-shell`），执行与围栏在 `sandbox` / kernel。
> 效力：规范｜核对：2026-12-29｜依据：`src/units/business/shell/api.rs`
> 系统侧门户是 [docs/systool.md](../systool.md)；工具面与授权见 [docs/agentloop/tools-and-roles.md](../agentloop/tools-and-roles.md)。本页 → [`unit-map.md`](unit-map.md)；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)。

## 管什么 / 不管什么

- 管：`shell` 工具命令声明（`commands.yaml`、`agent: true`、`boundary: fenced_process`）与参数 / timeout / 命令长度解析（`parse`）。
- 管：`ShellCall`、`ShellFacts`（cwd / 耗时 / 围栏准备 / 退出码 / 状态 / 截断）以及执行回执的稳定码解析（`did_run` / `status` / `exit_code` / `place_notes` / `shared_exec_note`）。
- 不管：进程拉起、围栏安装、虚拟机 guest 执行（`sandbox` / `kernel` / `vm`）；产品无关 shell 库（`crates/shell`）；工具面装配与引擎分派（`agentloop`）。
- 不管：模块工具进程编排与文件工具（`filetools` 是独立工具）。

## 入站契约与状态归属

- 入站面：`api` 的 `parse` / `shell_facts` / `did_run` / `place_notes` / `shared_exec_note` / `ShellFacts` / `commands()`。
- 出站端口：无（不持端口，纯规则 + 命令声明）。
- 状态归属：不持状态；`ShellFacts` 是回执里的结构化事实，随工具行落盘。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`kernel`（进程与围栏原语）、`agentloop`（工具面装配与分派只读取本单元事实）、`transcript`（`ShellFacts`）。
- 谁在用我：`agentloop`（shell 分派、回合事实）、`transcript`（工具行的 shell 快照）、`runtime`（动作回执），以及组合根（`commands()`）。

## 改动本单元时必须同步

- 改 `shell` 参数契约 → `src/units/business/shell/commands.yaml`、`crates/shell`（产品无关执行库）、`src/tests/tools/shell.rs` 与 `src/tests/shell.rs`。
- 改 `ShellFacts` / 回执码 → `src/units/business/shell/domain/shell.rs`、`src/units/business/transcript/domain/events.rs`、Web 的状态栏与转录渲染。
- 改工具面/授权 → [docs/agentloop/tools-and-roles.md](../agentloop/tools-and-roles.md)。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
