//! 目的：启动期的围栏事实：本机能力、Windows 容器授权、首次授权问答与报告。
//! 管：围栏能力判定、人机问答与授权写回；`FenceReport` 是唯一一份事实。
//! 不管：各探针的实现（`entry/probes/`）、能力内部机制（`crate::kernel::detail::confine`）、
//!   会话级的围栏要求（那由会话创建时选的执行环境策略决定）。
//! 联动：`src/main.rs` 在装配后调用；`entry/web.rs` 读 `FenceReport`；`docs/` 的围栏说明。

use std::io::{BufRead, Write};

/// 目的：环境变量优先于设置里的写 ACL 授权；只认 1/0，其它值不覆盖。
pub(crate) fn authorize(env: Option<&str>, setting: bool) -> bool {
    match env {
        Some("1") => true,
        Some("0") => false,
        _ => setting,
    }
}

/// 目的：启动报告先说清这台机器能装什么、以及 Windows 容器授权有没有打开。
pub(crate) fn print_fence_report(report: &FenceReport) {
    let usable = |ok: bool| if ok { "可用" } else { "不可用" };
    eprintln!(
        "[围栏] 本机能力：文件系统={} 断网={} 进程树={}（{}）",
        usable(report.cap.fs),
        usable(report.cap.net),
        usable(report.cap.tree),
        report.cap.note
    );
    eprintln!(
        "[围栏] 容器授权={}（{}）",
        fence_auth_label(report.write_allowed),
        fence_auth_note(report.write_allowed)
    );
}

/// 目的：可注入读写的 y/n 提问——启动引导与测试用同一套默认值（空行 = 默认项）。
pub(crate) fn ask_yes_no<R: BufRead, W: Write>(
    reader: &mut R,
    writer: &mut W,
    question: &str,
    default_yes: bool,
) -> bool {
    let hint = if default_yes { "[Y/n]" } else { "[y/N]" };
    let _ = write!(writer, "{} {} ", question, hint);
    let _ = writer.flush();
    let mut answer = String::new();
    if reader.read_line(&mut answer).is_err() {
        return default_yes;
    }
    match answer.trim().to_ascii_lowercase().as_str() {
        "y" | "yes" => true,
        "n" | "no" => false,
        _ => default_yes,
    }
}

/// 目的：把 Windows 的写 ACL 授权落进设置；调用方负责让授权事实立即生效（不用重启）。
pub(crate) fn write_acl_setting(
    registry: &mut dyn crate::units::business::catalog::registry::api::Registry,
    value: bool,
) -> Result<(), String> {
    let mut app = registry.app_settings();
    app.sandbox.machine.windows.write_acl = value;
    registry.set_app_settings(app)
}

/// 目的：首次启动（没有 settings.yaml）时先给一次授权机会；只 Windows、只 TTY、无环境变量覆盖。
///   返回 true = 已写盘，调用方继续本次启动并在后台补机器级预授；false = 没写（用户暂不授权/不适用）。
pub(crate) fn maybe_onboard_windows<R: BufRead, W: Write>(
    settings_exists: bool,
    tty: bool,
    fence_write_env: Option<&str>,
    cap: &crate::kernel::detail::confine::Capability,
    registry: &mut dyn crate::units::business::catalog::registry::api::Registry,
    reader: &mut R,
    writer: &mut W,
) -> Result<bool, String> {
    if !crate::kernel::api::platform::HAS_EXTERNAL_ACL_STEP
        || settings_exists
        || !tty
        || fence_write_env.is_some()
        || !cap.fs
        || !cap.net
    {
        return Ok(false);
    }
    let _ = writeln!(
        writer,
        "[围栏] Windows 的容器围栏需要授权 Solomni 在工具执行时给 agent 沙箱目录写 ACL。"
    );
    let _ = writeln!(
        writer,
        "[围栏] 授权会记进台账，可用 --fence-clean 撤销；程序默认不写。"
    );
    if !ask_yes_no(reader, writer, "[围栏] 现在授权并启用容器围栏？", true) {
        return Ok(false);
    }
    write_acl_setting(registry, true)?;
    Ok(true)
}

/// 目的：启动报告与 Web 概览共用的一份围栏事实：本机能力 + 本次授权后的路径级围栏。
/// 约束：授权只影响 Windows 的目录 ACL；其它平台由 `Capability::effective_paths` 判成与本机能力相同。
///   这里不再有「全局要求」——每条会话要什么由它创建时选的执行环境策略决定。
pub(crate) struct FenceReport {
    pub(crate) cap: crate::kernel::detail::confine::Capability,
    pub(crate) write_allowed: bool,
    pub(crate) fs: bool,
    pub(crate) net: bool,
}

impl FenceReport {
    /// 目的：按本机能力与本次授权算出同一份事实；启动报告与 Web 不再各编一套。
    pub(crate) fn new(
        cap: crate::kernel::detail::confine::Capability,
        write_allowed: bool,
    ) -> Self {
        let (fs, net) = cap.effective_paths(write_allowed);
        Self {
            cap,
            write_allowed,
            fs,
            net,
        }
    }
}

/// 目的：本次授权状态的人类可读标签——Unix 没有外层写 ACL 这一步，不能显示成"未授权"。
pub(crate) fn fence_auth_label(write_allowed: bool) -> &'static str {
    if !crate::kernel::api::platform::HAS_EXTERNAL_ACL_STEP {
        return "不适用";
    }
    if write_allowed {
        "已授权"
    } else {
        "未授权"
    }
}

/// 目的：本次授权影响的说明——只讲 Windows 的目录 ACL，避免让 Unix 读者以为还有一步授权没做。
pub(crate) fn fence_auth_note(write_allowed: bool) -> &'static str {
    if !crate::kernel::api::platform::HAS_EXTERNAL_ACL_STEP {
        return "sandbox.machine.windows.write_acl 只影响 Windows 的目录 ACL；本平台围栏在守门进程里自足，与授权无关";
    }
    if write_allowed {
        "容器围栏按本机能力装，写入的权限项逐条记台账"
    } else {
        "不写本机任何权限项，带围栏的执行环境会显示为不可用；要启用：设置里打开，或 .home/settings.yaml 写 sandbox.machine.windows.write_acl: true"
    }
}
