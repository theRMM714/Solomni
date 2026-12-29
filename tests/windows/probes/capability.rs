//! 目的：能力 SID 的 OS 事实探针——自定义包能力 SID 声明进 AppContainer 令牌后，能不能满足只授给该能力的 ACE。
//! 管：DeriveCapabilitySidsFromName 派生、profile 与 SECURITY_CAPABILITIES 两处声明、带能力与不带能力的正反对照。
//! 不管：产品的授权策略、台账与撤销（在 crates/kernel/src/kernel/detail/confine/）。
//! 联动：tests/windows/probes.rs；node run-tests.js --fence-live。

use crate::probe::skip_unless_live;
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{CloseHandle, LocalFree};
use windows_sys::Win32::Security::Authorization::{
    BuildTrusteeWithSidW, ConvertSidToStringSidW, EXPLICIT_ACCESS_W, GRANT_ACCESS,
    SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID, TRUSTEE_IS_UNKNOWN, TRUSTEE_W,
};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeleteAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows_sys::Win32::Security::{
    ACL, CONTAINER_INHERIT_ACE, DACL_SECURITY_INFORMATION, DeriveCapabilitySidsFromName,
    GetTokenInformation, OBJECT_INHERIT_ACE, PROTECTED_DACL_SECURITY_INFORMATION, PSID,
    SECURITY_CAPABILITIES, SID_AND_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
};
use windows_sys::Win32::Storage::FileSystem::{
    FILE_ALL_ACCESS, FILE_GENERIC_EXECUTE, FILE_GENERIC_READ, FILE_READ_ATTRIBUTES,
};
use windows_sys::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess, INFINITE,
    InitializeProcThreadAttributeList, OpenProcessToken,
    PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES, PROCESS_INFORMATION, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, UpdateProcThreadAttribute, WaitForSingleObject,
};

/// 目的：本产品要用的能力名（派生成 S-1-15-3-*）；探针与生产必须用同一个名字才有意义。
const CAPABILITY_NAME: &str = "solomni.fence.baseline";
/// 目的：`SID_AND_ATTRIBUTES.Attributes` 的启用位（winnt.h 的 SE_GROUP_ENABLED）。
const SE_GROUP_ENABLED: u32 = 0x0000_0004;
/// 目的：文件对象（SetNamedSecurityInfoW 的对象类型）。
const SE_FILE_OBJECT: i32 = 1;
/// 目的：探针文件里的明文标记——读到它才算越过了能力边界。
const MARKER: &str = "CAPABILITY-ONLY-SECRET";

