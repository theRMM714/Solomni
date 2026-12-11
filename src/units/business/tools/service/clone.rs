//! 目的：`work_clone` 的执行——把共享工作树忠实拷进私有沙箱的 `.clone/<label>`，供 shell 就地跑测试；以及 `clean` 永久清理这份 scratch。
//! 管：源路径校验与共享区读权限收口、活态树遍历（含未跟踪依赖）、磁盘余量守卫、逐文件复制与回执；clean 直接删 scratch。
//! 不管：复制机制（在 `SysIo` 适配层与内核）；围栏与按会话 ACL（work_clone 是宿主侧批量 IO，与 read/write 同信任边界，不进容器）；版本提交 / 基线 / refs（纯文件系统快照，不产生任何版本对象）。
//! 联动：由 `service/systool.rs` 的 `execute_with_budget` 按 `WORK_CLONE` 路由进来；寻址与读权限用 `workbench` 的 `Bench` / `SharedScope`；路径原语取 `kernel::api`，卷余量经 `SysIo::volume`。

use crate::kernel::api::note::Note;
use crate::kernel::api::path::{clean_rel, join_rel};
use crate::units::business::i18n::api::{Lang, render};
use crate::units::business::tools::domain::systool::{ToolOutcome, fail};
use crate::units::business::tools::ports::{CopyMethod, SysIo, WalkOpts};
use crate::units::business::workbench::api::Bench;
use crate::units::pure::receipt::api as codes;
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

/// 目的：scratch 在私有沙箱里的保留目录名——所有 clone 副本落在它下面；进 `.workignore` 种子，不污染未跟踪清单与提交展开。
const CLONE_DIR: &str = ".clone";

/// 目的：克隆之后磁盘至少还要剩下的百分比（按全量上界保守预留）。
const MIN_FREE_PERCENT: u128 = 15;

/// 目的：执行一次 `work_clone`（`action` = clone 缺省 / clean）。
/// 约束：`label` 必须是单层目录名（无路径分隔与穿越），副本恒落在私有沙箱 `.clone/<label>`；不写共享区一字节。
pub fn run(sb: &Bench, io: &dyn SysIo, args: &Value) -> ToolOutcome {
    let action = args
        .get("action")
        .and_then(|v| v.as_str())
        .unwrap_or("clone");
    let raw_label = args.get("label").and_then(|v| v.as_str()).unwrap_or("test");
    let label = match clean_rel(raw_label) {
        Ok(l) if !l.contains('/') => l,
        Ok(_) => {
            return fail(render(
                Lang::source(),
                &Note::info(codes::TOOLS_CLONE_BAD_LABEL),
            ));
        }
        Err(e) => {
            return fail(render(
                Lang::source(),
                &Note::info(codes::TOOLS_CLONE_LABEL_INVALID).arg("error", e),
            ));
        }
    };
    let target = sb.private.join(CLONE_DIR).join(&label);
    match action {
        "clean" => clean(io, &target, &label),
        "clone" => clone(sb, io, args, &target, &label),
        other => fail(render(
            Lang::source(),
            &Note::info(codes::TOOLS_CLONE_UNKNOWN_ACTION).arg("other", other),
        )),
    }
}

/// 目的：永久删除一份 clone scratch。
/// 约束：直接删文件系统，不登记 GC、不留 reflog、不可找回（与 work_gc 的可达性 / 事务恢复相反）；副本不存在视为已清理。
fn clean(io: &dyn SysIo, target: &Path, label: &str) -> ToolOutcome {
    if !io.is_dir(target).unwrap_or(false) {
        return ToolOutcome::new(
            true,
            render(
                Lang::source(),
                &Note::info(codes::TOOLS_CLONE_ABSENT)
                    .arg("dir", CLONE_DIR)
                    .arg("label", label),
            ),
        );
    }
    match io.delete(target, true) {
        Ok(()) => ToolOutcome::new(
            true,
            render(
                Lang::source(),
                &Note::info(codes::TOOLS_CLONE_CLEANED)
                    .arg("dir", CLONE_DIR)
                    .arg("label", label),
            ),
        ),
        Err(e) => fail(render(
            Lang::source(),
            &Note::info(codes::TOOLS_CLEANUP_FAILED)
                .arg("dir", CLONE_DIR)
                .arg("label", label)
                .arg("error", e),
        )),
    }
}

