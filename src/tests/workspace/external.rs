//! 目的：外部工作区落点与沙箱身份的取用。
//! 管：沙箱按 agent 实例名取（不按模块 id 反查）。
//! 不管：共享区提交算法（`work.rs`）；外部根的绑定与导入等真机行为——那些走 e2e 的 `vm` 旅程段
//!   （`tests/cross-platform/e2e/driver.js`，含 `SOLOMNI_UNC_ROOT` 的 UNC 外部根一趟）。
//! 联动：`docs/storage/README.md`。

use super::super::prelude::*;

/// 目的：工作区的沙箱集合按 **agent 实例名**取，不再拿模块 id 反查。
/// 约束：模块 id 与 agent 名可以同名不同物，按 id 反查会把别人的私沙递给这个 agent。
#[test]
pub(crate) fn sandboxes_lookup_is_by_agent() {
    let boxes = crate::units::business::workbench::api::Benches {
        shared: abs(&["w", "work"]),
        workspace_root: abs(&["w"]),
        tree_root: abs(&["w"]),
        list: vec![test_sandbox("甲", &["a"])],
        codec: None,
    };
    assert!(boxes.for_agent("甲").is_some(), "按 agent 实例名取沙箱");
    assert!(boxes.for_agent("a").is_none(), "沙箱不再按模块 id 反查");
}
