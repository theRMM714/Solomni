//! 目的：`procs` 的 Windows 后端——作业对象、进程创建时间与 `taskkill`。
//! 管：父死子亡的绑定、身份判据、存活探测与连树终止、对账的身份结论。
//! 不管：账本读写与对账流程（在门面）；命令行标记（Unix 的判据）。
//! 联动：由 `crates/kernel/src/kernel/detail/procs.rs` 按平台选中。

use super::*;
use std::process::Command;

/// 目的：Windows 不需要在 spawn 前配置进程树（作业对象在 spawn 后绑定）。
pub(super) fn guard(_cmd: &mut Command) {}

/// 目的：Windows 直接起进程（作业对象与发起线程无关）。
pub(super) fn spawn(mut cmd: Command) -> std::io::Result<Child> {
    cmd.spawn()
}

/// 目的：把刚起的子进程绑到本进程的作业对象上（核心一死，它们跟着死）。
pub(super) fn bind(child: &Child) -> Result<(), String> {
    use std::os::windows::io::AsRawHandle;
    assign(child.as_raw_handle())
}

/// 目的：本进程唯一的作业对象（0 = 建不起来；只建一次，核心一死句柄一关，里面的进程跟着死）。
fn job_object() -> usize {
    use std::sync::OnceLock;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::JobObjects::{
        CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JobObjectExtendedLimitInformation, SetInformationJobObject,
    };
    static JOB: OnceLock<usize> = OnceLock::new();
    // SAFETY: CreateJobObjectW 两参均可空（默认安全属性、匿名对象），返回句柄已查空；
    //   JOBOBJECT_EXTENDED_LIMIT_INFORMATION 全为整数字段，全零是合法位模式，按 JobObjectExtendedLimitInformation
    //   类以 &info 与 size_of 传入，指针/大小/类三者匹配，内核同步读取；句柄存入 OnceLock 活到进程结束
    //   （KILL_ON_JOB_CLOSE 要求句柄常开，进程退出时系统关闭并收掉组内进程）；设置失败路径先 CloseHandle 再返回 0，不泄漏。
    *JOB.get_or_init(|| unsafe {
        let h = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
        if h.is_null() {
            return 0;
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        let ok = SetInformationJobObject(
            h,
            JobObjectExtendedLimitInformation,
            &info as *const _ as *const std::ffi::c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 {
            // SAFETY: h 是 CreateJobObjectW 成功开出的有效句柄；设置失败后本函数不再使用它，恰好关闭一次避免泄漏。
            CloseHandle(h);
            return 0;
        }
        h as usize
    })
}

/// 目的：把一个进程句柄绑进作业对象；系统按句柄的访问权决定成败。
/// 约束：拆出来是为了让失败分支可注入——传一个只带查询权的句柄就能造出真实失败。
pub(crate) fn assign(process: *mut std::ffi::c_void) -> Result<(), String> {
    use windows_sys::Win32::System::JobObjects::AssignProcessToJobObject;
    let job = job_object();
    if job == 0 {
        return Err("建作业对象失败（子进程不会被作业兜底）".to_string());
    }
    // SAFETY: job 非 0 已检查，是 OnceLock 里活到进程结束的有效作业句柄；process 由调用方传入（bind 传 Child 的
    //   原始句柄，测试故意传只带查询权的句柄造失败）；Win32 按句柄访问权校验，权不够只返回 0 报错，不构成 UB。
    if unsafe { AssignProcessToJobObject(job as *mut _, process) } == 0 {
        return Err("把子进程绑进作业对象失败".to_string());
    }
    Ok(())
}

/// 目的：进程创建时间（FILETIME）——对账时用它区分「还是我们那一个」与「pid 被复用」。
pub(super) fn created(pid: u32) -> Option<u64> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: OpenProcess 失败回 null 已检查；四个 FILETIME 全零初始化（各两个 u32，合法位模式），&mut 独占可写，
    //   GetProcessTimes 只需 PROCESS_QUERY_LIMITED_INFORMATION（与打开权一致）；h 在每条开出路径上恰好
    //   CloseHandle 一次后才返回。
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            return None;
        }
        let mut birth: FILETIME = std::mem::zeroed();
        let mut exit: FILETIME = std::mem::zeroed();
        let mut kernel: FILETIME = std::mem::zeroed();
        let mut user: FILETIME = std::mem::zeroed();
        let ok = GetProcessTimes(h, &mut birth, &mut exit, &mut kernel, &mut user);
        CloseHandle(h);
        if ok == 0 {
            return None;
        }
        Some(((birth.dwHighDateTime as u64) << 32) | birth.dwLowDateTime as u64)
    }
}

/// 目的：Windows 由作业对象兜底，不需要额外的守门进程。
pub(super) fn watch(_child: &Child) -> Result<(), String> {
    Ok(())
}

/// 目的：Windows 没有守门进程模式；真被调起时如实报错。
pub(super) fn watchdog_serve(_parent: u32, _child: u32) -> i32 {
    eprintln!("[进程] 守门进程只在 macOS 上存在：Windows 走作业对象");
    2
}

/// 目的：用 `OpenProcess` + `GetExitCodeProcess` 判活；打不开时按错误码分出「已不在」与「判不了」。
/// 约束：`ERROR_ACCESS_DENIED` 是唯一算「判不了」的错误码——其余错误说明这个 pid 已经不存在。
pub(super) fn presence(pid: u32) -> Presence {
    use windows_sys::Win32::Foundation::{CloseHandle, STILL_ACTIVE};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: OpenProcess 失败回 null 已检查（该分支无句柄可关）；code 初始 0，&mut code 独占可写，
    //   GetExitCodeProcess 只需 PROCESS_QUERY_LIMITED_INFORMATION；h 在开出后恰好 CloseHandle 一次。
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h.is_null() {
            const ERROR_ACCESS_DENIED: i32 = 5;
            let err = std::io::Error::last_os_error().raw_os_error().unwrap_or(0);
            return if err == ERROR_ACCESS_DENIED {
                Presence::Unknown
            } else {
                Presence::Dead
            };
        }
        let mut code: u32 = 0;
        let ok = GetExitCodeProcess(h, &mut code);
        CloseHandle(h);
        if ok != 0 && code == STILL_ACTIVE as u32 {
            Presence::Live
        } else {
            Presence::Dead
        }
    }
}

/// 目的：用 `taskkill /T /F` 连整棵树收掉。
pub(super) fn terminate(pid: u32) -> Result<(), String> {
    let out = Command::new("taskkill")
        .args(["/PID", &pid.to_string(), "/T", "/F"])
        .output()
        .map_err(|e| format!("taskkill 起不来：{}", e))?;
    if out.status.success() {
        return Ok(());
    }
    Err(format!(
        "taskkill 失败：{}",
        String::from_utf8_lossy(&out.stderr).trim()
    ))
}

/// 目的：对账的身份结论——创建时间对得上才是我们的；账上没有创建时间就只报不动手。
pub(super) fn ownership(entry: &Entry) -> Ownership {
    match (entry.created, created(entry.pid)) {
        (Some(expected), Some(actual)) if expected == actual => Ownership {
            ours: true,
            keep_alive: false,
        },
        (Some(_), Some(_)) => Ownership {
            ours: false,
            keep_alive: false,
        },
        (Some(_), None) => Ownership {
            ours: false,
            keep_alive: false,
        },
        (None, _) => Ownership {
            ours: false,
            keep_alive: true,
        },
    }
}
