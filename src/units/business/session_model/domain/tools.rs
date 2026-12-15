//! 目的：工具能力组 id 的字符串口径——工作台策略与授权按它决定执行者与回合钩子；不引 tools 单元的形状。
//! 管：`FS_READ` / `FS_WRITE` / `EXEC` / `SHARED_WRITE` 四个能力组名。
//! 不管：某个能力组覆盖哪些工具 id（在 `agentloop::domain::policy::ids_of`）；开放配置（在 registry）。
//! 联动：`policy::ids_of` 用它把 `Loop.deny` 的能力组展开成工具 id；工作台策略用 `SHARED_WRITE` 决定版本工具执行者。

/// 目的：读面能力组（read / list / grep）。
pub const FS_READ: &str = "fs-read";
/// 目的：工作面能力组（write / edit / patch / delete）。
pub const FS_WRITE: &str = "fs-write";
/// 目的：执行能力组（shell）。
pub const EXEC: &str = "exec";
/// 目的：共享区写入能力组（workspace 的 work_* 面）。
pub const SHARED_WRITE: &str = "shared-write";
