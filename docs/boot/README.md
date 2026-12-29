# boot（启动步骤表）

> 定位：启动相**顺序的唯一声明处**——哪些阶段、先后怎么排、单步失败怎么收。
> 效力：规范｜核对：2026-12-12｜依据：`src/units/pure/boot/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)。

## 管什么 / 不管什么

- 管：`Phase` 阶段枚举与 `PHASES` 顺序表（Terminal → Toolchains → Root → ToolchainLogs → FenceLedger → Processes → FenceCapability → Assembly → Residents → Cli）、`Step`（阶段 + 标识 + 要跑的事）、`run`（按表执行、逐步收 `Done / Skipped / Failed`）、`Summary`（问题摘要）。
- 不管：每一步具体做什么（入口把闭包传进来）；输出文案与日志（调用方给）。
- 不管：装配本身（`main` 仍是组合根，new 具体适配器只在那里）。

## 入站契约与状态归属

- 入站面：`api`——`Phase` / `PHASES` / `Step` / `Status` / `Summary` / `run`。
- 状态归属：无全局状态；`run` 只持有传入的步骤与逐步结论。
- 约束：步骤必须按 `PHASES` 的次序传入（允许跳过阶段，不允许倒序）；倒序是程序错误，`run` 在发现处停下并记 `order_error`（`src/units/pure/boot/domain.rs`）。
- `Summary.has_failures()` 只认 `Failed` 与 `order_error`；`Skipped` 是正常结论（例如没有根目录结论），不算失败——`has_problems()` 仍把跳过计入摘要供信息级日志留痕，不能因为跳过就发警告。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：无（`pure`，只依赖标准库）。
- 谁在用我：`src/main.rs`。

## 一、为什么单独成单元

- 启动顺序原先散在 `main.rs` 的过程代码里：先后关系只能靠读代码，新增一步容易插错位置。
- 抽成表后：顺序是数据，机器可比对；单步失败只记结论、不打断启动（启动相的原语义），失败摘要统一落日志。

## 二、现状与下一步

- 已表驱动：工具链事实、根目录结论、工具链日志、围栏台账对账、进程账对账、围栏能力告知。
- 装配、常驻服务与进入呈现层仍在 `main.rs`：`Assembly` / `Residents` / `Cli` 三个阶段已在表里占位，后续把这三大块按同一形状搬进步骤。

## 改动本单元时必须同步

- 改阶段或顺序 → `src/main.rs` 的步骤构造、本页与 [`unit-map.md`](unit-map.md)。
- 新增步骤 → 同时补「单步失败不打断」的行为说明与用例。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
