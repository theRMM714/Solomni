//! 目的：工作台策略的契约——一席的工具、执行者、写入门禁与回合钩子由策略给出，会话只持策略引用。
//! 管：`BenchPolicy`（一个策略怎么开一席、在界面上怎么自称）、`BenchPolicies`（有哪些策略）、
//!   `BenchLayout`（这一局铺不铺版本库目录）、`BenchPlan`（开出来的东西）、`BenchDriver`（版本化那类策略在回合边界要做的四件事）。
//! 不管：实现（`workspace` 的 versioned 与 plain）；组合根接哪几个；布局怎么落盘。
//! 联动：`agentloop` 装配期调 `plan`、执行期调驱动；`turn` 注入策略表；视图按 `capabilities` 渲染。

use std::path::PathBuf;
use std::sync::Arc;

use serde::Serialize;

use crate::kernel::api::types::ToolOutcome;
use crate::kernel::ports::Log;
use crate::units::pure::exec_model::api::ToolHandler;

use crate::units::business::workbench::domain::bench::Bench;
use crate::units::business::workbench::domain::gate::WriteGate;
use crate::units::business::workbench::domain::observed::ObservationFact;
use crate::units::business::workbench::domain::readfact::ReadQuery;

/// 目的：两个内置策略的 id（会话声明里存的就是它们）。
pub const VERSIONED_POLICY: &str = "versioned";
/// 目的：不版本化的策略 id。
pub const PLAIN_POLICY: &str = "plain";

/// 目的：版本化能力的名字——视图按它决定要不要渲染回档 / 留档类按键。
pub const VERSIONS_CAP: &str = "versions";

/// 目的：共享区（主副本）那一组动作的 id——版本化策略按它整组发放，被抑制时按它整组拦。
/// 约束：需要版本库才成立的动作，因此形状与拦截口径都留在契约单元，`versions` 只重导出。
pub const SHARED_TOOLS: &[&str] = &[
    "work_pull",
    "work_commit",
    "work_push",
    "work_status",
    "work_versions",
    "work_diff",
    "work_reset",
    "work_resolve",
    "work_lost",
    "work_sync",
    "work_ignore",
];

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
    /// 目的：这一席由策略发放的工具 id（版本化策略的 11 个 `work_*`；不版本化时为空）。
    pub tools: Vec<String>,
    /// 目的：这些 id 的执行者（`kernel::ports::ToolHandler`）。
    pub handlers: Vec<Arc<dyn ToolHandler>>,
    /// 目的：回合边界要做的版本化动作；不版本化 = None（引擎不认识版本库）。
    pub driver: Option<Arc<dyn BenchDriver>>,
}

/// 目的：造门禁要的现场：哪条工作线、哪棵树、当时的观察事实、拒绝时往哪记审计。
pub struct GateRequest<'a> {
    /// 目的：工作名（定位工作线）。
    pub work: &'a str,
    /// 目的：agent 名（定位它的工作线）。
    pub agent: &'a str,
    /// 目的：这些事实属于哪棵工作树（空 = 主副本）。
    pub worktree: &'a str,
    /// 目的：批前的观察快照。
    pub facts: &'a [ObservationFact],
    /// 目的：拒绝时记审计日志（只记路径与版本，不记内容）。
    pub log: Option<Arc<dyn Log>>,
}

/// 目的：一次工具调用之前的现场（版本化策略据此拦未读的已追踪路径）。
pub struct CallRequest<'a> {
    /// 目的：这一席的工作面。
    pub bench: &'a Bench,
    /// 目的：工具名。
    pub name: &'a str,
    /// 目的：调用参数原文。
    pub args_json: &'a str,
    /// 目的：批前的观察快照。
    pub facts: &'a [ObservationFact],
}

/// 目的：一次写工具落地之后的事实（版本化策略据此把改动记进存档线）。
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

/// 目的：一批调用结束时的现场（版本化策略据此采纳 shell / 模块工具的改动）。
pub struct BatchDone<'a> {
    /// 目的：这一席的工作面。
    pub bench: &'a Bench,
    /// 目的：这一批结束时的观察快照。
    pub facts: &'a [ObservationFact],
    /// 目的：这一批最后一个工具调用所属的转录行锚。
    pub line: u64,
}

