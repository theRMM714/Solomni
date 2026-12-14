//! 目的：入口层的第二个程序入口——围栏守门（`--fence-run`）与长驻子进程守门（`--proc-watchdog`）。
//! 管：argv → 机制的分发：装好围栏跑模块作者的命令、按条处置围栏台账、盯核心收子进程组（macOS）。
//! 不管：围栏与进程账的机制本身（在 `crates/kernel/src/kernel/detail/confine` 与 `crates/kernel/src/kernel/detail/procs.rs`）；启动形态。
//! 联动：由工具进程按 `--fence-run` 拉起、由 `procs::watch` 按 `--proc-watchdog` 拉起；`src/main.rs` 负责分发。

use crate::kernel::contracts::note::Note;
use crate::units::business::i18n::api::{Lang, render};
use crate::units::pure::layout::api as layout;
use crate::units::pure::receipt::api as codes;

/// 目的：`--fence-revoke` 的用法（SID + 路径）；返回 2 让调用方直接收场。
fn revoke_usage() -> i32 {
    eprintln!(
        "{}",
        render(Lang::source(), &Note::error(codes::FENCE_USAGE_REVOKE))
    );
    2
}

/// 目的：守门模式——读回围栏参数与命令，装围栏 → 跑命令 → 以工具退出码收场（失败如实报错，不静默）。
pub fn fence_run(args: &[String], flag: usize) -> i32 {
    let raw_job = args.get(flag + 1).cloned().unwrap_or_default();
    let command = match args.iter().position(|a| a == "--") {
        Some(j) => args.get(j + 1).cloned().unwrap_or_default(),
        None => String::new(),
    };
    match crate::kernel::detail::confine::FenceJob::from_json(&raw_job) {
        Ok(job) => crate::kernel::detail::confine::run_fenced(&job, &command),
        Err(e) => {
            // 作业 JSON 拼错只可能是我们自己（生产路径不会走到）：留一条稳定 ASCII 前缀给探针与排障锚定。
            // 面向用户的围栏结论走结构化回报（fence.degraded / fence.refused），不走这条文本。
            eprintln!("fence.bad-job: {}", e);
            crate::kernel::detail::confine::FENCE_FAILED
        }
    }
}

/// 目的：长驻子进程守门模式（内部协议）：盯住核心 `<核心 pid>`，核心没了就收掉 `<子进程 pid>` 的进程组。
/// 返回：0 = 收完（或本来就没得收）；2 = 用法错 / 盯不住（如实报错）。
/// 约束：模式只在 macOS 上真起作用（Linux / Windows 由 `procs::guard` / `procs::bind` 兜）。
pub fn proc_watch(args: &[String], flag: usize) -> i32 {
    let pid = |i: usize| args.get(i).and_then(|s| s.parse::<u32>().ok());
    match (pid(flag + 1), pid(flag + 2)) {
        (Some(parent), Some(child)) => crate::kernel::detail::procs::watchdog_serve(parent, child),
        _ => {
            eprintln!(
                "{}",
                render(
                    Lang::source(),
                    &Note::error(codes::FENCE_USAGE_WATCHDOG)
                        .arg("flag", crate::kernel::detail::procs::WATCHDOG_FLAG)
                )
            );
            2
        }
    }
}

