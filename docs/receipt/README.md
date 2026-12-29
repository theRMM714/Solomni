# receipt（产品回执码表）

> 定位：工具、会话、虚拟机与呈现层共用的**稳定码**的唯一家——内核不认识这些产品词汇。
> 效力：规范｜核对：2026-12-12｜依据：`src/units/pure/receipt/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)。

## 管什么 / 不管什么

- 管：产品侧回执的稳定码常量（`TOOLS_*` / `GREP_*` / `SHELL_*` 中只在用户态使用的那些、`AGENT_*` / `COLLAB_*` / `VM_*` / `LABEL_*` / `RESULT_*` 的用户态部分）与 `ALL`。
- 不管：内核机制自己的诊断码（fence / fs / net / process 的机制码仍在 `kernel::contracts::note`）；码的含义与渲染（i18n）。
- 不管：IO 与状态（纯常量表）。

## 入站契约与状态归属

- 入站面：`api`——重导出 domain 的全部常量与 `ALL`。
- 状态归属：无状态，编译期常量。
- 与内核的关系：内核只保留「机制自己会产生」的码；产品码在这里，i18n 的目录覆盖检查把两张表并起来判。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：无（`pure`）。
- 谁在用我：`tools` / `agentloop` / `vm` / `guard` / `i18n`。

## 一、为什么独立成单元

- 码表原先全在 kernel 的 `contracts::note`：二百多条里只有约九十条是内核机制自己产生的，其余是工具、会话与虚拟机的产品词汇。内核不该持有它们。
- 拆开后：内核的码表只剩机制码；产品码与文案同属用户态，i18n 覆盖检查按并集判，码的唯一性仍由各自的用例钉住。

## 二、关键约束

- 码是契约、可改文案不改码；新增码要同时补 `locales/zh-CN.ftl` 并让 i18n 的 `catalog_covers_every_code` 通过。
- **每个码必须有生产调用方**：只被测试引用或无人引用的码必须删除，并同次删除 `ALL` 登记、locale 文案与只测试它的断言；判据是 `structure/receipt-codes`（`tests/gates/structure/receipt-codes.js`）。
- locale 只承载用户可见文案，不复制工具用法、参数、旗标或格式；这些只在 `各单元的 commands.yaml`（模块工具在各自 `module.yaml`）。
- `pure` 单元（如 `exec_model` 的预算）用到的那几个 `RESULT_*` 码留在内核：它们是内核机制自己产生的码，纯单元直接读契约值即可，不必为几个常量再连一条单元边。

## 改动本单元时必须同步

- 新增 / 删除码 → `locales/zh-CN.ftl`、`ALL`、生产调用方、i18n 的覆盖用例与 `structure/receipt-codes` 门禁。
- 把某个码从内核搬进这里或反向搬 → `crates/kernel/src/kernel/contracts/note.rs` 的 `ALL` 与调用点同次改。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
