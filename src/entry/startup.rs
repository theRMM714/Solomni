//! 目的：启动期的围栏事实：本机能力、Windows 容器授权、首次授权问答与报告。
//! 管：围栏能力判定、人机问答与授权写回；`FenceReport` 是唯一一份事实。
//! 不管：各探针的实现（`entry/probes/`）、能力内部机制（`crate::kernel::detail::confine`）、
//!   会话级的围栏要求（那由会话创建时选的执行环境策略决定）。
//! 联动：`src/main.rs` 在装配后调用；`entry/web.rs` 读 `FenceReport`；`docs/` 的围栏说明。

use crate::units::business::viewdrive::api::{
    ViewLetterChange, view_drive_enabled, view_drive_reserve_letter,
};
use std::io::{BufRead, Write};
use std::path::Path;

/// 目的：环境变量优先于设置里的写 ACL 授权；只认 1/0，其它值不覆盖。
pub(crate) fn authorize(env: Option<&str>, setting: bool) -> bool {
    match env {
        Some("1") => true,
        Some("0") => false,
        _ => setting,
    }
}

/// 目的：启动报告先说清这台机器能装什么、以及 Windows 容器授权有没有打开。
/// 返回：准备好的一行行事实——由入口按终端能力决定写转录区还是 stderr。
pub(crate) fn fence_report_lines(report: &FenceReport) -> Vec<String> {
    let usable = |ok: bool| if ok { "可用" } else { "不可用" };
    let mut lines = vec![format!(
        "[围栏] 本机能力：文件系统={} 断网={} 进程树={}（{}）",
        usable(report.cap.fs),
        usable(report.cap.net),
        usable(report.cap.tree),
        report.cap.note
    )];
    // 端口级回环中继是按本机判的能力（Linux 要看这台机器建不建得出网络命名空间）：落不下去时 `Local` 档
    //   会拒绝执行，这里先把原因与出路说清楚，不等用户撞上一次失败才问（原因词与回执共用 locales 的 enum-reason-*）。
    let relay = crate::kernel::api::fence::local_relay_available();
    lines.push(format!(
        "[围栏] 端口级回环中继={}",
        if relay {
            "可用：Local 档按端口清单放行，容器内的 127.0.0.2 经中继到宿主的 127.0.0.1".to_string()
        } else {
            format!(
                "不可用：{}",
                crate::units::business::i18n::api::enum_word(
                    crate::units::business::i18n::api::Lang::source(),
                    "reason",
                    crate::kernel::api::fence::local_relay_reason(),
                )
            )
        }
    ));
    lines.push(format!(
        "[围栏] 容器授权={}（{}）",
        fence_auth_label(report.write_allowed),
        fence_auth_note(report.write_allowed)
    ));
    lines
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

/// 目的：启动期定字母的结论——继续分配视图盘，或本次改用真实路径。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ViewLetterOutcome {
    Continue,
    SkipPaths,
}

/// 目的：启动期把视图盘的预留字母定下来——预留字母被别的程序占着就先换字母，再谈分配盘符。
/// 返回：`Continue` = 照常分配视图盘；`SkipPaths` = 本次按真实路径启动（开关关着、用户放弃、没有终端）。
/// 约束：只在视图盘开关生效时做事；换字母会把容器内已生成的环境标成待重建（它们的坐标记的是旧字母）。
///   非交互（Web / 管道）没有地方问人：把冲突与两条出路说清楚后按真实路径继续——不悄悄换个字母，
///   换了字母，容器里现成的 venv / node_modules 就都指向一个不存在的盘。
pub(crate) fn resolve_view_letter<R: BufRead, W: Write>(
    root: &Path,
    tty: bool,
    env_letter: Option<&str>,
    reader: &mut R,
    writer: &mut W,
) -> ViewLetterOutcome {
    if !view_drive_enabled() {
        return ViewLetterOutcome::Continue;
    }
    let mut want = env_letter
        .map(str::trim)
        .filter(|value| !value.is_empty())
        .map(str::to_string);
    loop {
        match view_drive_reserve_letter(root, want.as_deref()) {
            Ok(change) => {
                report_letter(writer, &change);
                return ViewLetterOutcome::Continue;
            }
            Err(e) => {
                let _ = writeln!(writer, "[围栏] 视图盘字母用不了：{}", e);
                if !tty {
                    let _ = writeln!(
                        writer,
                        "[围栏] 没有可交互的终端：本次按真实路径启动；换字母后可恢复（设置 SOLOMNI_VIEW_LETTER=<字母>）"
                    );
                    return ViewLetterOutcome::SkipPaths;
                }
                let _ = write!(writer, "[围栏] 输入一个可用盘符（C–Z，直接回车放弃）：");
                let _ = writer.flush();
                let mut line = String::new();
                if reader.read_line(&mut line).is_err() {
                    return ViewLetterOutcome::SkipPaths;
                }
                let line = line.trim();
                if line.is_empty() {
                    let _ = writeln!(writer, "[围栏] 没换字母：本次按真实路径启动。");
                    return ViewLetterOutcome::SkipPaths;
                }
                want = Some(line.to_string());
            }
        }
    }
}

