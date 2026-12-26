//! 目的：diff 与写前预览（edit / patch --dry-run）的契约单测——只读比较、版本、差异、验证与不写盘。
//! 管：通用 diff 的版本/统计/上下文/无末尾换行/错误；edit 与 patch dry-run 的锁内校验、预览字段与零落盘。
//! 不管：普通写入与事务（在 `tests/mutations.rs`）；帮助文案逐字（在 `tests/cli.rs`）；差异算法纯单元（在 `solomni-diff`）。
//! 联动：夹具在 `tests/support.rs`；预览与 diff 都走公开 `run`。

use super::support::{Scratch, json, sha};

#[test]
fn diff_reports_versions_unified_hunks_and_does_not_write() {
    let s = Scratch::new("diff");
    let original = "alpha\nbeta\ngamma\n";
    let changed = "alpha\nBETA\ngamma\ndelta\n";
    s.write("old.txt", original.as_bytes());
    s.write("new.txt", changed.as_bytes());
    let out = s.run(&["diff", &s.arg("old.txt"), &s.arg("new.txt"), "--json"]);
    out.ok();
    let value = json(&out);
    assert_eq!(value["command"], "diff");
    assert_eq!(value["old"], s.shown("old.txt"));
    assert_eq!(value["new"], s.shown("new.txt"));
    assert_eq!(value["old_version"], sha(original.as_bytes()));
    assert_eq!(value["new_version"], sha(changed.as_bytes()));
    assert_eq!(value["old_bytes"], original.len());
    assert_eq!(value["new_bytes"], changed.len());
    assert_eq!(value["old_lines"], 3);
    assert_eq!(value["new_lines"], 4);
    assert_eq!(value["identical"], false);
    assert_eq!(value["removed"], 1);
    assert_eq!(value["added"], 2);
    assert_eq!(value["context"], 3);
    let diff = value["diff"].as_str().expect("diff 字符串");
    assert!(diff.contains(&format!("--- a/{}", s.shown("old.txt"))));
    assert!(diff.contains(&format!("+++ b/{}", s.shown("new.txt"))));
    assert!(diff.contains("@@ -1,3 +1,4 @@"), "{diff}");
    assert!(diff.contains("\n-beta\n+BETA\n"));
    assert!(diff.contains("+delta"));
    assert_eq!(s.text("old.txt"), original, "diff 不改旧侧");
    assert_eq!(s.text("new.txt"), changed, "diff 不改新侧");
    assert_eq!(s.names(), vec!["new.txt", "old.txt"]);

    // text 回执与 JSON 同源：版本、统计、统一差异正文都在。
    let text = s.run(&["diff", &s.arg("old.txt"), &s.arg("new.txt")]);
    text.ok()
        .has("old_version: ")
        .has("new_version: ")
        .has("identical: false")
        .has("removed: 1")
        .has("added: 2")
        .has("--- a/")
        .has("-beta")
        .has("+BETA");

    // 相同内容：成功、identical、diff 空串（即使是不同路径）。
    s.write("copy.txt", original.as_bytes());
    let same = s.run(&["diff", &s.arg("old.txt"), &s.arg("copy.txt"), "--json"]);
    same.ok();
    let value = json(&same);
    assert_eq!(value["identical"], true);
    assert_eq!(value["old_version"], value["new_version"]);
    assert_eq!(value["removed"], 0);
    assert_eq!(value["added"], 0);
    assert_eq!(value["diff"], "");

    // --context 只影响上下文行，不是差异是否存在。
    let zero = s.run(&[
        "diff",
        &s.arg("old.txt"),
        &s.arg("new.txt"),
        "--context",
        "0",
        "--json",
    ]);
    zero.ok();
    let value = json(&zero);
    assert_eq!(value["context"], 0);
    let diff = value["diff"].as_str().unwrap();
    assert!(diff.contains("-beta") && diff.contains("+BETA"));
    assert!(
        !diff.contains("\n alpha\n"),
        "context=0 不应带上下文：{diff}"
    );

    // context 越界与缺参数是用法错误。
    s.run(&[
        "diff",
        &s.arg("old.txt"),
        &s.arg("new.txt"),
        "--context",
        "51",
    ])
    .exit(2)
    .has("--context");
    s.run(&["diff", &s.arg("old.txt")]).exit(2).has("位置参数");
    s.run(&["diff", "--help"])
        .ok()
        .has("用法：")
        .has("--context");
}

