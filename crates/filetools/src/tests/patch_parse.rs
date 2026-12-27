//! 目的：补丁解析与整行编辑的纯规则单测——块语法、Expect 位置与校验、End File 收尾、换行保持与失败事实。
//! 管：`patch::parse` 的成功 / 失败形状与行号；`patch::apply_edits` 的顺序、整行匹配、CRLF / 无末尾换行保持与 EditFault。
//! 不管：锁内事务与多文件原子性（在 `tests/mutations.rs`）；命令参数词法（在产品 `filetools` 单元的统一命令 schema）。
//! 联动：直接调用 `crate::patch`。

use crate::patch::{Block, Edit, EditFault, ParseError, apply_edits, parse};
use std::path::Path;

const H: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn edit(search: &str, replace: &str) -> Edit {
    Edit {
        search: search.to_string(),
        replace: replace.to_string(),
    }
}

#[test]
fn parses_add_update_expect_with_prose_around() {
    let text = format!(
        "我先改两处。\n\n*** Update File: a.md\n*** Expect: {H}\n*** SEARCH\n第一行\n*** REPLACE\n改后的第一行\n*** SEARCH\n旧句\n*** REPLACE\n新句\n*** End File\n中间说一句。\n*** Add File: b.md\n新文件的\n两行内容\n*** End File\n我改完了。\n"
    );
    let got = parse(&text).expect("应能解析");
    assert_eq!(
        got,
        vec![
            Block::Update {
                path: "a.md".to_string(),
                expect: H.to_string(),
                edits: vec![edit("第一行", "改后的第一行"), edit("旧句", "新句"),],
                line: 3,
            },
            Block::Add {
                path: "b.md".to_string(),
                content: "新文件的\n两行内容".to_string(),
                line: 15,
            },
        ],
        "补丁之后的散话不写进文件"
    );
    assert_eq!(got[0].path(), "a.md");
    assert_eq!(got[1].line(), 15);
}

#[test]
fn missing_or_misplaced_expect_is_an_error() {
    // 缺 Expect：在第 1 行报出
    assert_eq!(
        parse("*** Update File: /a\n*** SEARCH\nx\n*** REPLACE\ny\n*** End File\n"),
        Err(ParseError::ExpectMissing { line: 1 })
    );
    // 错位：Expect 写在 SEARCH 之后（没有紧跟 Update File）
    assert_eq!(
        parse(&format!(
            "*** Update File: /a\n*** SEARCH\nx\n*** Expect: {H}\n*** REPLACE\ny\n*** End File\n"
        )),
        Err(ParseError::ExpectMissing { line: 1 })
    );
    // 第二组 Expect 出现在第一组之后：错位
    assert_eq!(
        parse(&format!(
            "*** Update File: /a\n*** Expect: {H}\n*** SEARCH\nx\n*** REPLACE\ny\n*** Expect: {H}\n*** End File\n"
        )),
        Err(ParseError::ExpectMisplaced { line: 7 })
    );
    // Add File 不能带 Expect（紧跟 Add 的 Expect 是错位）
    assert_eq!(
        parse(&format!(
            "*** Add File: /a\n*** Expect: {H}\ncontent\n*** End File\n"
        )),
        Err(ParseError::ExpectMisplaced { line: 2 })
    );
    // 顶层 Expect 是错位
    assert_eq!(
        parse(&format!("*** Expect: {H}\n*** End File\n")),
        Err(ParseError::ExpectMisplaced { line: 1 })
    );
    // 值非法 / 为空
    assert_eq!(
        parse(
            "*** Update File: /a\n*** Expect: nope\n*** SEARCH\nx\n*** REPLACE\ny\n*** End File\n"
        ),
        Err(ParseError::ExpectInvalid {
            line: 2,
            value: "nope".to_string(),
        })
    );
    assert_eq!(
        parse("*** Update File: /a\n*** Expect:\n*** SEARCH\nx\n*** REPLACE\ny\n*** End File\n"),
        Err(ParseError::ExpectInvalid {
            line: 2,
            value: String::new(),
        })
    );
    // Expect 行后面不能跟正文（必须是 SEARCH 或 End File）
    assert_eq!(
        parse(&format!(
            "*** Update File: /a\n*** Expect: {H}\n正文\n*** SEARCH\nx\n*** REPLACE\ny\n*** End File\n"
        )),
        Err(ParseError::ExpectMisplaced { line: 2 })
    );
}