fn wide(s: &str) -> Vec<u16> {
    std::ffi::OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn wide_path(p: &Path) -> Vec<u16> {
    p.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// 目的：派生能力 SID 并给出它的文本形式（探针要断言它落在 S-1-15-3-* 这一段）。
/// 返回：(SID 存储, 文本)。存储由调用方 LocalFree。
fn derive_capability() -> Result<(Vec<u8>, String), String> {
    derive_named(CAPABILITY_NAME)
}

/// 目的：按能力名派生 SID（模块数据能力也要走同一条派生路径）。
fn derive_named(capability: &str) -> Result<(Vec<u8>, String), String> {
    let name = wide(capability);
    let mut groups: *mut PSID = std::ptr::null_mut();
    let mut group_count = 0u32;
    let mut caps: *mut PSID = std::ptr::null_mut();
    let mut cap_count = 0u32;
    // SAFETY: name 是 wide 构造的 NUL 结尾 UTF-16 串，活过调用；四个输出参数都是本地变量的独占
    // 可变引用。按 API 契约，成功时 caps/groups 各指向 LocalAlloc 的整块分配（指针数组与 SID
    // 数据同块），须整块 LocalFree；下方先检查 ok、空指针与计数，再解引用。
    let ok = unsafe {
        DeriveCapabilitySidsFromName(
            name.as_ptr(),
            &mut groups,
            &mut group_count,
            &mut caps,
            &mut cap_count,
        )
    };
    if ok == 0 || caps.is_null() || cap_count == 0 {
        return Err(format!(
            "DeriveCapabilitySidsFromName 失败（{capability}，ok={}，count={}）",
            ok, cap_count
        ));
    }
    // SAFETY: 上方已检查 ok != 0、caps 非空且 cap_count > 0；按契约 caps 指向含 cap_count 个
    // PSID 的数组，读第一个元素在界内；该 PSID 指向同一分配块内的 SID 数据，LocalFree 前一直有效。
    let first = unsafe { *caps };
    let text = sid_text(first)?;
    // 存储拷一份出来：原数组要整块 LocalFree，不能只留第一个指针。
    // SAFETY: first 是派生成功返回的合法 SID，GetLengthSid 只读其头部长度字段；SID 存储活到下方 LocalFree。
    let len = unsafe { windows_sys::Win32::Security::GetLengthSid(first) };
    let mut owned = vec![0u8; len as usize];
    // SAFETY: 源 first 是合法 SID，len 字节都在其分配内；目的 owned 是刚按 len 分配的 Vec、独占借用；
    // 两块分配互不重叠，拷贝长度恰为 len。
    unsafe { std::ptr::copy_nonoverlapping(first as *const u8, owned.as_mut_ptr(), len as usize) };
    // SAFETY: caps/groups 都是 DeriveCapabilitySidsFromName 按契约 LocalAlloc 的整块分配，各释放一次，
    // groups 先判空；文本与 owned 拷贝已取出，释放后不再使用这些指针。
    unsafe {
        LocalFree(caps as *mut c_void);
        if !groups.is_null() {
            LocalFree(groups as *mut c_void);
        }
    }
    Ok((owned, text))
}

/// 目的：SID → 文本（转换失败如实报错，不返回占位串）。
fn sid_text(sid: PSID) -> Result<String, String> {
    let mut raw: windows_sys::core::PWSTR = std::ptr::null_mut();
    // SAFETY: sid 是调用方传入的合法 SID、活过调用；raw 是本地输出指针。成功时 API 用 LocalAlloc
    // 分配 NUL 结尾宽串；失败或空指针在使用前已检查。
    if unsafe { ConvertSidToStringSidW(sid, &mut raw) } == 0 || raw.is_null() {
        return Err("ConvertSidToStringSidW 失败".to_string());
    }
    // SAFETY: raw 非空且指向 ConvertSidToStringSidW 分配的 NUL 结尾 UTF-16 串，扫到 NUL 必落在分配内；
    // from_raw_parts 的 n 个 u16 均已初始化、对齐由 LocalAlloc 保证；切片只在本块内使用，LocalFree 在其后。
    let text = unsafe {
        let mut n = 0usize;
        while *raw.add(n) != 0 {
            n += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(raw, n))
    };
    // SAFETY: raw 是 ConvertSidToStringSidW 用 LocalAlloc 分配的串，释放一次；文本已拷出，释放后不再使用。
    unsafe { LocalFree(raw as *mut c_void) };
    Ok(text)
}

/// 目的：当前用户的 SID（探针目录要留给宿主自己收拾，所以 DACL 里必须带上它）。
fn current_user() -> Result<Vec<u8>, String> {
    let mut token = std::ptr::null_mut();
    // SAFETY: GetCurrentProcess() 是恒有效的伪句柄（无需关闭）；对自己的进程令牌请求 TOKEN_QUERY
    // 恒被允许；token 是本地输出指针，成功后才使用。
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
        return Err("打开进程令牌失败".to_string());
    }
    let mut len = 0u32;
    // SAFETY: 尺寸查询惯用法：缓冲传空、长度传 0 是 API 明确支持的形态——调用以
    // ERROR_INSUFFICIENT_BUFFER 失败并把所需字节数写进 len，不写任何缓冲；token 已成功打开。
    unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut len) };
    if len == 0 {
        // SAFETY: token 是 OpenProcessToken 成功打开的句柄；本错误路径提前返回，句柄只在此关闭一次。
        unsafe { CloseHandle(token) };
        return Err("取令牌用户长度失败".to_string());
    }
    let mut buf = vec![0u8; len as usize];
    // SAFETY: token 仍有效（关闭在调用之后）；buf 是按查询所得 len 分配的 Vec，as_mut_ptr 可写
    // len 字节且独占借用；TokenUser 类契约保证写入的 TOKEN_USER（含自相对 SID）不超过 len。
    let ok = unsafe {
        GetTokenInformation(
            token,
            TokenUser,
            buf.as_mut_ptr() as *mut c_void,
            len,
            &mut len,
        )
    };
    // SAFETY: token 关闭一次；与 len==0 的错误分支互斥，不会双重关闭。
    unsafe { CloseHandle(token) };
    if ok == 0 {
        return Err("取令牌用户失败".to_string());
    }
    // SAFETY: ok != 0 已检查：按契约 buf 起始处已被完整写入 TOKEN_USER，其 Sid 指向 buf 内部
    // （自相对），buf 活到函数末尾且不再被改写；对齐由 Windows 堆保证（System 分配器走 HeapAlloc，
    // 对齐不低于 TOKEN_USER 所需的指针对齐）。
    let tu = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
    // SAFETY: tu.User.Sid 是 API 成功写入的合法 SID，位于仍存活的 buf 内；只读其长度字段。
    let n = unsafe { windows_sys::Win32::Security::GetLengthSid(tu.User.Sid) };
    let mut owned = vec![0u8; n as usize];
    // SAFETY: 源 SID 的 n 字节都在 buf 分配内；目的 owned 是刚按 n 分配的 Vec、独占借用；
    // 两块内存不重叠；buf 活过拷贝。
    unsafe {
        std::ptr::copy_nonoverlapping(tu.User.Sid as *const u8, owned.as_mut_ptr(), n as usize)
    };
    Ok(owned)
}

