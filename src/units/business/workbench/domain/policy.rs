//! 目的：工作台策略的契约——一席的工具、执行者、写入门禁与回合钩子由策略给出，会话只持策略引用。
//! 管：`BenchPolicy`（一个策略怎么开一席）、`BenchPolicies`（按 id 取策略）、
//!   `BenchPlan`（开出来的东西）、`BenchDriver`（版本化那类策略在回合边界要做的两件事）。
//! 不管：实现（`workspace` 的 versioned 与 plain）；组合根接哪几个；布局怎么落盘。
//! 联动：`agentloop` 装配期调 `plan`、执行期调驱动；`turn` 注入策略表；视图按 `capabilities` 渲染。

use std::path::PathBuf;
use std::sync::Arc;

use crate::units::pure::exec_model::api::ToolHandler;

use crate::units::business::workbench::domain::bench::Bench;
use crate::units::business::workbench::domain::observed::ObservationFact;

/// 目的：两个内置策略的 id（会话声明里存的就是它们）。
pub const VERSIONED_POLICY: &str = "versioned";
/// 目的：不版本化的策略 id。
pub const PLAIN_POLICY: &str = "plain";

/// 目的：会话工作树开关临时映射到现有工具面策略（阶段 2b 移除策略后删掉）。
pub fn policy_for_worktree(worktree: bool) -> &'static str {
    if worktree {
        VERSIONED_POLICY
    } else {
        PLAIN_POLICY
    }
}

/// 目的：版本化能力的名字——视图按它决定要不要渲染回档 / 留档类按键。
pub const VERSIONS_CAP: &str = "versions";

/// 目的：共享区（主副本）那一组动作的 id——版本化策略按它整组发放，被抑制时按它整组拦。
/// 约束：需要版本库才成立的动作，因此形状与拦截口径都留在契约单元，`versions` 只重导出。
pub const SHARED_TOOLS: &[&str] = &[
    "work_add",
    "work_commit",
    "work_push",
    "work_ignore",
    "work_pull",
    "work_sync",
    "work_restore",
];

/// 目的：只读版本工具组——任何版本化席都发（含无 shared-write 的代理席），看状态 / 历史 / 详情 / 差异。
pub const VERSION_READ_TOOLS: &[&str] = &["work_status", "work_log", "work_show", "work_diff"];

/// 目的：开一席工作面要的事实：这一席的工作面、它的能力组与策略参数。
pub struct PlanRequest<'a> {
    /// 目的：这一席的工作面（寻址与权限面已落值）。
    /// 约束：None = 只要名单（工具面诊断用）：策略交工具 id，不造执行者与回合钩子。
    pub bench: Option<&'a Bench>,
    /// 目的：这个 agent 的能力组（策略按它决定发不发某类工具）。
    pub abilities: &'a [String],
    /// 目的：策略参数（会话声明里那一段不透明 JSON；策略自己解释）。
    /// 约束：端口契约的字段，今天的 versioned / plain 都不读它——留给要旋钮的策略。
    #[allow(dead_code)]
    pub params: &'a serde_json::Value,
}

/// 目的：一个策略为一席开出来的东西：工具 id、它们的执行者、回合钩子。
#[derive(Default)]
pub struct BenchPlan {
    /// 目的：这一席由策略发放的工具 id（独立工作树的 4 个 `work_*`；共享工作树为空）。
    pub tools: Vec<String>,
    /// 目的：这些 id 的执行者（`kernel::ports::ToolHandler`）。
    pub handlers: Vec<Arc<dyn ToolHandler>>,
    /// 目的：回合边界要做的版本动作（共享工作树自动提交）；没有驱动 = None（引擎不认识版本库）。
    pub driver: Option<Arc<dyn BenchDriver>>,
}

/// 目的：一次写工具落地之后的事实（共享工作树驱动据此自动提交 main）。
pub struct WriteDone<'a> {
    /// 目的：这一席的工作面。
    pub bench: &'a Bench,
    /// 目的：这次调用真正写过的绝对路径。
    pub written: &'a [PathBuf],
    /// 目的：这次调用删掉的绝对路径。
    pub removed: &'a [PathBuf],
    /// 目的：这次调用所属的转录行锚。
    pub line: u64,
}

