//! 目的：挂载仅 Linux 可跑的探针。
//! 管：fence（文件围栏）与 guest_image（虚拟根产物）两个子模块。
//! 不管：其它平台。
//! 联动：tests/linux/。

mod fence;
mod guest_image;

#[path = "../helpers/https_probe.rs"]
mod https;
