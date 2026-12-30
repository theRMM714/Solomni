#![cfg(windows)]
//! 目的：声明 Windows 的 AppContainer 文件系统/网络围栏与 Job Object 进程树围栏真机验收目标（L3）。
//! 管：probe 与 probes 的挂载。
//! 不管：其它平台与跨平台断言；本目标只在 Windows 上编译（`probes/capability.rs` 直接调 Win32 API）。
//! 联动：src/guard/。

#[path = "../helpers/probe.rs"]
mod probe;

#[path = "../helpers/fence_contract.rs"]
#[allow(
    dead_code,
    reason = "Windows 目标只消费长驻服务契约，其余共享契约供 Linux/macOS 目标使用"
)]
mod fence_contract;

mod probes;
