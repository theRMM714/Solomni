//! 目的：工作台契约单元的入站面——其它单元与呈现层只准用这里。
//! 管：一席工作面的形状与寻址语义（`Area` / `Bench` / `Benches`）、寻址根与用量（`WorkRoots` / `WorkFiles` /
//!   `AreaUsage` / `WorkUsage` / `safe_file_name`）、过滤名单（`filter`）、行级差异（`line_diff`）与工作台策略契约（`policy`）。
//! 不管：实现（`workspace` 的布局、`versions` 的版本库）；装配（组合根）。
//! 联动：`tools` 按 `Bench` 定位读写；`agentloop` 持 `Bench` 并按策略装配。

#[allow(unused_imports)]
pub use crate::units::business::workbench::domain::area::Area;
#[allow(unused_imports)]
pub use crate::units::business::workbench::domain::bench::{Bench, ModuleAccess};
#[allow(unused_imports)]
pub use crate::units::business::workbench::domain::benches::Benches;

/// 目的：工作区过滤的唯一名单与匹配规则——内容面的导入 / 清单与工作区规则都只从这里取。
#[allow(unused_imports)] // 入站面：规则类型给调用方与测试取用
pub use crate::units::business::workbench::domain::filter;
#[allow(unused_imports)] // 入站面：规则类型给调用方与测试取用
pub use crate::units::business::workbench::domain::filter::{
    MAX_RULE_BYTES, MAX_RULE_CHARS, MAX_RULE_LINES, Rules, WORKIGNORE, WORKIGNORE_SEED, check_rule,
};

/// 目的：文件行级差异的共享算法与形状——版本差异与约定文档摘要共用这一份。
#[allow(unused_imports)]
pub use crate::units::business::workbench::domain::line_diff::{
    DiffLine, DiffSign, Hunk, diff_text, render_hunks,
};

#[allow(unused_imports)]
// 入站面：策略表与回合钩子（组合根注册、会话装配、引擎执行）
pub use crate::units::business::workbench::domain::policy::{
    BatchDone, BenchDriver, BenchPlan, BenchPolicies, BenchPolicy, FenceRequirement, PLAIN_POLICY,
    PlanRequest, Policies, SHARED_TOOLS, SharedAccess, VERSION_READ_TOOLS, VERSIONED_POLICY,
    VERSIONS_CAP, policy_for_worktree, supports_versions,
};

#[allow(unused_imports)]
pub use crate::units::business::workbench::domain::roots::{
    AreaUsage, WorkFiles, WorkRoots, WorkUsage, safe_file_name,
};
