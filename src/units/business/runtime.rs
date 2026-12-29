//! 目的：runtime 单元（`usecase`）——**只做应用编排**：命令队列、长步骤编排、动作分发；本身没有业务状态机。
//! 管：`api` 的入站契约与呈现层词汇、`service` 的核心本体与手柄、动作目录与分发、代理入站桥。
//! 不管：各单元的用例实现（一律经它们的 `api` 面调用，不搬身体）；HTTP / JSON / 终端呈现（在 presentation）。
//! 联动：组合根 `src/main.rs` 造 `service::Core` 再 `Handle::spawn`；`entry/faces.rs` 把手柄拆成各单元自己的窄契约（种类表见 units.yaml：runtime 是 `usecase`）。

pub mod api;
pub(crate) mod service;

pub(crate) mod cli_commands;
/// 目的：运行包管理的一次性 CLI handler（与命令声明分开拆文件）。
pub(crate) mod cli_packages;
/// 目的：登记处资源的 CLI 一次性命令 flow（provider / agent / model / core）。
pub(crate) mod cli_registry;
