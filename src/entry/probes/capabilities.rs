//! 目的：本机围栏策略的能力清单（隐藏模式 --print-host-capabilities）——机器可读入口，不是用户功能。
//! 管：把「本机围栏」策略此刻声明的能力逐行打出来（一行一个稳定 id）。
//! 不管：清单怎么算（在 `units::business::tools::api::host_capabilities`，界面读的是同一份）。
//! 联动：由 `entry::args` 在取根前分派；探针据此核对「本机落不下去就不声明」（tests/linux/probes/relay_restricted.rs）。

/// 目的：逐行打印本机围栏策略声明的能力 id。
/// 约束：不在这里补任何判据——策略声明什么就打什么，否则机器可读入口会与界面各说一套。
pub fn print_host_capabilities() {
    for capability in crate::units::business::sandbox::api::host_capabilities() {
        println!("{}", capability.id());
    }
}
