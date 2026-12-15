//! 目的：上下文写入门禁的批量与拒绝形状。
//! 管：新文件放行、已存在文件未读被拒、批量返回首个失败项、拒绝带稳定码。
//! 不管：工作区快照、版本语义或过期判定（分别在 `work.rs` 与 `context` 域）。
//! 联动：`docs/session/session-model.md`。

use crate::tests::prelude::*;

/// 目的：已存在的文件未观察被拒；拒绝信息带稳定码与路径。
#[test]
pub(crate) fn gate_refusal_is_explained_without_file_content() {
    use crate::units::business::workbench::api::{GateFault, Need, VersionRef};

    let gate = test_gate(&[]);
    let current = VersionRef {
        hash: "abc".to_string(),
        size: None,
    };
    let fault = gate
        .check("base.md", "a", Need::Observed, Some(&current))
        .unwrap_err();
    assert_eq!(fault, GateFault::NotObserved);
    assert_eq!(fault.code(), "FS_NOT_OBSERVED");
    let message = fault.message("base.md");
    assert!(message.contains("FS_NOT_OBSERVED") && message.contains("base.md"));
    assert!(!message.contains("abc"), "拒绝信息不记文件正文");
    assert_eq!(
        gate.check("new.md", "a", Need::Full, None),
        Ok(()),
        "新建文件不受门禁限制"
    );
}

/// 目的：一批写入逐条按同一语义判定；返回第一条失败的序号。
#[test]
pub(crate) fn batch_gate_returns_the_first_failed_item() {
    use crate::units::business::workbench::api::{GateFault, GateItem, Need, VersionRef};

    let gate = test_gate(&[]);
    let current = VersionRef {
        hash: "abc".to_string(),
        size: None,
    };
    let items = [
        GateItem {
            path: "new.md",
            tree: "a",
            need: Need::Full,
            current: None,
        },
        GateItem {
            path: "base.md",
            tree: "a",
            need: Need::Observed,
            current: Some(&current),
        },
    ];
    assert_eq!(
        gate.check_many(&items),
        Err((1, GateFault::NotObserved)),
        "新文件放行，已存在未读路径拒"
    );
    assert_eq!(gate.check_many(&items[..1]), Ok(()));
}
