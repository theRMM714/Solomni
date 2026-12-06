//! 目的：内置 `work_clone` 的行为契约——忠实拷共享工作树进沙箱 scratch、paths 子集、读权限收口、磁盘余量守卫、clean 永久清理与非法输入拒绝。
//! 管：克隆/清理的回执与落盘结论；副本恒在私有沙箱 `.clone/<label>`，共享区零改动。
//! 不管：复制机制（写时复制 / 全量在 `SysIo` 适配层与内核）、工具面发放（`src/tests/tools/face.rs`）与派发路由（`src/tests/tools/dispatch.rs`）。
//! 联动：被测实现在 `src/units/business/tools/service/clone.rs`，夹具是 `src/tests/doubles/io.rs` 的 `InMemorySysIo`（卷余量经 `volume` 字段设值）。

use super::super::prelude::*;
use crate::units::business::tools::ports::SysIo;
use crate::units::pure::permission::api::ScopeMode;

/// 目的：一棵共享工作树：正常文件、子目录、未跟踪依赖（node_modules）与点文件——克隆必须全收（不剪 ignore）。
fn seed_shared(io: &InMemorySysIo) {
    io.seed(&["demo", "work", "a.txt"], "甲");
    io.seed(&["demo", "work", "sub", "b.txt"], "乙");
    io.seed(&["demo", "work", "node_modules", "dep.js"], "依赖");
    io.seed(&["demo", "work", ".env"], "SECRET=1");
}

/// 目的：缺省整树克隆——含未跟踪依赖与点文件，全部落进沙箱 `.clone/test`，共享区一字节不动。
#[test]
pub(crate) fn clone_copies_the_whole_live_tree_into_sandbox_scratch() {
    let io = InMemorySysIo::new();
    seed_shared(&io);
    let sb = test_sandbox("a1", &[]);
    let out = run_builtin(&sb, &io, "work_clone", "{}");
    assert!(out.ok, "{}", out.output);
    assert!(
        out.output.contains("已克隆到沙箱 .clone/test"),
        "{}",
        out.output
    );
    assert!(out.output.contains("4 个文件"), "{}", out.output);
    assert!(out.output.contains("方式 copy"), "{}", out.output);
    assert!(out.output.contains("cd .clone/test"), "{}", out.output);
    // 未跟踪依赖与点文件正是测试要的，必须收进来（读源不应用 .workignore）。
    assert_eq!(
        io.get(&["demo", "a1", ".clone", "test", "a.txt"])
            .as_deref(),
        Some("甲")
    );
    assert_eq!(
        io.get(&["demo", "a1", ".clone", "test", "sub", "b.txt"])
            .as_deref(),
        Some("乙")
    );
    assert_eq!(
        io.get(&["demo", "a1", ".clone", "test", "node_modules", "dep.js"])
            .as_deref(),
        Some("依赖")
    );
    assert_eq!(
        io.get(&["demo", "a1", ".clone", "test", ".env"]).as_deref(),
        Some("SECRET=1")
    );
    // 共享区零改动。
    assert_eq!(io.get(&["demo", "work", "a.txt"]).as_deref(), Some("甲"));
}