/// 目的：换过字母就报出旧新字母与被标成待重建的环境；字母没变不吭声（每次启动都念一遍是噪音）。
fn report_letter<W: Write>(writer: &mut W, change: &ViewLetterChange) {
    let Some(old) = &change.replaced_from else {
        return;
    };
    let _ = writeln!(writer, "[围栏] 视图盘字母 {} → {}。", old, change.letter);
    if change.retired.is_empty() {
        let _ = writeln!(writer, "[围栏] 容器里还没有要重建的环境。");
        return;
    }
    let _ = writeln!(
        writer,
        "[围栏] 这些容器内环境已标成待重建（下次在沙箱里按新字母重新生成）："
    );
    for path in &change.retired {
        let _ = writeln!(writer, "[围栏]   {}", path);
    }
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

/// 目的：启动相事实：项目内工具链的逐行结论（事实 + 缺口）。
pub(crate) fn report_toolchains(
    line: &dyn Fn(&str),
    base: &crate::units::business::catalog::packages::api::BaseFacts,
    applied: &crate::entry::toolchains::Applied,
) {
    for l in crate::units::business::system::api::toolchain_lines(base) {
        line(&format!("[工具链] {l}"));
    }
    for w in &applied.warnings {
        line(&format!("[工具链] {w}"));
    }
}

/// 目的：根目录结论：给用户看一行，日志照抄一份。
pub(crate) fn report_root(line: &dyn Fn(&str), log: &dyn crate::kernel::ports::Log, note: &str) {
    line(&format!("[根目录] {note}"));
    log.warn("main::root", note);
}

/// 目的：工具链的生效情况与警告落日志。
pub(crate) fn log_toolchains(
    log: &dyn crate::kernel::ports::Log,
    applied: &crate::entry::toolchains::Applied,
) {
    if !applied.active.is_empty() {
        log.info(
            "main::toolchains",
            &format!(
                "项目内工具链：{}",
                applied
                    .active
                    .iter()
                    .map(|(id, version)| format!("{} {}", id, version))
                    .collect::<Vec<_>>()
                    .join("、")
            ),
        );
    }
    for w in &applied.warnings {
        log.warn("main::toolchains", w);
    }
}

/// 目的：围栏台账的启动对账（装配期，会话尚未开工）。
pub(crate) fn reconcile_ledger(
    line: &dyn Fn(&str),
    log: &dyn crate::kernel::ports::Log,
    root: &Path,
) -> crate::units::pure::boot::api::Status {
    use crate::units::pure::boot::api::Status;
    let rep =
        crate::kernel::detail::ledger::reconcile(&crate::units::pure::layout::api::state(root));
    if rep.has_activity() {
        line(&format!("[围栏] 启动对账：{}", rep.summary()));
    }
    if rep.errors.is_empty() {
        Status::Done
    } else {
        log.warn("main::fence_reconcile", &rep.summary());
        Status::Failed(rep.summary())
    }
}

/// 目的：长驻子进程账的启动对账（Unix 确认命令行标记才动手）。
pub(crate) fn reconcile_processes(
    line: &dyn Fn(&str),
    book: &crate::kernel::detail::procs::ProcessBook,
) -> crate::units::pure::boot::api::Status {
    use crate::units::pure::boot::api::Status;
    let rep = book.reconcile();
    if rep.touched() {
        line(&format!(
            "[进程] 启动对账：清掉 {} 条已不在的登记，收掉 {} 个孤儿，仍有 {} 个在跑",
            rep.dropped,
            rep.killed,
            rep.alive.len()
        ));
    }
    Status::Done
}

/// 目的：围栏能力如实告知（不强于实际：机制缺什么就说缺什么）。
pub(crate) fn report_fence_capability(
    line: &dyn Fn(&str),
    log: &dyn crate::kernel::ports::Log,
    cap: &crate::kernel::detail::confine::Capability,
) {
    log.info(
        "main::fence",
        &format!(
            "围栏能力：文件系统={} 断网={} 进程树={}；{}",
            cap.fs, cap.net, cap.tree, cap.note
        ),
    );
    line(&format!("[围栏] {}", cap.note));
}

/// 目的：围栏事实报告：造一份 `FenceReport` 并把它的几行事实写出去（返回给状态页复用）。
pub(crate) fn report_fence(
    line: &dyn Fn(&str),
    cap: &crate::kernel::detail::confine::Capability,
    authorized: bool,
) -> FenceReport {
    let report = FenceReport::new(cap.clone(), authorized);
    for l in fence_report_lines(&report) {
        line(&l);
    }
    report
}
