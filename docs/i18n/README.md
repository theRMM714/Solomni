# i18n（回执文案与语言选择）

> 定位：稳定码到人读文本的唯一词表处——内核只产生 `Note`（码 + 轻重 + 参数），文案与语言协商都在这里。
> 效力：规范｜核对：2026-12-12｜依据：`src/units/business/i18n/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)。

## 管什么 / 不管什么

- 管：语言登记与协商（`Lang` / `resolve` / `pick` / `pick_with`）、整份目录（`messages`）、按说明渲染（`render` / `render_notes` / `render_receipt` / `label` / `enum_word`）。
- 管：给内核装渲染器（`install_kernel_renderer`）——内核机制只产生说明，渲染由本单元提供。
- 不管：说明的语义与码的含义（产生它的机制）；界面排版与上色（呈现层）；工具用法、参数、旗标、格式与示例（内置工具在 `各单元的 commands.yaml`，模块工具在各自 `module.yaml` 的 `tools` 声明）。locale 只承载用户可见文案，不复制工具契约。
- 不管：语言设置怎么存（登记处）；环境变量怎么读（`kernel::api::env`）。

## 入站契约与状态归属

- 入站面：`api`——上面的函数与 `SOURCE_LANG`。
- 状态归属：目录在编译期编入（`locales/<lang>.ftl`），进程内按语言缓存一份 Fluent bundle（只读）。
- 与内核的关系：内核经 `kernel::api::render` 收渲染器；未安装时回退成「稳定码 + 参数」，内核测试据此断言契约。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`kernel`（`api::env`、`contracts::note` 的码表与说明形状）。
- 谁在用我：`main` / `guard`（装渲染器）、`presentation`（界面文案）、`runtime`、`agentloop`、`tools`、`registry`。

## 一、为什么是独立单元

- 文案是产品资产：它随界面语言、措辞与模板变化，且与具体业务强相关；放在 kernel 等于让地基库持有产品词表。
- 搬出后内核只剩「结构化说明」这一层中性事实，机制可以继续产生「哪一环失败、缺什么前提、怎么补」，但不决定怎么说。

## 二、关键约束

- 码是契约、文案可改：改措辞不动 `codes`；新增码必须同时补 `locales/zh-CN.ftl`（`catalog_covers_every_code` 用例钉住）并接入生产调用方。
- **只给有生产者的码写文案**：码在码表登记后必须至少有一个生产调用方（测试专用引用不算）；无生产者的码连同 locale 文案、`ALL` 登记与只测试它的断言一起删除。判据是 `structure/receipt-codes`（`tests/gates/structure/receipt-codes.js`），覆盖检查仍是 `catalog_covers_every_code`。
- **locale 不放工具用法**：文案只描述运行时事实与恢复出路，不复述工具的参数、旗标、补丁格式或调用示例；这些只在 `commands.yaml`（模块工具在各自 `module.yaml`）。
- 未装渲染器时回退成稳定码 + 参数：测试与探针断言码，不依赖具体措辞。
- 中文目录是源语言；其它语言只换目录，不换码。

## 改动本单元时必须同步

- 新增 / 删除码 → 码所在单元的 `ALL`（产品码 `src/units/pure/receipt/domain.rs`、内核机制码 `crates/kernel/src/kernel/contracts/note.rs`）、`locales/zh-CN.ftl`、生产调用方、`catalog_covers_every_code` 与 `structure/receipt-codes`。
- 改渲染入口 → 内核的 `render` 槽（`crates/kernel/src/kernel/domain/render.rs`）与两处安装点（`main` / `guard`）。
- 改语言协商 → `rules/specs/registry.md` 的 `lang` 字段与设置页。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
