//! 目的：CLI 入口与参数解析的契约单测——帮助覆盖、未知命令 / 旗语 / 缺值、内容来源与 JSON 回执。
//! 管：help / --help / help <命令>；参数错误退出 2；--force；--content / --content-file / stdin；--json 字段。
//! 不管：具体业务规则（在 `tests/mutations.rs` / `tests/reading.rs` / `tests/search.rs`）。
//! 联动：夹具在 `tests/support.rs`。

use super::support::{Scratch, json, sha};

#[test]
fn help_covers_every_command_and_expect() {
    let full = crate::help(&[]);
    for word in [
        "read",
        "list",
        "grep",
        "write",
        "edit",
        "patch",
        "delete",
        "move",
        "--expect",
        "--expect-dest",
        "--force",
        "--json",
        "退出码",
        "FS_STALE",
        "FS_EXISTS",
        "FS_ANCHOR_NOT_FOUND",
        "FS_ANCHOR_AMBIGUOUS",
    ] {
        assert!(full.contains(word), "总览帮助应覆盖 {word}：\n{full}");
    }
    for command in [
        "read", "list", "grep", "write", "edit", "patch", "delete", "move", "help",
    ] {
        let text = crate::help(&[command]);
        assert!(
            text.contains("solomni filetools"),
            "{command} 帮助应是该命令的用法：\n{text}"
        );
        assert!(!text.contains("未知命令"), "{command} 不应被当成未知命令");
    }
    for command in ["write", "edit", "delete", "move"] {
        assert!(
            crate::help(&[command]).contains("--expect"),
            "{command} 帮助应提到 --expect"
        );
    }
    assert!(crate::help(&["patch"]).contains("*** Expect"));
    assert!(crate::help(&["filetools", "read"]).contains("--offset"));
    assert!(crate::help(&["unknown"]).contains("未知命令"));

    // 与 run 的 --help 一致
    let s = Scratch::new("help");
    s.run(&[]).ok().has("solomni filetools").has("--expect");
    s.run(&["--help"]).ok().has("版本契约");
    s.run(&["help", "read"]).ok().has("--offset");
    s.run(&["read", "--help"]).ok().has("--offset");
    s.run(&["grep", "-h"]).ok().has("--pattern");
    s.run(&["write", "--help"])
        .ok()
        .has("--expect")
        .lacks("未知");
}

#[test]
fn cli_rejects_unknown_commands_flags_and_missing_values() {
    let s = Scratch::new("cli");
    s.run(&["nope"]).exit(2).has("未知的 filetools 命令");
    s.run(&["read", &s.arg("x"), "--force"])
        .exit(2)
        .has("--force");
    s.run(&["read"]).exit(2).has("位置参数");
    s.run(&["read", &s.arg("x"), "--offset"])
        .exit(2)
        .has("缺值");
    s.run(&["write", &s.arg("x"), "--content", "a", "--content", "b"])
        .exit(2)
        .has("重复");
    s.run(&[
        "write",
        &s.arg("x"),
        "--content",
        "a",
        "--content-file",
        "f",
    ])
    .exit(2)
    .has("二选一");
    s.run(&["move", &s.arg("a"), "--expect", &sha(b"x")])
        .exit(2)
        .has("位置参数");
    s.run(&["write", &s.arg("x"), "--content", "a", "--bogus"])
        .exit(2)
        .has("未知选项");
    assert!(!s.exists("x"), "用法错误不该写盘");
}

#[test]
fn write_reads_content_from_content_flag_file_and_stdin() {
    let s = Scratch::new("writesrc");

    // --content
    let out = s.run(&[
        "write",
        &s.arg("a.txt"),
        "--content",
        "从参数来\n",
        "--json",
    ]);
    out.ok();
    assert_eq!(json(&out)["created"], true);
    assert_eq!(s.text("a.txt"), "从参数来\n");

    // --content-file：原样字节（不改 CRLF）
    s.write("input.txt", "从文件来\r\n第二行".as_bytes());
    let out = s.run(&[
        "write",
        &s.arg("b.txt"),
        "--content-file",
        &s.arg("input.txt"),
    ]);
    out.ok().has("created: true");
    assert_eq!(s.read("b.txt"), "从文件来\r\n第二行".as_bytes());

    // stdin
    let out = s.run_stdin(&["write", &s.arg("c.txt")], b"from stdin\n");
    out.ok();
    assert_eq!(s.text("c.txt"), "from stdin\n");

    // 空 stdin = 空文件（合法）
    s.run_stdin(&["write", &s.arg("empty.txt")], b"").ok();
    assert_eq!(s.read("empty.txt"), b"");

    // 非 UTF-8 内容 → FS_INVALID_UTF8，不创建
    let out = s.run_stdin(&["write", &s.arg("bad.txt")], &[0xff, 0xfe]);
    out.exit(1).has("FS_INVALID_UTF8");
    assert!(!s.exists("bad.txt"));

    // --content-file 不存在 → 1，不创建
    s.run(&[
        "write",
        &s.arg("d.txt"),
        "--content-file",
        &s.arg("nope.txt"),
    ])
    .exit(1);
    assert!(!s.exists("d.txt"));
}

#[test]
fn json_receipts_have_stable_fields_and_versions() {
    let s = Scratch::new("json");

    // write → edit → read：版本一路对得上
    let wrote = s.run(&[
        "write",
        &s.arg("a.txt"),
        "--content",
        "one\ntwo\n",
        "--json",
    ]);
    wrote.ok();
    let value = json(&wrote);
    assert_eq!(value["command"], "write");
    assert_eq!(value["path"], s.shown("a.txt"));
    assert_eq!(value["version"], sha(b"one\ntwo\n"));
    assert_eq!(value["bytes"], 8);
    assert_eq!(value["created"], true);
    let v1 = value["version"].as_str().unwrap().to_string();

    let edited = s.run(&[
        "edit",
        &s.arg("a.txt"),
        "--expect",
        &v1,
        "--old",
        "two",
        "--new",
        "TWO",
        "--json",
    ]);
    edited.ok();
    let value = json(&edited);
    assert_eq!(value["command"], "edit");
    assert_eq!(value["replaced"], 1);
    assert_eq!(value["version"], sha(b"one\nTWO\n"));
    let v2 = value["version"].as_str().unwrap().to_string();

    let read = s.run(&["read", &s.arg("a.txt"), "--json"]);
    read.ok();
    let value = json(&read);
    assert_eq!(value["command"], "read");
    assert_eq!(value["version"], v2);
    assert_eq!(value["lines"], serde_json::json!(["one", "TWO"]));

    // delete / move 的 JSON 字段
    let deleted = s.run(&["delete", &s.arg("a.txt"), "--expect", &v2, "--json"]);
    deleted.ok();
    let value = json(&deleted);
    assert_eq!(value["command"], "delete");
    assert_eq!(value["deleted"], true);
    assert_eq!(value["version"], v2);

    s.write("m1.txt", b"payload\n");
    let mv = sha(b"payload\n");
    let moved = s.run(&[
        "move",
        &s.arg("m1.txt"),
        &s.arg("m2.txt"),
        "--expect",
        &mv,
        "--json",
    ]);
    moved.ok();
    let value = json(&moved);
    assert_eq!(value["command"], "move");
    assert_eq!(value["from"], s.shown("m1.txt"));
    assert_eq!(value["to"], s.shown("m2.txt"));
    assert_eq!(value["version"], mv);
    assert_eq!(value["overwritten"], false);
}
