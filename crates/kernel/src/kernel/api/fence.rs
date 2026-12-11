//! 目的：围栏的对外面——什么该被围住（描述符）、围栏执行的宽严口径（沙箱策略）与本机的围栏能力事实。
//! 管：围栏意图（`FencePlan` / `Grant` / `Access` / `Reach` / `NetPolicy` / `FenceBlocked` / `FenceRunPolicy`）、
//!   沙箱策略（`SandboxMode` / `call_lease`）、本机能力查询（`local_relay_available` 与落不出去时的原因 id `local_relay_reason`）。
//! 不管：描述符的构造与判据（在 `contracts/fence` 与 `domain/fence`）；围栏的执行（在 `detail/confine`）。
//! 联动：能力侧经本面取契约；内核内部直接取 `contracts::fence` / `domain::fence`，不绕本面。

// 围栏意图是内核对外契约的一部分：
// 部分条目眼下只有内核内部与测试用（内部直取机制），不在出口删掉——出口少一个，契约就悄悄漂了。
#[allow(unused_imports)]
pub use crate::kernel::contracts::fence::{
    Access, FenceBlocked, FencePlan, FenceRunPolicy, Grant, LINUX_READ_ONLY_BASELINE,
    LINUX_WRITABLE_BASELINE, NetPolicy, Reach,
};
pub use crate::kernel::detail::confine::{local_relay_available, local_relay_reason};
pub use crate::kernel::domain::fence::{FenceAuthority, SandboxMode, call_lease};
