//! 目的：`clock` 的 Unix 后端——系统本地时间（`localtime_r`），时区坏掉时退到 UTC。
//! 管：`now`（秒经 `localtime_r` 转本地民用时间，毫秒取同一瞬间的余数）。
//! 不管：时区数据库从哪来（系统提供）；夏令时的规则。
//! 联动：机制门面在 `crates/kernel/src/kernel/detail/clock.rs`。

use std::time::{SystemTime, UNIX_EPOCH};

pub(super) fn now() -> super::Local {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default();
    let secs = now.as_secs() as libc::time_t;
    let millis = now.subsec_millis();
    let mut tm = std::mem::MaybeUninit::<libc::tm>::zeroed();
    // SAFETY: secs 是本栈上存活的 time_t；tm 是本栈 MaybeUninit<libc::tm>，as_mut_ptr 指向
    // 足够容纳 tm 的可写内存；localtime_r 是线程安全变体，只写 *tm，返回 null 表示失败，由下方分支处理。
    let local = unsafe { libc::localtime_r(&secs, tm.as_mut_ptr()) };
    // SAFETY: 仅当 localtime_r 失败（返回 null，tm 可能未写）才调 gmtime_r，参数有效性同上；
    // 两者之一返回非空即已完整初始化 tm，assume_init 才成立；都失败则提前返回，不读未初始化值。
    let filled = unsafe {
        if local.is_null() && libc::gmtime_r(&secs, tm.as_mut_ptr()).is_null() {
            return super::Local {
                year: 1970,
                month: 1,
                day: 1,
                hour: 0,
                minute: 0,
                second: 0,
                millis,
            };
        }
        tm.assume_init()
    };
    super::Local {
        year: filled.tm_year + 1900,
        month: (filled.tm_mon + 1) as u32,
        day: filled.tm_mday as u32,
        hour: filled.tm_hour as u32,
        minute: filled.tm_min as u32,
        second: filled.tm_sec as u32,
        millis,
    }
}
