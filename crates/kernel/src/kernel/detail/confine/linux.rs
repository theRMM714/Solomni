//! 目的：Linux 后端——Landlock（内核 5.13+）把「可达到哪些路径」变成内核强制，seccomp 把「能不能建网络 socket」变成内核强制；
//!   两者都不需要 root、不需要额外二进制。
//! 管：规则——计划里的每条授予（写授予读写与目录操作、读授予只读）、运行基线（系统只读区）只读可执行；其余一律拒绝。
//!   断网——`net=Off` 时用 seccomp 拒绝非 AF_UNIX / AF_NETLINK socket（TCP / UDP / raw 都出不去），
//!   `net=Public` 不装网络过滤器（Linux 没有与 Windows / macOS 对等的入站限制，平台差异见 docs/kernel/README.md）。
//! 不管：虚拟机档网络——由虚拟化引擎的网卡决定。
//! 联动：机制不可用时（老内核、规则被内核拒、seccomp 不可用）如实降级并按结构化事件回报（不往工具 stderr 写散文）；能力等级在启动报告里已如实告知。

use super::{Capability, Cause, FENCE_FAILED, FenceVerdict, Piece, Sink, shell_command};
use crate::kernel::contracts::fence::{
    Access, FencePlan, LINUX_READ_ONLY_BASELINE, LINUX_WRITABLE_BASELINE,
};
use crate::kernel::contracts::note::{Note, codes};
use crate::kernel::detail::container;
use crate::kernel::detail::io::env;
use crate::kernel::detail::launch::interpreter_sites;
use std::ffi::CString;
use std::os::raw::c_int;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};

/// 目的：稳定标记：本机 Landlock 机制有效（自检已过），但我们的规则/安装步骤装不上。
///   与「本机内核不能围栏」是两回事——前者是代码写错（掩码/路径），探针据此响亮失败；
///   后者才是环境结论，探针如实跳过。
pub const RULES_REJECTED_MARK: &str = "landlock 规则被拒绝";

/// 目的：稳定标记：seccomp 自检有效，但网络过滤器的安装步骤装不上（规则写错）。
///   与「本机环境不允许 seccomp」是两回事——探针据此响亮失败，而不是当成环境跳过。
pub const SECCOMP_REJECTED_MARK: &str = "seccomp 规则被拒绝";

/// 自检之后仍然装不上 = 规则写错，统一带上稳定标记（与 macOS 的 PROFILE_REJECTED_MARK 对称）。
fn rules_rejected(reason: String) -> String {
    format!("{}：{}", RULES_REJECTED_MARK, reason)
}

/// 目的：没装上的原因归类——自检过了还失败 = 规则写错（我们的 bug），否则是本机环境的结论。
/// 约束：稳定 id 进回报通道；OS 原话只留在 --fence-verify 那条探针通道上，不进回执。
fn cause_of(error: &str, rejected_mark: &str) -> Cause {
    if error.starts_with(rejected_mark) {
        Cause::RulesRejected
    } else {
        Cause::Unavailable
    }
}

const LANDLOCK_CREATE_RULESET_VERSION: u32 = 1;
const LANDLOCK_RULE_PATH_BENEATH: u32 = 1;

const FS_EXECUTE: u64 = 1 << 0;
const FS_WRITE_FILE: u64 = 1 << 1;
const FS_READ_FILE: u64 = 1 << 2;
const FS_READ_DIR: u64 = 1 << 3;
const FS_REMOVE_DIR: u64 = 1 << 4;
const FS_REMOVE_FILE: u64 = 1 << 5;
const FS_MAKE_CHAR: u64 = 1 << 6;
const FS_MAKE_DIR: u64 = 1 << 7;
const FS_MAKE_REG: u64 = 1 << 8;
const FS_MAKE_SOCK: u64 = 1 << 9;
const FS_MAKE_FIFO: u64 = 1 << 10;
const FS_MAKE_BLOCK: u64 = 1 << 11;
const FS_MAKE_SYM: u64 = 1 << 12;
/// ABI 2（内核 5.19）起才有"跨目录改名/链接"这一位。
const FS_REFER: u64 = 1 << 13;
/// ABI 3（内核 6.2）起才有 truncate 这一位。
const FS_TRUNCATE: u64 = 1 << 14;

const RW_ALL: u64 = FS_EXECUTE
    | FS_WRITE_FILE
    | FS_READ_FILE
    | FS_READ_DIR
    | FS_REMOVE_DIR
    | FS_REMOVE_FILE
    | FS_MAKE_CHAR
    | FS_MAKE_DIR
    | FS_MAKE_REG
    | FS_MAKE_SOCK
    | FS_MAKE_FIFO
    | FS_MAKE_BLOCK
    | FS_MAKE_SYM
    | FS_REFER
    | FS_TRUNCATE;
const RO_ALL: u64 = FS_EXECUTE | FS_READ_FILE | FS_READ_DIR;

