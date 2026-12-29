//! 目的：macOS 后端——seatbelt（sandbox_init，私有且已弃用的 ABI）把「可达到哪些路径」变成内核强制。
//! 管：生成 profile 文本——默认拒绝一切，再逐条放行运行基线（只读；/dev/null 例外：可写，供标准重定向丢弃输出）、
//!   计划里的写授予（读写）与读授予（只读）；
//!   网络按 `net`：`Public` = 放行出站，`Off` = 拒绝。
//! 不管：入站 / 局域网 / 回环的细分策略——本档只按 `net` 放行出站。
//! 联动：装不上时如实降级（按结构化事件回报，不往工具 stderr 写散文）；降级原因分「本机 ABI 失效」（环境结论）与「profile 被拒」（写错，探针硬失败）。

use super::{Capability, Cause, FENCE_FAILED, FenceVerdict, Piece, Sink, shell_command};
use crate::kernel::contracts::fence::{Access, FencePlan};
use crate::kernel::contracts::note::{Note, codes};
use crate::kernel::detail::io::env;
use crate::kernel::detail::launch::interpreter_sites;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};
use std::path::Path;

/// 目的：稳定标记：本机 seatbelt 机制有效（自检已过），但我们生成的 profile 被 sandbox_init 拒绝。
///   与「本机该私有 ABI 失效」是两回事——前者是 profile 写错（非法操作名/语法/转义），
///   探针据此响亮失败；后者才是环境结论，探针如实跳过。
pub const PROFILE_REJECTED_MARK: &str = "seatbelt profile 被拒绝";

// SAFETY: seatbelt 的私有 ABI；调用点先过自检，符号缺失即判定环境不可用。
unsafe extern "C" {
    fn sandbox_init(profile: *const c_char, flags: u64, errorbuf: *mut *mut c_char) -> c_int;
    fn sandbox_free_error(errorbuf: *mut c_char);
}

/// 只读运行基线：解释器与系统运行库所在处（脚本要跑起来必须读得到这些）。
const READ_ONLY_BASELINE: &[&str] = &[
    "/usr",
    "/bin",
    "/sbin",
    "/System",
    "/Library/Apple",
    "/private/etc",
    "/private/var/db/timezone",
    // 动态加载器的共享缓存（现代 macOS 上在这里）。
    "/private/var/db/dyld",
    "/dev/null",
    "/dev/zero",
    "/dev/urandom",
    "/dev/random",
    "/private/tmp",
];

pub fn capability() -> Capability {
    if seatbelt_confines() {
        Capability {
            fs: true,
            net: true,
            tree: true,
            note: "macOS：seatbelt（sandbox_init，私有且已弃用的 ABI）强制可达范围，并按 net 断网/放行出站"
                .to_string(),
        }
    } else {
        Capability {
            fs: false,
            net: false,
            tree: true,
            note: "macOS：本机 sandbox_init 不产生实际约束（该私有 ABI 在新版 macOS 上已失效）——文件系统与断网围栏如实降级，只有进程树围栏"
                .to_string(),
        }
    }
}

/// 自检：最小 profile `(deny default)` 装进子进程后，读金丝雀文件必须失败。
/// 这是**唯一**能分辨「机制在本机失效」与「我们的 profile 写错」的办法：
/// 前者如实降级，后者由探针响亮失败（见 tests/macos/probes/fence.rs）。
fn seatbelt_confines() -> bool {
    // 测试专用的注入：探针要能确定性地走「本机不允许」这一路（见 confine::SELFCHECK_FAIL_FLAG）。
    if super::selfcheck_forced_unavailable() {
        return false;
    }
    static EFFECTIVE: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *EFFECTIVE.get_or_init(seatbelt_confines_probe)
}

