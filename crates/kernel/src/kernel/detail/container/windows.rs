//! 目的：Windows 容器围栏的启动面——AppContainer 档案与 SID、UTF-16 转换、system shell、kill-on-close job 对象。
//! 管：在容器里拉进程这一层（Windows 独有：Linux/macOS 是「先装规则再 exec」）；容器 profile 的建立（同名创建 / 删除经 `profile_lock.rs` 跨进程串行）。
//! 不管：授权与撤销（在 acl）、台账（在 ledger）、环境与程序名改写（在 launch）、策略（在 confine::windows::prepare_fence）。
//! 联动：由 confine 的 Windows 后端（prepare_fence / run_fenced）调用；失败如实返回而非假装成功。

use crate::kernel::contracts::fence::{FENCE_FAILED, FencePlan};
use crate::kernel::detail::io::env;
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use windows_sys::Win32::Foundation::{CloseHandle, LocalFree};
use windows_sys::Win32::Security::Isolation::{
    CreateAppContainerProfile, DeriveAppContainerSidFromAppContainerName,
};
use windows_sys::Win32::Security::{
    CreateWellKnownSid, DeriveCapabilitySidsFromName, GetLengthSid, PSID, SECURITY_CAPABILITIES,
    SID_AND_ATTRIBUTES, WinCapabilityInternetClientSid,
};
use windows_sys::Win32::System::Console::{
    GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_ACTIVE_PROCESS,
    JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
    JobObjectExtendedLimitInformation, SetInformationJobObject,
};
use windows_sys::Win32::System::Threading::{
    CREATE_UNICODE_ENVIRONMENT, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess, INFINITE,
    InitializeProcThreadAttributeList, PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES,
    PROCESS_INFORMATION, STARTF_USESTDHANDLES, STARTUPINFOEXW, UpdateProcThreadAttribute,
    WaitForSingleObject,
};

mod relay;
pub use relay::relay_entry;
mod profile_lock;
pub(crate) use profile_lock::lock_profile;

/// 目的：本程序建的容器 profile 前缀（`container_name` 生成的就是它；`--fence-clean` 按它扫整族）。
pub(crate) const PROFILE_PREFIX: &str = "Solomni.Agent.";

/// 目的：容器名：**只按"会话租约 + agent"派生**——同一会话的每次调用复用同一个 SID。
///   授予集合、home、cwd 与网络都不进身份：换模块、换 cwd、切网络档只改令牌能力与本次授权，不换容器身份，
///   因而不会因为身份变化重写整棵树的 ACL。不同会话、不同 agent 仍是不同身份。
///   外层授权与守门进程各自能算出同一个 SID；其它平台行为不变（这个名字只用于 Windows 的容器身份与日志）。
pub(crate) fn container_name(spec: &FencePlan) -> String {
    // FNV-1a：只为把名字收敛成定长标识（不是安全用途），避免容器名里出现中文与路径。
    // 字段值逐段喂入并补分隔符，避免 ("ab","c") 与 ("a","bc") 撞成同一个身份。
    let parts: Vec<String> = vec![spec.lease.clone(), spec.tag.clone(), "\u{1}".to_string()];
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for part in &parts {
        for b in part.as_bytes() {
            h ^= *b as u64;
            h = h.wrapping_mul(0x100_0000_01b3);
        }
        h ^= 0u64;
        h = h.wrapping_mul(0x100_0000_01b3);
    }
    format!("{}{:016x}", PROFILE_PREFIX, h)
}

/// 目的：容器进程的**系统临时目录**（`GetTempPath2` 在 AppContainer 里返回的落点）。
/// 参数：`spec` = 这次执行的围栏规格。
/// 返回：`<私有沙箱>/Packages/<容器名>/AC/Temp`；私有沙箱为空（连 cwd 也没有）时 `None`——没有落点，不猜。
/// 约束：`prepare_fence` 在授权前把它建出来。`GetTempPath2` **不读 TMP/TEMP**：容器里缺了它，
///   编译器这类程序连临时文件都写不了（真机：g++ 直接 abort）。
pub(crate) fn container_temp_dir(spec: &FencePlan) -> Option<PathBuf> {
    container_package_dir(spec).map(|dir| dir.join("AC").join("Temp"))
}