/// 目录专属位：规则挂在**普通文件/设备**上时，内核对这些位直接回 EINVAL。
/// （LINUX_READ_ONLY_BASELINE 里的 /etc/ld.so.cache、/dev/null 等是文件，不能带着 FS_READ_DIR 去 add_rule。）
const DIR_ONLY: u64 = FS_READ_DIR
    | FS_REMOVE_DIR
    | FS_REMOVE_FILE
    | FS_MAKE_CHAR
    | FS_MAKE_DIR
    | FS_MAKE_REG
    | FS_MAKE_SOCK
    | FS_MAKE_FIFO
    | FS_MAKE_BLOCK
    | FS_MAKE_SYM
    | FS_REFER;

// ---- seccomp：net=false 时阻断网络 socket ----
/// seccomp 的常量与 Linux 的 UAPI 对齐；libc 只给了结构体，动作位自己写，避免依赖额外的 seccomp crate。
const SECCOMP_RET_KILL_PROCESS: u32 = 0x8000_0000;
const SECCOMP_RET_ERRNO: u32 = 0x0005_0000;
const SECCOMP_RET_ALLOW: u32 = 0x7fff_0000;
const BPF_LD_W_ABS: u16 = 0x20;
const BPF_JEQ_K: u16 = 0x15;
const BPF_JSET_K: u16 = 0x45;
const BPF_RET_K: u16 = 0x06;
/// x32 ABI 的 syscall 号带这一位；不单独拦，x32 进程就能绕过下面的 socket 判断。
const X32_SYSCALL_BIT: u32 = 0x4000_0000;

#[cfg(target_arch = "x86_64")]
const AUDIT_ARCH: u32 = 0xC000_003E;
#[cfg(target_arch = "aarch64")]
const AUDIT_ARCH: u32 = 0xC000_00B7;

/// 本架构的 AUDIT_ARCH；其它架构如实报不可用（seccomp 过滤器需要按 arch 校验）。
fn audit_arch() -> Option<u32> {
    #[cfg(any(target_arch = "x86_64", target_arch = "aarch64"))]
    {
        Some(AUDIT_ARCH)
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        None
    }
}

fn bpf_stmt(code: u16, k: u32) -> libc::sock_filter {
    libc::sock_filter {
        code,
        jt: 0,
        jf: 0,
        k,
    }
}

fn bpf_jump(code: u16, k: u32, jt: u8, jf: u8) -> libc::sock_filter {
    libc::sock_filter { code, jt, jf, k }
}

fn bpf_ret(action: u32) -> libc::sock_filter {
    bpf_stmt(BPF_RET_K, action)
}

/// 目的：net=false 的 seccomp 过滤器——只放行 AF_UNIX / AF_NETLINK 的 socket，其余域一律 EPERM；
///   同时拒绝 io_uring_setup（io_uring 里发的 socket 请求不受 seccomp 逐条约束）。
/// 约束：arch 不匹配直接杀进程（过滤器只服务本架构）；x32 syscall 一律拒绝。
fn network_filter(arch: u32) -> Vec<libc::sock_filter> {
    let deny = SECCOMP_RET_ERRNO | (libc::EPERM as u32 & 0xffff);
    let socket = libc::SYS_socket as u32;
    let io_uring_setup = libc::SYS_io_uring_setup as u32;
    let args0 = std::mem::offset_of!(libc::seccomp_data, args) as u32;
    vec![
        // arch 校验
        bpf_stmt(
            BPF_LD_W_ABS,
            std::mem::offset_of!(libc::seccomp_data, arch) as u32,
        ),
        bpf_jump(BPF_JEQ_K, arch, 1, 0),
        bpf_ret(SECCOMP_RET_KILL_PROCESS),
        // syscall 号；x32 号段先拒
        bpf_stmt(
            BPF_LD_W_ABS,
            std::mem::offset_of!(libc::seccomp_data, nr) as u32,
        ),
        bpf_jump(BPF_JSET_K, X32_SYSCALL_BIT, 0, 1),
        bpf_ret(deny),
        // socket(2) 才看 domain；其它 syscall 跳过整个 socket 判断，直接到 io_uring 检查
        bpf_jump(BPF_JEQ_K, socket, 0, 4),
        bpf_stmt(BPF_LD_W_ABS, args0),
        bpf_jump(BPF_JEQ_K, libc::AF_UNIX as u32, 4, 0),
        bpf_jump(BPF_JEQ_K, libc::AF_NETLINK as u32, 3, 0),
        // 非 AF_UNIX / AF_NETLINK 的 socket：拒绝
        bpf_ret(deny),
        // 非 socket：只额外拦 io_uring_setup；其余一律放行
        bpf_jump(BPF_JEQ_K, io_uring_setup, 0, 1),
        bpf_ret(deny),
        bpf_ret(SECCOMP_RET_ALLOW),
    ]
}

