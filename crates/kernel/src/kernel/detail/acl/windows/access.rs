//! 目的：当前进程对该对象有没有写 DACL 的资格——属主判断、AccessCheck 预检、模拟令牌与句柄/内存收尾。
//! 管：owner_is_current_user / can_write_dacl / current_user_sid 与 Impersonation、CloseOnDrop、LocalFreeOnDrop。
//! 不管：实际授权与撤权（grant.rs）、授权后的核对（verify.rs）。
//! 联动：prepare_fence 在授权前用 can_write_dacl 预检；预检与真实授权同一把尺子。

use super::scan::is_sid_text;
use super::*;
use std::path::Path;
use windows_sys::Win32::Foundation::{CloseHandle, HANDLE, LocalFree};
use windows_sys::Win32::Security::Authorization::GetNamedSecurityInfoW;
use windows_sys::Win32::Security::{
    ACL, AccessCheck, DACL_SECURITY_INFORMATION, GENERIC_MAPPING, GROUP_SECURITY_INFORMATION,
    GetTokenInformation, ImpersonateSelf, OWNER_SECURITY_INFORMATION, PRIVILEGE_SET,
    PSECURITY_DESCRIPTOR, PSID, RevertToSelf, SecurityImpersonation, TOKEN_QUERY, TOKEN_USER,
    TokenUser,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, OpenProcessToken, OpenThreadToken,
};

/// 目的：目录属主是不是当前用户（能写 DACL 的充分条件；不判显式 WRITE_DAC ACE）。
pub(crate) fn owner_is_current_user(path: &Path) -> Result<bool, String> {
    let me = current_user_sid()?;
    if !is_sid_text(&me) {
        return Ok(false);
    }
    let w = wide(path);
    let mut owner: PSID = std::ptr::null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    // SAFETY: w 是 wide() 产的 NUL 结尾 UTF-16 路径，调用期间存活；owner 与 sd 是有效栈上出参，其余出参按约定给空。
    // 成功时系统以 LocalAlloc 分配 SD、owner 指向其内部，故下方先把 owner 转成文本再释放 SD。
    let rc = unsafe {
        GetNamedSecurityInfoW(
            w.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION,
            &mut owner,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            &mut sd,
        )
    };
    if rc != 0 {
        return Err(format!("错误码 {}", rc));
    }
    let owner_text = sid_to_string(owner);
    // SAFETY: rc == 0 保证 sd 是 GetNamedSecurityInfoW 以 LocalAlloc 分配的非空指针；owner 文本已复制进 String，
    // 此处是唯一一次释放，释放后不再触碰 owner 与 sd。
    unsafe {
        LocalFree(sd as _);
    }
    Ok(is_sid_text(&owner_text) && owner_text == me)
}

/// 目的：当前进程能不能写这个对象的 DACL（READ_CONTROL | WRITE_DAC）——预检与真实授权同一把尺子。
/// 约束：AccessCheck 要模拟令牌（进程令牌会错误 1309）；SD 必须带 owner/group/DACL（只给 DACL 会错误 1338）。
pub(crate) fn can_write_dacl(path: &Path) -> Result<bool, String> {
    let _imp = Impersonation::begin()?;
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: GetCurrentThread() 是当前线程伪句柄，恒有效；token 是有效栈上出参。
    // Impersonation::begin 已成功让线程带上模拟令牌，此处才拿得到线程令牌；成功后由 CloseOnDrop 关闭。
    if unsafe { OpenThreadToken(GetCurrentThread(), TOKEN_QUERY, 0, &mut token) } == 0 {
        return Err(format!(
            "打开线程令牌失败：{}",
            std::io::Error::last_os_error()
        ));
    }
    let _token = CloseOnDrop(token);
    let mut owner: PSID = std::ptr::null_mut();
    let mut group: PSID = std::ptr::null_mut();
    let mut dacl: *mut ACL = std::ptr::null_mut();
    let mut sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
    let w = wide(path);
    // SAFETY: w 是 NUL 结尾 UTF-16 路径且调用期间存活；owner/group/dacl/sd 均为有效栈上出参，sacl 按约定给空。
    // 成功后 SD 由 LocalFreeOnDrop 持有；owner/group/dacl 指向 SD 内部，AccessCheck 用完前不释放。
    let rc = unsafe {
        GetNamedSecurityInfoW(
            w.as_ptr(),
            SE_FILE_OBJECT,
            OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
            &mut owner,
            &mut group,
            &mut dacl,
            std::ptr::null_mut(),
            &mut sd,
        )
    };
    if rc != 0 {
        return Err(format!(
            "读安全描述符失败（{}）：错误码 {}",
            path.display(),
            rc
        ));
    }
    let _sd = LocalFreeOnDrop(sd);
    let mapping = GENERIC_MAPPING {
        GenericRead: FILE_GENERIC_READ,
        GenericWrite: FILE_GENERIC_WRITE,
        GenericExecute: FILE_GENERIC_EXECUTE,
        GenericAll: FILE_ALL_ACCESS,
    };
    let mut privileges = vec![0u8; 1024];
    let mut len = privileges.len() as u32;
    let mut granted: u32 = 0;
    let mut status: i32 = 0;
    // SAFETY: sd 与 token 分别由 LocalFreeOnDrop / CloseOnDrop 持有，调用期间有效；mapping 是栈上只读入参，
    // len/granted/status 是有效栈上出参。privileges 缓冲 1024 字节，足够 PRIVILEGE_SET 及其特权数组，
    // len 初始化为缓冲长度，AccessCheck 至多写 len 字节；缓冲来自全局分配器（Windows 堆按 ≥8 字节对齐），
    // 满足 PRIVILEGE_SET 的 4 字节对齐要求。
    let ok = unsafe {
        AccessCheck(
            sd,
            token,
            READ_CONTROL | WRITE_DAC,
            &mapping,
            privileges.as_mut_ptr() as *mut PRIVILEGE_SET,
            &mut len,
            &mut granted,
            &mut status,
        )
    };
    if ok == 0 {
        return Err(format!(
            "AccessCheck 失败：{}",
            std::io::Error::last_os_error()
        ));
    }
    Ok(status != 0 && granted & (READ_CONTROL | WRITE_DAC) == (READ_CONTROL | WRITE_DAC))
}

