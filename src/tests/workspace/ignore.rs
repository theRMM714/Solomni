//! 目的：work_ignore 与「规则只管发现」的语义——名单读改写、越界拒绝、显式点名仍生效。
//! 管：list / add / remove 三种 op、去重、删规则、坏规则整次拒绝且不落盘、沙箱清单按规则剪枝。
//! 不管：规则匹配语义（filter.rs）；目录遍历剪枝（tests::detail::fs）。
//! 联动：solomni-work 的 LocalBackend；.gitignore 不在这里改。

use super::support::*;
use crate::units::business::workbench::api::Rules;
use std::path::Path;
use std::path::PathBuf;

fn rule_file(rw: &RealWork) -> PathBuf {
    rw.workspace_dir.join(".work").join(".workignore")
}

#[test]
pub(crate) fn work_ignore_lists_seed_then_add_dedupes_and_remove_drops() {
    let rw = real_work("ignore-list", &["a"]);
    let path = rule_file(&rw);
    let listed = rw.versions.work_ignore("w", "list", &[]).unwrap();
    assert!(
        listed.rules.iter().any(|l| l.trim() == "node_modules"),
        "初始名单含种子规则"
    );
    for dir in [
        ".work",
        ".git",
        ".svn",
        ".hg",
        "node_modules",
        "target",
        "__pycache__",
        ".venv",
        "venv",
        ".clone",
        ".tmp",
        ".solomni",
        "AppData",
        "npm-cache",
        "node-compile-cache",
        ".npm",
        ".pnpm-store",
        ".cache",
        ".node-gyp",
        ".pytest_cache",
        ".mypy_cache",
        ".ruff_cache",
        ".tox",
        ".nox",
        ".nuget",
        ".gradle",
        ".m2",
        ".next",
        ".turbo",
        ".parcel-cache",
        ".rustup",
        ".coverage",
        ".DS_Store",
        "Thumbs.db",
    ] {
        assert!(
            listed.rules.iter().any(|l| l.trim() == dir),
            "初始名单要含种子噪声项 {dir}：{:?}",
            listed.rules
        );
    }
    let before = std::fs::read_to_string(&path).unwrap();
    assert!(before.contains("node_modules"));
    let added = rw
        .versions
        .work_ignore("w", "add", &["*.log".to_string(), "*.log".to_string()])
        .unwrap();
    assert_eq!(
        added.rules.iter().filter(|l| l.trim() == "*.log").count(),
        1,
        "同一次 add 里的重复规则只加一条"
    );
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("node_modules"), "种子规则不被覆盖掉");
    assert!(text.ends_with("*.log\n"), "写回以换行收尾");
    let rules = Rules::compile(Path::new("."), &text).unwrap();
    assert!(rules.is_ignored("debug.log", false), "新规则立刻生效");

    let removed = rw
        .versions
        .work_ignore("w", "remove", &["*.log".to_string()])
        .unwrap();
    assert!(!removed.rules.iter().any(|l| l.trim() == "*.log"));
    assert!(!std::fs::read_to_string(&path).unwrap().contains("*.log"));
    assert!(
        rw.versions
            .work_ignore("w", "remove", &["nope.tmp".to_string()])
            .is_ok(),
        "删一条不存在的规则是幂等操作"
    );
}

