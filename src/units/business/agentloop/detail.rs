//! 目的：agentloop 的机制适配层——只放与平台 / 环境打交道的实现，不放进领域规则。
//! 管：shell-only 的私有目录 shim、队列通道与平台入口。
//! 不管：工具循环与工具实现（domain / engine / tools）。
//! 联动：`engine::tools` 在 shell-only 分支调用；队列在 `kernel::api::control`。

pub(crate) mod shell_control;