/// 目的：按次容器在私有沙箱里的**包目录**（`<私有沙箱>/Packages/<容器名>`）——临时目录的父级。
/// 返回：私有沙箱为空（连 cwd 也没有）时 `None`。
/// 约束：按次调用结束要连这份目录一起删（profile 被删后它就是空壳）；只在 release_call 里用。
pub(crate) fn container_package_dir(spec: &FencePlan) -> Option<PathBuf> {
    let private = spec.home_or_cwd();
    if private.as_os_str().is_empty() {
        return None;
    }
    Some(private.join("Packages").join(container_name(spec)))
}

/// 目的：名字是不是本程序建过的容器 profile（Windows 把包目录名转成小写，所以按不区分大小写比）。
pub(crate) fn is_our_profile(name: &str) -> bool {
    name.get(..PROFILE_PREFIX.len())
        .map(|head| head.eq_ignore_ascii_case(PROFILE_PREFIX))
        .unwrap_or(false)
}

/// 目的：本环境**建不出**容器 profile 的标记（环境结论要能被机器认出来，不能靠猜字符串）。
///   改不了目录 ACL 的会话、受限令牌的会话都走这一态。
pub const PROFILE_ENV_BLOCKED_MARK: &str = "拒绝访问：本环境不允许建 AppContainer profile";

/// 目的：跨进程 profile 锁拿不到 / 等超时的标记（与 `PROFILE_ENV_BLOCKED_MARK` 分开：这不是环境受限）。
///   调用方据此按机制失败（`broken`）处理，不降级成「本环境不允许建容器」。
pub(crate) const PROFILE_LOCK_FAILED_MARK: &str = "容器 profile 锁获取失败";

