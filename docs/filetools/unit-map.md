# 单元地图 · filetools

> 定位：filetools（文件工具）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-27｜依据：`src/units/business/filetools/api.rs`

> 本文是 **filetools** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/filetools.rs` | 单元模块根：声明 api 与内部 service；测试构建下另挂 `local_cli`（与 solomni-mini 共用的本地 CLI 实现） |
| `src/units/business/filetools/api.rs` | 对外契约：命令声明读入（commands.yaml）与执行入口 `run` |
| `src/units/business/filetools/service.rs` | 参数对象 → solomni-filetools 功能调用的适配（argv 翻译、输出捕获、退出码） |
| `src/units/business/filetools/local_cli.rs` | solomni-mini 的本地 CLI 实现：本地命令书选取、`filetools` 子命令参数解析 / 帮助 / schema 投影与执行；mini bin 经 `src/mini/filetools.rs` 引入，产品测试经 `#[cfg(test)]` 引入 |
