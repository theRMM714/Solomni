# 单元地图 · content

> 定位：content（内容盘资源）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/resource/content/api.rs`

> 本文是 **content** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/resource/content.rs` | 单元根：只声明子业务（`domain` / `detail`）与 api / ports / service |
| `src/units/resource/content/api.rs` | 入站面：`paths()` 落点派生、`Content`（私有区 / 运行包根）、`ContentInstall`（槽位 / 暂存 / 换入 / 移除的文件面）与 `InstallRecord` / `SlotRecord` / `Staged` |
| `src/units/resource/content/ports.rs` | 出站端口 `ContentFs`（目录、树摘要/统计、复制、解包、锁）；URL 下载用 download 单元的 `api::Download`，不在这里另设端口 |
| `src/units/resource/content/service.rs` | 用例：持端口，把模块 id 变成私有区并确保它存在；运行包暂存 / 换入 / 移除与槽位扫描（`ContentInstall`） |
| `src/units/resource/content/domain.rs` | 纯定义入口：只声明 `paths` |
| `src/units/resource/content/domain/paths.rs` | 落点派生：`ContentPaths` / `ModuleArea`、稳定下载目录（`.staging/downloads`）、模块 id 的路径段安全化 |
| `src/units/resource/content/detail.rs` | 机制入口：只声明 `fs_content` 并重导出 `FsContentFs` |
| `src/units/resource/content/detail/fs_content.rs` | 真实文件适配器：目录/文件机制、树 sha256 与统计、解包、文件锁；写盘一律走 `kernel::api::fs` |
