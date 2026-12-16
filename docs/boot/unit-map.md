# 单元地图 · boot

> 定位：boot（启动步骤表）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-12｜依据：`src/units/pure/boot/api.rs`

> 本文是 **boot** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。

| 文件 | 职责 |
| --- | --- |
| `src/units/pure/boot/domain.rs` | `Phase` / `PHASES` / `Step` / `Status` / `Summary`（`has_problems` 含跳过、`has_failures` 只认失败）/ `run`：阶段顺序、执行与结论收口 |