/// 目的：一批调用结束时的现场（共享工作树驱动据此采纳 shell / 模块工具的改动）。
pub struct BatchDone<'a> {
    /// 目的：这一席的工作面。
    pub bench: &'a Bench,
    /// 目的：这一批结束时的观察快照。
    #[allow(dead_code)]
    pub facts: &'a [ObservationFact],
    /// 目的：这一批最后一个工具调用所属的转录行锚。
    pub line: u64,
}

/// 目的：工作台驱动在回合边界要做的事——引擎只按这个契约调，不认识版本库。
/// 约束：默认全部不做（没有驱动的席不实现任何一条）；实现方不得改观察账本。
pub trait BenchDriver: Send + Sync {
    /// 目的：写工具落地后自动提交 main；Some = 挂到回执后的说明。
    fn after_write(&self, _req: &WriteDone<'_>) -> Option<String> {
        None
    }
    /// 目的：一批结束后的采纳（shell / 模块工具改的东西）；Some = 挂到最后一个不透明工具回执后的说明。
    fn after_batch(&self, _req: &BatchDone<'_>) -> Option<String> {
        None
    }
}

/// 目的：围栏之下共享主副本的访问面——独立工作树只读（改动经 `work_push` 发布进主副本），共享工作树直写时共享树本身就是可写工作树。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharedAccess {
    /// 目的：共享主副本只读：进程只写自己的私有工作副本，改动经提交进主副本。
    ReadOnly,
    /// 目的：共享树就是可写工作树（共享工作树会话）：围栏把它当可写 home 整棵授。
    Writable,
}

/// 目的：一个工作台对执行环境围栏的结构化需求——匹配按它逐条判，不再拿一个 bool 与档位的围栏位做相等比较。
/// 约束：两轴独立（要不要围栏 / 围栏下共享区什么访问面），默认由 `shared_writable` 派生，保证两个内置策略不自说自话；
///   实现可覆盖 `fence_requirement` 表达别的组合（如不强制围栏但共享只读）。能不能授到具体目录另由落点的能力检查判
///   （`fences_owned_targets` 等），不在需求里编第二套。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FenceRequirement {
    /// 目的：是不是必须有文件围栏（独立工作树要：无围栏进程能直写主副本，提交 / 推送语义会被绕过）。
    pub required: bool,
    /// 目的：围栏之下共享主副本的访问面（投影与文档按它陈述信任级）。
    pub shared: SharedAccess,
}

impl FenceRequirement {
    /// 目的：本侧有没有围栏时这个需求成不成立——强制要围栏而本侧没有 = 不成立；其余成立。
    /// 约束：不强制围栏的工作台（共享树当可写工作树）带围栏与无沙箱两侧都成立；带围栏时共享树按可写 home 授，
    ///   信任级（只靠围栏约束进程、没有逐路径写归属与提交纪律）由呈现与文档按组合陈述。
    pub fn satisfied_by(&self, fenced: bool) -> bool {
        !self.required || fenced
    }
}