/// 目的：装 seccomp 过滤器（调用方先做自检）。走到这里才失败 = 规则/安装步骤写错，带稳定标记。
fn install_network_filter() -> Result<(), String> {
    let Some(arch) = audit_arch() else {
        return Err(format!(
            "{}：本架构没有 seccomp 网络过滤器",
            SECCOMP_REJECTED_MARK
        ));
    };
    let mut filter = network_filter(arch);
    let prog = libc::sock_fprog {
        len: filter.len() as libc::c_ushort,
        filter: filter.as_mut_ptr(),
    };
    // SAFETY: prctl 是变参 FFI：PR_SET_NO_NEW_PRIVS 按内核契约 arg2 传 1（置位）、arg3..arg5 必须为 0（此处显式传 0）；
    //   无指针参数，内核只修改调用线程的 no_new_privs 位，失败返回 -1 由 errno 报告。
    if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } != 0 {
        return Err(format!(
            "{}：prctl(PR_SET_NO_NEW_PRIVS) 失败：{}",
            SECCOMP_REJECTED_MARK,
            std::io::Error::last_os_error()
        ));
    }
    // SAFETY: prog 是栈上合法的 sock_fprog：len 与 filter.len() 一致，filter 指针来自活着的 Vec，
    //   调用期间不重分配不 drop；内核在 prctl 返回前同步拷走过滤器，不保留指针。
    //   前面的 prctl(PR_SET_NO_NEW_PRIVS) 已成功（失败已提前返回）——非特权进程装 seccomp 的内核前置；
    //   第三参按 PR_SET_SECCOMP/SECCOMP_MODE_FILTER 契约传 sock_fprog 指针。
    if unsafe {
        libc::prctl(
            libc::PR_SET_SECCOMP,
            libc::SECCOMP_MODE_FILTER as libc::c_ulong,
            &prog as *const libc::sock_fprog,
        )
    } != 0
    {
        return Err(format!(
            "{}：prctl(PR_SET_SECCOMP) 失败：{}",
            SECCOMP_REJECTED_MARK,
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

/// 目的：seccomp 自检——确认本机既能建 AF_INET socket，又能在过滤器装上后挡住它，且 AF_UNIX 仍可用。
///   只看「装上了没有」不够：外层可能已经有过滤器挡住 socket（此时 allow 模式也无法恢复），
///   或我们的规则把 AF_UNIX 也一起砍了。
fn network_confines() -> bool {
    if super::selfcheck_forced_unavailable() {
        return false;
    }
    static EFFECTIVE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *EFFECTIVE.get_or_init(network_confines_probe)
}

/// 子进程退出码：1 = 过滤器有效；0 = 基线不允许 / 装不上 / 过滤器没挡住或误伤 AF_UNIX。
fn network_confines_probe() -> bool {
    // SAFETY: fork 在多线程进程里只复制调用线程，子进程在 exec/_exit 前只能做异步信号安全操作：
    //   下方子分支只做系统调用与构建过滤器所需的堆分配（系统 malloc 经 atfork 在子进程复位自身锁），
    //   不运行析构、不 flush stdio，所有路径以 libc::_exit 收尾；父分支 pid<0 提前返回，只对有效子 pid waitpid。
    let pid = unsafe { libc::fork() };
    if pid == 0 {
        // SAFETY: 本块运行在 fork 出的单线程子进程（pid==0）：socket/close 与 install_network_filter 里的
        //   prctl 都是内核校验参数的系统调用，过滤器构建的堆分配走 fork 安全的系统 malloc（atfork 复位锁）；
        //   不触碰其它线程可能持有的 Rust 内部锁，每条路径以 libc::_exit 结束，绝不返回父进程的 Rust 栈。
        unsafe {
            let baseline = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0);
            if baseline < 0 {
                libc::_exit(0);
            }
            libc::close(baseline);
            if install_network_filter().is_err() {
                libc::_exit(0);
            }
            let denied = libc::socket(libc::AF_INET, libc::SOCK_STREAM, 0);
            if denied >= 0 {
                libc::close(denied);
                libc::_exit(0);
            }
            let unix = libc::socket(libc::AF_UNIX, libc::SOCK_STREAM, 0);
            if unix < 0 {
                libc::_exit(0);
            }
            libc::close(unix);
            libc::_exit(1);
        }
    }
    if pid < 0 {
        return false;
    }
    let mut status: c_int = 0;
    // SAFETY: pid 是刚 fork 出的子进程（pid<0 已提前返回）；status 是独占可写的 c_int，由内核写入退出状态；
    //   本进程是该子进程的唯一收尸者，options=0 阻塞到它退出，返回后才读 status。
    unsafe {
        libc::waitpid(pid, &mut status, 0);
    }
    libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 1
}

/// 目的：net=false 时安装网络围栏；自检不过 = 本机环境结论，不是规则写错。
fn install_net() -> Result<(), String> {
    if !network_confines() {
        return Err("本机 seccomp 不产生实际约束（内核不支持或环境不允许）".to_string());
    }
    install_network_filter()
}

#[repr(C)]
struct RulesetAttr {
    handled_access_fs: u64,
}

#[repr(C)]
struct PathBeneathAttr {
    allowed_access: u64,
    parent_fd: i32,
}

fn sys_create_ruleset(attr: *const RulesetAttr, size: usize, flags: u32) -> i32 {
    // SAFETY: 变参 syscall 按 landlock_create_ruleset 契约传参：attr/size 由调用方配对——版本查询传 null/0/VERSION，
    //   建规则集传指向 repr(C) RulesetAttr（单 u64，与内核 UAPI 布局一致）的指针与 size_of；
    //   内核只在调用期间读取该结构，返回 fd 或负错误码。
    unsafe { libc::syscall(libc::SYS_landlock_create_ruleset, attr, size, flags) as i32 }
}

fn sys_add_rule(ruleset_fd: i32, rule_type: u32, attr: *const PathBeneathAttr, flags: u32) -> i32 {
    // SAFETY: ruleset_fd 是 create_ruleset 成功返回的有效 fd；attr 指向栈上 repr(C) PathBeneathAttr
    //   （allowed_access/parent_fd 偏移与 UAPI 一致，内核按 UAPI 大小读取），其 parent_fd 是有效 O_PATH fd；
    //   flags=0；内核在调用期间同步读取结构，不保留指针。
    unsafe {
        libc::syscall(
            libc::SYS_landlock_add_rule,
            ruleset_fd,
            rule_type,
            attr,
            flags,
        ) as i32
    }
}

fn sys_restrict_self(ruleset_fd: i32, flags: u32) -> i32 {
    // SAFETY: ruleset_fd 由调用方保证有效（创建失败已提前返回）；flags=0；调用方已先置 PR_SET_NO_NEW_PRIVS
    //   （内核前置）；无指针参数，内核把规则集应用到当前线程。
    unsafe { libc::syscall(libc::SYS_landlock_restrict_self, ruleset_fd, flags) as i32 }
}

/// 本机 Landlock ABI 版本（拿不到 = 内核不支持）。
fn abi_version() -> Result<i32, String> {
    let v = sys_create_ruleset(std::ptr::null(), 0, LANDLOCK_CREATE_RULESET_VERSION);
    if v < 0 {
        return Err(format!("{}", std::io::Error::last_os_error()));
    }
    Ok(v)
}

/// 按 ABI 去掉本内核不认识的那些位（否则 add_rule 会 EINVAL）。
fn mask_for(abi: i32, mut access: u64) -> u64 {
    if abi < 2 {
        access &= !FS_REFER;
    }
    if abi < 3 {
        access &= !FS_TRUNCATE;
    }
    access
}

/// 自检：本机 Landlock 装上之后是否真的产生约束（结果缓存，只探一次）。
/// 只问 ABI 版本不够——landlock_add_rule 会因为规则细节被内核拒（例如掩码带了该类型不支持的位），
/// 那之后 landlock_restrict_self 根本没被调用，围栏等于不存在。
fn landlock_confines() -> bool {
    // 测试专用的注入：探针要能确定性地走「本机不允许」这一路（见 confine::SELFCHECK_FAIL_FLAG）。
    if super::selfcheck_forced_unavailable() {
        return false;
    }
    static EFFECTIVE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *EFFECTIVE.get_or_init(landlock_confines_probe)
}

/// 装一个「什么都不放行」的最小 ruleset，再去读金丝雀：读不到才算本机真能围。
/// 子进程退出码：0 = 读到了（没约束）、1 = 被挡住（机制有效）、2 = 装不上（无法判定）。
fn landlock_confines_probe() -> bool {
    let canary = env::temp_dir().join(format!("solomni-landlock-selfcheck-{}", std::process::id()));
    if std::fs::write(&canary, "canary").is_err() {
        return false;
    }
    // SAFETY: fork 只复制调用线程：子分支（pid==0）只做系统调用与读金丝雀所需的堆分配（系统 malloc 经 atfork
    //   在子进程复位锁），不运行析构，所有路径以 libc::_exit 收尾；RulesetAttr 是 repr(C) 且与 UAPI 布局一致，
    //   按 size_of 传入，内核只在调用期间读取；restrict_self 前已置 PR_SET_NO_NEW_PRIVS；
    //   父分支 pid<0 不 waitpid，否则对有效子 pid 独占写 status，waitpid 返回后才读。
    let verdict = unsafe {
        let pid = libc::fork();
        if pid == 0 {
            let abi = match abi_version() {
                Ok(a) => a,
                Err(_) => libc::_exit(2),
            };
            let attr = RulesetAttr {
                handled_access_fs: mask_for(abi, RW_ALL | RO_ALL),
            };
            let fd = sys_create_ruleset(&attr, std::mem::size_of::<RulesetAttr>(), 0);
            if fd < 0 {
                libc::_exit(2);
            }
            if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                libc::_exit(2);
            }
            if sys_restrict_self(fd, 0) != 0 {
                libc::_exit(2);
            }
            let read = std::fs::read_to_string(&canary)
                .map(|s| s.contains("canary"))
                .unwrap_or(false);
            libc::_exit(if read { 0 } else { 1 });
        }
        if pid < 0 {
            0
        } else {
            let mut status: c_int = 0;
            libc::waitpid(pid, &mut status, 0);
            if libc::WIFEXITED(status) && libc::WEXITSTATUS(status) == 1 {
                1
            } else {
                0
            }
        }
    };
    let _ = std::fs::remove_file(&canary);
    verdict == 1
}

pub fn capability() -> Capability {
    let abi = abi_version().ok();
    let fs = abi.is_some() && landlock_confines();
    let net = network_confines();
    let note = match (fs, net) {
        (true, true) => format!(
            "Linux：Landlock（ABI {}）强制文件系统可达范围；seccomp 强制断网（net=false 时拒绝非本地 socket）",
            abi.unwrap_or(-1)
        ),
        (true, false) => format!(
            "Linux：Landlock（ABI {}）强制文件系统可达范围；断网机制不可用",
            abi.unwrap_or(-1)
        ),
        (false, true) => {
            "Linux：本机 Landlock 不产生实际约束——文件系统围栏如实降级；seccomp 断网可用"
                .to_string()
        }
        (false, false) => "Linux：本机文件系统围栏与断网机制都不可用——只有进程树围栏".to_string(),
    };
    Capability {
        fs,
        net,
        tree: true,
        note,
    }
}

/// 目的：`_prepared`（外层是否已完成本机授权）与 `_home`（容器 profile 的台账落点）只有 Windows 的容器围栏用得上：
///   Linux 的 Landlock 在守门进程里自足，也没有容器 profile 这一步。
pub fn run_fenced(
    spec: &FencePlan,
    _prepared: bool,
    _home: Option<&std::path::Path>,
    command: &str,
    policy: &crate::kernel::contracts::fence::FenceRunPolicy,
    report: &Sink,
) -> i32 {
    // 会话选了「无沙箱」：不装任何机制，直接跑（回执由外层按「无围栏」自陈）。
    if policy.unfenced {
        return spawn_tool(spec, command, report);
    }
    // 回环中继档：网络边界由命名空间给出，seccomp 那一档**不装**——装了会把宿主侧的 dial 一起挡掉。
    if let Some(ports) = spec.net.local_ports() {
        return run_local(spec, command, ports, policy, report);
    }
    // 文件系统与网络**独立**收口：一项装不上不该把另一项也丢掉。
    let fs = install_filesystem(spec, command);
    let net = if spec.net.on() { Ok(()) } else { install_net() };
    let missing = [
        (Piece::Fs, fs.as_ref().err(), RULES_REJECTED_MARK),
        (Piece::Net, net.as_ref().err(), SECCOMP_REJECTED_MARK),
    ];
    let required = (policy.require_fs && missing[0].1.is_some())
        || (policy.require_net && missing[1].1.is_some());
    // 正向边界声明的前提：**这次要求的**围栏真的都装上了（一项没装上就不声明）。
    let enforced = missing.iter().all(|(_, error, _)| error.is_none());
    // 这次要求强制且不许降级：如实拒绝执行（事实进通道，不往 stderr 打散文）。
    if required && !policy.allow_degraded {
        for (piece, error, mark) in missing {
            if let Some(error) = error {
                report.refused(piece, cause_of(error, mark));
            }
        }
        return FENCE_FAILED;
    }
    // 如实降级：机制装不上就不装，但不假装装上了（启动时已报告能力等级）。
    for (piece, error, mark) in missing {
        if let Some(error) = error {
            report.degraded(piece, cause_of(error, mark));
        }
    }
    if enforced {
        report.enforced();
    } else if fs.is_err() {
        // 无文件系统围栏时，范围上下文会变成假的边界说明；按实际生效情况剥掉。
        // SAFETY: 守门进程此时不需要并发读环境；只为即将 spawn 的子进程清一份诊断变量。
        unsafe {
            std::env::remove_var(crate::kernel::detail::launch::FENCE_SCOPE_ENV);
        }
    }
    spawn_tool(spec, command, report)
}

/// 目的：`NetPolicy::Local` 的落点——把命令起在只留回环的 netns 里，清单内端口经宿主中继接到 `127.0.0.1:<端口>`。
/// 约束：**网络这一项不许降级**——没有命名空间就等于把宿主回环上的一切（含产品端口）全送出去，
///   所以中继起不来一律拒绝执行（与 `confine::job` 对「本机落不出中继」同一口径）；
///   文件系统这一项仍与普通档一致，按策略降级或拒绝，两项独立判定。
/// 约束：规则在本进程构造（本模块是唯一懂 Landlock 的地方）、在容器内的子进程里应用，顺序不能颠倒——
///   守门进程自己先进了围栏，fork 出的中继就写不动 `/proc/self/uid_map`；这一档里守门进程本来也在容器外，
///   它要 dial 宿主回环替容器搬字节（与 Windows 的中继同形）。中继自己那条单文件只读授权必须在交给它之前
///   写进规则，否则它 `execve` 不动自己。
/// 返回：命令的退出码；拒绝执行时是 `FENCE_FAILED` 且**不写** exec 事实（外层据此说「命令未执行」）。
fn run_local(
    spec: &FencePlan,
    command: &str,
    ports: &[u16],
    policy: &crate::kernel::contracts::fence::FenceRunPolicy,
    report: &Sink,
) -> i32 {
    let mut fs_ok = true;
    let ruleset = match build_ruleset(spec, command).and_then(|fd| {
        // SAFETY: fd 是 build_ruleset 刚交出的有效 ruleset fd；grant_relay_exec 失败时这里是唯一关闭点，
        //   `?` 随即把错误传出闭包，fd 不再被使用（Ok(fd) 分支不会到达），无二次关闭。
        grant_relay_exec(fd).inspect_err(|_| unsafe {
            libc::close(fd);
        })?;
        Ok(fd)
    }) {
        Ok(fd) => Some(fd),
        Err(e) => {
            let cause = cause_of(&e, RULES_REJECTED_MARK);
            if policy.require_fs && !policy.allow_degraded {
                report.refused(Piece::Fs, cause);
                return FENCE_FAILED;
            }
            fs_ok = false;
            report.degraded(Piece::Fs, cause);
            None
        }
    };
    if !fs_ok {
        // 文件系统围栏没落上，就不能让 filetools 拿计划范围当生效边界来分类。
        // SAFETY: 守门进程此时不需要并发读环境；只为即将 spawn 的子进程清一份诊断变量。
        unsafe {
            std::env::remove_var(crate::kernel::detail::launch::FENCE_SCOPE_ENV);
        }
    }
    let outcome = container::run_relay(spec, command, ports, ruleset);
    if let Some(fd) = ruleset {
        // SAFETY: fd 来自 build_ruleset 成功且 grant_relay_exec 成功的 ruleset；run_relay 已返回，无论成败
        //   父进程这份 fd 副本都不再被使用（成功路径里子进程已在 pre_exec 应用 ruleset 并被 wait 收尸）；
        //   这里是唯一关闭点（grant_relay_exec 失败路径的 close 只在 ruleset=None 时发生）。
        unsafe {
            libc::close(fd);
        }
    }
    match outcome {
        Ok(code) => {
            // 正向声明的前提：这次要求的每一项都真装上了（Landlock 没落上就没有范围可说）。
            if fs_ok {
                report.enforced();
            }
            report.exec();
            code
        }
        // 中继起不来：命令一步都没走，按「我们这一步失败」拒绝，绝不退回无容器执行。
        Err(_) => {
            report.refused(Piece::Net, Cause::Broken);
            FENCE_FAILED
        }
    }
}

/// 目的：本平台能不能把 `Local` 落成端口级中继——本机建不出 netns 就是不能（不降级成回环全通）。
/// 约束：测试专用的注入开关优先，让探针能确定性地压出「本机不允许」那一路（见 `confine::SELFCHECK_FAIL_FLAG`）。
fn local_relay() -> bool {
    !super::selfcheck_forced_unavailable() && container::relay_available()
}

/// 目的：把工具进程拉起来并如实交回退出码；起来之后先写 exec——「命令执行过」的唯一凭据。
/// 约束：起不来时只回 FENCE_FAILED（没有 exec），外层据此仍说「命令未执行」。
fn spawn_tool(spec: &FencePlan, command: &str, report: &Sink) -> i32 {
    let mut cmd = shell_command(command);
    cmd.current_dir(&spec.cwd);
    // 父进程（守门进程）一死，工具进程跟着死——不留孤儿。
    // SAFETY: pre_exec 闭包在 fork 后 exec 前的子进程单线程上下文运行：只做 prctl(PR_SET_PDEATHSIG, SIGKILL)
    //   这一个异步信号安全系统调用（arg3..arg5 显式传 0），无捕获、无分配、无锁。
    unsafe {
        cmd.pre_exec(|| {
            libc::prctl(
                libc::PR_SET_PDEATHSIG,
                libc::SIGKILL as libc::c_ulong,
                0,
                0,
                0,
            );
            Ok(())
        });
    }
    match cmd.spawn() {
        Ok(mut child) => {
            report.exec();
            child
                .wait()
                .map(|s| s.code().unwrap_or(FENCE_FAILED))
                .unwrap_or(FENCE_FAILED)
        }
        Err(_) => FENCE_FAILED,
    }
}

/// 目的：装围栏并**如实分类**结果：自检不过 = 本机环境结论（降级照跑）；自检过了还装不上 = 我们写错了。
///   探针早就按这两类分别处理（前者如实跳过、后者响亮失败），运行期在未授权时段也照这一份结论走。
/// 目的：本次实际生效的路径级围栏——没有外层写 ACL 这一步，授权值不参与判据。
pub fn effective_paths(fs: bool, net: bool, _write_allowed: bool) -> (bool, bool) {
    (fs, net)
}

pub fn verify(spec: &FencePlan, command: &str) -> FenceVerdict {
    if !landlock_confines() {
        return FenceVerdict::EnvUnavailable(
            Note::error(codes::FENCE_MECH_UNAVAILABLE)
                .arg("reason", "linux-landlock")
                .arg("detail", ""),
        );
    }
    if spec.net.is_local() {
        if !local_relay() {
            return FenceVerdict::EnvUnavailable(
                Note::error(codes::FENCE_MECH_UNAVAILABLE)
                    .arg("reason", "linux-netns")
                    .arg("detail", ""),
            );
        }
    } else if !spec.net.on() && !network_confines() {
        return FenceVerdict::EnvUnavailable(
            Note::error(codes::FENCE_MECH_UNAVAILABLE)
                .arg("reason", "linux-seccomp")
                .arg("detail", ""),
        );
    }
    // 两条路都试一遍：自检说机制有效却装不上 = 我们写错了，如实归到 Broken。
    let fs = install_rules(spec, command);
    // `Local` 的网络边界由命名空间提供：这一档不装 seccomp 的 socket 过滤器（装了连宿主侧的 dial 也会被挡）。
    let net = if spec.net.on() || spec.net.is_local() {
        Ok(())
    } else {
        install_net()
    };
    match (fs, net) {
        (Ok(()), Ok(())) => FenceVerdict::Enforced,
        (Err(e), _) => FenceVerdict::Broken(
            Note::error(codes::FENCE_MECH_BROKEN)
                .arg("reason", "install")
                .arg("detail", format!("：{}", e)),
        ),
        (_, Err(e)) => FenceVerdict::Broken(
            Note::error(codes::FENCE_MECH_BROKEN)
                .arg("reason", "install")
                .arg("detail", format!("：{}", e)),
        ),
    }
}

/// 守门进程路径：装文件系统围栏（自检不过与规则装不上都如实降级照跑——能力等级已在启动报告里说过）。
fn install_filesystem(spec: &FencePlan, command: &str) -> Result<(), String> {
    if !landlock_confines() {
        return Err("本机 Landlock 不产生实际约束（内核不支持，或规则被内核拒绝）".to_string());
    }
    install_rules(spec, command)
}

/// 目的：按装好的计划造出 Landlock ruleset（含全部规则），把 fd 交给调用方——**不 restrict 自己**。
/// 约束：回环中继档要用它：规则在本进程构造（本模块是唯一懂 Landlock 的地方），应用发生在容器内的子进程里，
///   因为子进程要先写 id 映射、再进围栏（顺序反过来会被自己的围栏挡住 `/proc`）。
/// 返回：ruleset fd（调用方负责关）。
/// 错误：自检由调用方先做；走到这里还失败 = 规则/安装步骤写错，一律带稳定标记。
fn build_ruleset(spec: &FencePlan, command: &str) -> Result<i32, String> {
    let abi = abi_version().map_err(rules_rejected)?;
    let attr = RulesetAttr {
        handled_access_fs: mask_for(abi, RW_ALL | RO_ALL),
    };
    let fd = sys_create_ruleset(&attr, std::mem::size_of::<RulesetAttr>(), 0);
    if fd < 0 {
        return Err(rules_rejected(format!(
            "landlock_create_ruleset 失败：{}",
            std::io::Error::last_os_error()
        )));
    }
    // **先收集所有放行规则，最后统一挂**：挂上第一条之后进程自己也被约束，
    // 后续 add_rule 要 open 的路径可能已打不开（会被误报成「规则被拒绝」）；先算清楚再装。
    let mut wanted: Vec<(PathBuf, u64)> = Vec::new();
    let allowed_rw = mask_for(abi, RW_ALL);
    // 写授予（私有沙箱 home 隐含的那条 + 计划里的写授予）整棵子树读写：工具进程的 HOME / TEMP 在这里。
    for path in spec.write_roots() {
        wanted.push((path, allowed_rw));
    }
    // 读授予**一个写位都不给**。
    // Landlock 只有子树粒度（path-beneath），所以 Dir 与 Tree 在这里同价——按 Tree 落实，如实放宽（见 `Reach`）。
    for grant in &spec.grants {
        if grant.access == Access::Read && !grant.path.as_os_str().is_empty() {
            wanted.push((grant.path.clone(), RO_ALL));
        }
    }
    for p in LINUX_READ_ONLY_BASELINE {
        if LINUX_WRITABLE_BASELINE.contains(p) {
            continue;
        }
        let path = Path::new(*p);
        if path.exists() {
            wanted.push((path.to_path_buf(), RO_ALL));
        }
    }
    for p in LINUX_WRITABLE_BASELINE {
        let path = Path::new(p);
        if path.exists() {
            wanted.push((path.to_path_buf(), mask_for(abi, RO_ALL | FS_WRITE_FILE)));
        }
    }
    // 命令里解释器的安装目录也要只读放行：否则解释器装在 /usr 之外（pyenv、homebrew、自装）时，工具在围栏里起不来。
    for (dir, _) in interpreter_sites(command) {
        wanted.push((dir, RO_ALL));
    }
    for (path, access) in &wanted {
        add_rule(fd, path, *access).map_err(rules_rejected)?;
    }
    Ok(fd)
}

/// 目的：把造好的 ruleset 应用到**当前进程**，随后关掉 fd。
/// 错误：Landlock 要求先设「不许再提权」；任一步失败都带稳定标记（自检过了还失败 = 我们写错了）。
fn apply_ruleset(fd: i32) -> Result<(), String> {
    // Landlock 的前置条件：不许再提权。
    // SAFETY: prctl 是变参 FFI：PR_SET_NO_NEW_PRIVS 按内核契约 arg2 传 1、arg3..arg5 必须为 0（此处显式传 0）；
    //   无指针参数，内核只修改调用线程的 no_new_privs 位（Landlock 的前置），失败返回 -1 由 errno 报告。
    if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } != 0 {
        return Err(rules_rejected(format!(
            "prctl(PR_SET_NO_NEW_PRIVS) 失败：{}",
            std::io::Error::last_os_error()
        )));
    }
    if sys_restrict_self(fd, 0) != 0 {
        return Err(rules_rejected(format!(
            "landlock_restrict_self 失败：{}",
            std::io::Error::last_os_error()
        )));
    }
    // SAFETY: fd 是 build_ruleset 交出、restrict_self 已成功应用的有效 ruleset fd；Landlock 约束挂在进程上，
    //   关闭 fd 不会解除已生效的规则；apply_ruleset 是该 fd 的唯一关闭点，关后不再使用。
    unsafe {
        libc::close(fd);
    }
    Ok(())
}

