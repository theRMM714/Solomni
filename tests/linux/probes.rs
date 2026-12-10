//! 目的：挂载仅 Linux 可跑的探针。
//! 管：fence（文件围栏）、relay（回环中继）、relay_restricted（内核拒绝建命名空间时的受限现场）与
//!   guest_image（虚拟根产物）四个子模块。
//! 不管：其它平台。
//! 联动：tests/linux/。

mod fence;
mod guest_image;
mod relay;
mod relay_restricted;

#[path = "../helpers/https_probe.rs"]
mod https;
