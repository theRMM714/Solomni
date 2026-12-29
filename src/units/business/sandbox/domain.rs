//! 目的：沙箱单元的纯形状——声明、事实、注册项与本机策略。
//! 管：`decl`（会话声明与分类）、`facts`（策略回答的事实）、`guest`（另一侧的 OS 与架构）、`image`（镜像契约与画像）、`exec`（执行端口）、`readiness`（就绪判定）、`env` / `fence` / `host_exec`（执行环境派生与本机策略）。
//! 不管：策略注册（在 `service`）；命令通道的实现（本机在 `host_exec` 与执行服务，客机在 `vm`）。
//! 联动：由本单元的 `api` 重导出。

pub mod access;
pub mod capability;
pub mod decl;
pub mod env;
pub mod exec;
pub mod facts;
pub mod fence;
pub mod guest;
pub mod guest_tools;
pub mod host_exec;
pub mod image;
pub mod policy;
pub mod readiness;