/// 目的：版本化工作台在回合边界要做的事——引擎只按这个契约调，不认识版本库。
/// 约束：默认全部不做（不版本化的策略不实现任何一条）；实现方不得改观察账本。
pub trait BenchDriver: Send + Sync {
    /// 目的：造这一次调用用的写入门禁；None = 这一席不拦写。
    fn gate(&self, _req: &GateRequest<'_>) -> Option<Arc<dyn WriteGate>> {
        None
    }
    /// 目的：调用之前的准入（`work_commit` 不能提交未读的已追踪路径）；Some = 拒绝回执。
    fn before(&self, _req: &CallRequest<'_>) -> Option<ToolOutcome> {
        None
    }
    /// 目的：写工具落地后记进存档线；Some = 挂到回执后的说明。
    fn after_write(&self, _req: &WriteDone<'_>) -> Option<String> {
        None
    }
    /// 目的：一批结束后的采纳（shell / 模块工具改的东西）；Some = 挂到最后一个不透明工具回执后的说明。
    fn after_batch(&self, _req: &BatchDone<'_>) -> Option<String> {
        None
    }
    /// 目的：判定一组读取是否已过期（上下文保真用）；None = 这一席不做过期判定。
    fn stale_reads(&self, _work: &str, _agent: &str, _queries: &[ReadQuery]) -> Option<Vec<bool>> {
        None
    }
    /// 目的：判一份**约定文档**（共享区主副本）相对上次记录变没变：没记录过（`known` 传空串）时它就是
    ///   「取当前内容好注入」，记录过就是「变了没、变了给摘要」。回合边界只问这一处，首次注入与补注入共用。
    /// 参数：`rel` 是主副本下的斜杠相对路径；`known` 是上次注入 / 回执记录的整份指纹（没注入过传空串）；
    ///   `old` 是上次注入的正文（被截断过就传 `None`——两份长度不齐的 diff 会骗人）；`cap` 是单份上限。
    /// 约束：默认 `None` = 这一席没有可对照的盘（与 `stale_reads` 同一退路，宁可不知道也不瞎报）。
    fn doc_state(
        &self,
        _work: &str,
        _rel: &str,
        _known: &str,
        _old: Option<&str>,
        _cap: u64,
    ) -> Option<DocState> {
        None
    }
}

/// 目的：一次约定文档判定的结论（端口载荷；判据与 diff 渲染在实现方，形状在这里）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DocState {
    /// 目的：整份指纹与记录的一致——什么都没变。
    Same,
    /// 目的：与上次记录不同（含"从没记录过"）：给出当前整份指纹与大小、可进上下文的正文与改动摘要。
    /// 参数：`text` 是上限内读到的正文——`complete` 为真时就是整份，为假时只是开头
    ///   （解不出 UTF-8 = `None`，此时既不能注入也不能做 diff）；`complete` 说明 `text` 是不是整份；
    ///   `diff` 是能直接进上下文的改动摘要（超上限、改动太大、上次被截断或这次读不出正文时不给，
    ///   回执退回"只报路径"）。
    Changed {
        sha256: String,
        size: u64,
        text: Option<String>,
        complete: bool,
        diff: Option<String>,
    },
    /// 目的：盘上已经没有了（被删或移走）。
    Gone,
}

/// 目的：铺局的形状——由策略给出，工作区只管照做（布局不自己猜这一局要不要版本库）。
/// 约束：会话创建时按**本会话策略**传一次；子会话沿父会话继承同一形状，整棵树只有一个版本库目录。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BenchLayout {
    /// 目的：要不要版本库目录（`.work` 与其过滤种子）——只有版本化策略要。
    /// 约束：false 时工作区不建这个目录，检索面读不到过滤规则即退回种子名单。
    pub store: bool,
}

impl BenchLayout {
    /// 目的：版本化那种铺法：带上版本库目录与过滤种子。
    pub const fn store() -> Self {
        Self { store: true }
    }
    /// 目的：不版本化那种铺法：只有会话目录、work/ 与各 agent 沙箱。
    pub const fn plain() -> Self {
        Self { store: false }
    }
}