/// 目的：paths 子集只拷命中的子树；未命中的 paths 如实回报，不静默吞掉。
#[test]
pub(crate) fn clone_honors_paths_subset_and_reports_missing() {
    let io = InMemorySysIo::new();
    seed_shared(&io);
    let sb = test_sandbox("a1", &[]);
    let out = run_builtin(&sb, &io, "work_clone", r#"{"paths":["sub","nope"]}"#);
    assert!(out.ok, "{}", out.output);
    assert!(out.output.contains("1 个文件"), "{}", out.output);
    assert!(
        out.output.contains("未命中的 paths：nope"),
        "{}",
        out.output
    );
    assert_eq!(
        io.get(&["demo", "a1", ".clone", "test", "sub", "b.txt"])
            .as_deref(),
        Some("乙")
    );
    assert!(
        io.get(&["demo", "a1", ".clone", "test", "a.txt"]).is_none(),
        "子集外的不该拷"
    );
}

/// 目的：逐文件过共享区读权限——黑名单里的文件跳过并计数，不拷进沙箱。
#[test]
pub(crate) fn clone_skips_files_outside_the_read_scope() {
    let io = InMemorySysIo::new();
    io.seed(&["demo", "work", "a.txt"], "甲");
    io.seed(&["demo", "work", "secret.txt"], "密");
    let mut sb = test_sandbox("a1", &[]);
    sb.scope.deny.push("secret.txt".to_string());
    let out = run_builtin(&sb, &io, "work_clone", "{}");
    assert!(out.ok, "{}", out.output);
    assert!(
        out.output.contains("跳过 1 个无读权限的文件"),
        "{}",
        out.output
    );
    assert_eq!(
        io.get(&["demo", "a1", ".clone", "test", "a.txt"])
            .as_deref(),
        Some("甲")
    );
    assert!(
        io.get(&["demo", "a1", ".clone", "test", "secret.txt"])
            .is_none()
    );
}

/// 目的：整席无共享读权限时直接拒绝，不遍历、不落盘。
#[test]
pub(crate) fn clone_refuses_when_the_seat_cannot_read_shared() {
    let io = InMemorySysIo::new();
    seed_shared(&io);
    let mut sb = test_sandbox("a1", &[]);
    sb.scope.read = ScopeMode::None;
    let out = run_builtin(&sb, &io, "work_clone", "{}");
    assert!(!out.ok);
    assert!(out.output.contains("没有共享区读取权限"), "{}", out.output);
    assert!(io.get(&["demo", "a1", ".clone", "test", "a.txt"]).is_none());
}

/// 目的：磁盘守卫——克隆后剩余低于 15% 总量时整次拒绝，一个文件都不拷（余量不足不毁已有副本）。
#[test]
pub(crate) fn clone_rejects_when_headroom_would_drop_below_15_percent() {
    let mut io = InMemorySysIo::new();
    io.seed(&["demo", "work", "big.txt"], &"x".repeat(100));
    io.volume = Some((1000, 200)); // 克隆后剩 100 < 150（15%）
    let sb = test_sandbox("a1", &[]);
    let out = run_builtin(&sb, &io, "work_clone", "{}");
    assert!(!out.ok);
    assert!(out.output.contains("磁盘余量不足"), "{}", out.output);
    assert!(out.output.contains("15%"), "{}", out.output);
    assert!(
        io.get(&["demo", "a1", ".clone", "test", "big.txt"])
            .is_none(),
        "拒绝时不该落盘"
    );
}

/// 目的：恰好剩 15% 是允许的边界（>= 而非 >）。
#[test]
pub(crate) fn clone_passes_at_exactly_15_percent() {
    let mut io = InMemorySysIo::new();
    io.seed(&["demo", "work", "big.txt"], &"x".repeat(100));
    io.volume = Some((1000, 250)); // 克隆后剩 150 == 15%
    let sb = test_sandbox("a1", &[]);
    let out = run_builtin(&sb, &io, "work_clone", "{}");
    assert!(out.ok, "{}", out.output);
    assert_eq!(
        io.get(&["demo", "a1", ".clone", "test", "big.txt"])
            .as_deref(),
        Some(&"x".repeat(100)[..])
    );
}

/// 目的：取不到卷余量（None）时跳过守卫，与内核 None 同口径——不因查不到空间就拦死克隆。
#[test]
pub(crate) fn clone_skips_the_guard_when_volume_is_unknown() {
    let io = InMemorySysIo::new(); // volume 缺省 None
    seed_shared(&io);
    let sb = test_sandbox("a1", &[]);
    let out = run_builtin(&sb, &io, "work_clone", "{}");
    assert!(out.ok, "{}", out.output);
    assert!(out.output.contains("4 个文件"), "{}", out.output);
}

/// 目的：再次克隆先清旧副本——源里删掉的文件不会残留在 scratch，改过的内容如实刷新（忠实快照）。
#[test]
pub(crate) fn clone_refreshes_stale_scratch_on_reclone() {
    let io = InMemorySysIo::new();
    io.seed(&["demo", "work", "a.txt"], "旧");
    io.seed(&["demo", "work", "gone.txt"], "将删");
    let sb = test_sandbox("a1", &[]);
    assert!(run_builtin(&sb, &io, "work_clone", "{}").ok);
    assert_eq!(
        io.get(&["demo", "a1", ".clone", "test", "gone.txt"])
            .as_deref(),
        Some("将删")
    );
    // 源变化：a.txt 改内容、gone.txt 删除。
    io.seed(&["demo", "work", "a.txt"], "新");
    io.delete(&abs(&["demo", "work", "gone.txt"]), false)
        .unwrap();
    let out = run_builtin(&sb, &io, "work_clone", "{}");
    assert!(out.ok, "{}", out.output);
    assert_eq!(
        io.get(&["demo", "a1", ".clone", "test", "a.txt"])
            .as_deref(),
        Some("新")
    );
    assert!(
        io.get(&["demo", "a1", ".clone", "test", "gone.txt"])
            .is_none(),
        "清旧后不该残留"
    );
}

/// 目的：clean 永久删除 scratch（不进 GC、不可找回）；副本不存在时幂等报「无需清理」。
#[test]
pub(crate) fn clean_removes_scratch_permanently_and_is_idempotent() {
    let io = InMemorySysIo::new();
    seed_shared(&io);
    let sb = test_sandbox("a1", &[]);
    assert!(run_builtin(&sb, &io, "work_clone", "{}").ok);
    let out = run_builtin(&sb, &io, "work_clone", r#"{"action":"clean"}"#);
    assert!(out.ok, "{}", out.output);
    assert!(out.output.contains("永久删除，不可找回"), "{}", out.output);
    assert!(io.get(&["demo", "a1", ".clone", "test", "a.txt"]).is_none());
    // 共享区不受 clean 影响。
    assert_eq!(io.get(&["demo", "work", "a.txt"]).as_deref(), Some("甲"));
    let again = run_builtin(&sb, &io, "work_clone", r#"{"action":"clean"}"#);
    assert!(again.ok, "{}", again.output);
    assert!(
        again.output.contains("不存在，无需清理"),
        "{}",
        again.output
    );
}

/// 目的：label 必须是单层目录名——含路径分隔或穿越一律拒绝，副本不能逃出 `.clone/`。
#[test]
pub(crate) fn clone_rejects_labels_that_escape_the_scratch_dir() {
    let io = InMemorySysIo::new();
    seed_shared(&io);
    let sb = test_sandbox("a1", &[]);
    let sep = run_builtin(&sb, &io, "work_clone", r#"{"label":"a/b"}"#);
    assert!(!sep.ok);
    assert!(sep.output.contains("单层目录名"), "{}", sep.output);
    let dotdot = run_builtin(&sb, &io, "work_clone", r#"{"label":"../evil"}"#);
    assert!(!dotdot.ok);
    assert!(dotdot.output.contains("label 非法"), "{}", dotdot.output);
}

/// 目的：未知动作由 schema 的 values 枚举如实拒绝，不静默当成 clone。
#[test]
pub(crate) fn clone_rejects_an_unknown_action() {
    let io = InMemorySysIo::new();
    let sb = test_sandbox("a1", &[]);
    let out = run_builtin(&sb, &io, "work_clone", r#"{"action":"bogus"}"#);
    assert!(!out.ok);
    assert!(out.output.contains("参数 action 只能是"), "{}", out.output);
}
