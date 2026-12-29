//! 目的：同一条落点上的「复查 — 写 — 回滚」串行化：按路径命名的跨进程互斥体。
//! 管：PathGate::enter 按落点路径拿一把命名互斥体（进程内与进程外是同一把），离开作用域即释放。
//! 不管：要不要写 ACL、台账怎么记（在 journal.rs），也不管台账锁（在 store.rs）。
//! 联动：journal 的 grant_one_journaled / grant_machine_journaled 在复查前拿、写完或回滚后放；
//!   锁序是「台账锁（claim / abort 的短事务）→ 路径锁」，两把锁从不嵌套。

use std::path::Path;

use crate::kernel::contracts::note::{Note, codes};
use crate::kernel::domain::render::render;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows_sys::Win32::System::Threading::{CreateMutexW, ReleaseMutex, WaitForSingleObject};

/// 目的：等另一处授权让出的上限。整树重算在真机上可以到分钟级，但卡死的进程不该让后来者无限等。
const WAIT_MS: u32 = 300_000;

/// 目的：一条落点的互斥门。持有时别的进程对同一落点只能在复查之前排队。
/// 约束：只罩「复查 + 写」这一段；台账事务不在这把锁里面（见文件头的锁序）。
pub(crate) struct PathGate {
    handle: HANDLE,
}

impl PathGate {
    /// 目的：拿住这条落点的门；调用方在「复查 ACE 是否够用 → 写 → 写后核对」整段持有。
    /// 错误：建不出命名互斥体、或等待超过 WAIT_MS（多半是持有者卡死）时返回原因。
    /// 约束：WAIT_ABANDONED 视为已拿到——上一个持有者中途死了，ACE 的实际状态交给调用方的复查如实判断。
    pub(crate) fn enter(path: &Path) -> Result<PathGate, String> {
        let name = mutex_name(path);
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: wide 是 NUL 结尾的 UTF-16 互斥体名，调用期间存活；安全属性传 null 为契约允许，
        // bInitialOwner=0 表示创建时不持有。返回句柄先查空指针，非空才进入等待。
        let handle = unsafe { CreateMutexW(std::ptr::null(), 0, wide.as_ptr()) };
        if handle.is_null() {
            return Err(render(
                &Note::error(codes::FENCE_GATE_MUTEX_FAILED)
                    .arg("name", name)
                    .arg("detail", std::io::Error::last_os_error()),
            ));
        }
        // SAFETY: handle 是上方刚创建、已排除空指针的互斥体句柄，等待期间保持打开；
        // WaitForSingleObject 只读句柄状态，WAIT_MS 给出超时上限。
        match unsafe { WaitForSingleObject(handle, WAIT_MS) } {
            WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(PathGate { handle }),
            other => {
                // SAFETY: handle 有效且未关闭；等待未成功即不持有互斥体，只需关句柄，此后不再使用。
                unsafe { CloseHandle(handle) };
                Err(render(
                    &Note::error(codes::FENCE_GATE_WAIT_TIMEOUT)
                        .arg("name", name)
                        .arg("wait", format!("{:#x}", other)),
                ))
            }
        }
    }
}

impl Drop for PathGate {
    fn drop(&mut self) {
        // SAFETY: enter 成功（WAIT_OBJECT_0 或 WAIT_ABANDONED）即本线程持有该互斥体，
        // Drop 恰好执行一次：先 ReleaseMutex 归还所有权再 CloseHandle，句柄此后不再使用。
        unsafe {
            ReleaseMutex(self.handle);
            CloseHandle(self.handle);
        }
    }
}

/// 目的：把落点路径变成互斥体名：同一条路径在两个进程里必须算出同一个名字。
/// 约束：先规范化（同一目录的 \\?\ 与盘符两种写法落到同一个键），再按大小写不敏感折叠。
fn mutex_name(path: &Path) -> String {
    let canonical = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let key = canonical.to_string_lossy().to_lowercase();
    // FNV-1a 64：名字要短、要稳定；哈希撞了只是多串行化，不会少写授权。
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("Local\\Solomni.Fence.Path.{:016x}", hash)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// 同一个落点的不同写法（带 .. 的路径、另一个进程看到的绝对路径）要算出同一个名字：
    /// 否则两侧各拿一把锁，等于没串。
    #[test]
    fn the_same_landing_gets_one_name() {
        let base = std::env::temp_dir().join(format!("solomni-gate-{}", std::process::id()));
        std::fs::create_dir_all(base.join("leaf")).expect("建探针目录");
        let outer = mutex_name(&base);
        let round_about = mutex_name(&base.join("leaf").join(".."));
        let inner = mutex_name(&base.join("leaf"));
        assert_eq!(outer, round_about, "带 .. 的写法要规范化到同一个落点");
        assert_ne!(outer, inner, "不同落点要用不同的门");
        std::fs::remove_dir_all(&base).ok();
    }

    /// 后到的一侧必须等前一侧放手：「复查 — 写 — 撤」不再交错的机制保证。
    #[test]
    fn a_second_gate_waits_for_the_first() {
        let base = std::env::temp_dir().join(format!("solomni-gate-wait-{}", std::process::id()));
        std::fs::create_dir_all(&base).expect("建探针目录");
        let (tx, rx) = mpsc::channel();
        let held = base.clone();
        let holder = std::thread::spawn(move || {
            let _gate = PathGate::enter(&held).expect("第一侧拿门");
            tx.send(()).expect("通知主线程已持门");
            std::thread::sleep(Duration::from_millis(150));
        });
        rx.recv().expect("第一侧已持门");
        let started = Instant::now();
        let _gate = PathGate::enter(&base).expect("第二侧拿门");
        let waited = started.elapsed();
        holder.join().expect("第一侧结束");
        assert!(
            waited >= Duration::from_millis(100),
            "第二侧要等第一侧放手（实际等了 {:?}）",
            waited
        );
        std::fs::remove_dir_all(&base).ok();
    }
}