/// 目的：模拟当前用户拿线程令牌，离开作用域时一定还原（失败路径也不把线程留在模拟态）。
struct Impersonation;

impl Impersonation {
    fn begin() -> Result<Impersonation, String> {
        // SAFETY: ImpersonateSelf 无指针入参，只按当前进程令牌复制出线程模拟令牌；成功后由 Drop 的 RevertToSelf 还原。
        if unsafe { ImpersonateSelf(SecurityImpersonation) } == 0 {
            return Err(format!(
                "模拟当前用户失败：{}",
                std::io::Error::last_os_error()
            ));
        }
        Ok(Impersonation)
    }
}

impl Drop for Impersonation {
    fn drop(&mut self) {
        // SAFETY: RevertToSelf 无入参；Impersonation 只在 ImpersonateSelf 成功后构造，Drop 恰好还原一次。
        unsafe { RevertToSelf() };
    }
}

/// 目的：句柄离开作用域即关闭。
struct CloseOnDrop(HANDLE);

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        // SAFETY: 句柄来自成功的 OpenThreadToken，CloseOnDrop 独占持有，Drop 时关闭恰好一次。
        unsafe { CloseHandle(self.0) };
    }
}

/// 目的：安全描述符离开作用域即释放。
struct LocalFreeOnDrop(PSECURITY_DESCRIPTOR);

impl Drop for LocalFreeOnDrop {
    fn drop(&mut self) {
        // SAFETY: 指针来自成功的 GetNamedSecurityInfoW（LocalAlloc 分配），LocalFreeOnDrop 独占持有，Drop 时释放恰好一次。
        unsafe { LocalFree(self.0 as _) };
    }
}

/// 目的：当前进程令牌里的用户 SID。
fn current_user_sid() -> Result<String, String> {
    use windows_sys::Win32::Foundation::HANDLE;
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: GetCurrentProcess() 是当前进程伪句柄，恒有效；token 是有效栈上出参，成功后由本函数负责关闭。
    let opened = unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) };
    if opened == 0 {
        return Err("打开进程令牌失败".to_string());
    }
    let mut len = 0u32;
    // SAFETY: token 来自成功的 OpenProcessToken 且尚未关闭；缓冲给空、长度给 0 是 API 约定的尺寸探测用法，
    // 预期以 ERROR_INSUFFICIENT_BUFFER 失败并把所需字节数写回 len；len 是有效栈上出参。
    unsafe {
        GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut len);
    }
    if len == 0 {
        // SAFETY: token 来自成功的 OpenProcessToken；此错误分支提前返回，关闭恰好一次，不与正常路径的关闭重复。
        unsafe {
            CloseHandle(token);
        }
        return Err("读取令牌用户失败".to_string());
    }
    let mut buf = vec![0u8; len as usize];
    let read =
        // SAFETY: buf 按尺寸探测给出的 len 分配，足够容纳 TOKEN_USER 及其后随的 SID；token 仍有效，len 是有效出参。
        // 缓冲来自全局分配器（Windows 堆按 ≥8 字节对齐），满足 TOKEN_USER 的指针对齐要求。
        unsafe { GetTokenInformation(token, TokenUser, buf.as_mut_ptr() as *mut _, len, &mut len) };
    // SAFETY: token 来自成功的 OpenProcessToken；len==0 分支已提前返回并关闭，走到这里只关闭这一次。
    unsafe {
        CloseHandle(token);
    }
    if read == 0 {
        return Err("读取令牌用户失败".to_string());
    }
    // SAFETY: read != 0 保证 GetTokenInformation 已把 TOKEN_USER 写进 buf，len 不小于结构体尺寸；
    // Windows 堆分配按 ≥8 字节对齐，满足 TOKEN_USER 的指针对齐；User.Sid 指向 buf 内部，
    // sid_to_string 在 buf 存活期内把它复制成 String，引用不外泄。
    let user = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    Ok(sid_to_string(user.User.Sid))
}