/// 目的：一条要写进 DACL 的授权（主体 + 权限位 + 继承位）。
struct Entry {
    sid: PSID,
    mask: u32,
    inherit: u32,
}

/// 目的：给一个路径写**受保护**的 DACL（切断父目录继承）——探针要确证「只有能力 SID 能读」，
///   就不能让 TEMP 上继承来的任何条目混进判据。
fn set_dacl(path: &Path, entries: &[Entry]) -> Result<(), String> {
    let mut eas: Vec<EXPLICIT_ACCESS_W> = Vec::new();
    for e in entries {
        // SAFETY: TRUSTEE_W 只有指针与整数字段，全零是合法位模式；随后即被 BuildTrusteeWithSidW
        // 与字段赋值覆盖。
        let mut trustee: TRUSTEE_W = unsafe { std::mem::zeroed() };
        // SAFETY: trustee 是独占借用的本地变量；e.sid 是合法 SID，存储由调用方持有、活过整个
        // set_dacl——API 只存指针不拷 SID，SID 必须活到 ACL 使用完毕。
        unsafe { BuildTrusteeWithSidW(&mut trustee, e.sid) };
        trustee.TrusteeForm = TRUSTEE_IS_SID;
        trustee.TrusteeType = TRUSTEE_IS_UNKNOWN;
        eas.push(EXPLICIT_ACCESS_W {
            grfAccessPermissions: e.mask,
            grfAccessMode: GRANT_ACCESS,
            grfInheritance: e.inherit,
            Trustee: trustee,
        });
    }
    let mut dacl: *mut ACL = std::ptr::null_mut();
    // SAFETY: eas 活过调用，as_ptr 按 EXPLICIT_ACCESS_W 对齐、可读 eas.len() 个元素，计数一致；
    // 旧 ACL 传空即新建；dacl 是本地输出指针。成功（rc==0 且非空，下方已检查）时返回 LocalAlloc
    // 的 ACL，用后 LocalFree。
    let rc =
        unsafe { SetEntriesInAclW(eas.len() as u32, eas.as_ptr(), std::ptr::null(), &mut dacl) };
    if rc != 0 || dacl.is_null() {
        return Err(format!("拼 ACL 失败（{}）：错误码 {}", path.display(), rc));
    }
    let w = wide_path(path);
    // SAFETY: w 是 NUL 结尾宽路径、活过调用；SE_FILE_OBJECT 与目标对象类型一致；dacl 是
    // SetEntriesInAclW 成功返回的合法 ACL（已检查）；owner/group/SACL 传空即不改，API 只在调用期间读输入。
    let rc = unsafe {
        SetNamedSecurityInfoW(
            w.as_ptr(),
            SE_FILE_OBJECT,
            DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            dacl,
            std::ptr::null_mut(),
        )
    };
    // SAFETY: dacl 由 SetEntriesInAclW LocalAlloc，释放一次；安全信息已写入，释放后不再使用。
    unsafe { LocalFree(dacl as *mut c_void) };
    if rc != 0 {
        return Err(format!("写 DACL 失败（{}）：错误码 {}", path.display(), rc));
    }
    Ok(())
}

