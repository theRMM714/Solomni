//! 目的：只读命令的契约单测——read 的行窗口 / 整文件版本 / 边界，以及 list 的排序与元数据。
//! 管：默认窗口、绝对行号、越过末行、默认 2000 行、CRLF、空文件、非法 UTF-8、目录 / 缺失与参数错误；list 排序与计数。
//! 不管：写入与搜索（在 `tests/mutations.rs` / `tests/search.rs`）。
//! 联动：夹具在 `tests/support.rs`。

use super::support::{Scratch, json, sha};

#[test]
fn read_returns_whole_file_version_and_window() {
    let s = Scratch::new("read");
    s.write("a.txt", b"l1\nl2\nl3\nl4\nl5\n");
    let version = sha(b"l1\nl2\nl3\nl4\nl5\n");
    let a = s.arg("a.txt");

    let all = s.run(&["read", &a]);
    all.ok()
        .has(&format!("version: {version}"))
        .has("total_lines: 5")
        .has("window: 1-5")
        .has("1: l1")
        .has("5: l5")
        .has("已到文件末尾");
    assert_eq!(super::support::text_version(&all), version);

    let value = json(&s.run(&["read", &a, "--json"]));
    assert_eq!(value["command"], "read");
    assert_eq!(value["version"], version);
    assert_eq!(value["bytes"], 15);
    assert_eq!(value["total_lines"], 5);
    assert_eq!(value["offset"], 1);
    assert_eq!(value["limit"], 2000);
    assert_eq!(value["start_line"], 1);
    assert_eq!(value["end_line"], 5);
    assert_eq!(value["eof"], true);
    assert_eq!(value["lines"].as_array().unwrap().len(), 5);
    assert_eq!(value["lines"][0], "l1");
    assert_eq!(value["lines"][4], "l5");

    // 窗口：绝对行号 + 总行数 + 仍是整文件版本
    let mid = s.run(&["read", &a, "--offset", "2", "--limit", "2"]);
    mid.ok()
        .has(&format!("version: {version}"))
        .has("total_lines: 5")
        .has("window: 2-3")
        .has("2: l2")
        .has("3: l3")
        .has("继续读用 offset=4")
        .lacks("1: l1")
        .lacks("4: l4");
    let value = json(&s.run(&["read", &a, "--offset", "2", "--limit", "2", "--json"]));
    assert_eq!(value["version"], version);
    assert_eq!(value["offset"], 2);
    assert_eq!(value["limit"], 2);
    assert_eq!(value["start_line"], 2);
    assert_eq!(value["end_line"], 3);
    assert_eq!(value["eof"], false);
    assert_eq!(value["lines"], serde_json::json!(["l2", "l3"]));

    // 末尾窗口：已到文件末尾
    let tail = s.run(&["read", &a, "--offset", "5", "--limit", "2"]);
    tail.ok()
        .has("window: 5-5")
        .has("5: l5")
        .has("已到文件末尾");

    // 越过末行：成功并如实给总数（不是错误）
    let past = s.run(&["read", &a, "--offset", "9"]);
    past.ok().has("window: none").has("共 5 行").has("offset=9");
    let value = json(&s.run(&["read", &a, "--offset", "9", "--json"]));
    assert_eq!(value["start_line"], serde_json::Value::Null);
    assert_eq!(value["end_line"], serde_json::Value::Null);
    assert_eq!(value["lines"].as_array().unwrap().len(), 0);
    assert_eq!(value["eof"], true);
    assert_eq!(value["version"], version);
}

#[test]
fn read_default_limit_is_2000_but_version_covers_the_whole_file() {
    let s = Scratch::new("readbig");
    let text: String = (1..=2100).map(|i| format!("l{i}\n")).collect();
    let version = sha(text.as_bytes());
    s.write("many.txt", text.as_bytes());
    let a = s.arg("many.txt");

    let head = s.run(&["read", &a]);
    head.ok()
        .has(&format!("version: {version}"))
        .has("total_lines: 2100")
        .has("window: 1-2000")
        .has("2000: l2000")
        .lacks("2001: l2001")
        .has("继续读用 offset=2001");

    let tail = s.run(&["read", &a, "--offset", "2001"]);
    tail.ok()
        .has(&format!("version: {version}"))
        .has("total_lines: 2100")
        .has("window: 2001-2100")
        .has("2100: l2100")
        .has("已到文件末尾");
}