/// 目的：**按条处置**围栏台账（与 --fence-clean 的整体收尾并列）：列清单 / 还原一条 / 撤一条 / 删一个 profile。
/// 返回：Some(退出码) = 这组开关出现了并已处置（0 成功 / 1 失败 / 2 用法错）；None = 没出现（交给别的模式）。
/// 约束：与 --fence-clean 共用同一份台账与同一套 ACE 读法（confine 的 catalog / restore_one / revoke_grant /
///   remove_profile_one）；**未指定的条目一概不动**。
pub fn fence_grant(args: &[String], root: &std::path::Path) -> Option<i32> {
    let after = |flag: &str| -> Option<String> {
        args.iter()
            .position(|a| a == flag)
            .and_then(|i| args.get(i + 1))
            .cloned()
    };
    // 启动对账的手动入口（与启动期同一份实现）：按台账回收归属明确已死的陈旧授权。
    if args.iter().any(|a| a == "--fence-reconcile") {
        let rep = crate::kernel::detail::ledger::reconcile(&layout::state(root));
        if rep.errors.is_empty() {
            println!(
                "{}",
                render(
                    Lang::source(),
                    &Note::info(codes::FENCE_MECH_LINE).arg("line", rep.summary())
                )
            );
            return Some(0);
        }
        eprintln!(
            "{}",
            render(
                Lang::source(),
                &Note::error(codes::FENCE_MECH_LINE).arg("line", rep.summary())
            )
        );
        return Some(1);
    }
    // 撤授权：一个参数 = 外部工作区的机器级只读（显式动作，O(子树)，会慢）；两个参数 = 旧语义按 SID+路径。
    if args
        .iter()
        .any(|a| a == "--fence-revoke" || a.starts_with("--fence-revoke="))
    {
        let inline = args
            .iter()
            .find_map(|a| a.strip_prefix("--fence-revoke=").map(str::to_string));
        let (first, second) = match inline {
            Some(v) => (Some(v), None),
            None => {
                let i = args.iter().position(|a| a == "--fence-revoke").unwrap_or(0);
                (args.get(i + 1).cloned(), args.get(i + 2).cloned())
            }
        };
        match (first, second) {
            // 单参数不再是合法形式：撤授权必须指明是哪个 SID 的哪一条（工作区不再有机器级预授）。
            (Some(_), None) => return Some(revoke_usage()),
            (Some(sid), Some(path)) => {
                return Some(report(crate::kernel::detail::ledger::revoke_grant(
                    &layout::state(root),
                    &sid,
                    &std::path::PathBuf::from(path),
                )));
            }
            _ => return Some(revoke_usage()),
        }
    }
    // 列清单：机器可读优先（默认 JSON）；--human 给一行一句的可读版。恒退出 0，判定归调用方。
    if args.iter().any(|a| a == "--fence-ledger") {
        let view = crate::kernel::detail::ledger::ledger(&layout::state(root));
        if args.iter().any(|a| a == "--human") {
            for line in ledger_lines(&view) {
                println!(
                    "{}",
                    render(
                        Lang::source(),
                        &Note::info(codes::FENCE_MECH_LINE).arg("line", line)
                    )
                );
            }
        } else {
            match serde_json::to_string_pretty(&view) {
                Ok(text) => println!("{}", text),
                Err(e) => {
                    eprintln!(
                        "{}",
                        render(
                            Lang::source(),
                            &Note::error(codes::FENCE_LEDGER_SERIALIZE_FAILED).arg("detail", e)
                        )
                    );
                    return Some(1);
                }
            }
        }
        return Some(0);
    }
    // 按路径只还原一条快照（其余条目与整份 DACL 不受影响）。
    if args.iter().any(|a| a == "--fence-restore") {
        let Some(path) = after("--fence-restore") else {
            eprintln!(
                "{}",
                render(Lang::source(), &Note::error(codes::FENCE_USAGE_RESTORE))
            );
            return Some(2);
        };
        return Some(report(crate::kernel::detail::ledger::restore_one(
            &layout::state(root),
            &std::path::PathBuf::from(path),
        )));
    }
    // 按名只删一个容器 profile。
    if args.iter().any(|a| a == "--fence-profile-rm") {
        let Some(name) = after("--fence-profile-rm") else {
            eprintln!(
                "{}",
                render(Lang::source(), &Note::error(codes::FENCE_USAGE_PROFILE_RM))
            );
            return Some(2);
        };
        return Some(report(crate::kernel::detail::ledger::remove_profile_one(
            &layout::state(root),
            &name,
        )));
    }
    None
}

/// 一行一句的可读清单（时间记 Unix 秒：不引时区与本地化）。
fn ledger_lines(view: &crate::kernel::detail::ledger::Ledger) -> Vec<String> {
    use crate::kernel::detail::ledger::LedgerEntry;
    let mut out: Vec<String> = Vec::new();
    if !view.note.is_empty() {
        out.push(view.note.clone());
    }
    for e in &view.entries {
        let LedgerEntry {
            kind,
            sid,
            path,
            rights,
            at,
            present,
            owners,
            ace_sids,
            notes,
        } = e;
        let state = if *present { "present" } else { "absent" };
        let mut line = match *kind {
            "snapshot" => render(
                Lang::source(),
                &Note::info(codes::FENCE_LEDGER_SNAPSHOT)
                    .arg("path", path)
                    .arg("at", at)
                    .arg("state", state),
            ),
            "grant" => render(
                Lang::source(),
                &Note::info(codes::FENCE_LEDGER_GRANT)
                    .arg("sid", sid)
                    .arg("path", path)
                    .arg("rights", format!("0x{:X}", rights.unwrap_or(0)))
                    .arg("at", at)
                    .arg("state", state),
            ),
            _ => render(
                Lang::source(),
                &Note::info(codes::FENCE_LEDGER_PROFILE)
                    .arg("path", path)
                    .arg("at", at)
                    .arg("state", state),
            ),
        };
        if !owners.is_empty() {
            let who: Vec<String> = owners
                .iter()
                .map(|o| {
                    if o.lease.is_empty() {
                        render(
                            Lang::source(),
                            &Note::info(codes::FENCE_LEDGER_OWNER)
                                .arg("pid", o.pid)
                                .arg("start", o.start),
                        )
                    } else {
                        render(
                            Lang::source(),
                            &Note::info(codes::FENCE_LEDGER_OWNER_LEASE)
                                .arg("pid", o.pid)
                                .arg("start", o.start)
                                .arg("lease", &o.lease),
                        )
                    }
                })
                .collect();
            line.push_str(&render(
                Lang::source(),
                &Note::info(codes::FENCE_LEDGER_OWNERS).arg("who", who.join("、")),
            ));
        }
        if !ace_sids.is_empty() {
            line.push_str(&render(
                Lang::source(),
                &Note::info(codes::FENCE_LEDGER_ACE_SIDS).arg("sids", ace_sids.join("、")),
            ));
        }
        for n in notes {
            line.push_str(&render(
                Lang::source(),
                &Note::info(codes::FENCE_LEDGER_NOTE).arg("note", n),
            ));
        }
        out.push(line);
    }
    if out.is_empty() {
        out.push(render(
            Lang::source(),
            &Note::info(codes::FENCE_LEDGER_EMPTY),
        ));
    }
    out
}

