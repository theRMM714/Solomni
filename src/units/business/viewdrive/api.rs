//! 目的：视图盘单元的对外面——分配 / 清扫 / 释放、当前视图、路径编解码与字母预留。
//! 管：生命周期四步（`view_drive_begin` / `view_codec` / `view_drive_release` / `view_drive_sweep`）、
//!   `ViewDrive` 与挂载/回收（`active_view` / `ensure_view_drive` / `host_of` / `view_of` / `release_view_drive` / `sweep_view_drive`）、
//!   字母预留（`view_drive_enabled` / `view_drive_reserve_letter` 与 `ViewLetterChange`）。
//! 不管：盘符分配与记录台账的实现（在 detail/view_drive 与 detail/lifecycle）。
//! 联动：入口、守门进程与探针经本面取；围栏只读 `kernel::contracts::view` 的当前值。

#[allow(unused_imports)]
pub use crate::units::business::viewdrive::detail::lifecycle::{
    begin as view_drive_begin, codec as view_codec, enabled as view_drive_enabled,
    release as view_drive_release, reserve_letter as view_drive_reserve_letter,
    sweep as view_drive_sweep,
};
#[cfg(windows)]
#[allow(unused_imports)]
pub use crate::units::business::viewdrive::detail::view_drive::{
    ViewDrive, active_view, ensure_view_drive, host_of, release_view_drive, sweep_view_drive,
    view_of,
};
#[allow(unused_imports)]
pub use crate::units::business::viewdrive::domain::ViewLetterChange;