/// 目的：围栏之下共享主副本的访问面——版本化只读（写经 `work_commit` 进主副本），单树直写时共享树本身就是可写工作树。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SharedAccess {
    /// 目的：共享主副本只读：进程只写自己的私有工作副本，改动经提交进主副本。
    ReadOnly,
    /// 目的：共享树就是可写工作树（不版本化）：围栏把它当可写 home 整棵授。
    Writable,
}

/// 目的：一个工作台对执行环境围栏的结构化需求——匹配按它逐条判，不再拿一个 bool 与档位的围栏位做相等比较。
/// 约束：两轴独立（要不要围栏 / 围栏下共享区什么访问面），默认由 `shared_writable` 派生，保证两个内置策略不自说自话；
///   实现可覆盖 `fence_requirement` 表达别的组合（如不强制围栏但共享只读）。能不能授到具体目录另由落点的能力检查判
///   （`fences_owned_targets` 等），不在需求里编第二套。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FenceRequirement {
    /// 目的：是不是必须有文件围栏（版本化要：无围栏进程能直写主副本，提交 / 回档语义会被绕过）。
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

/// 目的：创建界面上的一个工作台选项（名字与说明由策略自述，前端照抄，不另抄一份）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BenchChoice {
    /// 目的：策略 id（提交创建时原样带回）。
    pub id: String,
    /// 目的：界面显示名。
    pub name: String,
    /// 目的：一句说明：给什么、代价是什么。
    pub hint: String,
    /// 目的：这个工作台是不是**强制**要文件围栏（值由策略的 `fence_requirement().required` 派生）。
    /// 约束：不强制（plain）时带围栏与无沙箱都可用；可用性由后端按需求×能力判（`bench_fence_refusal`），
    ///   前端只用这个字段选提示文案，不再拿它过滤选项。
    pub needs_fence: bool,
}

/// 目的：创建界面要的工作台清单：缺省 id + 全部选项（登记顺序＝界面顺序）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BenchChoices {
    /// 目的：创建界面预选哪一个（登记表里第一个需求被带围栏侧满足的策略）。
    /// 约束：预选与创建链路同取 `default_for`；真正落盘的缺省由创建链路解析。
    pub default: String,
    /// 目的：可选项。
    pub policies: Vec<BenchChoice>,
}
/// 目的：一个工作台策略：id、它在界面上怎么自称、它声明的能力位、以及怎么开一席。
pub trait BenchPolicy: Send + Sync {
    /// 目的：策略 id（会话声明里存的就是它）。
    fn id(&self) -> &'static str;
    /// 目的：界面上的显示名（创建向导与配置页照抄，免得前端再抄一份策略名）。
    fn name(&self) -> &'static str;
    /// 目的：一句说明：这个工作台给什么、代价是什么（同样由界面照抄）。
    fn hint(&self) -> &'static str;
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
    /// 目的：铺局形状——创建会话时交给工作区（要不要版本库目录）。
    fn layout(&self) -> BenchLayout;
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
    /// 目的：登记表本身（登记顺序＝界面顺序）。
    /// 约束：创建界面照着它渲染选项，可选值只在这里有权威。
    fn list(&self) -> Vec<Arc<dyn BenchPolicy>>;
    /// 目的：没自选工作台时的缺省——登记表里第一个**需求被本侧满足**的策略。
    /// 约束：创建链路与界面预选共用这一条；没有什么合适项时返回 `None`（由调用方如实报错或留空）。
    fn default_for(&self, fenced: bool) -> Option<Arc<dyn BenchPolicy>> {
        self.list()
            .into_iter()
            .find(|p| p.fence_requirement().satisfied_by(fenced))
    }
    /// 目的：按 id 取这一局的铺法（铺局只问策略，不在调用点猜）。
    /// 约束：id 没登记时按版本化铺——既有会话的版本库目录不该因为一次登记缺失被抹掉。
    fn layout(&self, id: &str) -> BenchLayout {
        self.get(id)
            .map(|p| p.layout())
            .unwrap_or_else(BenchLayout::store)
    }
    /// 目的：创建界面要的清单：预选 id（带围栏会话的缺省）+ 全部选项。
    /// 约束：预选与创建链路同取 `default_for`；没有什么合适项时留空，界面取第一个选项。
    fn choices(&self) -> BenchChoices {
        let list = self.list();
        BenchChoices {
            default: self
                .default_for(true)
                .map(|p| p.id().to_string())
                .unwrap_or_default(),
            policies: list
                .iter()
                .map(|p| BenchChoice {
                    id: p.id().to_string(),
                    name: p.name().to_string(),
                    hint: p.hint().to_string(),
                    needs_fence: p.fence_requirement().required,
                })
                .collect(),
        }
    }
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

