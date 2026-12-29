# layout（产品盘面）

> 定位：产品盘面的唯一书写处——安装根与数据根的分界、介质名与介质内子路径都在这里拼。
> 效力：规范｜核对：2026-12-12｜依据：`src/units/pure/layout/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)。

## 管什么 / 不管什么

- 管：介质名常量（`DATA` / `HOME` / `STATE` / `LOGS` / `SESSION` / `WORKSPACES` / `VM` / `MODULES` / `RUNTIMES` / `BIN` / `PROMPTS` / `SYSTOOLS` / `LOCALES` / `GUEST_SPEC`）与由安装根派生的访问器（`data` / `home` / `state` / `locks` / `logs` / `session` / `workspaces` / `vm` / `modules_data` / `runtimes` / `modules_src` / `bin` / `prompts` / `systools` / `locales` / `guest_spec`）。
- 不管：介质里装什么、谁在什么时机建它们（归属方在各自的资源单元）；内核不认识任何产品路径。
- 不管：IO。纯路径拼接，纯单元判据见 [direction.md](../../rules/architecture/direction.md) 的「`pure` 的内容判据」。

## 入站契约与状态归属

- 入站面：`api`——重导出 domain 的全部条目。
- 状态归属：无状态；每个访问器只做一次路径拼接。
- 与内核的关系：内核机制不再派生盘面，落点由调用方（入口、资源单元、本单元）算好传入；围栏的授予、台账目录、日志目录都是入参。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：无（`pure`，只依赖标准库）。
- 谁在用我：`main` / `entry` / `guard`、`assets` / `content` / `home` / `sessions` / `vmstore`、`catalog` / `maintenance` / `provision` / `sandbox` / `system` / `viewdrive` / `workspace`。

## 一、为什么从 kernel 搬出来

- 盘面是**产品决策**：介质名、哪些内容落数据根、哪些随包只读，都是产品的目录契约；内核只需要「按给定落点读写」，不需要知道 `data/state` 这类名字。
- 搬出后：内核机制收「调用方算好的落点」（台账目录、日志目录、可信基座清单、模块数据标识），盘面改动只影响本单元与它的调用方。

## 改动本单元时必须同步

- 新增 / 重命名介质 → 同步主人单元（`home` / `sessions` / `content` / `vmstore` / `assets` 等）、`tests/gates/structure/disk-owners.js` 的主人表与 `docs/storage/README.md`。
- 改访问器名 → 同步 `tests/gates/structure/resource-names.js` 与 `root-entries.js` 的布局路径。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