/// 目的：一个工作台策略：id、它在界面上怎么自称、它声明的能力位、以及怎么开一席。
pub trait BenchPolicy: Send + Sync {
    /// 目的：策略 id（会话声明里存的就是它）。
    fn id(&self) -> &'static str;
    /// 目的：这个工作台对执行环境围栏的结构化需求（要不要围栏 + 围栏下共享区访问面）。
    /// 约束：默认由 `shared_writable` 派生——共享区可写 ⇒ 不强制围栏、围栏下共享树当可写 home；
    ///   共享区只读 ⇒ 强制围栏、围栏下共享主副本只读。实现可覆盖以表达别的组合，两个内置策略用派生默认。
    fn fence_requirement(&self) -> FenceRequirement {
        if self.shared_writable() {
            FenceRequirement {
                required: false,
                shared: SharedAccess::Writable,
            }
        } else {
            FenceRequirement {
                required: true,
                shared: SharedAccess::ReadOnly,
            }
        }
    }
    /// 目的：这个策略提供的能力位（视图据此渲染回档 / 留档类按键）。
    fn capabilities(&self) -> &'static [&'static str];
    /// 目的：这个策略是不是把共享区当可写工作树（不版本化时是单树直写）。
    fn shared_writable(&self) -> bool;
    /// 目的：外部工作区首次启用时的初始导入（只有版本化策略有这一步；不版本化是空操作）。
    /// 错误：导入失败如实报给调用方（重建据此记一条告警，不拦会话）。
    fn import_root(&self, _work: &str, _at: i64) -> Result<(), String> {
        Ok(())
    }
    /// 目的：按这一席的事实开出工具、执行者与回合钩子。
    /// 错误：参数不合法或工作面缺事实时逐字报给调用方（装配期失败即这一席没有工具）。
    fn plan(&self, req: &PlanRequest<'_>) -> Result<BenchPlan, String>;
}

/// 目的：工作台策略表——组合根接哪几个由它决定；会话只按 id 取。
pub trait BenchPolicies: Send + Sync {
    /// 目的：按 id 取策略；没有 = None（调用方如实报「没有这个工作区策略」）。
    fn get(&self, id: &str) -> Option<Arc<dyn BenchPolicy>>;
}

/// 目的：一张按 id 取的策略表——组合根把哪几个策略接进来由它决定，会话只按 id 取。
/// 约束：登记顺序只决定界面顺序；id 重复时先来的生效（装配期问题由调用方在 `main` 报）。
pub struct Policies {
    list: Vec<Arc<dyn BenchPolicy>>,
}

impl Policies {
    /// 目的：按顺序接一组策略（顺序只影响界面呈现）。
    pub fn new(list: Vec<Arc<dyn BenchPolicy>>) -> Self {
        Self { list }
    }
}

impl BenchPolicies for Policies {
    fn get(&self, id: &str) -> Option<Arc<dyn BenchPolicy>> {
        self.list.iter().find(|p| p.id() == id).cloned()
    }
}

/// 目的：这条工作台策略有没有版本库（versions 能力位）——work 系列、回档与工作区回收共用这一处判据。
/// 约束：策略没登记时按没有版本库拒绝（不猜一个默认）；判据是能力位，不按策略 id 字符串比。
pub fn supports_versions(bench: &dyn BenchPolicies, policy_id: &str) -> bool {
    bench
        .get(policy_id)
        .is_some_and(|p| p.capabilities().contains(&VERSIONS_CAP))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 目的：一个只实现端口的新策略（交一个工具）：注册表按 id 取到它，装配期就能把工具放进面。
    struct OneTool;

    impl BenchPolicy for OneTool {
        fn id(&self) -> &'static str {
            "one"
        }

        fn capabilities(&self) -> &'static [&'static str] {
            &[]
        }

        /// 目的：交一个**强制围栏**的策略（共享区只读）：需求由 `shared_writable` 派生。
        fn shared_writable(&self) -> bool {
            false
        }

        fn plan(&self, _req: &PlanRequest<'_>) -> Result<BenchPlan, String> {
            Ok(BenchPlan {
                tools: vec!["one.ping".to_string()],
                ..BenchPlan::default()
            })
        }
    }

    /// 目的：策略表按 id 取到策略，未登记的 id 如实没有；共享区可写性派生围栏需求。
    #[test]
    fn any_policy_that_implements_the_port_is_visible_by_its_id() {
        let table: std::sync::Arc<dyn BenchPolicies> =
            std::sync::Arc::new(Policies::new(vec![std::sync::Arc::new(OneTool)]));
        let policy = table.get("one").expect("按 id 取到");
        assert_eq!(policy.id(), "one");
        assert!(!policy.shared_writable(), "共享区只读：这是强制围栏那一档");
        assert!(
            policy.fence_requirement().required,
            "需求由共享区可写性派生"
        );
        assert!(table.get("nope").is_none());
    }
}