    fn list(&self) -> Vec<Arc<dyn BenchPolicy>> {
        self.list.clone()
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

        fn name(&self) -> &'static str {
            "一个"
        }

        fn hint(&self) -> &'static str {
            "测试用"
        }

        fn capabilities(&self) -> &'static [&'static str] {
            &[]
        }

        fn layout(&self) -> BenchLayout {
            BenchLayout::store()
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

    /// 目的：共享区可写的策略不强制围栏：带围栏与无沙箱两侧都能取它做缺省（plain×fence 合法）。
    #[test]
    fn a_shared_writable_policy_does_not_require_a_fence() {
        struct SingleTree;
        impl BenchPolicy for SingleTree {
            fn id(&self) -> &'static str {
                "single-tree"
            }
            fn name(&self) -> &'static str {
                "单树"
            }
            fn hint(&self) -> &'static str {
                "测试用"
            }
            fn capabilities(&self) -> &'static [&'static str] {
                &[]
            }
            fn layout(&self) -> BenchLayout {
                BenchLayout::plain()
            }
            fn shared_writable(&self) -> bool {
                true
            }
            fn plan(&self, _req: &PlanRequest<'_>) -> Result<BenchPlan, String> {
                Ok(BenchPlan::default())
            }
        }
        let policy = SingleTree;
        assert!(policy.shared_writable());
        let req = policy.fence_requirement();
        assert!(!req.required, "共享区可写就不强制要围栏");
        assert_eq!(
            req.shared,
            SharedAccess::Writable,
            "围栏下共享树当可写 home"
        );
        assert!(req.satisfied_by(false), "无沙箱满足不强制围栏的需求");
        assert!(
            req.satisfied_by(true),
            "带围栏也满足：不强制围栏的工作台两侧都成立"
        );
        let table = Policies::new(vec![std::sync::Arc::new(SingleTree)]);
        assert_eq!(
            table.default_for(false).map(|p| p.id().to_string()),
            Some("single-tree".to_string()),
            "无沙箱会话取登记表里第一个需求被满足的策略"
        );
        assert_eq!(
            table.default_for(true).map(|p| p.id().to_string()),
            Some("single-tree".to_string()),
            "带围栏会话也取它：不强制围栏的工作台不被围栏侧排除"
        );
    }

    /// 目的：创建界面要的清单与策略表同源：预选 = 带围栏会话的缺省，选项自带名字与说明；
    ///   未登记的 id 铺局退回版本化（既有会话的版本库目录不该因为一次登记缺失被抹掉）。
    #[test]
    fn the_table_reports_choices_and_falls_back_to_the_versioned_layout() {
        let table = Policies::new(vec![std::sync::Arc::new(OneTool)]);
        let choices = table.choices();
        assert_eq!(choices.default, "one");
        assert_eq!(
            table.default_for(true).map(|p| p.id().to_string()),
            Some("one".to_string()),
            "有围栏时取登记表里第一个带围栏要求的策略"
        );
        assert!(
            table.default_for(false).is_none(),
            "没有无围栏策略时如实没有缺省"
        );
        assert_eq!(
            choices.policies,
            vec![BenchChoice {
                id: "one".to_string(),
                name: "一个".to_string(),
                hint: "测试用".to_string(),
                needs_fence: true,
            }]
        );
        assert_eq!(
            table.layout("nope"),
            BenchLayout::store(),
            "登记缺失时按版本化铺"
        );
    }

    /// 目的：新增一种工作区不需要改 session / tools / agentloop——只要实现端口并登记进策略表。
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
        let abilities: Vec<String> = Vec::new();
        let params = serde_json::Value::Null;
        let plan = policy
            .plan(&PlanRequest {
                bench: None,
                abilities: &abilities,
                params: &params,
            })
            .expect("新策略交名单");
        assert_eq!(plan.tools, vec!["one.ping".to_string()]);
        assert!(table.get("nope").is_none());
    }
}