#[test]
fn read_handles_crlf_empty_invalid_and_non_files() {
    let s = Scratch::new("readedge");

    // CRLF：行尾 \r 不算正文，但版本按原始字节算
    s.write("crlf.txt", b"a\r\nb\r\n");
    let value = json(&s.run(&["read", &s.arg("crlf.txt"), "--json"]));
    assert_eq!(value["version"], sha(b"a\r\nb\r\n"));
    assert_eq!(value["total_lines"], 2);
    assert_eq!(value["lines"], serde_json::json!(["a", "b"]));

    // 空文件
    s.write("empty.txt", b"");
    let out = s.run(&["read", &s.arg("empty.txt"), "--json"]);
    out.ok();
    let value = json(&out);
    assert_eq!(value["version"], sha(b""));
    assert_eq!(value["bytes"], 0);
    assert_eq!(value["total_lines"], 0);
    assert_eq!(value["eof"], true);
    assert_eq!(value["lines"].as_array().unwrap().len(), 0);
    let text = s.run(&["read", &s.arg("empty.txt")]);
    text.ok().has("window: none").has("共 0 行");

    // 非法 UTF-8：明确报错，不猜编码
    s.write("bad.txt", &[0x66, 0xff, 0x0a]);
    let out = s.run(&["read", &s.arg("bad.txt")]);
    out.exit(1).has("FS_INVALID_UTF8");

    // 目录：FS_NOT_FILE 并提示用 list
    s.write("dir/inner.txt", b"x");
    s.run(&["read", &s.arg("dir")])
        .exit(1)
        .has("FS_NOT_FILE")
        .has("list");

    // 不存在
    s.run(&["read", &s.arg("nope.txt")])
        .exit(1)
        .has("FS_MISSING");

    // 参数错误
    s.run(&["read", &s.arg("crlf.txt"), "--offset", "0"])
        .exit(2)
        .has("--offset");
    s.run(&["read", &s.arg("crlf.txt"), "--limit", "0"])
        .exit(2)
        .has("--limit");
    s.run(&["read", &s.arg("crlf.txt"), "--offset", "abc"])
        .exit(2)
        .has("--offset");
    s.run(&["read", &s.arg("crlf.txt"), "--bogus"])
        .exit(2)
        .has("未知选项");
}

#[test]
fn list_sorts_names_and_reports_kind_and_bytes() {
    let s = Scratch::new("list");
    s.write("b.txt", b"bb");
    s.write("a.md", b"aaaa");
    s.write("sub/c.txt", b"c");
    let root = s.root_arg();

    let out = s.run(&["list", &root]);
    out.ok()
        .has("count: 3")
        .has("a.md")
        .has("b.txt")
        .has("sub")
        .lacks("version");
    let a = out.output.find("a.md").expect("a.md");
    let b = out.output.find("b.txt").expect("b.txt");
    let sub = out.output.find("sub").expect("sub");
    assert!(a < b && b < sub, "该按名字排序：\n{}", out.output);

    let value = json(&s.run(&["list", &root, "--json"]));
    assert_eq!(value["command"], "list");
    assert_eq!(value["count"], 3);
    let entries = value["entries"].as_array().expect("entries");
    assert_eq!(entries.len(), 3);
    assert_eq!(entries[0]["name"], "a.md");
    assert_eq!(entries[0]["is_dir"], false);
    assert_eq!(entries[0]["bytes"], 4);
    assert_eq!(entries[1]["name"], "b.txt");
    assert_eq!(entries[1]["bytes"], 2);
    assert_eq!(entries[2]["name"], "sub");
    assert_eq!(entries[2]["is_dir"], true);
    assert_eq!(entries[2]["bytes"], 0);
    assert!(
        value["entries"][0].get("version").is_none(),
        "list 不返回版本"
    );

    // 空目录
    std::fs::create_dir_all(s.path("empty")).unwrap();
    let out = s.run(&["list", &s.arg("empty")]);
    out.ok().has("count: 0").has("空目录");

    // 不是目录 / 不存在
    s.run(&["list", &s.arg("a.md")]).exit(1).has("FS_NOT_DIR");
    s.run(&["list", &s.arg("nope")]).exit(1).has("FS_MISSING");
}
