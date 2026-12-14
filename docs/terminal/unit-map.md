# 单元地图 · terminal

> 定位：terminal（终端）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-12｜依据：`src/units/business/terminal/api.rs`

> 本文是 **terminal** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/terminal/api.rs` | 入站面 `TerminalOps`（开/写/resize/关/列/取输出）+ DTO（`TerminalInfo`/`OutputChunk`）+ `NoTerminals`；行编辑语义重导出 |
| `src/units/business/terminal/domain.rs` | 领域模块根：行编辑与 shell 选择 |
| `src/units/business/terminal/domain/editor.rs` | 按键到编辑动作的映射、光标移动、补全、跨提示符历史与提交 |
| `src/units/business/terminal/domain/shell.rs` | 交互终端默认 shell 的平台选择（平台事实，不用 cfg 分支） |
| `src/units/business/terminal/emulator.rs` | 服务端 VT 屏幕模型：alacritty_terminal 的 Term/Grid 无头集成，vte 喂字节、resize、栅格快照 |
| `src/units/business/terminal/service.rs` | 托管终端实现：PTY 会话表、输出环形缓冲与读线程、`TerminalOps` 实现 |