/// 目的：普通档的「造好并立刻应用」——守门进程自己进围栏，命令原样继承。
fn install_rules(spec: &FencePlan, command: &str) -> Result<(), String> {
    apply_ruleset(build_ruleset(spec, command)?)
}

/// 目的：给中继进程本身补一条**单文件只读**授权——中继就是本产品的可执行文件，而它进了围栏之后才 `execve` 自己。
/// 约束：不给这一条，容器内的中继会在 `execve` 上吃 `EACCES`；与 Windows 侧 `FencePart::Relay` 是同一条要求。
fn grant_relay_exec(fd: i32) -> Result<(), String> {
    let exe = env::current_exe()
        .map_err(|e| rules_rejected(format!("取本产品可执行文件路径失败：{}", e)))?;
    add_rule(fd, &exe, RO_ALL).map_err(rules_rejected)
}

fn add_rule(ruleset_fd: i32, path: &Path, access: u64) -> Result<(), String> {
    let c = CString::new(path.as_os_str().as_encoded_bytes())
        .map_err(|_| format!("路径含非法字节：{}", path.display()))?;
    // SAFETY: c 是由路径字节构造的 CString：保证 NUL 结尾且无内嵌 NUL，as_ptr() 在调用期间有效、内核只读；
    //   O_PATH 只取文件引用不做访问检查，O_CLOEXEC 防继承；返回 fd 或 -1（下方已检查）。
    let parent = unsafe { libc::open(c.as_ptr(), libc::O_PATH | libc::O_CLOEXEC) };
    if parent < 0 {
        return Err(format!(
            "打不开允许的根（{}）：{}",
            path.display(),
            std::io::Error::last_os_error()
        ));
    }
    // 掩码必须跟根的类型对得上（内核对非目录 parent 会拒目录专属位，回 EINVAL）：
    // 少了这个分叉，规则链会在第一个「文件型基线路径」（/etc/ld.so.cache）上断掉，围栏一条都不生效。
    let allowed_access = match std::fs::metadata(path) {
        Ok(m) if m.is_dir() => access,
        Ok(_) => access & !DIR_ONLY,
        Err(e) => {
            // SAFETY: parent 是上方 open 成功（>=0 已检查）的有效 O_PATH fd；此早退分支是唯一关闭点，
            //   return 后不会再走到 add_rule 之后的 close，无二次关闭。
            unsafe {
                libc::close(parent);
            }
            return Err(format!("取允许的根的类型失败（{}）：{}", path.display(), e));
        }
    };
    let rule = PathBeneathAttr {
        allowed_access,
        parent_fd: parent,
    };
    let rc = sys_add_rule(ruleset_fd, LANDLOCK_RULE_PATH_BENEATH, &rule, 0);
    // SAFETY: parent 是有效的 O_PATH fd；sys_add_rule 已在调用期间把规则拷入内核（规则持有文件引用而非 fd 号），
    //   关闭 fd 不影响已挂规则；此路径唯一关闭点（metadata 失败的早退分支已另行关闭并返回）。
    unsafe {
        libc::close(parent);
    }
    if rc != 0 {
        return Err(format!(
            "landlock_add_rule 失败（{}）：{}",
            path.display(),
            std::io::Error::last_os_error()
        ));
    }
    Ok(())
}

