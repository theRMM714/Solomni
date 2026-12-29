//! 目的：工具的纯逻辑——工具总表、预算与 shell/模块工具说明（待后续阶段归位）。
//! 管：`budget` / `module_tools` / `shell` / `systool` / `table` 子模块（命令词表、Op 解析与参数 schema 已下沉到 `solomni-cli`）。
//! 不管：起进程、装围栏、读写系统工具册这些机制（在 `detail/`）；端口的定义（在 `ports.rs`）。
//! 联动：由本单元的 `service/` 消费。

pub mod budget;
pub mod module_tools;
pub mod shell;
pub mod systool;
pub mod table;