#[test]
fn diff_marks_missing_final_newline_and_reports_read_errors() {
    let s = Scratch::new("diffeof");
    s.write("with.txt", b"same\n");
    s.write("without.txt", b"same");
    let out = s.run(&["diff", &s.arg("with.txt"), &s.arg("without.txt"), "--json"]);
    out.ok();
    let value = json(&out);
    assert_eq!(value["identical"], false, "只差末尾换行也要报差异");
    assert_eq!(value["removed"], 1);
    assert_eq!(value["added"], 1);
    let diff = value["diff"].as_str().unwrap();
    assert!(
        diff.contains("\\ No newline at end of file"),
        "无末尾换行要有标准标记：{diff}"
    );
    assert_eq!(s.text("with.txt"), "same\n");
    assert_eq!(s.text("without.txt"), "same");

    s.run(&["diff", &s.arg("missing.txt"), &s.arg("with.txt")])
        .exit(1)
        .has("FS_MISSING");
    std::fs::create_dir(s.path("dir")).unwrap();
    s.run(&["diff", &s.arg("dir"), &s.arg("with.txt")])
        .exit(1)
        .has("FS_NOT_FILE");
    s.write("bad.bin", &[0xff, 0xfe, 0xfd]);
    s.run(&["diff", &s.arg("with.txt"), &s.arg("bad.bin")])
        .exit(1)
        .has("FS_INVALID_UTF8");
    s.run(&[
        "diff",
        "--context",
        "x",
        &s.arg("with.txt"),
        &s.arg("without.txt"),
    ])
    .exit(2)
    .has("--context");
}

#[test]
fn edit_dry_run_validates_like_a_write_but_never_writes() {
    let s = Scratch::new("editdry");
    let original = "alpha\nbeta\ngamma\n";
    let changed = "alpha\nBETA\ngamma\n";
    s.write("a.txt", original.as_bytes());
    let v1 = sha(original.as_bytes());
    let a = s.arg("a.txt");
    let base = [
        "edit",
        a.as_str(),
        "--expect",
        v1.as_str(),
        "--old",
        "beta",
        "--new",
        "BETA",
        "--dry-run",
    ];
    let mut args = base.to_vec();
    args.push("--json");
    let out = s.run(&args);
    out.ok();
    let value = json(&out);
    assert_eq!(value["command"], "edit");
    assert_eq!(value["dry_run"], true);
    assert_eq!(value["path"], s.shown("a.txt"));
    assert_eq!(value["current_version"], v1);
    assert_eq!(value["next_version"], sha(changed.as_bytes()));
    assert_eq!(value["bytes"], changed.len());
    assert_eq!(value["replaced"], 1);
    assert_eq!(value["changed"], true);
    let diff = value["diff"].as_str().unwrap();
    assert!(diff.contains("\n-beta\n+BETA\n"), "{diff}");
    assert_eq!(s.text("a.txt"), original, "dry-run 不写盘");
    assert_eq!(s.names(), vec!["a.txt"], "dry-run 不留下暂存文件");

    // text 回执也带版本与差异。
    let text = s.run(&base);
    text.ok()
        .has("dry_run: true")
        .has(&format!("current_version: {v1}"))
        .has(&format!("next_version: {}", sha(changed.as_bytes())))
        .has("changed: true")
        .has("--- a/")
        .has("-beta")
        .has("+BETA");
    assert_eq!(s.text("a.txt"), original);

    // 无变化：changed=false、diff 为空、next_version 仍是当前版本。
    let noop = s.run(&[
        "edit",
        &a,
        "--expect",
        &v1,
        "--old",
        "beta",
        "--new",
        "beta",
        "--dry-run",
        "--json",
    ]);
    noop.ok();
    let value = json(&noop);
    assert_eq!(value["changed"], false);
    assert_eq!(value["diff"], "");
    assert_eq!(value["next_version"], v1);
    assert_eq!(s.text("a.txt"), original);

    // dry-run 与真实写一样：旧版本、错误锚点都先拒绝，且不写盘。
    let stale = s.run(&[
        "edit",
        &a,
        "--expect",
        &sha(b"wrong"),
        "--old",
        "beta",
        "--new",
        "BETA",
        "--dry-run",
    ]);
    stale.exit(1).has("FS_STALE");
    let missing_anchor = s.run(&[
        "edit",
        &a,
        "--expect",
        &v1,
        "--old",
        "delta",
        "--new",
        "x",
        "--dry-run",
    ]);
    missing_anchor.exit(1).has("FS_ANCHOR_NOT_FOUND");
    assert_eq!(s.text("a.txt"), original);
    assert_eq!(s.names(), vec!["a.txt"]);

    // 同一版本随后能真正写入：预览没有推进任何状态。
    let written = s.run(&[
        "edit", &a, "--expect", &v1, "--old", "beta", "--new", "BETA",
    ]);
    written.ok();
    assert_eq!(s.text("a.txt"), changed);
}

