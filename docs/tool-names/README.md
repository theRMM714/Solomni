# tool_names（系统工具保留名）

> 定位：纯领域——系统工具保留名常量与内置 / 执行 / 元工具判定。
> 效力：规范｜核对：2026-12-26｜依据：`src/units/pure/tool_names/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../architecture/direction.md)，业务边界判据见 [boundaries.md](../architecture/boundaries.md)，测试规范见 [TESTING.md](../../TESTING.md)。

## 管什么 / 不管什么

- 管：五个系统工具保留名常量（`submit_report` / `shell` / `tool_search` / `tool_help` / `tool_call`）与纯谓词——`is_builtin`（只认 `submit_report`）、`is_exec`（只认 `shell`）、`is_meta`（`tool_search` / `tool_help` / `tool_call`）、`names`（保留名清单）、`refuse`（越权调用拒绝回执）。
- 不管：**纯领域词汇**——没有端口、没有 `service`；不做 IO、不碰会话、不认识 LLM。参数校验、回执拼装与预算上限留在 `tools` / `exec_model`；文件工具与版本契约在 `crates/filetools` / `crates/fs`，不占保留名。

## 入站契约与状态归属

- 入站面：`api`（五个保留名常量 + `is_builtin` / `is_exec` / `is_meta` / `names` / `refuse`）。
- 消费者：`tools`（域内纯规则与执行编排）、`agentloop`（纯词汇、工具卡过滤与派发）、`turn` 与组合根（回报名 / 保留名清单），均经本 api 向下取用。
- 状态归属：不持有状态；常量与纯函数，`refuse` 只产出一个 `ToolOutcome` 值（取自 `kernel::api::types`）。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：无（纯领域，不依赖别的单元；只从 `kernel::api::types` 取 `ToolOutcome` 值形状，kernel 是地基）。
- 谁在用我：`tools`、`agentloop`、`turn`（另有组合根与测试）。

## 改动本单元时必须同步

- 保留名增删或谓词改动 → `src/units/pure/tool_names/domain/names.rs` 的内联穷举测试；各消费方经 `::api` 的引用；`units.yaml` 的环归属。
- 保留名是模块工具不得占用的名单 → `src/tests/modules.rs` 的 `module_tools_may_not_take_builtin_names`。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
