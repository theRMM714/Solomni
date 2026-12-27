//! 目的：写类操作的契约单测——write / edit / patch / delete / move 的版本前置、锚点与整笔原子性。
//! 管：新建与整份覆盖、错误 expect、edit 锚点失败、patch 多文件失败不写、delete / move 版本与目标前置。
//! 不管：参数词法与未知旗语（在 `commands.yaml` 的统一 schema）；读与搜索（在 `tests/reading.rs` / `tests/search.rs`）。
//! 联动：夹具在 `tests/support.rs`；全部经 `solomni_filetools::api` 的类型化入口。

use super::support::{Scratch, done, json, sha, text_version};

#[test]
fn write_new_refuses_overwrite_and_requires_expect() {
    let s = Scratch::new("write");
    let a = s.path("a.txt");
    let first = done(crate::api::write(&a, Some("hello\n"), None, None));
    first
        .ok()
        .has("created: true")
        .has("bytes: 6")
        .has(&format!("version: {}", sha(b"hello\n")));
    assert_eq!(s.text("a.txt"), "hello\n");
    assert_eq!(text_version(&first), sha(b"hello\n"));

    // 无 expect 再写：已存在拒绝（FS_EXISTS），旧内容不动
    let again = done(crate::api::write(&a, Some("other"), None, None));
    again.exit(1).has("FS_EXISTS");
    assert_eq!(s.text("a.txt"), "hello\n");

    // 错误 expect：FS_STALE，旧内容不动
    let wrong = done(crate::api::write(
        &a,
        Some("other"),
        None,
        Some(&sha(b"not it")),
    ));
    wrong.exit(1).has("FS_STALE");
    assert_eq!(s.text("a.txt"), "hello\n");

    // 正确 expect 才能整份覆盖
    let replaced = done(crate::api::write(
        &a,
        Some("other\n"),
        None,
        Some(&sha(b"hello\n")),
    ));
    replaced.ok();
    let value = json(&replaced);
    assert_eq!(value["created"], false);
    assert_eq!(value["bytes"], 6);
    assert_eq!(value["version"], sha(b"other\n"));
    assert_eq!(s.text("a.txt"), "other\n");

    // 格式错的 expect 是用法错误，不写盘
    done(crate::api::write(&a, Some("x"), None, Some("not-a-hash")))
        .exit(2)
        .has("--expect");
    assert_eq!(s.text("a.txt"), "other\n");

    // 带 expect 但文件不存在 → FS_MISSING，不创建
    let missing = done(crate::api::write(
        &s.path("none.txt"),
        Some("x"),
        None,
        Some(&sha(b"x")),
    ));
    missing.exit(1).has("FS_MISSING");
    assert!(!s.exists("none.txt"));
}

