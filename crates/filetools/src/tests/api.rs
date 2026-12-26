//! 目的：`solomni-filetools::api` 的新类型化入口的契约测试——文本 / JSON 双回执、成功与用法失败。
//! 管：read / write / edit / grep 的类型化调用与 code；不再经 `cli::run`。
//! 不管：锁内事务的细节（由原用例覆盖）；产品命令层的 schema 校验。

use super::support::Scratch;

#[test]
fn typed_api_write_read_edit_roundtrip_returns_text_and_json() {
    let scratch = Scratch::new("api-roundtrip");
    let path = scratch.path("note.txt");
    let written = crate::api::write(&path, Some("alpha\n"), None, None).expect("write 成功");
    assert_eq!(written.code, 0);
    assert!(written.text.contains("created: true"), "{}", written.text);
    let version = written.json["version"]
        .as_str()
        .expect("json 有 version")
        .to_string();

    let read = crate::api::read(&path, 1, 100).expect("read 成功");
    assert_eq!(read.json["total_lines"], 1);
    assert!(read.text.contains("1: alpha"), "{}", read.text);
    assert_eq!(read.json["version"].as_str(), Some(version.as_str()));

    let preview = crate::api::edit(
        &path,
        &version,
        Some("alpha"),
        Some("beta"),
        None,
        None,
        false,
        true,
    )
    .expect("dry-run 成功");
    assert_eq!(preview.json["dry_run"], true);
    assert_eq!(scratch.text("note.txt"), "alpha\n", "dry-run 不写盘");

    let edited = crate::api::edit(
        &path,
        &version,
        Some("alpha"),
        Some("beta"),
        None,
        None,
        false,
        false,
    )
    .expect("edit 成功");
    assert_eq!(edited.code, 0);
    assert_eq!(scratch.text("note.txt"), "beta\n");
}

#[test]
fn typed_api_grep_no_hits_is_success_with_code_one() {
    let scratch = Scratch::new("api-grep");
    scratch.write("a.txt", b"alpha\n");
    let request = crate::api::GrepRequest {
        path: scratch.path("a.txt"),
        pattern: "not-there".to_string(),
        max: 200,
        ..Default::default()
    };
    let reply = crate::api::grep(&request).expect("无命中仍是回执");
    assert_eq!(reply.code, 1);
    assert_eq!(reply.json["hits"], 0);
}

#[test]
fn typed_api_usage_failures_are_code_two() {
    let scratch = Scratch::new("api-usage");
    let path = scratch.path("note.txt");
    let failure = crate::api::write(&path, None, None, None).expect_err("缺内容应是用法错");
    assert_eq!(failure.code, 2);
    assert!(failure.text.contains("content"), "{}", failure.text);
    assert!(!path.exists(), "用法错不能创建文件");
}