#[test]
fn structural_faults_name_the_line() {
    assert_eq!(parse(""), Err(ParseError::Empty));
    assert_eq!(parse("   \n"), Err(ParseError::Empty));
    assert_eq!(parse("这里没有标记"), Err(ParseError::NoBlocks));
    assert_eq!(
        parse("*** Update File:\n*** SEARCH\nx\n*** REPLACE\ny\n*** End File\n"),
        Err(ParseError::MissingPath {
            line: 1,
            marker: "Update File".to_string(),
        })
    );
    assert_eq!(
        parse("*** Add File: /a\n*** End File\n"),
        Err(ParseError::EmptyAdd { line: 1 })
    );
    assert_eq!(
        parse(&format!(
            "*** Update File: /a\n*** Expect: {H}\n*** End File\n"
        )),
        Err(ParseError::EmptyUpdate { line: 1 })
    );
    assert_eq!(
        parse(&format!(
            "*** Update File: /a\n*** Expect: {H}\n*** SEARCH\n\n*** REPLACE\ny\n*** End File\n"
        )),
        Err(ParseError::EmptySearch { line: 3 })
    );
    assert_eq!(
        parse(&format!(
            "*** Update File: /a\n*** Expect: {H}\n*** SEARCH\nx\n*** End File\n"
        )),
        Err(ParseError::SearchWithoutReplace { line: 3 })
    );
    assert_eq!(
        parse(&format!(
            "*** Update File: /a\n*** Expect: {H}\n*** REPLACE\ny\n*** End File\n"
        )),
        Err(ParseError::ReplaceWithoutSearch { line: 3 })
    );
    assert_eq!(
        parse("*** Add File: /a\n内容\n"),
        Err(ParseError::MissingEnd { line: 1 })
    );
    assert_eq!(
        parse(&format!(
            "*** Update File: /a\n*** Expect: {H}\n*** SEARCH\nx\n*** REPLACE\ny\n"
        )),
        Err(ParseError::MissingEnd { line: 1 })
    );
    assert_eq!(
        parse("*** Add File: /a\n内容\n*** Fix File: /a\n*** End File\n"),
        Err(ParseError::MissingEnd { line: 1 })
    );
    assert_eq!(
        parse("*** Fix File: /a\n*** End File\n"),
        Err(ParseError::UnknownMarker {
            line: 1,
            text: "Fix File".to_string(),
        })
    );
    assert_eq!(
        parse("*** SEARCH\nx\n"),
        Err(ParseError::StraySearch { line: 1 })
    );
    // 没有块时的 End File 是空话：忽略
    let got = parse("*** End File\n*** Add File: /a\n内容\n*** End File\n").expect("应能解析");
    assert_eq!(
        got,
        vec![Block::Add {
            path: "/a".to_string(),
            content: "内容".to_string(),
            line: 2,
        }]
    );
}

#[test]
fn marker_names_ignore_case_and_empty_replace_deletes() {
    let got = parse(&format!(
        "*** update file: /a\n*** expect: {H}\n*** search\nx\n*** replace\ny\n*** end file\n"
    ))
    .expect("大小写不敏感");
    assert_eq!(
        got,
        vec![Block::Update {
            path: "/a".to_string(),
            expect: H.to_string(),
            edits: vec![edit("x", "y")],
            line: 1,
        }]
    );

    let got = parse(&format!(
        "*** Update File: /a\n*** Expect: {H}\n*** SEARCH\n删掉这行\n*** REPLACE\n*** End File\n"
    ))
    .expect("空 REPLACE = 删除");
    match &got[0] {
        Block::Update { edits, .. } => assert_eq!(edits, &vec![edit("删掉这行", "")]),
        other => panic!("应为 Update：{other:?}"),
    }
}

#[test]
fn apply_edits_preserves_line_endings_and_order() {
    let two =
        apply_edits("一\n二\n三\n", &[edit("二", "二改"), edit("三", "三改")]).expect("两处都能改");
    assert_eq!(two.0, "一\n二改\n三改\n");
    assert_eq!(two.1, 2);

    // 按顺序应用：后一处看到前一处的结果
    let chain = apply_edits("a\n", &[edit("a", "b"), edit("b", "c")]).expect("顺序应用");
    assert_eq!(chain.0, "c\n");

    // CRLF 保持
    let crlf = apply_edits("一\r\n二\r\n", &[edit("二", "二改")]).expect("CRLF");
    assert_eq!(crlf.0, "一\r\n二改\r\n");

    // 没有末尾换行也保持没有
    let no_newline = apply_edits("只有一行", &[edit("只有一行", "改了")]).expect("无末尾换行");
    assert_eq!(no_newline.0, "改了");

    // 空替换删除整行，保留其余行与末尾换行
    let deleted = apply_edits("留\n删\n", &[edit("删", "")]).expect("删除");
    assert_eq!(deleted.0, "留\n");

    // 多行 SEARCH 必须连续整行匹配
    let multi = apply_edits("一\n二\n三\n", &[edit("一\n二", "合并")]).expect("多行 SEARCH");
    assert_eq!(multi.0, "合并\n三\n");
    assert!(apply_edits("一\n二\n三\n", &[edit("二\n一", "x")]).is_err());

    // 缩进逐字符相等：差空白不算命中
    assert!(apply_edits("    缩进过的句子\n", &[edit("缩进过的句子", "x")]).is_err());
}

