//! 目的：shell 资源——一次性 shell 工具的参数规则、结构化事实与命令声明（产品无关执行库在 solomni-shell）。
//! 管：`api`（入站面）与 `domain`（纯规则）；命令声明 `commands.yaml`。
//! 不管：进程拉起与围栏（`sandbox` / kernel）；工具面装配与执行循环（`agentloop`）。
//! 联动：agentloop 的 shell 分派与转录的事实经 `api` 取；命令声明经 `commands()` 供组合根。

pub mod api;
pub mod domain;
