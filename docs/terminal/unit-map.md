# 单元地图 · terminal

> 定位：terminal（终端）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-12｜依据：`src/units/business/terminal/api.rs`

> 本文是 **terminal** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/terminal/domain/editor.rs` | 按键到编辑动作的映射、光标移动、补全、跨提示符历史与提交 |
