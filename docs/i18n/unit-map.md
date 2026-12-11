# 单元地图 · i18n

> 定位：i18n（回执文案与语言选择）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-12｜依据：`src/units/business/i18n/api.rs`

> 本文是 **i18n** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/i18n/api.rs` | 入站面：`Lang` / `SOURCE_LANG` / 语言协商 / `render*` / `messages` / `label` / `enum_word`，以及给内核装渲染器的 `install_kernel_renderer` |
| `src/units/business/i18n/domain.rs` | 语言登记与协商、Fluent 目录（编译期 `locales/zh-CN.ftl`）、按说明渲染与回执渲染、码表覆盖用例 |