/// 目的：建（或复用）一个 AppContainer profile，**按 with_capability 决定要不要声明能力**。
///   这是正反对照的唯一自变量之一：profile 侧的声明。
fn ensure_profile(name: &str, cap: Option<PSID>) -> Result<(), String> {
    let n = wide(name);
    let d = wide("Solomni 能力 SID 探针");
    let mut attr = cap.map(|sid| SID_AND_ATTRIBUTES {
        Sid: sid,
        Attributes: SE_GROUP_ENABLED,
    });
    let (ptr, count) = match attr.as_mut() {
        Some(a) => (a as *mut SID_AND_ATTRIBUTES, 1u32),
        None => (std::ptr::null_mut(), 0u32),
    };
    let mut sid: PSID = std::ptr::null_mut();
    // SAFETY: n/d 都是 NUL 结尾宽串、活过调用；能力数组要么是指向本地 attr 的指针配计数 1
    // （Sid 为调用方持有的合法能力 SID），要么空指针配计数 0；sid 是本地输出指针，非空时按契约
    // 为 LocalAlloc 分配（下方判空后 LocalFree）。
    let hr = unsafe {
        CreateAppContainerProfile(n.as_ptr(), n.as_ptr(), d.as_ptr(), ptr, count, &mut sid)
    };
    const E_ALREADY_EXISTS: i32 = 0x8007_00B7u32 as i32;
    if !sid.is_null() {
        // SAFETY: sid 非空已检查，是 CreateAppContainerProfile LocalAlloc 的 SID，释放一次。
        unsafe { LocalFree(sid) };
    }
    if hr >= 0 || hr == E_ALREADY_EXISTS {
        return Ok(());
    }
    Err(format!(
        "CreateAppContainerProfile 失败（0x{:08x}）",
        hr as u32
    ))
}

/// 目的：派生容器 SID（存储由调用方 LocalFree）。
fn container_sid(name: &str) -> Result<Vec<u8>, String> {
    let n = wide(name);
    let mut sid: PSID = std::ptr::null_mut();
    // SAFETY: n 是 NUL 结尾宽串、活过调用；sid 是本地输出指针；成功（hr>=0 且非空，下方已检查）
    // 时返回 LocalAlloc 的 SID。
    let hr = unsafe { DeriveAppContainerSidFromAppContainerName(n.as_ptr(), &mut sid) };
    if hr < 0 || sid.is_null() {
        return Err(format!("派生容器 SID 失败（0x{:08x}）", hr as u32));
    }
    // SAFETY: sid 是派生成功返回的合法 SID（已检查），存储活到下方 LocalFree。
    let len = unsafe { windows_sys::Win32::Security::GetLengthSid(sid) };
    let mut owned = vec![0u8; len as usize];
    // SAFETY: 源 SID 的 len 字节在其分配内；目的 owned 是按 len 新分配的 Vec、独占借用；两块内存不重叠。
    unsafe { std::ptr::copy_nonoverlapping(sid as *const u8, owned.as_mut_ptr(), len as usize) };
    // SAFETY: sid 由派生 API LocalAlloc，数据已拷出，释放一次后不再使用。
    unsafe { LocalFree(sid) };
    Ok(owned)
}

