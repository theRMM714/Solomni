# prompt（提示词册）

> 定位：册子的唯一持有者——按名字给段，不替业务拼回合。
> 效力：规范｜核对：2026-12-28｜依据：`src/units/business/prompt/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [rules/testing.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：提示词册（`prompts/`）的内存形态与 `{{key}}` 渲染；`@` 引用改写成**本环境写法**的绝对路径；按名字取段；按会话类型取机制说明，按这一回合的事实（`when` 闭集：平台 / 共享区模式 / 通道 / 面 / 模块）取环境块。
- 不管：**不替业务拼「哪个回合发哪几段」**（组装留在各业务）。
- 不管：不落盘；界面通知文案不进册子；运行时回执不归本单元。

## 入站契约与状态归属

- 入站面：`api::Prompt`（`text` / `render` / `mechanism` / `env`）+ 词汇（`Segment` / `RefRoots` / `rewrite` / `Vars`）。
- 出站端口：`PromptSource` 由本单元的装载入口 `load()` 使用，组合根注入。
- `RefRoots` 带 `path_codec`（虚拟机档把宿主路径渲染成 guest 写法；本机档 None = 恒等）——调用方只给真实根，写法由本单元按会话环境渲染；纯逻辑（无 IO）。
- 状态归属：提示词册在内存只有一份，由本单元持有；不落盘。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`kernel`
- 谁在用我：`agentloop`、`conversation`、`runtime`、`tools`、`turn`、`turn_state`、`session_ops`、`workspace`

## 改动本单元时必须同步

- 册子只被本单元持有一次（组合根装载后把 `Arc<dyn Prompt>` 注入协调业务）。
- 缺文件 / 缺键 = 装载失败；`{{key}}` 缺变量 = 渲染时 panic（按装配错误处理）。禁止静默兜底文案（`src/units/business/prompt/service.rs`）。
- 键清单一改 → `prompts/`、本目录 `prompts.md`、`src/tests/prompt.rs`。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
| [`prompts.md`](prompts.md) | `prompts/` 的结构与键清单 |