#[test]
pub(crate) fn work_ignore_rejects_bad_rules_and_bad_ops_without_writing() {
    let rw = real_work("ignore-bad", &["a"]);
    let path = rule_file(&rw);
    let before = std::fs::read_to_string(&path).unwrap();
    let err = rw
        .versions
        .work_ignore("w", "add", &["C:/tmp/x".to_string()])
        .unwrap_err();
    assert!(err.contains("绝对路径"), "{err}");
    let err = rw
        .versions
        .work_ignore("w", "add", &["\\".to_string()])
        .unwrap_err();
    assert!(
        err.contains("绝对路径"),
        "单反斜杠也要按绝对路径拒绝：{err}"
    );
    let err = rw
        .versions
        .work_ignore("w", "add", &["../up".to_string()])
        .unwrap_err();
    assert!(err.contains(".."), "{err}");
    let err = rw
        .versions
        .work_ignore("w", "add", &["a/../../b".to_string()])
        .unwrap_err();
    assert!(err.contains(".."), "{err}");
    let err = rw
        .versions
        .work_ignore("w", "add", &["\\\\server\\share".to_string()])
        .unwrap_err();
    assert!(err.contains("绝对路径"), "{err}");
    let err = rw
        .versions
        .work_ignore("w", "add", &["*".to_string()])
        .unwrap_err();
    assert!(err.contains("忽略全部文件"), "{err}");
    for rule in ["**", "/*", "/**"] {
        let err = rw
            .versions
            .work_ignore("w", "add", &[rule.to_string()])
            .unwrap_err();
        assert!(
            err.contains("忽略全部文件"),
            "规则 {rule:?} 要按忽略全部文件拒绝：{err}"
        );
    }
    let err = rw
        .versions
        .work_ignore("w", "add", &["".to_string()])
        .unwrap_err();
    assert!(err.contains("空行"), "空规则要拒绝：{err}");
    let err = rw
        .versions
        .work_ignore("w", "add", &["   ".to_string()])
        .unwrap_err();
    assert!(err.contains("空行"), "纯空白规则要拒绝：{err}");
    let err = rw
        .versions
        .work_ignore("w", "add", &["a\0b".to_string()])
        .unwrap_err();
    assert!(err.contains("NUL"), "含 NUL 的规则要拒绝：{err}");
    let long = "a".repeat(513);
    let err = rw.versions.work_ignore("w", "add", &[long]).unwrap_err();
    assert!(err.contains("太长"), "超长规则要拒绝：{err}");
    let err = rw
        .versions
        .work_ignore("w", "remove", &["".to_string()])
        .unwrap_err();
    assert!(err.contains("空行"), "remove 的空规则要拒绝：{err}");
    let err = rw.versions.work_ignore("w", "add", &[]).unwrap_err();
    assert!(err.contains("至少一条"), "{err}");
    let err = rw
        .versions
        .work_ignore("w", "list", &["*.log".to_string()])
        .unwrap_err();
    assert!(err.contains("list 不收 patterns"), "{err}");
    let err = rw.versions.work_ignore("w", "drop", &[]).unwrap_err();
    assert!(err.contains("op 只认"), "{err}");
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        before,
        "被拒的操作不改名单文件"
    );
}

#[test]
pub(crate) fn sandbox_listing_follows_workignore_but_named_files_still_count() {
    let rw = real_work("ignore-discovery", &["a"]);
    rw.write("a", "src/main.rs", "fn main() {}\n");
    rw.write("a", "node_modules/pkg/index.js", "module.exports = 1;\n");

    let err = rw
        .versions
        .work_add("w", "a", "s", &["node_modules".to_string()])
        .unwrap_err();
    assert!(err.contains("node_modules"), "{err}");

    rw.versions
        .work_add("w", "a", "s", &["node_modules/pkg/index.js".to_string()])
        .unwrap();
    let report = rw
        .versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "vendor file", 3))
        .unwrap();
    assert!(
        report
            .changes
            .iter()
            .any(|c| c.path == "node_modules/pkg/index.js"),
        "{:?}",
        report.changes
    );
}

/// 目的：主 work 留有非法 .workignore 规则时，会话首次使用报错要指出名单文件与移除命令。
#[test]
pub(crate) fn invalid_primary_rule_error_names_workignore_and_removal_command() {
    let rw = real_work("ignore-corrupt", &["a"]);
    let path = rule_file(&rw);
    let before = std::fs::read_to_string(&path).expect("读主 work 过滤名单");
    std::fs::write(&path, format!("{before}\\\n")).expect("写入一条非法规则");
    let err = rw.versions.work_status("w", "a", "s").unwrap_err();
    assert!(err.contains(".workignore"), "报错要指出名单文件：{err}");
    assert!(
        err.contains("work ignore --op remove"),
        "报错要给出移除命令：{err}"
    );
    assert!(
        err.contains("绝对路径") || err.contains("不合法"),
        "报错要说明是哪条规则的问题：{err}"
    );
}
