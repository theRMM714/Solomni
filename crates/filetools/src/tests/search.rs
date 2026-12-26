//! 目的：grep 的契约单测——遍历剪枝、过滤、glob、上下文、上限截断、files-only、字面模式、版本与退出码。
//! 管：.gitignore / 隐藏 / 二进制剪枝、--hidden 与 --no-ignore 逃生口、每个命中文件的整文件版本、无命中=1 / 错误=2。
//! 不管：grep 的参数解析细节（在 `tests/cli.rs` 一并覆盖）；写类事务（在 `tests/mutations.rs`）。
//! 联动：夹具在 `tests/support.rs`。

use super::support::{Scratch, json, sha};

fn seed_tree(s: &Scratch) {
    s.write("src/app.txt", "alpha one\nbeta\nALPHA two\n".as_bytes());
    s.write("vendor/skip.txt", b"alpha vendor\n");
    s.write(".secret/hidden.txt", b"alpha hidden\n");
    s.write("logo.bin", b"alpha\0binary\n");
    s.write(".gitignore", b"vendor/\n");
}

#[test]
fn grep_prunes_ignore_hidden_binary_and_reports_versions() {
    let s = Scratch::new("grepwalk");
    seed_tree(&s);
    let app_bytes = "alpha one\nbeta\nALPHA two\n".as_bytes();
    let app_version = sha(app_bytes);
    let root = s.root_arg();

    let out = s.run(&[
        "grep",
        &root,
        "--pattern",
        "alpha",
        "--ignore-case",
        "--json",
    ]);
    out.ok();
    let value = json(&out);
    let files = value["files"].as_array().expect("files");
    assert_eq!(files.len(), 1, "只该命中 src/app.txt：{value}");
    assert_eq!(files[0]["path"], s.shown("src/app.txt"));
    assert_eq!(files[0]["version"], app_version);
    assert_eq!(files[0]["hits"], 2);
    let matches = value["matches"].as_array().expect("matches");
    assert_eq!(matches.len(), 2);
    assert_eq!(matches[0]["path"], s.shown("src/app.txt"));
    assert_eq!(matches[0]["line"], 1);
    assert_eq!(matches[0]["text"], "alpha one");
    assert_eq!(matches[0]["hit"], true);
    assert_eq!(matches[1]["line"], 3);
    assert_eq!(matches[1]["text"], "ALPHA two");
    assert_eq!(value["hits"], 2);
    assert_eq!(value["files_count"], 1);
    assert_eq!(value["skipped_binary"], 1);
    assert_eq!(value["truncated"], false);
    assert_eq!(value["lossy"], false);
    assert!(value["scanned"].as_u64().unwrap() >= 2);

    // text 回执：命中行 "路径:行号:正文"，并带命中文件的版本
    let text = s.run(&["grep", &root, "--pattern", "alpha", "--ignore-case"]);
    text.ok()
        .has(&format!("version: {app_version}"))
        .has("app.txt:1:alpha one")
        .has("app.txt:3:ALPHA two")
        .lacks("vendor")
        .lacks("hidden")
        .lacks("logo.bin")
        .has("stats: hits=2 files=1")
        .has("skipped_binary=1")
        .has("truncated=false");

    // --no-ignore 只关忽略规则，隐藏仍跳过
    let no_ignore = s.run(&[
        "grep",
        &root,
        "--pattern",
        "alpha",
        "--ignore-case",
        "--no-ignore",
        "--json",
    ]);
    no_ignore.ok();
    let value = json(&no_ignore);
    assert_eq!(
        value["files_count"], 2,
        "app.txt + vendor/skip.txt；隐藏仍跳过"
    );
    assert_eq!(value["hits"], 3);
    let paths: Vec<String> = value["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file["path"].as_str().unwrap().to_string())
        .collect();
    assert!(paths.iter().any(|path| path.ends_with("vendor/skip.txt")));
    assert!(paths.iter().all(|path| !path.contains(".secret")));

    // 两个逃生口一起开：放行忽略与隐藏
    let wide = s.run(&[
        "grep",
        &root,
        "--pattern",
        "alpha",
        "--ignore-case",
        "--hidden",
        "--no-ignore",
        "--json",
    ]);
    wide.ok();
    let value = json(&wide);
    assert_eq!(value["files_count"], 3);
    assert_eq!(value["hits"], 4);
    assert_eq!(value["skipped_binary"], 1);
    let paths: Vec<String> = value["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| file["path"].as_str().unwrap().to_string())
        .collect();
    assert!(paths.iter().any(|path| path.ends_with("vendor/skip.txt")));
    assert!(
        paths
            .iter()
            .any(|path| path.ends_with(".secret/hidden.txt"))
    );
    assert!(paths.iter().all(|path| !path.ends_with("logo.bin")));
}

#[test]
fn grep_honors_glob_context_files_only_and_literal_mode() {
    let s = Scratch::new("grepshape");
    s.write("dir/a.md", b"x one\nsecond\nx two\n");
    s.write("dir/b.txt", b"x three\n");
    s.write("dir/re.txt", b"a.b\naXb\n");
    let dir = s.arg("dir");

    // glob 只留 *.md；context=1 带出前后文（命中用 : 分隔，上下文用 - 分隔）
    let md = s.run(&[
        "grep",
        &dir,
        "--pattern",
        "x",
        "--glob",
        "*.md",
        "--context",
        "1",
        "--json",
    ]);
    md.ok();
    let value = json(&md);
    assert_eq!(value["files_count"], 1);
    assert_eq!(value["hits"], 2);
    let matches = value["matches"].as_array().expect("matches");
    assert_eq!(matches.len(), 3);
    assert_eq!(matches[0]["line"], 1);
    assert_eq!(matches[0]["hit"], true);
    assert_eq!(matches[1]["line"], 2);
    assert_eq!(matches[1]["hit"], false);
    assert_eq!(matches[1]["text"], "second");
    assert_eq!(matches[2]["line"], 3);
    assert_eq!(matches[2]["hit"], true);
    let text = s.run(&[
        "grep",
        &dir,
        "--pattern",
        "x",
        "--glob",
        "*.md",
        "--context",
        "1",
    ]);
    text.ok()
        .has("a.md:1:x one")
        .has("a.md-2-second")
        .has("a.md:3:x two")
        .has("stats: hits=2 files=1 scanned=1")
        .lacks("x three");

    // files-only：只列文件、条数与版本，不回正文
    let fo = s.run(&["grep", &dir, "--pattern", "x", "--files-only"]);
    fo.ok()
        .has("a.md")
        .has("hits: 2")
        .has("hits: 1")
        .has("version: ")
        .lacks(":1:x one")
        .lacks("matches:");
    let value = json(&s.run(&["grep", &dir, "--pattern", "x", "--files-only", "--json"]));
    assert_eq!(value["files_only"], true);
    assert_eq!(value["files_count"], 2);
    assert!(value["matches"].as_array().unwrap().is_empty());
    let files = value["files"].as_array().unwrap();
    assert!(files.iter().all(|file| {
        file["version"]
            .as_str()
            .map(|v| v.len() == 64)
            .unwrap_or(false)
    }));
    let a_md = files
        .iter()
        .find(|file| file["path"].as_str().unwrap().ends_with("a.md"))
        .expect("a.md 命中");
    assert_eq!(a_md["version"], sha(b"x one\nsecond\nx two\n"));

    // 默认正则：a.b 连 aXb 一起命中；--fixed 只认字面
    let re = s.run(&["grep", &s.arg("dir/re.txt"), "--pattern", "a.b", "--json"]);
    re.ok();
    assert_eq!(json(&re)["hits"], 2);
    let fixed = s.run(&[
        "grep",
        &s.arg("dir/re.txt"),
        "--pattern",
        "a.b",
        "--fixed",
        "--json",
    ]);
    fixed.ok();
    let value = json(&fixed);
    assert_eq!(value["hits"], 1);
    assert_eq!(value["matches"][0]["text"], "a.b");
    assert_eq!(value["files"][0]["version"], sha(b"a.b\naXb\n"));
}

#[test]
fn grep_stops_at_max_and_says_it_is_truncated() {
    let s = Scratch::new("grepmax");
    s.write("dir/a.txt", b"x1\nx2\nx3\n");
    s.write("dir/b.txt", b"x4\n");
    let dir = s.arg("dir");

    let out = s.run(&["grep", &dir, "--pattern", "x", "--max", "1", "--json"]);
    out.ok();
    let value = json(&out);
    assert_eq!(value["hits"], 1);
    assert_eq!(value["truncated"], true);
    assert_eq!(value["files_count"], 1);
    assert_eq!(value["matches"].as_array().unwrap().len(), 1);
    assert_eq!(value["files"][0]["truncated"], true);
    let text = s.run(&["grep", &dir, "--pattern", "x", "--max", "1"]);
    text.ok().has("truncated=true").has("--max=1").has("note:");

    // 恰好等于 max 且没有更多命中：不算截断
    let s2 = Scratch::new("grepmax2");
    s2.write("dir/c.txt", b"x\n");
    s2.write("dir/d.txt", b"x\n");
    let exact = s2.run(&[
        "grep",
        &s2.arg("dir"),
        "--pattern",
        "x",
        "--max",
        "2",
        "--json",
    ]);
    exact.ok();
    let value = json(&exact);
    assert_eq!(value["hits"], 2);
    assert_eq!(value["truncated"], false);
    assert_eq!(value["files_count"], 2);
}

#[test]
fn grep_exit_codes_and_invalid_inputs() {
    let s = Scratch::new("greperr");
    s.write("a.txt", b"alpha\n");
    let a = s.arg("a.txt");

    // 无命中：退出 1，仍给统计回执（不是错误）
    let none = s.run(&["grep", &a, "--pattern", "没有这个"]);
    none.exit(1)
        .has("hits=0")
        .has("files=0")
        .has("没有命中")
        .lacks("[错误]");
    // 有命中：0
    s.run(&["grep", &a, "--pattern", "alpha"]).ok();
    // 非法正则 → 2，提示可加 --fixed
    s.run(&["grep", &a, "--pattern", "["])
        .exit(2)
        .has("不是合法正则")
        .has("--fixed");
    // 非法 glob → 2
    s.run(&["grep", &a, "--pattern", "a", "--glob", "["])
        .exit(2)
        .has("glob");
    // 缺 / 空 pattern → 2
    s.run(&["grep", &a]).exit(2).has("--pattern");
    s.run(&["grep", &a, "--pattern", ""])
        .exit(2)
        .has("--pattern");
    // 路径不存在 → 2
    s.run(&["grep", &s.arg("nope"), "--pattern", "a"])
        .exit(2)
        .has("不存在");
    // 参数越界 → 2
    s.run(&["grep", &a, "--pattern", "a", "--max", "0"])
        .exit(2)
        .has("--max");
    s.run(&["grep", &a, "--pattern", "a", "--context", "11"])
        .exit(2)
        .has("--context");
    // 未知旗语 / --force → 2
    s.run(&["grep", &a, "--pattern", "a", "--force"])
        .exit(2)
        .has("--force");
}

#[test]
fn grep_skips_binary_and_marks_invalid_utf8_as_lossy() {
    let s = Scratch::new("greplossy");
    s.write("dir/bin.dat", b"needle\0hidden\n");
    s.write("dir/lossy.txt", b"needle \xff\n");
    let dir = s.arg("dir");
    let out = s.run(&["grep", &dir, "--pattern", "needle", "--json"]);
    out.ok();
    let value = json(&out);
    assert_eq!(value["skipped_binary"], 1);
    assert_eq!(value["files_count"], 1);
    assert_eq!(value["lossy"], true);
    let files = value["files"].as_array().unwrap();
    assert!(files[0]["path"].as_str().unwrap().ends_with("lossy.txt"));
    assert_eq!(files[0]["version"], sha(b"needle \xff\n"));
    let text = s.run(&["grep", &dir, "--pattern", "needle"]);
    text.ok().has("lossy").has("note:");
}
