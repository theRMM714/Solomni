# viewdrive（视图盘）

> 定位：把产品根映射成一个盘符，让容器 cwd 与程序名落在「根内」——产品根之外的祖先链因此一级都不必授。
> 效力：规范｜核对：2026-12-12｜依据：`src/units/business/viewdrive/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [TESTING.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：**盘符分配与回收**（`DefineDosDeviceW` / `QueryDosDeviceW`）、记录文件 `data/state/view-drive.json` 的清扫与多实例复用、进程级 active 视图、字母预留与换字母的产物改名、给沙箱用的 `PathCodec`。
- 管：**值的形状**：`ViewSpec`（盘符 + 真实根）的纯换算在 `kernel::contracts::view`，本单元只负责「分配出这个值并 install 给进程」。
- 不管：ACL 怎么授、容器怎么起（围栏机制）；工具参数怎么反译（`sandbox` 与装配层按 `PathCodec` 用）。
- 不管：界面怎么显示换字母结果（呈现层读 `ViewLetterChange`）。

## 入站契约与状态归属

- 入站面：`api`——生命周期四步（`view_drive_begin` / `view_codec` / `view_drive_release` / `view_drive_sweep`）、`ViewDrive` 与按进程挂载/回收、字母预留（`view_drive_enabled` / `view_drive_reserve_letter`）与 `ViewLetterChange`。
- 出站：`kernel::api::fs`（记录落盘）、`kernel::api::lock`（记录锁）、`kernel::api::procs`（归属活性）、`kernel::api::layout`（记录 / 工作区 / 会话落点）。
- 状态归属：**记录文件**与进程级 active 视图归本单元；内核只经 `contracts::view` 读那份值（视图对围栏是只读事实，不是可写状态）。
- 当前值安装：分配 / 挂载 / 释放时由本单元 `install` / `clear_if_letter`；守门进程从 `FenceJob.view` 安装外层那一份，不重读记录。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`kernel`（fs / lock / procs / layout / env / platform）、`kernel::contracts::view` / `fence`、`kernel::ports::PathCodec`。
- 谁在用我：`main`（启动分配 / 退出释放）、`guard`（视图盘收尾）、`entry`（换字母问答）、`sandbox`（工具参数反译）、`agentloop`（路径渲染）。

## 一、为什么从 kernel 搬出来

- 视图盘的**机制**（盘符映射、记录锁）是平台能力；但它的**策略**是产品决策：把哪个根映射成盘符、字母怎么预留、换字母后哪些容器内环境要标成待重建、记录落在 `data/state`。这些有产品词与用户可见后果，不属于「没有领域语义的地基库」。
- 搬出后 kernel 只剩 `contracts::view` 这个纯值：围栏与容器启动只读 `ViewSpec`，不再认识盘符分配与记录台账；视图盘单元则按用户态规则维护它们自己的状态。

## 二、关键约束

- **字母先定、产物后生**：首次分配就把字母记进 `reserved` 并持久化；容器里生成的 `venv` / `node_modules` 会把 cwd 的盘符写进自己的文件，字母每次重挑会让现成产物指向不存在的盘。
- **映射按进程、字母跨进程**：映射与登记按进程分配、退出即撤；`reserved` 与「这次有没有映射」无关，留给下次启动。
- **归属只认 pid + 进程创建时刻**：系统会复用 pid；对不上就不算还有人用。探不到活性时按「还活着」处理（宁可漏回收，也不误撤正在用的映射）。
- **收尾顺序**：先撤视图盘再删临时树——释放要读记录文件，树先删就再也撤不掉盘符映射。
- **视图盘只给 ShellRun**：`RunPlan.shell == false` 的模块 / `ExecKind::FileTools` 即使 `cwd == home` 也不传 `FenceJob.view`，`prepare_fence_with_view` 也不走视图盘；它们仍用宿主 cwd 与宿主程序名。`contracts::view::active_for_shell` 的 `cwd == home` 只是 shell 的必要条件，是否 shell 由 `process.rs` 的 `view_for_job` 声明（`crates/kernel/src/kernel/detail/process.rs`）。

## 三、平台差异

- Windows：盘符映射 + 记录文件；其它平台没有盘符，`begin` 恒 false、`codec` 恒 `None`、字母预留不产生变更。

## 改动本单元时必须同步

- 改记录形状或归属口径 → 同步 `guard` 的 `--fence-clean` 收尾与 `tests/windows/probes/` 的视图盘探针。
- 改换字母的产物改名规则 → 同步 `docs/kernel/README.md` 的围栏说明与 `docs/permission/README.md` 的路径模型。
- 改 `ViewSpec` 的换算 → 同步 `crates/kernel/src/kernel/contracts/view.rs` 与围栏的 `container_command` 用例。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