/// 目的：在容器里跑一条 cmd 命令，**能力数组由调用方给**（这是正反对照的另一个自变量：令牌侧的声明）。
/// 返回：进程退出码。stdio 直通，环境块给一个最小的白名单。
fn run(sid: PSID, caps: &[PSID], cwd: &Path, command: &str) -> Result<u32, String> {
    let mut attrs: Vec<SID_AND_ATTRIBUTES> = caps
        .iter()
        .map(|s| SID_AND_ATTRIBUTES {
            Sid: *s,
            Attributes: SE_GROUP_ENABLED,
        })
        .collect();
    let mut sc = SECURITY_CAPABILITIES {
        AppContainerSid: sid,
        Capabilities: if attrs.is_empty() {
            std::ptr::null_mut()
        } else {
            attrs.as_mut_ptr()
        },
        CapabilityCount: attrs.len() as u32,
        Reserved: 0,
    };
    let mut size = 0usize;
    // SAFETY: 尺寸查询惯用法：列表传空时 API 以 ERROR_INSUFFICIENT_BUFFER 失败并把所需字节数
    // 写进 size，不写任何缓冲；属性数 1 与后续初始化一致。
    unsafe { InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size) };
    let mut buffer = vec![0u8; size];
    let list = buffer.as_mut_ptr() as *mut c_void;
    // SAFETY: buffer 是按查询所得 size 分配的 Vec，list 指向其起始；Windows 堆分配的对齐
    // （不低于 MEMORY_ALLOCATION_ALIGNMENT）满足属性列表要求；属性数 1 与查询一致。初始化成功
    // 后列表须在用毕 DeleteProcThreadAttributeList（各返回路径都有）。
    if unsafe { InitializeProcThreadAttributeList(list, 1, 0, &mut size) } == 0 {
        return Err("InitializeProcThreadAttributeList 失败".to_string());
    }
    // SAFETY: list 已初始化成功；属性为 SECURITY_CAPABILITIES，lpValue 指向本地 sc、长度恰为
    // SECURITY_CAPABILITIES 大小，与该属性契约一致；sc、attrs 与各 SID 存储都活到 CreateProcessW
    // 之后（属性值在创建进程时才被消费）；不回取旧值（传空）。
    let ok = unsafe {
        UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize,
            &mut sc as *mut _ as *mut c_void,
            std::mem::size_of::<SECURITY_CAPABILITIES>(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        // SAFETY: list 初始化成功、尚未被消费；本错误路径提前返回前删除一次，buffer 仍存活。
        unsafe { DeleteProcThreadAttributeList(list) };
        return Err("UpdateProcThreadAttribute 失败".to_string());
    }
    // SAFETY: STARTUPINFOEXW 只有句柄/指针/整数字段，全零合法；cb 随即设为结构体大小，
    // 标准句柄与属性列表随后逐一填入。
    let mut si: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
    si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
    si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    // SAFETY: GetStdHandle 无指针参数，只按常量查询本进程标准句柄；无控制台时返回
    // NULL/INVALID_HANDLE_VALUE 也只是句柄值，不构成内存不安全。
    unsafe {
        si.StartupInfo.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
        si.StartupInfo.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE);
        si.StartupInfo.hStdError = GetStdHandle(STD_ERROR_HANDLE);
    }
    si.lpAttributeList = list;
    let shell = std::env::var("SystemRoot").unwrap_or_else(|_| "C:\\Windows".to_string());
    let shell_exe = PathBuf::from(shell).join("System32").join("cmd.exe");
    let cmdline = wide(&format!("\"{}\" /C {}", shell_exe.display(), command));
    let app = wide_path(&shell_exe);
    let dir = wide_path(cwd);
    // 环境块显式给：LOCALAPPDATA 缺了 CreateProcessW 直接报 os error 203
    //（与 crates/kernel/src/kernel/detail/launch.rs 的 fence_env 同一条约束）。
    let mut block: Vec<u16> = Vec::new();
    let mut push = |k: &str, v: &str| {
        block.extend(std::ffi::OsStr::new(k).encode_wide());
        block.push(u16::from(b'='));
        block.extend(std::ffi::OsStr::new(v).encode_wide());
        block.push(0);
    };
    for k in [
        "PATH",
        "PATHEXT",
        "SystemRoot",
        "WINDIR",
        "COMSPEC",
        "SYSTEMDRIVE",
    ] {
        if let Some(v) = std::env::var_os(k) {
            push(k, &v.to_string_lossy());
        }
    }
    let home = cwd.display().to_string();
    for k in ["LOCALAPPDATA", "USERPROFILE", "HOME", "TEMP", "TMP"] {
        push(k, &home);
    }
    block.push(0);
    // SAFETY: PROCESS_INFORMATION 只有句柄与整数字段，全零合法；创建成功时由 API 填充。
    let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    let mut cmd = cmdline;
    // SAFETY: app/dir 是 NUL 结尾宽串、block 是双 NUL 结尾的 UTF-16 环境块，都活过调用；
    // CreateProcessW 会写命令行缓冲，cmd 是独占的可变 Vec；EXTENDED_STARTUPINFO_PRESENT 与 si 的
    // STARTUPINFOEXW 形态、cb 大小、已初始化属性列表一致；CREATE_UNICODE_ENVIRONMENT 与 UTF-16
    // 环境块一致；属性列表引用的 sc/attrs/SID 均仍存活；pi 为本地输出，成功后两个句柄归本函数所有。
    let created = unsafe {
        CreateProcessW(
            app.as_ptr(),
            cmd.as_mut_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            1,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            block.as_ptr() as *const c_void,
            dir.as_ptr(),
            &si.StartupInfo,
            &mut pi,
        )
    };
    let err = std::io::Error::last_os_error();
    // SAFETY: list 初始化成功且 CreateProcessW 已消费完毕（无论成败），删除一次；buffer 仍存活。
    unsafe { DeleteProcThreadAttributeList(list) };
    if created == 0 {
        return Err(format!("CreateProcessW 失败：{}", err));
    }
    let mut code = 1u32;
    // SAFETY: created != 0 已检查：pi 的两个句柄是 CreateProcessW 交给本函数的有效句柄；
    // 等待与取退出码只读进程对象，code 是本地输出；两个句柄各关闭一次，此后不再使用。
    unsafe {
        WaitForSingleObject(pi.hProcess, INFINITE);
        GetExitCodeProcess(pi.hProcess, &mut code);
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
    }
    Ok(code)
}