#[test]
fn apply_edits_reports_which_edit_failed_and_maps_to_stable_codes() {
    assert_eq!(
        apply_edits("一\n二\n", &[edit("没有这行", "x")]),
        Err(EditFault::NotFound {
            edit: 1,
            total: 2,
            search: "没有这行".to_string(),
        })
    );
    assert_eq!(
        apply_edits("dup\n中\ndup\n", &[edit("dup", "x")]),
        Err(EditFault::Ambiguous {
            edit: 1,
            lines: vec![1, 3],
        })
    );
    assert_eq!(
        apply_edits("a\n", &[edit("a", "b"), edit("nope", "x")]),
        Err(EditFault::NotFound {
            edit: 2,
            total: 1,
            search: "nope".to_string(),
        })
    );
    let not_found = apply_edits("a\n", &[edit("nope", "x")])
        .expect_err("应失败")
        .into_fault(2, Path::new("a.txt"));
    assert_eq!(not_found.code, crate::error::FS_ANCHOR_NOT_FOUND);
    assert!(not_found.message.contains("第 2 块"));
    let ambiguous = apply_edits("d\nd\n", &[edit("d", "x")])
        .expect_err("应失败")
        .into_fault(1, Path::new("a.txt"));
    assert_eq!(ambiguous.code, crate::error::FS_ANCHOR_AMBIGUOUS);
    assert!(ambiguous.message.contains("第 1、2 行"));
}

#[test]
fn optional_patch_wrapper_and_hunk_separators_are_accepted() {
    let text = format!(
        "*** Begin Patch\n*** Update File: a.md\n*** Expect: {H}\n@@\n*** SEARCH\nold\n*** REPLACE\nnew\n@@ two\n*** SEARCH\nold2\n*** REPLACE\nnew2\n@@ -1,2 +1,2 @@\n*** SEARCH\nold3\n*** REPLACE\nnew3\n*** End File\n*** End Patch\n"
    );
    let got = parse(&text).expect("外壳与 @@ 都应接受");
    assert_eq!(
        got,
        vec![Block::Update {
            path: "a.md".to_string(),
            expect: H.to_string(),
            edits: vec![
                edit("old", "new"),
                edit("old2", "new2"),
                edit("old3", "new3"),
            ],
            line: 2,
        }]
    );
}

#[test]
fn at_at_inside_search_body_is_still_content() {
    let text = format!(
        "*** Update File: /a\n*** Expect: {H}\n*** SEARCH\nbefore\n@@ literal\nafter\n*** REPLACE\nnew\n*** End File\n"
    );
    let got = parse(&text).expect("正文里的 @@ 不能被吞");
    assert_eq!(
        got,
        vec![Block::Update {
            path: "/a".to_string(),
            expect: H.to_string(),
            edits: vec![edit("before\n@@ literal\nafter", "new")],
            line: 1,
        }]
    );
}

#[test]
fn patch_wrappers_must_be_balanced_and_at_the_edges() {
    let body = format!(
        "*** Update File: /a\n*** Expect: {H}\n*** SEARCH\nx\n*** REPLACE\ny\n*** End File\n"
    );
    assert_eq!(
        parse(&format!("*** Begin Patch\n{body}")),
        Err(ParseError::MissingEndPatch { line: 1 })
    );
    assert_eq!(
        parse(&format!("{body}*** End Patch\n")),
        Err(ParseError::EndPatchMisplaced { line: 8 })
    );
    assert_eq!(
        parse(&format!("{body}*** Begin Patch\n{body}*** End Patch\n")),
        Err(ParseError::BeginPatchMisplaced { line: 8 })
    );
    assert_eq!(
        parse(&format!("*** Begin Patch\n{body}*** End Patch\n{body}")),
        Err(ParseError::AfterEndPatch { line: 10 })
    );
}