fn seatbelt_confines_probe() -> bool {
    let canary = env::temp_dir().join(format!("solomni-seatbelt-selfcheck-{}", std::process::id()));
    if std::fs::write(&canary, "canary").is_err() {
        return false;
    }
    let path = CString::new(canary.to_string_lossy().as_bytes()).expect("临时路径不含 NUL");
    let profile = CString::new("(version 1)(deny default)").expect("字面量不含 NUL");
    // 子进程退出码：0 = 读到了（没约束）、1 = 被挡住（机制有效）、2 = 装不上（无法判定）
    // SAFETY: fork 只复制调用线程：子分支只做 sandbox_init 与读金丝雀所需的系统调用和堆分配（系统 malloc 经
    //   atfork 在子进程复位锁），不运行析构，所有路径以 libc::_exit 收尾；profile 是活着的 CString（NUL 结尾），
    //   flags=0，&mut err 指向已初始化为 null 的合法指针槽，sandbox_init 仅在失败时写入错误串指针；
    //   父分支 fork 失败 pid<0 直接判 0（不对 -1 调 waitpid，避免退化为等任意子进程）；成功才 waitpid 独占写 status 后读。
    let verdict = unsafe {
        let pid = libc::fork();
        if pid == 0 {
            let mut err: *mut c_char = std::ptr::null_mut();
            let rc = sandbox_init(profile.as_ptr(), 0, &mut err);
            if rc != 0 {
                libc::_exit(2);
            }
            let read = std::fs::read_to_string(path.to_string_lossy().as_ref())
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

/// 目的：`_prepared`（外层是否已完成本机授权）与 `_home`（容器 profile 的台账落点）只有 Windows 的容器围栏用得上：
///   macOS 的 seatbelt 在守门进程里自足，也没有容器 profile 这一步。
pub fn run_fenced(
    spec: &FencePlan,
    _prepared: bool,
    _home: Option<&std::path::Path>,
    command: &str,
    policy: &crate::kernel::contracts::fence::FenceRunPolicy,
    report: &Sink,
) -> i32 {
    if policy.unfenced {
        return spawn_tool(spec, command, report);
    }
    // seatbelt 一次性整体装上：装不上 = 文件系统与（需要挡时的）网络一起没生效。
    let installed = install(spec, command);
    let enforced = installed.is_ok();
    if let Err(e) = installed {
        let cause = if e.starts_with(PROFILE_REJECTED_MARK) {
            Cause::ProfileRejected
        } else {
            Cause::Unavailable
        };
        let net_needed = !spec.net.on();
        let required = policy.require_fs || (policy.require_net && net_needed);
        let pieces: &[Piece] = if net_needed {
            &[Piece::Fs, Piece::Net]
        } else {
            &[Piece::Fs]
        };
        if required && !policy.allow_degraded {
            for piece in pieces {
                report.refused(*piece, cause);
            }
            return FENCE_FAILED;
        }
        for piece in pieces {
            report.degraded(*piece, cause);
        }
    } else {
        report.enforced();
    }
    if !enforced {
        // seatbelt 没装上就是无围栏：不能把计划范围当成生效边界交给 filetools。
        // SAFETY: 守门进程此时不需要并发读环境；只为即将 spawn 的子进程清一份诊断变量。
        unsafe {
            std::env::remove_var(crate::kernel::detail::launch::FENCE_SCOPE_ENV);
        }
    }
    spawn_tool(spec, command, report)
}

/// 目的：把工具进程拉起来并如实交回退出码；起来后先写 exec——它是「命令执行过」的唯一凭据。
/// 约束：拿不到退出码（被信号结束 / 起不来）时只回 FENCE_FAILED，不写 exec。
fn spawn_tool(spec: &FencePlan, command: &str, report: &Sink) -> i32 {
    let mut cmd = shell_command(command);
    cmd.current_dir(&spec.cwd);
    // 孤儿防护：**不要**给工具另起进程组——守门进程自成一组（由拉起它的一侧设置），
    // 杀那一组 = 连根杀整棵工具树（与 Windows 的 Job Object 同一套语义）；另起组会让工具逃出去变成孤儿。
    match cmd.spawn() {
        Ok(mut child) => {
            report.exec();
            match child.wait() {
                Ok(status) => status.code().unwrap_or(FENCE_FAILED),
                Err(_) => FENCE_FAILED,
            }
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
    if !seatbelt_confines() {
        return FenceVerdict::EnvUnavailable(
            Note::error(codes::FENCE_MECH_UNAVAILABLE)
                .arg("reason", "macos-abi")
                .arg("detail", ""),
        );
    }
    match install_profile(spec, command) {
        Ok(()) => FenceVerdict::Enforced,
        Err(e) => FenceVerdict::Broken(
            Note::error(codes::FENCE_MECH_BROKEN)
                .arg("reason", "install")
                .arg("detail", format!("：{}", e)),
        ),
    }
}

/// 守门进程路径：装围栏（自检不过与 profile 被拒都如实降级照跑——能力等级已在启动报告里说过）。
fn install(spec: &FencePlan, command: &str) -> Result<(), String> {
    if !seatbelt_confines() {
        return Err(
            "本机 sandbox_init 不产生实际约束（该私有 ABI 在新版 macOS 上已失效）".to_string(),
        );
    }
    install_profile(spec, command)
}

/// 生成并装上 profile（自检由调用方先做）：走到这里才失败 = profile 写错，一律带稳定标记。
fn install_profile(spec: &FencePlan, command: &str) -> Result<(), String> {
    let profile = profile_text(spec, command);
    // 排障开关：把解释器解析结果与完整 profile 打出来（探针打开它；正常运行不打，免得污染工具回执）。
    if env::var("SOLOMNI_FENCE_PROFILE").is_some() {
        let dirs: Vec<String> = interpreter_sites(command)
            .iter()
            .map(|(dir, _)| dir.display().to_string())
            .collect();
        eprintln!("[围栏] 命令：{}", command);
        eprintln!("[围栏] 解析出的解释器目录：{:?}", dirs);
        eprintln!("[围栏] seatbelt profile：\n{}", profile);
    }
    let c = CString::new(profile)
        .map_err(|_| format!("{}：profile 文本含非法字节", PROFILE_REJECTED_MARK))?;
    let mut errbuf: *mut c_char = std::ptr::null_mut();
    // SAFETY: c 是刚构造的 CString：NUL 结尾、调用期间活着，as_ptr() 只读；flags=0（无标志位）；
    //   &mut errbuf 是合法独占的指针槽（已初始化 null）；契约：失败时 sandbox_init 可能写入自分配的错误串指针
    //   （须交 sandbox_free_error 释放），成功不写；符号可用性已由调用方先过 seatbelt_confines 自检。
    let rc = unsafe { sandbox_init(c.as_ptr(), 0, &mut errbuf) };
    if rc != 0 {
        let why = if errbuf.is_null() {
            "sandbox_init 失败（未给出原因）".to_string()
        } else {
            // SAFETY: errbuf 非空（is_null 分支已排除）；指向 sandbox_init 失败时分配的 NUL 结尾 C 串，
            //   在 sandbox_free_error 之前有效；这里立即拷成自有 String，释放后不再借用。
            let s = unsafe { CStr::from_ptr(errbuf) }
                .to_string_lossy()
                .into_owned();
            // SAFETY: errbuf 是 sandbox_init 失败时写入的错误串指针（非空已检查），按契约只能交 sandbox_free_error
            //   释放；此处唯一释放点，s 已拷成自有 String，释放后无使用。
            unsafe { sandbox_free_error(errbuf) };
            s
        };
        return Err(format!("{}：{}", PROFILE_REJECTED_MARK, why));
    }
    Ok(())
}

/// 生成 seatbelt profile：默认拒绝，再逐条放行（路径按 seatbelt 的字符串转义）。
/// 只读范围 = 系统只读基线 + **命令里解释器的安装目录**（否则工具在围栏里起不来）；
/// 另外给所有被放行路径的祖先目录放行"只读元数据"（路径解析要能按名穿过）。
fn profile_text(spec: &FencePlan, command: &str) -> String {
    // 取舍写在这里：`file-read-metadata` 全局放行（只 stat），因为路径解析本身需要它；内容读取（file-read-data）仍逐条放行。
    // 另外 file-map-executable 必须全局放行——dyld 要 mmap 可执行文件与动态库，逐路径列举覆盖不全。
    let mut out = String::from(
        "(version 1)\n(deny default)\n(allow process*)\n(allow sysctl-read)\n(allow mach*)\n(allow ipc*)\n(allow signal)\n(allow system-socket)\n(allow system-fsctl)\n(allow system-info)\n(allow file-read-metadata)\n(allow file-read* (literal \"/\"))\n(allow file-map-executable)\n",
    );
    let mut ro_paths: Vec<String> = Vec::new();
    for p in READ_ONLY_BASELINE {
        let path = Path::new(p);
        if path.exists() {
            ro_paths.push(p.to_string());
        }
    }
    for (dir, _) in interpreter_sites(command) {
        ro_paths.push(dir.to_string_lossy().replace('\\', "/"));
    }
    // 读授予：只放 `file-read*`，一个写位都不给。seatbelt 的 subpath 天然递归，
    // 所以 Dir 与 Tree 在这里同价——按 Tree 落实，如实放宽（见 `Reach`）。
    for grant in &spec.grants {
        if grant.access == Access::Read && !grant.path.as_os_str().is_empty() {
            ro_paths.push(grant.path.to_string_lossy().replace('\\', "/"));
        }
    }
    ro_paths.sort();
    ro_paths.dedup();
    for p in &ro_paths {
        out.push_str(&format!("(allow file-read* (subpath \"{}\"))\n", escape(p)));
    }
    // 标准重定向要能丢弃输出（`>/dev/null` / `2>/dev/null`）：只给这个设备文件写权，不给整个 /dev。
    if Path::new("/dev/null").exists() {
        out.push_str("(allow file-write* (literal \"/dev/null\"))\n");
    }
    let mut rw_paths: Vec<String> = Vec::new();
    // 写授予（私有沙箱 home 隐含的那条 + 计划里的写授予）：读写整棵子树。
    for path in spec.write_roots() {
        let path = path.to_string_lossy().replace('\\', "/");
        rw_paths.push(path.clone());
        out.push_str(&format!(
            "(allow file-read* file-write* (subpath \"{}\"))\n",
            escape(&path)
        ));
    }
    // 祖先目录只放行"读元数据"：路径解析要能按名穿过它们（与 Windows 的 FILE_TRAVERSE 对称），
    // 但不能读内容——少了这条，被放行目录里的命令行都跑不起来（连路径都解析不了）。
    let mut metas: Vec<String> = Vec::new();
    for p in ro_paths.iter().cloned().chain(rw_paths) {
        let mut cur = p.as_str();
        while let Some(i) = cur.rfind('/') {
            if i == 0 {
                break;
            }
            cur = &cur[..i];
            metas.push(cur.to_string());
        }
    }
    metas.sort();
    metas.dedup();
    for m in &metas {
        // literal 而不是 subpath：穿过祖先只需要对**祖先本身**取元数据；
        // 用 subpath 会把整棵子树的元数据都放行，等于把围栏开成筛子。
        out.push_str(&format!(
            "(allow file-read-metadata (literal \"{}\"))\n",
            escape(m)
        ));
    }
    if spec.net.on() {
        // 只放行出站（DNS / HTTP 等客户端连接）；入站与绑定仍由 (deny default) 拒绝。
        out.push_str("(allow network-outbound)\n");
    } else {
        out.push_str("(deny network*)\n");
    }
    out
}

/// seatbelt profile 里的字符串转义：反斜杠与引号。
fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// 目的：本平台后端（seatbelt 文件与网络围栏）。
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
    /// 目的：本平台没有回环中继：`Local` 由守门进程拒绝，不降级成回环全通。
    fn local_relay(&self) -> bool {
        false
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