/// 目的：把共享工作树（或其 paths 子集）忠实拷进沙箱 scratch。
/// 约束：读源不应用 `.workignore`（node_modules / target / .venv 正是测试要的依赖）；逐文件过共享区读权限；克隆后磁盘须至少剩 15%。
fn clone(sb: &Bench, io: &dyn SysIo, args: &Value, target: &Path, label: &str) -> ToolOutcome {
    if !sb.scope.may_read() {
        return fail(render(
            Lang::source(),
            &Note::info(codes::TOOLS_SHARED_READ_DENIED),
        ));
    }
    let paths = match parse_paths(args) {
        Ok(p) => p,
        Err(e) => return fail(e),
    };
    // 活态树整棵遍历一次（含点文件、不剪 ignore、不跟链接），再按 paths 前缀与读权限收口。
    let entries = match io.walk(
        &sb.shared,
        None,
        WalkOpts {
            hidden: true,
            ignore: false,
        },
    ) {
        Ok(e) => e,
        Err(e) => {
            return fail(render(
                Lang::source(),
                &Note::info(codes::TOOLS_SHARED_WALK_FAILED).arg("error", e),
            ));
        }
    };
    let mut files: Vec<(String, u64)> = Vec::new();
    let mut matched: BTreeSet<String> = BTreeSet::new();
    let mut skipped = 0usize;
    for ent in entries {
        if !sb.scope.read_ok(&ent.rel) {
            skipped += 1;
            continue;
        }
        let include = if paths.is_empty() {
            true
        } else {
            let mut hit = false;
            for p in &paths {
                if ent.rel == *p || ent.rel.starts_with(&format!("{p}/")) {
                    matched.insert(p.clone());
                    hit = true;
                }
            }
            hit
        };
        if include {
            files.push((ent.rel, ent.bytes));
        }
    }
    let missing: Vec<String> = paths
        .iter()
        .filter(|p| !matched.contains(*p))
        .cloned()
        .collect();
    // 磁盘守卫：按全量上界估算，克隆后剩余须 >= 15% 总量；取不到卷余量则不拦（与内核 None 同口径）。
    let estimate: u64 = files.iter().map(|(_, b)| b).sum();
    if let Some((total, free)) = io.volume(&sb.private)
        && !headroom_ok(total, free, estimate)
    {
        return fail(render(
            Lang::source(),
            &Note::info(codes::TOOLS_CLONE_LOW_DISK)
                .arg("estimate", estimate)
                .arg("free", free)
                .arg("total", total)
                .arg("percent", MIN_FREE_PERCENT),
        ));
    }
    // 守卫过后清旧副本，保证忠实快照无残留（清旧在守卫之后，余量不足不会毁掉已有副本）。
    if io.is_dir(target).unwrap_or(false)
        && let Err(e) = io.delete(target, true)
    {
        return fail(render(
            Lang::source(),
            &Note::info(codes::TOOLS_CLONE_OLD_CLEANUP_FAILED)
                .arg("dir", CLONE_DIR)
                .arg("label", label)
                .arg("error", e),
        ));
    }
    let mut copied = 0u64;
    let mut bytes = 0u64;
    let mut reflink = 0u64;
    for (rel, sz) in &files {
        let from = match join_rel(&sb.shared, rel) {
            Ok(p) => p,
            Err(e) => return fail(e),
        };
        let to = match join_rel(target, rel) {
            Ok(p) => p,
            Err(e) => return fail(e),
        };
        match io.copy_file(&from, &to) {
            Ok(CopyMethod::Reflink) => reflink += 1,
            Ok(CopyMethod::Full) => {}
            Err(e) => {
                return fail(render(
                    Lang::source(),
                    &Note::info(codes::TOOLS_CLONE_COPY_INTERRUPTED)
                        .arg("rel", rel)
                        .arg("error", e),
                ));
            }
        }
        copied += 1;
        bytes += sz;
    }
    let method = if copied == 0 {
        "none"
    } else if reflink == copied {
        "cow"
    } else if reflink == 0 {
        "copy"
    } else {
        "mixed"
    };
    let mut out = render(
        Lang::source(),
        &Note::info(codes::TOOLS_CLONED)
            .arg("dir", CLONE_DIR)
            .arg("label", label)
            .arg("copied", copied)
            .arg("bytes", bytes)
            .arg("method", method),
    );
    if skipped > 0 {
        out.push_str(&render(
            Lang::source(),
            &Note::info(codes::TOOLS_CLONE_SKIPPED).arg("skipped", skipped),
        ));
    }
    if !missing.is_empty() {
        out.push_str(&render(
            Lang::source(),
            &Note::info(codes::TOOLS_CLONE_MISSING_PATHS).arg("missing", missing.join(", ")),
        ));
    }
    out.push('\n');
    out.push_str(&render(
        Lang::source(),
        &Note::info(codes::TOOLS_CLONE_TEST_ENTRY)
            .arg("dir", CLONE_DIR)
            .arg("label", label),
    ));
    ToolOutcome::new(true, out)
}

/// 目的：解析可选 paths 数组为清洁的相对路径列表（缺省 / null / 空数组 = 整树）。
/// 错误：非数组、非字符串项、非法相对路径一律如实拒绝。
fn parse_paths(args: &Value) -> Result<Vec<String>, String> {
    let Some(v) = args.get("paths") else {
        return Ok(Vec::new());
    };
    if v.is_null() {
        return Ok(Vec::new());
    }
    let Some(arr) = v.as_array() else {
        return Err(render(
            Lang::source(),
            &Note::info(codes::TOOLS_CLONE_PATHS_NOT_ARRAY),
        ));
    };
    let mut out = Vec::new();
    for item in arr {
        let Some(s) = item.as_str() else {
            return Err(render(
                Lang::source(),
                &Note::info(codes::TOOLS_PATHS_NOT_STRING),
            ));
        };
        out.push(clean_rel(s)?);
    }
    Ok(out)
}

/// 目的：磁盘守卫纯判定——按全量上界估算克隆足迹后，剩余仍须 >= 15% 总量（便于 T1 钉规则）。
/// 约束：总量为 0（取不到）时不拦；用整数百分比避免浮点误差。
fn headroom_ok(total: u64, free: u64, estimate: u64) -> bool {
    if total == 0 {
        return true;
    }
    let after = free.saturating_sub(estimate) as u128;
    after * 100 >= (total as u128) * MIN_FREE_PERCENT
}