/// 目的：本平台后端（Landlock 文件围栏 + seccomp 断网）。
pub(crate) struct Backend;

impl super::Confine for Backend {
    fn capability(&self) -> super::Capability {
        capability()
    }

    fn verify(&self, plan: &FencePlan, command: &str) -> super::FenceVerdict {
        verify(plan, command)
    }

    fn effective_paths(&self, fs: bool, net: bool, write_allowed: bool) -> (bool, bool) {
        effective_paths(fs, net, write_allowed)
    }
    /// 目的：本平台能落端口级中继（netns 只留回环 + 宿主侧按清单转发）——按本机事实判，不按平台写死。
    fn local_relay(&self) -> bool {
        local_relay()
    }

    /// 目的：落不出去的原因是「这台机器建不出网络命名空间」——与 `verify()` 里同一条原因 id。
    fn local_relay_reason(&self) -> &'static str {
        "linux-netns"
    }

    fn run(
        &self,
        plan: &FencePlan,
        prepared: super::Prepared,
        command: &str,
        policy: &crate::kernel::contracts::fence::FenceRunPolicy,
        report: &super::Sink,
    ) -> i32 {
        run_fenced(
            plan,
            prepared.prepared,
            prepared.root,
            command,
            policy,
            report,
        )
    }
}