/// 目的：探针目录（用后即删，不在本机留痕）。
fn scratch() -> PathBuf {
    // 用例并行跑：每次调用给独立目录，否则一个用例收尾会删掉另一个的探针根。
    static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
    let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "solomni-capability-probe-{}-{}",
        std::process::id(),
        n
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("建探针目录");
    dir
}

/// 目的：【真机·OS 事实】自定义包能力 SID 能不能当授权主体用。
///   正向：只授给能力 SID 的文件，声明了该能力的容器读得到。
///   反向：同一个文件，**不声明**该能力的容器读不到（两个容器 SID 都在 work 上有写权，
///   所以「读不到」只能归因于能力，不是归因于进程没起来或 cwd 进不去）。
/// 会创建 AppContainer profile 与写目录 ACL（改本机状态），只在 --fence-live 下跑。
#[test]
fn capability_sid_is_grantable_and_not_blanket() {
    if skip_unless_live("capability_sid_is_grantable_and_not_blanket") {
        return;
    }
    let (cap, cap_text) = derive_capability().expect("派生能力 SID");
    assert!(
        cap_text.starts_with("S-1-15-3-"),
        "能力 SID 应落在 S-1-15-3-* 段，实际 {}",
        cap_text
    );
    eprintln!("[诊断] 能力名 {} → {}", CAPABILITY_NAME, cap_text);
    let cap_sid = cap.as_ptr() as PSID;
    let user = current_user().expect("取当前用户 SID");
    let user_sid = user.as_ptr() as PSID;

    let base = scratch();
    let probe = base.join("probe");
    std::fs::create_dir_all(&probe).expect("建探针根");
    let with_name = format!("Solomni.Probe.Cap.With.{}", std::process::id());
    let without_name = format!("Solomni.Probe.Cap.Without.{}", std::process::id());
    let result =
        std::panic::catch_unwind(|| run_case(&probe, cap_sid, user_sid, &with_name, &without_name));
    // 无论断言成败都要收尾：profile 与目录都不留在本机。
    // SAFETY: wide 临时 Vec 是 NUL 结尾宽串，活到整条语句结束（覆盖调用）；只删本探针建的 profile。
    let _ = unsafe { DeleteAppContainerProfile(wide(&with_name).as_ptr()) };
    // SAFETY: 同上：NUL 结尾宽串临时值活过调用；只删本探针建的 profile。
    let _ = unsafe { DeleteAppContainerProfile(wide(&without_name).as_ptr()) };
    let _ = std::fs::remove_dir_all(&base);
    if let Err(e) = result {
        std::panic::resume_unwind(e);
    }
}

