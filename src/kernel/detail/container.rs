//! 目的：容器身份与容器内启动——按一次围栏的 reach 派生容器身份，再在容器里拉起进程；回环中继的平台无关部分也住本机制。
//! 管：内部协议旗 `RELAY_FLAG`；Windows 侧的 AppContainer profile 与 SID、产品能力 SID、internetClient 能力、
//!   UTF-16 转换、system shell、kill-on-close job 对象、容器内启动。
//! 不管：授权与撤销（在 `acl`）、台账（在 `ledger`）、环境与程序名改写（在 `launch`）、策略（在 `confine::windows::prepare_fence`）、
//!   围栏档位该不该给（在 `confine`）。
//! 联动：由 `confine` 的平台后端在准备与执行时调用；容器名前缀也是 `--fence-clean` 认自己建过哪些 profile 的判据；
//!   `--fence-relay` 由 `src/entry/args.rs` 分派到当前平台的 `relay_entry`。

/// 目的：回环中继的内部协议旗——宿主用它重入自己的可执行文件，起容器侧的中继。
/// 约束：不进命令表、不进 `--help`；三平台共用同一个字面量，分派只有一处（`src/entry/args.rs`）。
pub(crate) const RELAY_FLAG: &str = "--fence-relay";

#[cfg(any(windows, target_os = "linux"))]
mod relay;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub(crate) use windows::*;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::*;
#[cfg(not(any(windows, target_os = "linux")))]
mod other;
#[cfg(not(any(windows, target_os = "linux")))]
pub(crate) use other::*;
