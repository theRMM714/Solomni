//! 目的：Windows 容器 profile 的跨进程互斥——同一 profile 名的创建与删除在任意进程间串行。
//! 管：锁键（profile 名 → 锁文件名）、锁落点（本用户 Known Folder LOCALAPPDATA 下的产品锁目录）、有界等待的取得与释放。
//! 不管：profile 怎么建 / 怎么删（在 `container/windows.rs` 与 `ledger/windows/sweep.rs`）、台账锁与路径互斥体（在 `ledger/windows/store.rs` 与 `gate.rs`）、容器身份派生（在 `container/windows.rs`）。
//! 联动：`ensure_profile` 在锁内调 CreateAppContainerProfile；`ledger/windows/sweep.rs` 的 `delete_profile` 在锁内调 DeleteAppContainerProfile；锁只罩一次系统调用，绝不与台账锁嵌套。

use std::path::{Path, PathBuf};
use std::time::Duration;

/// 目的：等另一处建 / 删同一 profile 的上限——系统调用本身是毫秒到秒级；卡死的持有者不该让后来者无限等。
const PROFILE_LOCK_WAIT: Duration = Duration::from_secs(60);

/// 目的：profile 锁文件所在的本用户目录：`%LOCALAPPDATA%` 下的 `Solomni/fence/locks`。
/// 约束：AppContainer profile 是**每用户共享**的系统资源（跨登录会话、跨产品根都是同一份），
///   锁因此按用户落点，而不是放进某个产品根的 state 目录；也不能读 `LOCALAPPDATA` 环境变量——
///   守门进程的 `LOCALAPPDATA` 被改写到 agent 私有沙箱（`crates/kernel/src/kernel/detail/launch.rs` 的 `fence_env`），
///   必须向系统取当前用户的 Known Folder。
fn lock_dir() -> Result<PathBuf, String> {
    let base = known_local_app_data().ok_or_else(|| {
        "取不到本用户的 LOCALAPPDATA（Known Folder），容器 profile 锁无法落点".to_string()
    })?;
    Ok(base.join("Solomni").join("fence").join("locks"))
}

/// 目的：当前用户的 Known Folder LOCALAPPDATA（不读环境变量：守门进程里它被改写到私有沙箱）。
fn known_local_app_data() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt;
    use windows_sys::Win32::System::Com::CoTaskMemFree;
    use windows_sys::Win32::UI::Shell::{FOLDERID_LocalAppData, SHGetKnownFolderPath};
    let mut raw: *mut u16 = std::ptr::null_mut();
    // SAFETY: FOLDERID_LocalAppData 是静态 GUID；htoken 传 null 表示当前用户（文档允许）；&mut raw 是本地 out 参数；成功时 API 用 CoTaskMemAlloc 分配 NUL 结尾路径，下方用 CoTaskMemFree 恰好释放一次。
    let hr =
        unsafe { SHGetKnownFolderPath(&FOLDERID_LocalAppData, 0, std::ptr::null_mut(), &mut raw) };
    if hr < 0 || raw.is_null() {
        if !raw.is_null() {
            // SAFETY: raw 非空即 API 分配的块（失败也可能已写），尚未释放；此处释放一次，之后不再使用。
            unsafe { CoTaskMemFree(raw as *const std::ffi::c_void) };
        }
        return None;
    }
    // SAFETY: hr >= 0 且 raw 非空：raw 指向 API 分配的 NUL 结尾 UTF-16 串，从 raw 起顺序读到第一个 0 都在同一分配块内。
    let len = unsafe {
        let mut n = 0usize;
        while *raw.add(n) != 0 {
            n += 1;
        }
        n
    };
    // SAFETY: 上一步确认 raw[0..len] 是同一分配块内的有效 UTF-16 码元，且不含 NUL。
    let slice = unsafe { std::slice::from_raw_parts(raw, len) };
    let text = std::ffi::OsString::from_wide(slice);
    // SAFETY: raw 由 SHGetKnownFolderPath 用 CoTaskMemAlloc 分配，此处恰好释放一次；text 已拷贝，之后不再使用 raw。
    unsafe { CoTaskMemFree(raw as *const std::ffi::c_void) };
    Some(PathBuf::from(text))
}

