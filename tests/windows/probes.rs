//! 目的：挂载仅 Windows 可跑的探针。
//! 管：container / capability / ledger / profile_lock / reach / guest_image / https 子模块。
//! 不管：其它平台。
//! 联动：tests/windows/。

mod capability;
mod container;
mod guest_image;
mod ledger;
mod profile_lock;
mod reach;

#[path = "../helpers/https_probe.rs"]
mod https;