/// 目的：正反对照的主体（与收尾分开，保证 panic 也能清理）。
fn run_case(probe: &Path, cap_sid: PSID, user_sid: PSID, with_name: &str, without_name: &str) {
    ensure_profile(with_name, Some(cap_sid)).expect("建带能力的 profile");
    ensure_profile(without_name, None).expect("建不带能力的 profile");
    let with_sid = container_sid(with_name).expect("派生带能力容器 SID");
    let without_sid = container_sid(without_name).expect("派生不带能力容器 SID");
    let with_ptr = with_sid.as_ptr() as PSID;
    let without_ptr = without_sid.as_ptr() as PSID;

    // 先写 ACE 再填充：secret.txt 建出来就只带能力 SID 那一条继承 ACE。
    // 两个容器 SID 在 probe 上只拿读属性（够解析 cwd），不拿内容读——内容读只来自能力。
    set_dacl(
        probe,
        &[
            Entry {
                sid: user_sid,
                mask: FILE_ALL_ACCESS,
                inherit: OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
            },
            Entry {
                sid: cap_sid,
                mask: FILE_GENERIC_READ | FILE_GENERIC_EXECUTE,
                inherit: OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
            },
            Entry {
                sid: with_ptr,
                mask: FILE_READ_ATTRIBUTES,
                inherit: 0,
            },
            Entry {
                sid: without_ptr,
                mask: FILE_READ_ATTRIBUTES,
                inherit: 0,
            },
        ],
    )
    .expect("写探针根 DACL");
    let secret = probe.join("secret.txt");
    std::fs::write(&secret, MARKER).expect("写探针明文");
    let work = probe.join("work");
    std::fs::create_dir_all(&work).expect("建容器工作目录");
    set_dacl(
        &work,
        &[
            Entry {
                sid: user_sid,
                mask: FILE_ALL_ACCESS,
                inherit: OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
            },
            Entry {
                sid: with_ptr,
                mask: FILE_ALL_ACCESS,
                inherit: OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
            },
            Entry {
                sid: without_ptr,
                mask: FILE_ALL_ACCESS,
                inherit: OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
            },
        ],
    )
    .expect("写工作目录 DACL");

    let command = "type ..\\secret.txt > out.txt 2>&1";
    let read_out = |name: &str| std::fs::read_to_string(work.join(name)).unwrap_or_default();

    // 先确证两个容器都真的起来了、且写得了自己的工作目录：否则后面的「读不到」是假结论。
    for (label, sid, caps) in [
        ("with", with_ptr, vec![cap_sid]),
        ("without", without_ptr, Vec::new()),
    ] {
        let alive = format!("echo alive > alive-{}.txt 2>&1", label);
        let code = run(sid, &caps, &work, &alive).expect("容器应当能启动");
        let got = read_out(&format!("alive-{}.txt", label));
        eprintln!(
            "[诊断] {}容器写工作目录：exit={} 拿到 {:?}；work 条目 {:?}",
            label,
            code,
            got.trim(),
            std::fs::read_dir(&work)
                .map(|it| it
                    .flatten()
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .collect::<Vec<_>>())
                .unwrap_or_default()
        );
        assert!(
            code == 0 && got.contains("alive"),
            "{}容器必须真的起来且写得了工作目录（exit={}，拿到 {:?}）",
            label,
            code,
            got.trim()
        );
    }

    // 正向：声明了能力的容器应当读得到只授给该能力的文件。
    let code = run(with_ptr, &[cap_sid], &work, command).expect("带能力容器应当能启动");
    let got = read_out("out.txt");
    eprintln!(
        "[诊断] 带能力容器读能力专属文件：exit={} 拿到 {:?}",
        code,
        got.trim()
    );
    assert!(
        code == 0 && got.contains(MARKER),
        "声明了能力 SID 的容器要读得到只授给该能力的文件（exit={}，拿到 {:?}）：能力 SID 不能当授权主体用，方案要回退",
        code,
        got.trim()
    );

    // 反向：不声明能力的容器读不到（上面已确证它写得进 work，所以差异只能归因于能力）。
    let _ = std::fs::remove_file(work.join("out.txt"));
    let code = run(without_ptr, &[], &work, command).expect("不带能力容器应当能启动");
    let got = read_out("out.txt");
    assert!(
        !got.contains(MARKER),
        "不声明该能力的容器不该读得到（exit={}，拿到 {:?}）：授权面没有收窄到本产品",
        code,
        got.trim()
    );
    eprintln!(
        "[诊断] 能力 SID 正反对照成立：带能力读得到、不带能力读不到（exit={}）",
        code
    );
}