/// 目的：profile 名 → 锁文件名：只由名字决定（Unicode 大小写折叠后 FNV-1a 64）——同名在任意进程算出同一个文件。
/// 返回：`profile-<16 位十六进制>.lock`。
/// 约束：哈希只用于收敛成定长文件名；撞了只是多串行化，不会少串。Windows 的 profile 名大小写不敏感，先折叠再算。
pub(crate) fn lock_name(profile: &str) -> String {
    let key = profile.to_lowercase();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("profile-{hash:016x}.lock")
}

/// 目的：一次 profile 锁的持有凭证；drop 即释放。
#[derive(Debug)]
pub(crate) struct ProfileLock {
    _file: std::fs::File,
}

/// 目的：在 `dir` 下按 profile 名拿跨进程独占锁（有界等待 `wait`）；返回的凭证 drop 即释放。
/// 错误：目录建不出、锁文件打不开、等待超时都如实返回原因（文案带 profile 名，便于定位）。
pub(crate) fn lock_in(dir: &Path, profile: &str, wait: Duration) -> Result<ProfileLock, String> {
    let path = dir.join(lock_name(profile));
    let file = solomni_fs::lock::lock_within(&path, wait, &format!("容器 profile（{profile}）"))?;
    Ok(ProfileLock { _file: file })
}

/// 目的：按 profile 名拿本用户的跨进程独占锁（锁落点在 `lock_dir`，等待上限 `PROFILE_LOCK_WAIT`）。
/// 错误：取不到本用户 Known Folder、建不出锁目录、等待超时都如实返回原因；不冒充 E_ACCESSDENIED。
pub(crate) fn lock_profile(profile: &str) -> Result<ProfileLock, String> {
    let dir = lock_dir()?;
    lock_in(&dir, profile, PROFILE_LOCK_WAIT)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 目的：锁键只由 profile 名决定：同名（大小写不同）同键、异名异键、形状固定。
    #[test]
    fn the_same_profile_gets_one_lock_name() {
        let one = lock_name("Solomni.Agent.0123456789abcdef");
        let again = lock_name("solomni.agent.0123456789ABCDEF");
        let other = lock_name("Solomni.Agent.0123456789abcdee");
        assert_eq!(one, again, "大小写不同的同一个 profile 名要落到同一把锁");
        assert_ne!(one, other, "不同 profile 名必须是不同的锁");
        assert!(
            one.starts_with("profile-") && one.ends_with(".lock") && one.len() == 29,
            "锁文件名要是定长、无路径成分的形状：{one}"
        );
    }

    /// 目的：同一把锁同一时刻只给一个持有者；等待有上限且如实报超时，释放后可再拿；异名互不阻塞。
    #[test]
    fn one_lock_serializes_the_same_profile_only() {
        let dir = std::env::temp_dir().join(format!("solomni-profile-lock-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("建锁测试目录");
        let first =
            lock_in(&dir, "Solomni.Agent.aaaa", Duration::from_millis(50)).expect("首把锁应当拿到");
        let err = lock_in(&dir, "solomni.agent.AAAA", Duration::from_millis(60))
            .expect_err("同名（大小写不同）第二把应当等不到");
        assert!(
            err.contains("超时") && err.contains("solomni.agent.AAAA"),
            "超时要如实说明且带 profile 名：{err}"
        );
        let other = lock_in(&dir, "Solomni.Agent.bbbb", Duration::from_millis(50));
        assert!(other.is_ok(), "不同 profile 不该互斥：{:?}", other.err());
        drop(first);
        let again = lock_in(&dir, "Solomni.Agent.aaaa", Duration::from_millis(1000));
        assert!(again.is_ok(), "释放后应当能再拿：{:?}", again.err());
        drop(again);
        drop(other);
        std::fs::remove_dir_all(&dir).ok();
    }
}
