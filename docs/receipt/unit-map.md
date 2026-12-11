# 单元地图 · receipt

> 定位：receipt（产品回执码表）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-12｜依据：`src/units/pure/receipt/api.rs`

> 本文是 **receipt** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。

| 文件 | 职责 |
| --- | --- |
| `src/units/pure/receipt/domain.rs` | 产品回执码常量与 `ALL`（唯一性与非空由自带用例钉住） |