#[test]
fn edit_requires_current_version_then_unique_literal_anchor() {
    let s = Scratch::new("edit");
    let a = s.path("a.txt");
    let original = "alpha\nbeta\ngamma\n";
    s.write("a.txt", original.as_bytes());
    let v1 = sha(original.as_bytes());

    // 正确替换
    let out = done(crate::api::edit(
        &a,
        &v1,
        Some("beta"),
        Some("BETA"),
        None,
        None,
        false,
        false,
    ));
    out.ok();
    let value = json(&out);
    assert_eq!(value["replaced"], 1);
    assert_eq!(value["version"], sha(b"alpha\nBETA\ngamma\n"));
    assert_eq!(s.text("a.txt"), "alpha\nBETA\ngamma\n");
    let v2 = sha(b"alpha\nBETA\ngamma\n");

    // 版本不符：即使锚点还匹配也拒，且优先报 FS_STALE
    done(crate::api::edit(
        &a,
        &v1,
        Some("BETA"),
        Some("x"),
        None,
        None,
        false,
        false,
    ))
    .exit(1)
    .has("FS_STALE")
    .lacks("FS_ANCHOR");
    assert_eq!(s.text("a.txt"), "alpha\nBETA\ngamma\n");
    done(crate::api::edit(
        &a,
        &v1,
        Some("没有这段"),
        Some("x"),
        None,
        None,
        false,
        false,
    ))
    .exit(1)
    .has("FS_STALE")
    .lacks("FS_ANCHOR_NOT_FOUND");
    assert_eq!(s.text("a.txt"), "alpha\nBETA\ngamma\n");

    // 0 处：FS_ANCHOR_NOT_FOUND，不写
    let not_found = done(crate::api::edit(
        &a,
        &v2,
        Some("delta"),
        Some("x"),
        None,
        None,
        false,
        false,
    ));
    not_found.exit(1).has("FS_ANCHOR_NOT_FOUND");
    assert_eq!(s.text("a.txt"), "alpha\nBETA\ngamma\n");

    // 多处：默认 FS_ANCHOR_AMBIGUOUS；replace_all 才全部替换
    s.write("dup.txt", b"dup\ndup\n");
    let dup = s.path("dup.txt");
    let vd = sha(b"dup\ndup\n");
    let ambiguous = done(crate::api::edit(
        &dup,
        &vd,
        Some("dup"),
        Some("x"),
        None,
        None,
        false,
        false,
    ));
    ambiguous
        .exit(1)
        .has("FS_ANCHOR_AMBIGUOUS")
        .has("第 1、2 行");
    assert_eq!(s.text("dup.txt"), "dup\ndup\n");
    let all = done(crate::api::edit(
        &dup,
        &vd,
        Some("dup"),
        Some("x"),
        None,
        None,
        true,
        false,
    ));
    all.ok();
    assert_eq!(json(&all)["replaced"], 2);
    assert_eq!(s.text("dup.txt"), "x\nx\n");

    // 文件不存在
    done(crate::api::edit(
        &s.path("none.txt"),
        &v1,
        Some("a"),
        Some("b"),
        None,
        None,
        false,
        false,
    ))
    .exit(1)
    .has("FS_MISSING");

    // 非法 UTF-8：版本对也拒，原字节不动
    let bad_bytes = [0xff, 0xfe];
    s.write("bad.bin", &bad_bytes);
    done(crate::api::edit(
        &s.path("bad.bin"),
        &sha(&bad_bytes),
        Some("\u{fffd}"),
        Some("x"),
        None,
        None,
        false,
        false,
    ))
    .exit(1)
    .has("FS_INVALID_UTF8");
    assert_eq!(s.read("bad.bin"), bad_bytes.to_vec());

    // 用法错误，不写盘：缺锚点 / 缺新文本 / 空锚点 / expect 格式不对
    done(crate::api::edit(
        &a,
        &v2,
        None,
        Some("x"),
        None,
        None,
        false,
        false,
    ))
    .exit(2)
    .has("缺少 old");
    done(crate::api::edit(
        &a,
        &v2,
        Some("BETA"),
        None,
        None,
        None,
        false,
        false,
    ))
    .exit(2)
    .has("缺少 new");
    done(crate::api::edit(
        &a,
        &v2,
        Some(""),
        Some("x"),
        None,
        None,
        false,
        false,
    ))
    .exit(2)
    .has("old 不能为空");
    done(crate::api::edit(
        &a,
        "zzz",
        Some("BETA"),
        Some("x"),
        None,
        None,
        false,
        false,
    ))
    .exit(2)
    .has("--expect");
    assert_eq!(s.text("a.txt"), "alpha\nBETA\ngamma\n");
}

