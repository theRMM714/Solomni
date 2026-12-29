//! 目的：声明 Linux 平台围栏真机验收目标（L3）。
//! 管：probe 与 probes 的挂载；本目标在任意宿主上都编译（非 Linux 用例按 `ignore` 跳过），
//!     好让别的主机的 `cargo clippy --all-targets` 也能看见这份代码。
//! 不管：其它平台与跨平台断言。
//! 联动：src/guard/、rules/testing/levels.md。

#[path = "../helpers/probe.rs"]
mod probe;

#[path = "../helpers/fence_contract.rs"]
mod fence_contract;

mod probes;