/// 把一次按条处置的结果如实打到用户面：成功一句话，失败写清为什么。
fn report(done: Result<String, String>) -> i32 {
    match done {
        Ok(msg) => {
            println!(
                "{}",
                render(
                    Lang::source(),
                    &Note::info(codes::FENCE_MECH_LINE).arg("line", msg)
                )
            );
            0
        }
        Err(e) => {
            eprintln!(
                "{}",
                render(
                    Lang::source(),
                    &Note::error(codes::FENCE_MECH_LINE).arg("line", e)
                )
            );
            1
        }
    }
}

/// 目的：--fence-clean-local 的按根收尾——只收这个产品根台账里的按次 / 会话授权、快照与 profile。
/// 约束：不扫全机 profile、不动机器级授权；夹具根必须独占，单测 teardown 用这条。
pub fn fence_clean_local(root: &std::path::Path) -> i32 {
    report(crate::kernel::detail::ledger::clean(&layout::state(root)))
}

/// 目的：--fence-clean 的整体收尾——按台账回收陈旧授权（隐藏模式，用户经文档知道它）。
/// 约束：台账可能不存在（探针、夹具的台账被删、进程被杀）；回收结果如实报告。
pub fn fence_clean(root: &std::path::Path) -> i32 {
    let mut lines: Vec<String> = Vec::new();
    let mut failed = false;
    match crate::kernel::detail::ledger::clean_all(&layout::state(root)) {
        Ok(msg) => lines.push(msg),
        Err(e) => {
            lines.push(render(
                Lang::source(),
                &Note::error(codes::FENCE_CLEAN_RECLAIM_FAILED).arg("detail", e),
            ));
            failed = true;
        }
    }
    // 孤儿授权清扫必须排在 profile 清扫**之前**：profile 删了就派生不出 SID，没法按 SID 找残留。
    match crate::kernel::detail::ledger::sweep_orphan_aces(root) {
        Ok(0) => {
            if crate::kernel::api::platform::HAS_EXTERNAL_ACL_STEP {
                lines.push(render(
                    Lang::source(),
                    &Note::info(codes::FENCE_CLEAN_NO_ORPHAN_ACES),
                ));
            }
        }
        Ok(n) => lines.push(render(
            Lang::source(),
            &Note::info(codes::FENCE_CLEAN_ORPHAN_ACES).arg("count", n),
        )),
        Err(e) => {
            lines.push(render(
                Lang::source(),
                &Note::error(codes::FENCE_CLEAN_ORPHAN_ACES_FAILED).arg("detail", e),
            ));
            failed = true;
        }
    }
    match crate::kernel::detail::ledger::sweep_profiles() {
        Ok(n) => lines.push(render(
            Lang::source(),
            &Note::info(codes::FENCE_CLEAN_PROFILES).arg("count", n),
        )),
        Err(e) => {
            lines.push(render(
                Lang::source(),
                &Note::error(codes::FENCE_CLEAN_PROFILES_FAILED).arg("detail", e),
            ));
            failed = true;
        }
    }
    // 视图盘是 Windows 独有的盘符映射：崩溃残留的映射与登记也在这次清扫里回收，
    // 不必等下一个实例启动时才被顺手清掉（否则 --fence-clean 之后盘符还挂着）。
    if crate::kernel::api::platform::IS_WINDOWS {
        let reclaimed = crate::units::business::viewdrive::api::view_drive_sweep(root);
        lines.push(match reclaimed {
            0 => render(
                Lang::source(),
                &Note::info(codes::FENCE_CLEAN_NO_VIEW_DRIVES),
            ),
            n => render(
                Lang::source(),
                &Note::info(codes::FENCE_CLEAN_VIEW_DRIVES).arg("count", n),
            ),
        });
    }
    for line in &lines {
        if failed {
            eprintln!(
                "{}",
                render(
                    Lang::source(),
                    &Note::error(codes::FENCE_CLEAN_FAILED_LINE).arg("line", line)
                )
            );
        } else {
            println!(
                "{}",
                render(
                    Lang::source(),
                    &Note::info(codes::FENCE_CLEAN_DONE_LINE).arg("line", line)
                )
            );
        }
    }
    if failed { 1 } else { 0 }
}