#[test]
fn edit_preserves_crlf_and_supports_multiline_files() {
    let s = Scratch::new("editcrlf");
    let a = s.path("a.txt");
    s.write("a.txt", "一\r\n二\r\n三\r\n".as_bytes());
    let v1 = sha("一\r\n二\r\n三\r\n".as_bytes());

    // 单行锚点：其它行的 CRLF 不变
    let out = done(crate::api::edit(
        &a,
        &v1,
        Some("二"),
        Some("贰"),
        None,
        None,
        false,
        false,
    ));
    out.ok();
    assert_eq!(s.text("a.txt"), "一\r\n贰\r\n三\r\n");
    let v2 = text_version(&out);
    assert_eq!(v2, sha("一\r\n贰\r\n三\r\n".as_bytes()));

    // 多行用 old_file / new_file：字节原样（含 \r\n）
    s.write("old.txt", "一\r\n贰".as_bytes());
    s.write("new.txt", "甲\r\n乙\r\n丙".as_bytes());
    let out = done(crate::api::edit(
        &a,
        &v2,
        None,
        None,
        Some(&s.path("old.txt")),
        Some(&s.path("new.txt")),
        false,
        false,
    ));
    out.ok();
    assert_eq!(s.text("a.txt"), "甲\r\n乙\r\n丙\r\n三\r\n");
    let v3 = sha("甲\r\n乙\r\n丙\r\n三\r\n".as_bytes());

    // old 里用 LF 锚点匹配不到 CRLF 原文（字面精确，不规范化换行）
    done(crate::api::edit(
        &a,
        &v3,
        Some("甲\n乙"),
        Some("x"),
        None,
        None,
        false,
        false,
    ))
    .exit(1)
    .has("FS_ANCHOR_NOT_FOUND");
    assert_eq!(s.text("a.txt"), "甲\r\n乙\r\n丙\r\n三\r\n");

    // new 为空串：删除锚点，其余内容与末尾换行保留
    let del = done(crate::api::edit(
        &a,
        &v3,
        Some("丙\r\n三\r\n"),
        Some(""),
        None,
        None,
        false,
        false,
    ));
    del.ok();
    assert_eq!(s.text("a.txt"), "甲\r\n乙\r\n");
    assert_eq!(text_version(&del), sha("甲\r\n乙\r\n".as_bytes()));

    // 同一选项的两种来源同时给 → 用法错误
    s.write("o.txt", b"a");
    done(crate::api::edit(
        &a,
        &sha("甲\r\n乙\r\n".as_bytes()),
        Some("甲"),
        None,
        Some(&s.path("o.txt")),
        Some(&s.path("o.txt")),
        false,
        false,
    ))
    .exit(2)
    .has("只能给一个");
}

#[test]
fn patch_adds_and_updates_multiple_files_in_one_transaction() {
    let s = Scratch::new("patch");
    s.write("b.txt", b"one\r\ntwo\r\n");
    let b_version = sha(b"one\r\ntwo\r\n");
    let patch = format!(
        "我先加两个文件再改一个。\n*** Add File: {}\n新建第一行\n新建第二行\n*** End File\n*** Update File: {}\n*** Expect: {}\n*** SEARCH\ntwo\n*** REPLACE\nTWO\n*** End File\n*** Add File: {}\n另一个新文件\n*** End File\n我改完了。\n",
        s.arg("new.txt"),
        s.arg("b.txt"),
        b_version,
        s.arg("other.txt"),
    );
    let out = s.apply_patch(&patch, false);
    out.ok();
    let value = json(&out);
    let files = value["files"].as_array().expect("files 数组");
    assert_eq!(files.len(), 3);
    assert_eq!(files[0]["action"], "add");
    assert_eq!(files[0]["path"], s.shown("new.txt"));
    assert_eq!(
        files[0]["version"],
        sha("新建第一行\n新建第二行".as_bytes())
    );
    assert_eq!(files[1]["action"], "update");
    assert_eq!(files[1]["replaced"], 1);
    assert_eq!(files[1]["version"], sha(b"one\r\nTWO\r\n"));
    assert_eq!(files[2]["action"], "add");
    assert_eq!(s.text("new.txt"), "新建第一行\n新建第二行");
    assert_eq!(s.text("other.txt"), "另一个新文件");
    assert_eq!(s.text("b.txt"), "one\r\nTWO\r\n", "Update 保留 CRLF");
    assert_eq!(s.names(), vec!["b.txt", "new.txt", "other.txt"]);
}

