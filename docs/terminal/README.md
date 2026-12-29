# terminal（终端）

> 定位：**托管交互式 PTY 终端**（开/写/resize/关/列/取输出）与**共享行编辑语义**——TUI / Web / 桌面共用；PTY 机制在内核 `open_pty`，终端设备事实在内核 `tty`。
> 效力：规范｜核对：2026-12-28｜依据：`src/units/business/terminal/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)。

## 管什么 / 不管什么

- 管：托管终端生命周期（`TerminalOps`：开起读线程、写输入、resize、关杀进程销账、列、按序号取输出与通知等待）；输出环形缓冲与裁剪重对齐。
- 管：中性按键语义（`Key`：字符、粘贴、退格、删除、方向键、Home/End、Tab、Esc、KillLine、Interrupt）、一次按键的下一步（`Step`：编辑 / 提交 / 取消 / 中断）、单行缓冲与光标、补全候选、跨提示符历史、Ctrl+C 与 EOF 的区分。
- 不管：键盘读取与绘制（呈现层的 `src/presentation/cli/term.rs` 用 crossterm 读事件、画输入框）。
- 不管：终端设备事实（内核 `kernel::api::tty`：是不是终端、尺寸、是否 dumb）。
- 不管：命令含义（呈现层）。

## 入站契约与状态归属

- 入站面：`api`——`TerminalOps`（托管终端）与 `Editor` / `Key` / `Step`（行编辑），测试构建额外导出 `clear_history`；组合根经 `assembly::terminal` 注入 `Faces.terminal`。
- 状态归属：编辑缓冲与光标在 `Editor` 实例里；历史是**进程级** thread-local（跨提示符共用，上限 100 条），只在本线程读写。
- 与内核的关系：内核只回答"这是不是终端、多宽、是不是 dumb"；行编辑语义属于用户态。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`kernel::api::process`（`open_pty` / `ProcessBook`）、`kernel::api::platform` / `env`（shell 选择）。
- 谁在用我：`presentation/cli`（输入框）、`presentation/web`（托管终端）。

## 一、为什么独立成单元

- 行编辑原先与呈现层的绘制混在一起；Web 终端与将来的桌面终端要复用同一套按键与编辑语义，不能各写一份。
- 抽成单元后，呈现层只剩"事件翻译 + 绘制"；编辑规则、补全与历史策略可以单独验收（`src/units/business/terminal/domain/editor.rs`）。

## 二、屏幕模型现在在哪

- 全屏 TUI 已落地（备用屏、转录区滚动、底部固定输入框）：渲染状态在 `src/presentation/cli/term.rs` 的 `Screen`，因为它拥有转录内容与输入框的呈现细节。
- 托管终端会话（PTY + 输出缓冲）已落地；Web 端用 xterm.js 在浏览器做 VT 模拟，后端喂原始字节。服务端 VT 屏幕模型（alacritty_terminal 的 Term/Grid，供 TUI 窗格 / 桌面 / 回放）作为 `emulator` 子业务接入中。

## 改动本单元时必须同步

- 改按键语义或 `Step` → `src/presentation/cli/term.rs` 的事件翻译与 `src/tests/cli.rs`。
- 改历史策略 → 本页与 `docs/presentation/cli/README.md` 的输入框一节。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
