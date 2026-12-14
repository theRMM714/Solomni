//! 目的：没有容器面的平台的容器面占位——这些平台上 `NetPolicy::Local` 落不出去，内部协议旗到这里就如实拒绝。
//! 管：`--fence-relay` 的如实拒绝（不假装有容器，也不静默退成「按断网档跑掉这次执行」）。
//! 不管：围栏本身（macOS 在 `confine/macos.rs`）、已落实中继的平台（Windows 在 `container/windows.rs`、Linux 在 `container/linux.rs`）。
//! 联动：`src/entry/args.rs` 把 `--fence-relay` 分派到当前平台的 `relay_entry`；拒绝的真正判据在
//!   `crates/kernel/src/kernel/detail/confine/job.rs`——`local_relay()` 为假时守门进程根本不会走到重入这一步。

use crate::kernel::contracts::fence::FENCE_FAILED;

/// 目的：本平台没有回环中继，收到旗就是上游判据漏了——如实拒绝并留下事实，不当成一次成功执行。
pub fn relay_entry(args: &[String]) -> i32 {
    eprintln!(
        "[中继] 本平台没有回环中继：收到 {} 个参数；这次调用没有执行。",
        args.len()
    );
    FENCE_FAILED
}