#[test]
fn patch_validation_failure_leaves_every_file_untouched() {
    // (a) 第二个文件 expect 错：第一个 Add 也不落盘
    let s = Scratch::new("patchstale");
    s.write("b.txt", b"old\n");
    let patch = format!(
        "*** Add File: {}\n新内容\n*** End File\n*** Update File: {}\n*** Expect: {}\n*** SEARCH\nold\n*** REPLACE\nnew\n*** End File\n",
        s.arg("a.txt"),
        s.arg("b.txt"),
        sha(b"different"),
    );
    let out = s.apply_patch(&patch, false);
    out.exit(1).has("FS_STALE").has("没有任何文件被写入");
    assert!(!s.exists("a.txt"));
    assert_eq!(s.text("b.txt"), "old\n");
    assert!(
        s.names().iter().all(|name| !name.contains(".solomni-")),
        "校验失败不该留下暂存临时文件：{:?}",
        s.names()
    );

    // (b) 第二个文件的锚点错：第一个 Update 也不落盘
    let s = Scratch::new("patchanchor");
    s.write("a.txt", b"keep\n");
    s.write("b.txt", b"only\n");
    let patch = format!(
        "*** Update File: {}\n*** Expect: {}\n*** SEARCH\nkeep\n*** REPLACE\nchanged\n*** End File\n*** Update File: {}\n*** Expect: {}\n*** SEARCH\n没有这行\n*** REPLACE\nx\n*** End File\n",
        s.arg("a.txt"),
        sha(b"keep\n"),
        s.arg("b.txt"),
        sha(b"only\n"),
    );
    let out = s.apply_patch(&patch, false);
    out.exit(1)
        .has("FS_ANCHOR_NOT_FOUND")
        .has("没有任何文件被写入");
    assert_eq!(s.text("a.txt"), "keep\n");
    assert_eq!(s.text("b.txt"), "only\n");
    assert!(s.names().iter().all(|name| !name.contains(".solomni-")));

    // (c) Add 目标已存在：其它块不写
    let s = Scratch::new("patchadd");
    s.write("exists.txt", b"here\n");
    let patch = format!(
        "*** Add File: {}\n新\n*** End File\n*** Add File: {}\n覆盖\n*** End File\n",
        s.arg("fresh.txt"),
        s.arg("exists.txt"),
    );
    let out = s.apply_patch(&patch, false);
    out.exit(1).has("FS_EXISTS");
    assert!(!s.exists("fresh.txt"));
    assert_eq!(s.text("exists.txt"), "here\n");
    assert!(s.names().iter().all(|name| !name.contains(".solomni-")));
}

