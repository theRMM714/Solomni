//! 目的：工作区过滤规则（`.workignore`）的语义——内容面与检索面共用的唯一名单。
//! 管：目录名命中整棵子树、取反、目录专属、锚定、空规则与非法行。
//! 不管：目录遍历与剪枝（见 `tests::detail::fs` 的 `list_visible` 用例）；`.gitignore`（只在 grep 的检索面生效）。
//! 联动：`src/units/business/workbench/domain/filter.rs`；工具面由 `work_ignore` 维护同一份文件。

use crate::units::business::workbench::api::Rules;
use std::path::Path;

fn rules(text: &str) -> Rules {
    Rules::compile(Path::new("."), text).expect("编译规则")
}

/// 目的：命中的目录名剪掉整棵子树（含任意层级的同名目录）。
#[test]
fn rules_ignore_a_whole_named_dir_at_any_depth() {
    let r = rules("node_modules\n");
    assert!(r.is_ignored("node_modules", true), "目录本身命中");
    assert!(
        r.is_ignored("node_modules/pkg/index.js", false),
        "目录下的文件随祖先后命中"
    );
    assert!(
        r.is_ignored("src/node_modules/x.js", false),
        "任意层级的同名目录同样命中"
    );
    assert!(!r.is_ignored("src/main.rs", false), "无关路径不命中");
}

/// 目的：取反、目录专属与锚定按 git 语义解释——不自创规则。
#[test]
fn rules_follow_gitignore_negation_dir_only_and_anchor() {
    let r = rules("*.log\n!keep.log\n");
    assert!(r.is_ignored("a.log", false), "通配命中");
    assert!(!r.is_ignored("keep.log", false), "取反放行");

    let r = rules("build/\n");
    assert!(r.is_ignored("build", true), "带 / 的规则匹配目录");
    assert!(!r.is_ignored("build", false), "同名文件不是目录，不命中");
    assert!(
        r.is_ignored("build/out.o", false),
        "目录下的文件随祖先后命中"
    );

    let r = rules("/top.txt\n");
    assert!(r.is_ignored("top.txt", false), "锚定到根");
    assert!(!r.is_ignored("sub/top.txt", false), "锚定后不匹配子目录");

    let r = rules("top.txt\n");
    assert!(r.is_ignored("sub/top.txt", false), "无锚定匹配任意层级");
}

/// 目的：空规则不过滤任何路径；非法行如实报错并点出行号与内容，不静默跳过。
#[test]
fn rules_treat_empty_text_as_no_filter_and_report_bad_lines() {
    assert!(!rules("").is_ignored("anything", false));
    assert!(!rules("# 只有注释\n\n").is_ignored("anything", false));

    let err = match Rules::compile(Path::new("."), "ok.txt\n[z-a]\n") {
        Ok(_) => panic!("非法字符类必须报错，不能静默跳过"),
        Err(e) => e,
    };
    assert!(
        err.contains("第 2 行") && err.contains("[z-a]"),
        "错误要点名行号与行内容：{err}"
    );
}
