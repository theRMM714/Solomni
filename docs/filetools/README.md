# filetools（文件工具）

> 定位：产品侧的文件工具命令单元——`solomni filetools` 与 `filetools_*` 的 `commands.yaml` 声明及到纯功能库的调用适配。
> 效力：规范｜核对：2026-12-27｜依据：`src/units/business/filetools/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [rules/testing.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：`filetools_*` 命令的 `commands.yaml` 声明（参数 schema、CLI 路径、可见性）与命令 id → 功能调用的适配。
- 不管：读写、版本前置、补丁、删除与移动的规则——都在 `crates/filetools`（`solomni-filetools`）；它不带 CLI。
- 不管：参数词法、命令目录投影、终端排版（在 `crates/cli` 与 `presentation/cli`）；围栏与权限（执行面的 `FencePlan` / `ExecKind::FileTools`）。

## 入站契约与状态归属

- 入站：`api::commands()` 交命令声明；`api::run(id, args, json)` 是参数对象 → 文本/退出码的执行入口。
- 无状态：所有文件事务状态由 `solomni-filetools` 的锁内事务管理；本单元不持缓存。
- 这些命令是 `human: true`、`agent: true`、`boundary: fenced_process`：已进入单机 / 代理的 `Profile.tools`；agent 直调时经 `ExecKind::FileTools` 起受围 helper 子进程（与本机 shell 共用 `FencePlan`），不经核心线程读盘。`solomni filetools …` 仍是同一份声明的根前 CLI；shell-only 会话里它和其它 `solomni` 命令一样经 shim 队列进入 CLI 门，再由 `run_one` 交给同一个 `ExecKind::FileTools` 受围 helper。虚拟机档的 `ExecKind::FileTools` 经 guest helper 的 Landlock 调 guest-tools 里的 `solomni-mini` 同源入口（`src/units/business/vm/domain/policy.rs`）。
- 单源：`commands.yaml` 是参数与 CLI 写法的唯一声明；帮助与参数 schema 由同一份声明派生。
- 越界失败的分类：`fence_env` 随子进程给一份只读的 `SOLOMNI_FENCE_SCOPE` JSON（read / write 的允许根；权限仍由围栏的 OS 机制落实，**无围栏或降级时不带**）。`service` 把 `FS_IO` 回执里的路径与对应的根比对，不在根内就改判 `FS_OUTSIDE`，并列出允许的根目录；普通根内 IO 错误保持原码。Windows 这类 OS 拒绝原话可能是 `os error 5` / `183`（183 像「文件已存在」），所以不能只凭 OS 错码分类。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：无（功能实现在 crate `solomni-filetools`）。
- 谁在用我：`presentation`、`entry`。

## 改动本单元时必须同步

- 命令声明或参数改变 → 在 `src/units/business/filetools/commands.yaml` 声明并同步相关测试（跑 `node dev.js run -- cargo test --bin solomni commands`）；文档只链接声明。
- 文件读写规则不要写进本单元：在 `crates/filetools` 与它的测试里改。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