#[test]
fn patch_requires_expect_and_rejects_duplicate_paths_and_bad_syntax() {
    let s = Scratch::new("patchsyntax");
    s.write("a.txt", b"alpha\n");
    let version = sha(b"alpha\n");
    let a = s.arg("a.txt");

    // 缺少 Expect
    let missing =
        format!("*** Update File: {a}\n*** SEARCH\nalpha\n*** REPLACE\nbeta\n*** End File\n");
    let out = s.apply_patch(&missing, false);
    out.exit(2).has("Expect").has("第 1 行");
    assert_eq!(s.text("a.txt"), "alpha\n");

    // Expect 位置错：写在 SEARCH 后面
    let misplaced = format!(
        "*** Update File: {a}\n*** SEARCH\nalpha\n*** Expect: {version}\n*** REPLACE\nbeta\n*** End File\n"
    );
    s.apply_patch(&misplaced, false).exit(2).has("Expect");
    assert_eq!(s.text("a.txt"), "alpha\n");

    // Expect 值非法
    let invalid = format!(
        "*** Update File: {a}\n*** Expect: nope\n*** SEARCH\nalpha\n*** REPLACE\nbeta\n*** End File\n"
    );
    s.apply_patch(&invalid, false).exit(2).has("Expect");

    // Add 带 Expect：位置错（Add 只允许新建）
    let add_expect = format!(
        "*** Add File: {}\n*** Expect: {version}\nnew\n*** End File\n",
        s.arg("x.txt")
    );
    s.apply_patch(&add_expect, false).exit(2).has("Expect");
    assert!(!s.exists("x.txt"));

    // 重复路径：两种写法（绝对 / 带 . 的绝对）也算同一路径，整笔不写
    let alt = s
        .root()
        .join(".")
        .join("a.txt")
        .to_string_lossy()
        .into_owned();
    let dup = format!(
        "*** Update File: {a}\n*** Expect: {version}\n*** SEARCH\nalpha\n*** REPLACE\nbeta\n*** End File\n*** Update File: {alt}\n*** Expect: {version}\n*** SEARCH\nbeta\n*** REPLACE\ngamma\n*** End File\n"
    );
    s.apply_patch(&dup, false).exit(2).has("两次");
    assert_eq!(s.text("a.txt"), "alpha\n");

    // 空补丁 / 没有标记 / 缺 End File / 未知标记
    s.apply_patch("   \n", false).exit(2).has("补丁正文是空的");
    s.apply_patch("just prose\n", false)
        .exit(2)
        .has("没认出任何补丁标记");
    let unclosed = format!("*** Add File: {}\n内容\n", s.arg("y.txt"));
    s.apply_patch(&unclosed, false).exit(2).has("*** End File");
    assert!(!s.exists("y.txt"));
    let unknown = format!("*** Fix File: {a}\n*** End File\n");
    s.apply_patch(&unknown, false).exit(2).has("看不懂的标记");
    assert_eq!(s.text("a.txt"), "alpha\n");

    // 以文件提供补丁正文
    let good = format!(
        "*** Update File: {a}\n*** Expect: {version}\n*** SEARCH\nalpha\n*** REPLACE\nbeta\n*** End File\n"
    );
    s.write("change.patch", good.as_bytes());
    done(crate::api::patch(&s.path("change.patch"), false)).ok();
    assert_eq!(s.text("a.txt"), "beta\n");
}

#[test]
fn patch_applies_edits_in_order_and_handles_empty_replacement() {
    let s = Scratch::new("patchorder");
    s.write("a.txt", b"one\ntwo\nthree\nfour\n");
    let version = sha(b"one\ntwo\nthree\nfour\n");
    let patch = format!(
        "*** Update File: {}\n*** Expect: {version}\n*** SEARCH\none\n*** REPLACE\nONE\n*** SEARCH\nthree\n*** REPLACE\n*** SEARCH\nfour\n*** REPLACE\nFOUR\n*** End File\n",
        s.arg("a.txt")
    );
    let out = s.apply_patch(&patch, false);
    out.ok();
    assert_eq!(json(&out)["files"][0]["replaced"], 3);
    assert_eq!(s.text("a.txt"), "ONE\ntwo\nFOUR\n");

    // 多行 SEARCH / REPLACE 按整行匹配，保留 CRLF 与末尾换行
    let s = Scratch::new("patchcrlf");
    s.write("a.txt", b"one\r\ntwo\r\nthree\r\nfour\r\n");
    let version = sha(b"one\r\ntwo\r\nthree\r\nfour\r\n");
    let patch = format!(
        "*** Update File: {}\n*** Expect: {version}\n*** SEARCH\ntwo\nthree\n*** REPLACE\n2\n3\n*** End File\n",
        s.arg("a.txt")
    );
    s.apply_patch(&patch, false).ok();
    assert_eq!(s.text("a.txt"), "one\r\n2\r\n3\r\nfour\r\n");
}

#[test]
fn delete_requires_matching_version_and_regular_file() {
    let s = Scratch::new("delete");
    s.write("a.txt", b"bye\n");
    let version = sha(b"bye\n");
    let a = s.path("a.txt");

    // 错版本 → FS_STALE，不删
    done(crate::api::delete(&a, &sha(b"other")))
        .exit(1)
        .has("FS_STALE");
    assert!(s.exists("a.txt"));

    // 正确版本 → 删除并回执旧版本
    let out = done(crate::api::delete(&a, &version));
    out.ok();
    let value = json(&out);
    assert_eq!(value["deleted"], true);
    assert_eq!(value["version"], version);
    assert!(!s.exists("a.txt"));

    // 已不存在 → FS_MISSING
    done(crate::api::delete(&a, &version))
        .exit(1)
        .has("FS_MISSING");

    // 目录不支持：FS_NOT_FILE，目录内容不动
    s.write("dir/inner.txt", b"x");
    done(crate::api::delete(&s.path("dir"), &sha(b"x")))
        .exit(1)
        .has("FS_NOT_FILE");
    assert!(s.exists("dir/inner.txt"));
}