#[test]
fn patch_dry_run_validates_the_whole_patch_and_never_writes() {
    let s = Scratch::new("patchdry");
    let original = "one\ntwo\n";
    let changed = "one\nTWO\n";
    s.write("b.txt", original.as_bytes());
    let v = sha(original.as_bytes());
    let added = "新文件";
    let patch = format!(
        "*** Add File: {}\n{added}\n*** End File\n*** Update File: {}\n*** Expect: {v}\n*** SEARCH\ntwo\n*** REPLACE\nTWO\n*** End File\n",
        s.arg("new.txt"),
        s.arg("b.txt"),
    );
    let out = s.run_stdin(&["patch", "--dry-run", "--json"], patch.as_bytes());
    out.ok();
    let value = json(&out);
    assert_eq!(value["command"], "patch");
    assert_eq!(value["dry_run"], true);
    let files = value["files"].as_array().expect("files 数组");
    assert_eq!(files.len(), 2);
    assert_eq!(files[0]["action"], "add");
    assert_eq!(files[0]["path"], s.shown("new.txt"));
    assert!(files[0]["current_version"].is_null(), "Add 的旧侧不存在");
    assert_eq!(files[0]["next_version"], sha(added.as_bytes()));
    assert_eq!(files[0]["changed"], true);
    assert_eq!(files[0]["bytes"], added.len());
    let add_diff = files[0]["diff"].as_str().unwrap();
    assert!(add_diff.contains("--- /dev/null"));
    assert!(add_diff.contains("+新文件"));
    assert_eq!(files[1]["action"], "update");
    assert_eq!(files[1]["path"], s.shown("b.txt"));
    assert_eq!(files[1]["current_version"], v);
    assert_eq!(files[1]["next_version"], sha(changed.as_bytes()));
    assert_eq!(files[1]["replaced"], 1);
    assert_eq!(files[1]["changed"], true);
    let update_diff = files[1]["diff"].as_str().unwrap();
    assert!(update_diff.contains("\n-two\n+TWO"), "{update_diff}");
    assert!(!s.exists("new.txt"), "dry-run 不创建新文件");
    assert_eq!(s.text("b.txt"), original, "dry-run 不改已有文件");
    assert_eq!(s.names(), vec!["b.txt"], "dry-run 不留暂存文件");

    // text 回执：计划数、每文件版本与差异都在；仍不写盘。
    let text = s.run_stdin(&["patch", "--dry-run"], patch.as_bytes());
    text.ok()
        .has("dry_run: true")
        .has("planned: 2")
        .has("current_version: (absent)")
        .has("action: update")
        .has("-two")
        .has("+TWO");
    assert!(!s.exists("new.txt"));
    assert_eq!(s.text("b.txt"), original);

    // 第二块版本错：整笔拒绝，连第一块 Add 也不预览、不写。
    let stale_patch = format!(
        "*** Add File: {}\n新文件\n*** End File\n*** Update File: {}\n*** Expect: {}\n*** SEARCH\ntwo\n*** REPLACE\nTWO\n*** End File\n",
        s.arg("new.txt"),
        s.arg("b.txt"),
        sha(b"not this"),
    );
    let stale = s.run_stdin(&["patch", "--dry-run"], stale_patch.as_bytes());
    stale.exit(1).has("FS_STALE").has("没有任何文件被写入");
    assert!(!stale.output.contains("dry_run:"), "失败时不给预览回执");
    assert!(!s.exists("new.txt"));
    assert_eq!(s.text("b.txt"), original);

    // 第二块锚点错同样整笔拒绝；Add 已存在同样失败。
    let bad_anchor = format!(
        "*** Update File: {}\n*** Expect: {v}\n*** SEARCH\ntwo\n*** REPLACE\nTWO\n*** End File\n*** Update File: {}\n*** Expect: {v}\n*** SEARCH\n没有这行\n*** REPLACE\nx\n*** End File\n",
        s.arg("b.txt"),
        s.arg("b.txt"),
    );
    s.run_stdin(&["patch", "--dry-run"], bad_anchor.as_bytes())
        .exit(2)
        .has("两次");
    let bad_anchor = format!(
        "*** Update File: {}\n*** Expect: {v}\n*** SEARCH\ntwo\n*** REPLACE\nTWO\n*** End File\n*** Update File: {}\n*** Expect: {v}\n*** SEARCH\n没有这行\n*** REPLACE\nx\n*** End File\n",
        s.arg("b.txt"),
        s.arg("a.txt"),
    );
    s.write("a.txt", original.as_bytes());
    s.run_stdin(&["patch", "--dry-run"], bad_anchor.as_bytes())
        .exit(1)
        .has("FS_ANCHOR_NOT_FOUND");
    assert_eq!(s.text("b.txt"), original);
    assert_eq!(s.text("a.txt"), original);
    assert_eq!(s.names(), vec!["a.txt", "b.txt"]);

    // 预览没有推进版本：原补丁随后能正常提交，并真正落到两个文件。
    let wrote = s.run_stdin(&["patch", "--json"], patch.as_bytes());
    wrote.ok();
    assert_eq!(s.text("new.txt"), added);
    assert_eq!(s.text("b.txt"), changed);
}
