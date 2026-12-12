# terminal（终端）

> 定位：宿主程序与用户之间的**行编辑语义**——按键、光标、补全与历史；终端设备事实在内核的 tty 原语。
> 效力：规范｜核对：2026-12-12｜依据：`src/units/business/terminal/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)；分层与依赖方向见 [direction.md](../architecture/direction.md)，业务边界判据见 [boundaries.md](../architecture/boundaries.md)。

## 管什么 / 不管什么

- 管：中性按键语义（`Key`：字符、粘贴、退格、删除、方向键、Home/End、Tab、Esc、KillLine、Interrupt）、一次按键的下一步（`Step`：编辑 / 提交 / 取消 / 中断）、单行缓冲与光标、补全候选、跨提示符历史、Ctrl+C 与 EOF 的区分。
- 不管：键盘读取与绘制（呈现层的 `src/presentation/cli/term.rs` 用 crossterm 读事件、画输入框）。
- 不管：终端设备事实（内核 `kernel::api::tty`：是不是终端、尺寸、是否 dumb）。
- 不管：命令含义（呈现层）。

## 入站契约与状态归属

- 入站面：`api`——`Editor` / `Key` / `Step`，测试构建额外导出 `clear_history`。
- 状态归属：编辑缓冲与光标在 `Editor` 实例里；历史是**进程级** thread-local（跨提示符共用，上限 100 条），只在本线程读写。
- 与内核的关系：内核只回答"这是不是终端、多宽、是不是 dumb"；行编辑语义属于用户态。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：无（`mechanism`，只依赖标准库）。
- 谁在用我：`presentation/cli`（输入框）。

## 一、为什么独立成单元

- 行编辑原先与呈现层的绘制混在一起；Web 终端与将来的桌面终端要复用同一套按键与编辑语义，不能各写一份。
- 抽成单元后，呈现层只剩"事件翻译 + 绘制"；编辑规则、补全与历史策略可以单独验收（`src/units/business/terminal/domain/editor.rs`）。

## 二、屏幕模型现在在哪

- 全屏 TUI 已落地（备用屏、转录区滚动、底部固定输入框）：渲染状态在 `src/presentation/cli/term.rs` 的 `Screen`，因为它拥有转录内容与输入框的呈现细节。
- 本单元暂时只含行编辑语义；等 Web / 桌面托管终端落地时，把屏幕模型与 VT 子集搬进本单元、与行编辑共用按键语义，托管方与 CLI 一起消费。

## 改动本单元时必须同步

- 改按键语义或 `Step` → `src/presentation/cli/term.rs` 的事件翻译与 `src/tests/cli.rs`。
- 改历史策略 → 本页与 `docs/presentation/cli/README.md` 的输入框一节。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