/// 目的：建（或复用）容器 profile：**必须有 profile** —— 没有 profile 的派生 SID 拿不到
///   ALL APPLICATION PACKAGES 组，连系统目录里的 cmd.exe 都打不开（实测会报"找不到文件"）。
///   已存在 = 成功（同一个名字派生出的 SID 与 profile 一致，所以外层用 Derive 预授权 ACL 也有效）。
/// 错误：E_ACCESSDENIED 带 `PROFILE_ENV_BLOCKED_MARK`（环境结论）；profile 锁拿不到 / 等超时带 `PROFILE_LOCK_FAILED_MARK`（机制失败，不是环境结论）；其它失败给 HRESULT。
/// 约束：profile 侧也要声明产品能力，与令牌侧（run_in_container）用同一个名字；同名创建 / 删除在跨进程锁内（见 `profile_lock.rs`）。
pub(crate) fn ensure_profile(name: &str) -> Result<(), String> {
    // 同一 profile 的跨进程创建串行：CreateAppContainerProfile 对同名并发可能返回 E_ACCESSDENIED。
    // 锁只罩这一次系统调用，拿到结果即释放（台账写入等慢事不在锁内）。
    let _lock = lock_profile(name).map_err(|e| format!("{PROFILE_LOCK_FAILED_MARK}：{e}"))?;
    let n: Vec<u16> = std::ffi::OsStr::new(name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let d: Vec<u16> = std::ffi::OsStr::new("Solomni 工具围栏")
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let capability = product_capability_sid()?;
    let attr = SID_AND_ATTRIBUTES {
        Sid: capability.as_ptr() as PSID,
        Attributes: SE_GROUP_ENABLED,
    };
    let mut sid: PSID = std::ptr::null_mut();
    // SAFETY: n/d 是补过 NUL 的 UTF-16 缓冲且调用期间存活；attr.Sid 指向 product_capability_sid 返回的 Vec<u8>（完整 SID 拷贝，调用期间存活），Capabilities 计数 1 与数组长度一致；&mut sid 是本地 out 参数，返回的 sid 由下方 free_sid 释放。
    let hr = unsafe {
        CreateAppContainerProfile(n.as_ptr(), n.as_ptr(), d.as_ptr(), &attr, 1, &mut sid)
    };
    // S_OK = 0；E_ALREADY_EXISTS（0x800700B7）= 已有同 profile，照用。
    const E_ALREADY_EXISTS: i32 = 0x8007_00B7u32 as i32;
    if hr >= 0 || hr == E_ALREADY_EXISTS {
        if !sid.is_null() {
            free_sid(sid);
        }
        return Ok(());
    }
    const E_ACCESSDENIED: i32 = 0x8007_0005u32 as i32;
    if hr == E_ACCESSDENIED {
        return Err(format!(
            "0x{:08x}（{}）",
            hr as u32, PROFILE_ENV_BLOCKED_MARK
        ));
    }
    Err(format!("0x{:08x}", hr as u32))
}

/// 目的：派生容器 SID（本机实测：非管理员可用）。
pub(crate) fn container_sid(name: &str) -> Result<PSID, String> {
    let wide: Vec<u16> = std::ffi::OsStr::new(name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut sid: PSID = std::ptr::null_mut();
    // SAFETY: wide 是补过 NUL 的 UTF-16 名字缓冲，调用期间存活；&mut sid 是本地 out 参数；成功时 API 分配的 SID 由调用方负责 LocalFree（失败已判 rc<0 或空指针）。
    let rc = unsafe { DeriveAppContainerSidFromAppContainerName(wide.as_ptr(), &mut sid) };
    if rc < 0 || sid.is_null() {
        return Err(format!(
            "DeriveAppContainerSidFromAppContainerName 失败（0x{:08x}）",
            rc
        ));
    }
    Ok(sid)
}

pub(crate) fn free_sid(sid: PSID) {
    // PSID 本身就是 `*mut c_void`：多写一层转换是多余的（clippy 的 unnecessary_cast 点名过）。
    // SAFETY: 调用方保证 sid 是 Windows API（CreateAppContainerProfile / DeriveAppContainerSidFromAppContainerName）分配、尚未释放的非空 SID 指针；LocalFree 恰好释放一次，此后不再使用该指针。
    unsafe {
        LocalFree(sid);
    }
}

pub(crate) fn wide(path: &Path) -> Vec<u16> {
    path.as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// 目的：系统 shell 的绝对路径（容器里显式给镜像路径比让系统搜索可靠）。
pub(crate) fn system_shell() -> PathBuf {
    if let Some(root) = env::system_root() {
        let p = root.join("System32").join("cmd.exe");
        if p.is_file() {
            return p;
        }
    }
    PathBuf::from("cmd.exe")
}

/// 目的：把自己放进一个 Job Object：最后一个句柄关闭（本进程消亡，含被杀）= 整棵树立即终止。
pub(crate) fn join_kill_on_close_job(max_processes: u32) -> Result<(), String> {
    // SAFETY: CreateJobObjectW 两个 null 参数表示匿名 job、默认安全描述符；info 是全零的 JOBOBJECT_EXTENDED_LIMIT_INFORMATION（全字段为整数/句柄，全零合法），按 JobObjectExtendedLimitInformation 类传入且长度取 size_of 与结构一致；GetCurrentProcess 的伪句柄对本进程恒有效。
    // SAFETY: job 句柄故意不关（见行内注释），由进程存活期持有；各 out/指针参数均为存活本地对象。
    unsafe {
        let job = CreateJobObjectW(std::ptr::null_mut(), std::ptr::null());
        if job.is_null() {
            return Err("CreateJobObjectW 失败".to_string());
        }
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
        info.BasicLimitInformation.LimitFlags =
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
        info.BasicLimitInformation.ActiveProcessLimit = max_processes;
        let ok = SetInformationJobObject(
            job,
            JobObjectExtendedLimitInformation,
            &mut info as *mut _ as *mut c_void,
            std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
        );
        if ok == 0 {
            return Err("SetInformationJobObject 失败".to_string());
        }
        if AssignProcessToJobObject(job, GetCurrentProcess()) == 0 {
            return Err("AssignProcessToJobObject 失败".to_string());
        }
        // 句柄故意不关：它在守门进程存活期间一直有效（关掉就等于立刻杀自己）。
        Ok(())
    }
}

/// 目的：`SID_AND_ATTRIBUTES.Attributes` 的启用位（winnt.h 的 SE_GROUP_ENABLED）。
const SE_GROUP_ENABLED: u32 = 0x0000_0004;
/// 目的：SID 缓冲上限（winnt.h 的 SECURITY_MAX_SID_SIZE；能力 SID 也在上限内）。
const MAX_SID_BYTES: u32 = 68;

/// 目的：本产品机器级只读授权的能力名——派生成 S-1-15-3-*，只授给声明了它的容器。
///   不用 ALL APPLICATION PACKAGES（S-1-15-2-1）：那会把读权限下放给本机所有 AppContainer 应用。
///   真机探针（tests/windows/probes/capability.rs）已确证：声明了它的容器读得到只授给该能力的文件，
///   不声明的读不到，且两者都写得了自己的工作目录（差异只能归因于能力）。
pub(crate) const CAPABILITY_NAME: &str = "solomni.fence.baseline";

/// 目的：派生本产品的能力 SID（存储自持，调用方不必 LocalFree）。
/// 约束：profile 声明与令牌声明必须用同一个名字，否则 ACE 认不上。
pub(crate) fn product_capability_sid() -> Result<Vec<u8>, String> {
    derive_capability_sid(CAPABILITY_NAME)
}

/// 目的：每模块数据能力名——模块自己的 userdata 只授给这个能力，不授给会话 SID。
///   换模块不换容器身份，令牌按本次调用的写根决定带哪个模块能力。
pub(crate) fn module_capability_name(id: &str) -> String {
    format!("solomni.module.{}.data", id)
}

/// 目的：派生某模块的数据能力 SID（存储自持，调用方不必 LocalFree）。
pub(crate) fn module_capability_sid(id: &str) -> Result<Vec<u8>, String> {
    derive_capability_sid(&module_capability_name(id))
}

/// 目的：每个工作区共享区一个能力名——共享区的只读 ACE 授给它，同一工作区的所有会话共用一份。
/// 约束：由共享区的**规范化小写路径**派生（大小写不敏感，跨进程稳定）：授权那一步与启动容器那一步
///   各算一次，必须算出同一个名字，否则 ACE 认不上。名字长短固定，落在能力名的长度上限之内。
pub(crate) fn workspace_capability_name(path: &Path) -> String {
    let key = path
        .canonicalize()
        .unwrap_or_else(|_| path.to_path_buf())
        .to_string_lossy()
        .to_lowercase();
    let digest = solomni_fs::hash::content_hash(key.as_bytes());
    format!("solomni.workspace.{}", &digest[..32])
}

/// 目的：派生某个工作区共享区的能力 SID（存储自持，调用方不必 LocalFree）。
pub(crate) fn workspace_capability_sid(path: &Path) -> Result<Vec<u8>, String> {
    derive_capability_sid(&workspace_capability_name(path))
}

/// 目的：路径在某个根下时，取它下面第一级目录名（模块 id）。
/// 目的：本次调用的模块数据能力来自哪条授予——由调用方在授予上声明，内核不猜盘面。
pub(crate) fn data_scope_capability(spec: &FencePlan) -> Option<String> {
    spec.grants.iter().find_map(|g| g.data_scope.clone())
}

/// 目的：按名字派生自定义包能力 SID；产品基线与每模块数据能力共用这一条。
fn derive_capability_sid(name: &str) -> Result<Vec<u8>, String> {
    let wide_name: Vec<u16> = std::ffi::OsStr::new(name)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut groups: *mut PSID = std::ptr::null_mut();
    let mut group_count = 0u32;
    let mut caps: *mut PSID = std::ptr::null_mut();
    let mut cap_count = 0u32;
    // SAFETY: wide_name 是补过 NUL 的 UTF-16 能力名，调用期间存活；四个 out 参数都是本地变量的有效指针；成功时 API 用 LocalAlloc 分配 groups/caps 数组，下方按同一契约 LocalFree。
    let ok = unsafe {
        DeriveCapabilitySidsFromName(
            wide_name.as_ptr(),
            &mut groups,
            &mut group_count,
            &mut caps,
            &mut cap_count,
        )
    };
    if ok == 0 || caps.is_null() || cap_count == 0 {
        return Err(format!(
            "派生能力 SID 失败（{}，count={}）",
            name, cap_count
        ));
    }
    // SAFETY: 上方已判 ok!=0、caps 非空且 cap_count>0：caps 指向 API 分配的 cap_count 个 PSID 的数组，读第一个元素在分配范围内且按指针对齐。
    let first = unsafe { *caps };
    // SAFETY: first 是 DeriveCapabilitySidsFromName 返回的合法 SID 指针，GetLengthSid 只读其头部长度字段，返回该 SID 的完整字节数。
    let len = unsafe { GetLengthSid(first) } as usize;
    let mut owned = vec![0u8; len];
    // SAFETY: first 指向的 SID 恰有 GetLengthSid 给出的 len 个可读字节；owned 是刚分配的 len 字节 Vec，两块内存不重叠，按 u8 拷贝无对齐要求。
    unsafe { std::ptr::copy_nonoverlapping(first as *const u8, owned.as_mut_ptr(), len) };
    // SAFETY: caps/groups 是 DeriveCapabilitySidsFromName 用 LocalAlloc 分配的数组指针，此处各释放一次；groups 可能为空已判空，caps 非空已在前校验；SID 内容已拷入 owned，释放后不再使用这两个指针。
    unsafe {
        LocalFree(caps as *mut c_void);
        if !groups.is_null() {
            LocalFree(groups as *mut c_void);
        }
    }
    Ok(owned)
}

/// 目的：按 `net` 准备容器的网络能力：`true` 只授 `internetClient`（公网出站），`false` 不授（断网）。
///   不授 `privateNetworkClientServer`，也不做 loopback 豁免；返回的 SID 存储必须活到 `CreateProcessW` 返回。
pub(crate) fn internet_client_sid(enabled: bool) -> Result<Option<Vec<u8>>, String> {
    if !enabled {
        return Ok(None);
    }
    let mut sid = vec![0u8; MAX_SID_BYTES as usize];
    let mut size = MAX_SID_BYTES;
    // SAFETY: sid 缓冲取 SECURITY_MAX_SID_SIZE（68）字节，足以容纳任何 well-known SID；size 初值即缓冲长度，是有效 in/out 参数；internetClient 能力 SID 不需域 SID，第二参 null 合法。
    let ok = unsafe {
        CreateWellKnownSid(
            WinCapabilityInternetClientSid,
            std::ptr::null_mut(),
            sid.as_mut_ptr() as PSID,
            &mut size,
        )
    };
    if ok == 0 {
        return Err("CreateWellKnownSid(internetClient) 失败".to_string());
    }
    sid.truncate(size as usize);
    Ok(Some(sid))
}

/// 目的：回环中继档的容器内启动（真现在 `relay` 子模块）。只有 `net.is_local()` 用得到。
pub(crate) fn relay_run(
    sid: PSID,
    spec: &FencePlan,
    command: &str,
    ports: &[u16],
    root: Option<&Path>,
    env_keys: &[String],
) -> Result<i32, String> {
    relay::run(sid, spec, command, ports, root, env_keys)
}

/// 目的：把工具命令包成容器里要跑的整条命令行：交系统 shell 解释，并配上容器里该用的程序（shell 自身）与 cwd。
/// 约束：视图盘只给 cwd == 私有沙箱的调用（shell）用：映射根一级即可，根外祖先链不必再授 ACE，程序名也译视图写法。
///   模块工具 cwd 是模块根，沿用宿主 cwd 与宿主程序名——译成视图写法会把相对程序名算成跨卷绝对路径。
pub(crate) fn container_command(spec: &FencePlan, command: &str) -> (PathBuf, String, PathBuf) {
    let view = crate::kernel::contracts::view::active_for_shell(&spec.home, &spec.cwd);
    let cwd = view
        .as_ref()
        .and_then(|v| v.view_of(&spec.cwd))
        .unwrap_or_else(|| spec.cwd.clone());
    // 程序名改写成相对 cwd 的路径：AppContainer 里绝对路径的程序会被拒（真机：同一文件用绝对路径报
    // Access denied，用 `..\` 相对路径正常）。裸名不碰——交给 cmd 按容器里的 PATH 解析。
    let command = match &view {
        Some(v) => crate::kernel::detail::launch::view_program_command(command, v),
        None => command.to_string(),
    };
    let command = crate::kernel::detail::launch::container_program_command(&command, &cwd);
    // 命令交系统 shell 解释（与既有语义一致：命令行来自 module.yaml）。
    // 镜像路径显式给出：容器里用 lpApplicationName 解析更稳（不给路径时搜索偶发失败）。
    let shell_exe = system_shell();
    let line = format!(
        "\"{}\" /C {}",
        shell_exe.display(),
        crate::kernel::detail::launch::windows_program_separators(&command)
    );
    (shell_exe, line, cwd)
}

/// 目的：在给定容器身份下起一个进程（stdio 继承调用方的三个标准句柄；环境 = 围栏白名单 + `extra_env`）。
/// 参数：`app` 给 `None` 时让 Windows 自己解析命令行首词；`command` 只用来算环境白名单，不参与启动。
/// 返回：起不来的进程句柄（调用方负责 `wait_and_reap`）。
pub(crate) struct ContainerLaunch<'a> {
    pub(crate) command: &'a str,
    pub(crate) app: Option<&'a Path>,
    pub(crate) cmdline: &'a str,
    pub(crate) cwd: &'a Path,
    pub(crate) extra_env: &'a [(String, String)],
}

/// 目的：把守门进程环境里的注入项按名字补进容器环境块。
/// 约束：只认调用方点名的名字；同名（大小写不敏感）已有就不覆盖；取不到值就跳过，由工具自己报缺。
fn add_injected_env(
    mut env: Vec<(std::ffi::OsString, std::ffi::OsString)>,
    keys: &[String],
    lookup: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    for key in keys {
        if env
            .iter()
            .any(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case(key))
        {
            continue;
        }
        if let Some(value) = lookup(key) {
            env.push((std::ffi::OsString::from(key), value));
        }
    }
    env
}

pub(crate) fn spawn_in_container(
    sid: PSID,
    spec: &FencePlan,
    _root: Option<&Path>,
    launch: &ContainerLaunch<'_>,
    env_keys: &[String],
) -> Result<PROCESS_INFORMATION, String> {
    // 环境块显式给（见 fence_env）：子进程拿到的就是白名单本身，不靠"守门进程恰好继承了什么"。
    // 本次注入项只有变量名：值从守门进程环境取，避免进 argv / 作业 JSON。
    let mut env = crate::kernel::detail::launch::fence_env(spec, launch.command);
    env = add_injected_env(env, env_keys, crate::kernel::detail::io::env::os);
    env.extend(
        launch
            .extra_env
            .iter()
            .map(|(k, v)| (std::ffi::OsString::from(k), std::ffi::OsString::from(v))),
    );
    let mut block: Vec<u16> = Vec::new();
    for (k, v) in env {
        block.extend(k.encode_wide());
        block.push(u16::from(b'='));
        block.extend(v.encode_wide());
        block.push(0);
    }
    block.push(0);
    // 能力数组：产品能力恒在（机器级只读 ACE 授给它，不是授给本机所有 AppContainer 应用）。
    // net=true 再加 internetClient（只公网出站，不授 privateNetworkClientServer、不做 loopback 豁免）；net=false 断网。
    let product = product_capability_sid()?;
    let network_sid = internet_client_sid(spec.net.on())?;
    // 模块私有区只授给该模块的数据能力：令牌按本次写根带能力，换模块就换能力，不换容器身份。
    let module_sid = match data_scope_capability(spec) {
        Some(id) => Some(module_capability_sid(&id)?),
        None => None,
    };
    // 工作区共享区：计划里有算工作区的授予时，令牌要带上那个工作区的能力——共享区的只读 ACE
    // 授给它（跨会话同一份），不是授给这次执行的容器 SID。同一路径只派生一次。
    let mut workspace_paths: Vec<PathBuf> = Vec::new();
    let mut workspace_sids: Vec<Vec<u8>> = Vec::new();
    for grant in spec
        .grants
        .iter()
        .filter(|g| g.owner == crate::kernel::contracts::fence::GrantOwner::Shared)
    {
        if workspace_paths.iter().any(|p| p == &grant.path) {
            continue;
        }
        workspace_paths.push(grant.path.clone());
        workspace_sids.push(workspace_capability_sid(&grant.path)?);
    }
    let mut attrs: Vec<SID_AND_ATTRIBUTES> = vec![SID_AND_ATTRIBUTES {
        Sid: product.as_ptr() as PSID,
        Attributes: SE_GROUP_ENABLED,
    }];
    if let Some(sid) = module_sid.as_ref() {
        attrs.push(SID_AND_ATTRIBUTES {
            Sid: sid.as_ptr() as PSID,
            Attributes: SE_GROUP_ENABLED,
        });
    }
    for sid in &workspace_sids {
        attrs.push(SID_AND_ATTRIBUTES {
            Sid: sid.as_ptr() as PSID,
            Attributes: SE_GROUP_ENABLED,
        });
    }
    if let Some(sid) = network_sid.as_ref() {
        attrs.push(SID_AND_ATTRIBUTES {
            Sid: sid.as_ptr() as PSID,
            Attributes: SE_GROUP_ENABLED,
        });
    }
    let mut caps = SECURITY_CAPABILITIES {
        AppContainerSid: sid,
        Capabilities: attrs.as_mut_ptr(),
        CapabilityCount: attrs.len() as u32,
        Reserved: 0,
    };
    let mut size: usize = 0;
    // SAFETY: 首参 null 是文档规定的尺寸查询用法：API 只向 &mut size 写所需字节数并返回失败（ERROR_INSUFFICIENT_BUFFER），不解引用空指针；属性数 1 与下方正式初始化一致。
    unsafe {
        InitializeProcThreadAttributeList(std::ptr::null_mut(), 1, 0, &mut size);
    }
    let mut buffer: Vec<u8> = vec![0; size];
    let list = buffer.as_mut_ptr() as *mut c_void;
    // SAFETY: list 指向按查询尺寸分配的 Vec<u8>，字节数恰为 API 所需且调用期间存活；属性数 1、flags 0 与查询一致；该属性列表需活到 CreateProcessW 返回之后（buffer 在函数末尾才析构），满足生命周期契约。
    if unsafe { InitializeProcThreadAttributeList(list, 1, 0, &mut size) } == 0 {
        return Err("InitializeProcThreadAttributeList 失败".to_string());
    }
    // SAFETY: list 已初始化；属性值指向本地 caps（SECURITY_CAPABILITIES），其 AppContainerSid 由调用方保证活到 CreateProcessW 返回，Capabilities 指向存活的 attrs 数组且计数等于其长度。
    // SAFETY: 属性列表存的是指针而非拷贝，caps/attrs/buffer 都活到 CreateProcessW 之后，满足该生命周期契约。
    let ok = unsafe {
        UpdateProcThreadAttribute(
            list,
            0,
            PROC_THREAD_ATTRIBUTE_SECURITY_CAPABILITIES as usize,
            &mut caps as *mut _ as *mut c_void,
            std::mem::size_of::<SECURITY_CAPABILITIES>(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    if ok == 0 {
        // SAFETY: list 是已成功初始化的属性列表，此错误路径上恰好销毁一次；销毁后立即返回，不再使用。
        unsafe { DeleteProcThreadAttributeList(list) };
        return Err("UpdateProcThreadAttribute 失败".to_string());
    }
    // SAFETY: STARTUPINFOEXW 全字段为整数/句柄/指针，全零是合法初始值（无引用或 NonZero 字段）；cb、dwFlags 与三个标准句柄随后逐一显式赋值。
    let mut si: STARTUPINFOEXW = unsafe { std::mem::zeroed() };
    si.StartupInfo.cb = std::mem::size_of::<STARTUPINFOEXW>() as u32;
    si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
    // SAFETY: GetStdHandle 只收常量标识、无指针参数，返回的句柄值原样存入 si；取到的值（含可能的 INVALID_HANDLE_VALUE）只是写入的整数，不发生解引用。
    unsafe {
        si.StartupInfo.hStdInput = GetStdHandle(STD_INPUT_HANDLE);
        si.StartupInfo.hStdOutput = GetStdHandle(STD_OUTPUT_HANDLE);
        si.StartupInfo.hStdError = GetStdHandle(STD_ERROR_HANDLE);
    }
    si.lpAttributeList = list;
    let mut line: Vec<u16> = std::ffi::OsStr::new(launch.cmdline)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let app_wide = launch.app.map(wide);
    let cwd = wide(launch.cwd);
    // SAFETY: PROCESS_INFORMATION 全字段为句柄/整数，全零合法；成功时由 CreateProcessW 完整填充，失败路径不读取其内容。
    let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: app_wide/line/cwd 都是补过 NUL 的 UTF-16 缓冲且活到调用结束；line 给可写指针（CreateProcessW 文档允许改写命令行缓冲）；block 是双 NUL 结尾的 UTF-16 环境块，与 CREATE_UNICODE_ENVIRONMENT 一致。
    // SAFETY: EXTENDED_STARTUPINFO_PRESENT 要求 STARTUPINFOEXW 且 lpAttributeList 有效——si 即该结构、list 已初始化并装好安全能力属性；&mut pi 为本地 out 参数。
    let created = unsafe {
        CreateProcessW(
            app_wide
                .as_ref()
                .map(|a| a.as_ptr())
                .unwrap_or(std::ptr::null()),
            line.as_mut_ptr(),
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            1,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            block.as_ptr() as *const c_void,
            cwd.as_ptr(),
            &si.StartupInfo,
            &mut pi,
        )
    };
    // 立刻取错误码：DeleteProcThreadAttributeList 会覆盖 GetLastError。
    let err = std::io::Error::last_os_error();
    // SAFETY: CreateProcessW 已返回，属性列表的生命周期契约到此为止；list 已成功初始化且尚未销毁，此处恰好销毁一次（错误码已在上一行取走）。
    unsafe { DeleteProcThreadAttributeList(list) };
    if created == 0 {
        return Err(format!(
            "CreateProcessW 失败（{}）：{}",
            err, launch.cmdline
        ));
    }
    Ok(pi)
}

/// 目的：等容器里的进程退出并拿退出码，顺手收掉两个句柄。
pub(crate) fn wait_and_reap(pi: PROCESS_INFORMATION) -> Result<i32, String> {
    let mut code: u32 = FENCE_FAILED as u32;
    // SAFETY: pi 来自成功的 CreateProcessW（调用方契约），两个句柄本进程独占且未关闭；WaitForSingleObject/GetExitCodeProcess 只读进程状态，&mut code 是本地 out 参数；两个 CloseHandle 各恰好一次，此后 pi 不再使用。
    unsafe {
        WaitForSingleObject(pi.hProcess, INFINITE);
        GetExitCodeProcess(pi.hProcess, &mut code);
        CloseHandle(pi.hThread);
        CloseHandle(pi.hProcess);
    }
    Ok(code as i32)
}

/// 目的：把工具进程放进容器里跑（常规档：不经回环中继）。
/// 参数：root 给产品安装根时，按本次写根给令牌追加对应的模块数据能力；不给则只带产品基线。
pub(crate) fn run_in_container_at(
    sid: PSID,
    spec: &FencePlan,
    command: &str,
    root: Option<&Path>,
    env_keys: &[String],
) -> Result<i32, String> {
    let (app, cmdline, cwd) = container_command(spec, command);
    let pi = spawn_in_container(
        sid,
        spec,
        root,
        &ContainerLaunch {
            command,
            app: Some(&app),
            cmdline: &cmdline,
            cwd: &cwd,
            extra_env: &[],
        },
        env_keys,
    )?;
    wait_and_reap(pi)
}

/// 目的：不给产品安装根时的容器执行（只给测试用：生产一律走 run_in_container_at，按写根带模块能力）。
#[cfg(test)]
pub(crate) fn run_in_container(sid: PSID, spec: &FencePlan, command: &str) -> Result<i32, String> {
    run_in_container_at(sid, spec, command, None, &[])
}

#[cfg(test)]
mod tests {
    use super::{add_injected_env, workspace_capability_name, workspace_capability_sid};
    use std::ffi::OsString;
    use std::path::Path;

    /// 目的：工作区能力名由共享区路径派生——同一路径恒同名（授权那一步与起容器那一步各算一次），
    ///   不同路径不同名（一个工作区的共享区不给另一个工作区开门）。
    #[test]
    fn workspace_capability_name_is_stable_and_path_specific() {
        let one = Path::new(r"D:\solomni-test\workspaces\w1\work");
        let again = Path::new(r"d:\solomni-test\workspaces\w1\work");
        let other = Path::new(r"D:\solomni-test\workspaces\w2\work");
        assert_eq!(
            workspace_capability_name(one),
            workspace_capability_name(again),
            "大小写不同的同一个目录要算出同一个能力名（路径存在与否都一样）"
        );
        assert_ne!(
            workspace_capability_name(one),
            workspace_capability_name(other),
            "不同工作区的共享区必须是不同的能力"
        );
        let name = workspace_capability_name(one);
        assert!(
            name.starts_with("solomni.workspace."),
            "能力名要有产品前缀：{name}"
        );
        assert!(name.len() <= 128, "能力名要落在系统上限之内：{name}");
        assert!(
            workspace_capability_sid(one).is_ok(),
            "能力 SID 要派得出来（派生规则与产品基线、模块数据能力同一条）"
        );
    }

    /// 目的：注入项只按点名从守门进程环境取；同名（大小写不敏感）不覆盖，取不到就跳过。
    #[test]
    fn injected_env_takes_only_named_values_from_ambient() {
        let ambient = |k: &str| match k {
            "DEMO_KEY" => Some(OsString::from("v")),
            _ => None,
        };
        let env = add_injected_env(
            vec![(OsString::from("PATH"), OsString::from("x"))],
            &[
                "DEMO_KEY".to_string(),
                "path".to_string(),
                "MISSING".to_string(),
            ],
            ambient,
        );
        assert!(
            env.iter().any(|(k, v)| k == "DEMO_KEY" && v == "v"),
            "点名变量要带进来"
        );
        assert_eq!(
            env.iter()
                .filter(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case("PATH"))
                .count(),
            1,
            "同名（大小写不敏感）不重复"
        );
        assert!(
            !env.iter().any(|(k, _)| k == "MISSING"),
            "取不到的变量不编造"
        );
    }
}