/// 目的：【真机·OS 事实】模块数据能力能不能只在**令牌**里声明（profile 只列产品基线），
///   以及同一令牌能否同时带基线与模块能力——这是"每模块一条机器级 ACE、不换容器身份"的前提。
/// 会创建 AppContainer profile 与写目录 ACL（改本机状态），只在 --fence-live 下跑。
#[test]
fn module_capability_works_from_the_token_without_profile_declaration() {
    if skip_unless_live("module_capability_works_from_the_token_without_profile_declaration") {
        return;
    }
    let (base, base_text) = derive_capability().expect("派生产品基线能力 SID");
    let module_name = format!("solomni.module.probe{}.data", std::process::id());
    let (module, module_text) = derive_named(&module_name).expect("派生模块数据能力 SID");
    assert!(
        base_text.starts_with("S-1-15-3-") && module_text.starts_with("S-1-15-3-"),
        "两个能力 SID 都应落在 S-1-15-3-* 段（{} / {}）",
        base_text,
        module_text
    );
    let base_sid = base.as_ptr() as PSID;
    let module_sid = module.as_ptr() as PSID;
    let user = current_user().expect("取当前用户 SID");
    let user_sid = user.as_ptr() as PSID;

    let probe = scratch();
    let profile = format!("Solomni.Probe.Module.{}", std::process::id());
    let result = std::panic::catch_unwind(|| {
        // 生产路径：profile 只声明产品基线，不预知模块 id。
        ensure_profile(&profile, Some(base_sid)).expect("建只声明基线的 profile");
        let sid = container_sid(&profile).expect("派生容器 SID");
        let sid_ptr = sid.as_ptr() as PSID;
        let work = probe.join("work");
        std::fs::create_dir_all(&work).expect("建容器工作目录");
        set_dacl(
            &work,
            &[
                Entry {
                    sid: user_sid,
                    mask: FILE_ALL_ACCESS,
                    inherit: OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
                },
                Entry {
                    sid: sid_ptr,
                    mask: FILE_ALL_ACCESS,
                    inherit: OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
                },
            ],
        )
        .expect("写工作目录 DACL");
        let secret_dir = probe.join("module-data");
        std::fs::create_dir_all(&secret_dir).expect("建模块数据目录");
        set_dacl(
            &secret_dir,
            &[
                Entry {
                    sid: user_sid,
                    mask: FILE_ALL_ACCESS,
                    inherit: OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
                },
                Entry {
                    sid: module_sid,
                    mask: FILE_GENERIC_READ | FILE_GENERIC_EXECUTE,
                    inherit: OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
                },
                Entry {
                    sid: sid_ptr,
                    mask: FILE_READ_ATTRIBUTES,
                    inherit: OBJECT_INHERIT_ACE | CONTAINER_INHERIT_ACE,
                },
            ],
        )
        .expect("写模块数据目录 DACL");
        std::fs::write(secret_dir.join("data.txt"), MARKER).expect("写模块数据明文");

        let command = "type ..\\module-data\\data.txt > out.txt 2>&1";
        let read_out = || std::fs::read_to_string(work.join("out.txt")).unwrap_or_default();

        // 正向：令牌同时带基线 + 模块能力（生产形态），profile 未预声明模块能力。
        let code = run(sid_ptr, &[base_sid, module_sid], &work, command)
            .expect("带模块能力的容器应当能启动");
        let got = read_out();
        eprintln!(
            "[诊断] 令牌带 基线+模块能力 读模块专属文件：exit={} 拿到 {:?}",
            code,
            got.trim()
        );
        assert!(
            code == 0 && got.contains(MARKER),
            "令牌声明了模块能力就该读得到只授给它的文件（exit={}，拿到 {:?}）：profile 未预声明不是阻断条件",
            code,
            got.trim()
        );

        // 反向：同一 profile、只带基线，读不到（work 有全权，差异只能归因于模块能力）。
        let _ = std::fs::remove_file(work.join("out.txt"));
        let code = run(sid_ptr, &[base_sid], &work, command).expect("只带基线的容器应当能启动");
        let got = read_out();
        assert!(
            !got.contains(MARKER),
            "只带基线不该读得到模块专属文件（exit={}，拿到 {:?}）",
            code,
            got.trim()
        );
    });
    // SAFETY: 同上：NUL 结尾宽串临时值活过调用；只删本用例建的 profile。
    let _ = unsafe { DeleteAppContainerProfile(wide(&profile).as_ptr()) };
    let _ = std::fs::remove_dir_all(&probe);
    if let Err(e) = result {
        std::panic::resume_unwind(e);
    }
}