#[test]
fn move_requires_source_version_and_destination_precondition() {
    let s = Scratch::new("move");
    s.write("from.txt", b"payload\n");
    let source = sha(b"payload\n");
    let from = s.path("from.txt");
    let to = s.path("to.txt");

    // 源版本错 → FS_STALE，两边都不动
    done(crate::api::move_file(&from, &to, &sha(b"wrong"), None))
        .exit(1)
        .has("FS_STALE");
    assert!(s.exists("from.txt") && !s.exists("to.txt"));

    // 正常移动
    let out = done(crate::api::move_file(&from, &to, &source, None));
    out.ok();
    let value = json(&out);
    assert_eq!(value["overwritten"], false);
    assert_eq!(value["version"], source);
    assert!(!s.exists("from.txt"));
    assert_eq!(s.text("to.txt"), "payload\n");

    // 目标存在但不带 expect_dest → FS_EXISTS，双方不动
    s.write("from2.txt", b"two\n");
    let v2 = sha(b"two\n");
    s.write("target.txt", b"target\n");
    done(crate::api::move_file(
        &s.path("from2.txt"),
        &s.path("target.txt"),
        &v2,
        None,
    ))
    .exit(1)
    .has("FS_EXISTS");
    assert_eq!(s.text("target.txt"), "target\n");
    assert_eq!(s.text("from2.txt"), "two\n");

    // 目标版本不符 → FS_STALE，双方不动
    let target_version = sha(b"target\n");
    done(crate::api::move_file(
        &s.path("from2.txt"),
        &s.path("target.txt"),
        &v2,
        Some(&sha(b"not target")),
    ))
    .exit(1)
    .has("FS_STALE");
    assert_eq!(s.text("target.txt"), "target\n");
    assert_eq!(s.text("from2.txt"), "two\n");

    // 目标版本匹配 → 覆盖成功
    let out = done(crate::api::move_file(
        &s.path("from2.txt"),
        &s.path("target.txt"),
        &v2,
        Some(&target_version),
    ));
    out.ok();
    assert_eq!(json(&out)["overwritten"], true);
    assert_eq!(s.text("target.txt"), "two\n");
    assert!(!s.exists("from2.txt"));

    // from == to 拒绝
    s.write("same.txt", b"same\n");
    let vs = sha(b"same\n");
    done(crate::api::move_file(
        &s.path("same.txt"),
        &s.path("same.txt"),
        &vs,
        None,
    ))
    .exit(2)
    .has("同一个路径");
    assert_eq!(s.text("same.txt"), "same\n");

    // 源不存在 → FS_MISSING
    done(crate::api::move_file(
        &s.path("ghost.txt"),
        &s.path("dest.txt"),
        &vs,
        None,
    ))
    .exit(1)
    .has("FS_MISSING");

    // 目标不存在：即使给了 expect_dest 也按新建处理，不覆盖任何东西
    done(crate::api::move_file(
        &s.path("same.txt"),
        &s.path("fresh.txt"),
        &vs,
        Some(&sha(b"anything")),
    ))
    .ok();
    assert_eq!(s.text("fresh.txt"), "same\n");
    assert!(!s.exists("same.txt"));

    // 目录源不支持
    s.write("dir/inner.txt", b"x");
    done(crate::api::move_file(
        &s.path("dir"),
        &s.path("dir2"),
        &sha(b"x"),
        None,
    ))
    .exit(1)
    .has("FS_NOT_FILE");
    assert!(s.exists("dir/inner.txt"));
}
