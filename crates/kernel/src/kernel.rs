//! 目的：地基库——无领域语义、无领域状态的机制；所有业务向下依赖它，它不依赖任何人。
//! 管：五个子模块——`contracts`（跨层共享的形状）/ `api`（对外面：按概念分文件，内核内部不经它）/ `ports`（全项目共享的机制端口）/ `domain`（纯机制逻辑）/ `detail`（实现）。
//! 不管：任何业务语义——判据是"它会不会需要知道回合、回复、工具执行、围栏裁决与用户文案"：会 = 业务，不会 = 机制（见 docs/architecture.md 的「三分法」）。
//! 联动：依赖方向由 T0 的依赖方向门禁机器判定（零豁免）。

pub mod api;
pub mod contracts;
pub mod detail;
pub mod domain;
#[cfg(test)]
#[path = "kernel/layout_fixture_tests.rs"]
pub(crate) mod layout_fixture;
pub mod ports;
