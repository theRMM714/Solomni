//! 目的：会话用例对外的契约面：一次工作的用户决定与结果（`SessionSpec` / `SessionOpened`）、
//!   会话与配置的读模型（`SessionView` / `SessionConfig` / `FilesView` / `RuntimeReport` 等），
//!   以及"要等 guest"的那几段自足任务（`GuestBoot` / `EditGuest` / `GuestDiagnose`；单次销毁 `GuestStop` 在 `vm`）。
//! 管：类型的定义与文档（值的唯一家）。
//! 不管：怎么建、怎么改、怎么报（在 service 里）；呈现层的 JSON 封装。
//! 联动：runtime 与呈现层都从这里取类型；guest 任务的 `run()` 在调用方线程上跑。

use crate::kernel::ports::{HostProbe, Log};
use crate::units::business::catalog::packages::api::ExecPlan;
use crate::units::business::session_model::api::HistorySnapshot;
use crate::units::business::session_model::api::SessionId;
use crate::units::business::transcript::api::{OptionView, SessionEvent};
use crate::units::business::vm::api::{GuestStop, Vm};
use crate::units::business::workbench::api::Benches;
use crate::units::pure::registry_model::api::AgentMeta;
use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

/// 目的：创建工作的全部用户决定（参与的 agent 与工具面；模型按 agent 指定）。
#[derive(Debug, Clone)]
pub struct SessionSpec {
    pub name: String,
    /// 目的：按名字选定的持久 agent（内置预设或用户 agent）；None = 用内联临时 agent。
    pub agent: Option<String>,
    /// 目的：工具面快照覆盖（fork 继承原会话时用）；None = 按 agent 预设或标准基座解析。
    pub tools: Option<Vec<String>>,
    pub agents: Vec<AgentMeta>,
    /// 目的：本次需求（必填时由调用方约束）。
    pub task: Option<String>,
    /// 目的：执行环境（用户在创建向导里选的策略与参数；创建时必填，没有全局默认）。
    /// 约束：承载不了就由 create_work 如实拒绝；子会话整段沿用父会话的这份声明。
    pub sandbox: crate::units::business::sandbox::api::SandboxDecl,
    /// 目的：创建时选的权限档位；None = 用设置里的默认档（代理创建时由呈现层显式选）。
    pub permission: Option<crate::units::pure::permission::api::ProfileId>,
    /// 目的：加进哪个**已有工作区**（id）；None = 按会话名新建一个同名工作区。
    /// 约束：只有顶层会话能选；子会话沿父链继承同一个工作区，自选即拒绝。
    pub workspace: Option<String>,
    /// 目的：新建工作区时共享区绑的**外部**根（已规范化的绝对路径）；None = 产品内 `<工作区>/work`。
    /// 约束：只对新建生效——加进已有工作区时共享区由那个工作区的记录决定，给了即拒绝。
    pub root: Option<std::path::PathBuf>,
    /// 目的：本会话是否使用独立工作树（自己的分支、检出与索引）；false = 直接写共享工作树，自动提交 main。
    /// 约束：创建时确定；子会话沿父会话继承，不接受自选。
    pub worktree: bool,
    /// 目的：创建时选定的**约定文档名单**（工作根下的相对路径）；None = 用设置里的 `context_docs` 默认。
    /// 约束：只解析进工作根 meta 一次，之后改登记处不影响这条会话；子会话沿根继承（忽略本值）；
    ///   `Some(vec![])` = 不注入任何约定文档。
    pub context_docs: Option<Vec<String>>,
}

/// 目的：创建工作后的结果：最终实例名（重名已加尾号）、名单，以及**开场事实**。
///   事实由 api 层发布进事件台（核心不持有事件台）；**不上回包**——
///   回包只给事件台头部序号，谁要看谁按 `since` 订阅。
#[derive(Debug, Clone)]
pub struct SessionOpened {
    pub sid: SessionId,
    pub agents: Vec<String>,
    pub facts: Vec<SessionEvent>,
}

/// 目的：运行能力诊断的**组合**：包选择问题与模块入口问题各归其所有者，报告只做聚合。
/// 约束：`untagged` 让前端拿到的 JSON 仍是扁平的 `{ "Missing": ... }` / `{ "MissingEntry": ... }`。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(untagged)]
pub enum RuntimeDiagnosis {
    Package(crate::units::business::catalog::packages::api::Problem),
}

/// 目的：组合诊断的可读说法（CLI / 日志用）。
pub fn diagnose_text(diags: &[RuntimeDiagnosis]) -> String {
    diags
        .iter()
        .map(|d| match d {
            RuntimeDiagnosis::Package(p) => {
                crate::units::business::catalog::packages::api::diagnose_text(std::slice::from_ref(
                    p,
                ))
            }
        })
        .collect::<Vec<_>>()
        .join("；")
}

/// 目的：运行能力报告（呈现与日志用）：声明了什么、包库里有什么、缺什么、执行环境诊断。
#[derive(Debug, Clone, serde::Serialize)]
pub struct RuntimeReport {
    /// 目的：这份报告算的是哪一侧（`host` / `guest`）。
    pub side: String,
    /// 目的：模块 id → 它声明的运行能力（升序）。
    pub declared: BTreeMap<String, Vec<String>>,
    /// 目的：能力名 → 包库里的可用版本（升序）。
    pub available: BTreeMap<String, Vec<String>>,
    /// 目的：模块 id → 本执行环境下用不了的能力。
    pub missing: BTreeMap<String, Vec<String>>,
    /// 目的：本执行环境下不能成立的诊断（包选择 + 模块入口）；空 = 没有。
    pub diagnoses: Vec<RuntimeDiagnosis>,
    /// 目的：本机能不能承载**当前执行环境**（guest 侧策略的前置条件；本机策略恒为可）。
    ///   界面据此决定 guest 侧策略能不能选，并与「开始」/编辑的校验同源（`crate::units::business::sandbox::api::SandboxPolicies::readiness`）。
    pub sandbox_ready: bool,
    /// 目的：承载不了时缺什么（空 = 齐了）。
    pub sandbox_missing: Vec<String>,
    /// 目的：被拒收的模块（原因如实）。
    pub rejected: Vec<String>,
    /// 目的：被拒收的运行包（原因如实）。
    pub rejected_packages: Vec<String>,
}

/// 目的：**一个执行环境策略**在呈现层的样子：声明 + 现在能不能选 + 缺什么 + 能不能补。
///   约束：所有字段都由策略自己给（`SandboxPolicy::decl/machine/fixer`），呈现层照抄；
///   新增一个策略 = 在组合根登记，**不需要改呈现层**。
#[derive(Debug, Clone, serde::Serialize)]
pub struct SandboxChoice {
    /// 目的：策略的自我介绍（名字、说明、参数表；`params[].values` 已由后端填成可选项）。
    pub decl: crate::units::business::sandbox::api::PolicyDecl,
    /// 目的：逐项前置（缺哪几项、每项怎么补）：界面照抄，不自己编话。
    pub needs: Vec<crate::units::business::sandbox::api::Requirement>,
    /// 目的：现在能不能选（= 前置全满足）。
    pub available: bool,
    /// 目的：不能选时的理由（能选 = 空）。
    pub refusal: String,
    /// 目的：缺的项能不能在这里补齐（策略带补齐器且缺项都是可下载的）。
    pub fixable: bool,
}

/// 目的：新建工作 / 会话配置时的执行环境选择视图（登记项 + 每项的可用性与逐项前置）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct SandboxChoices {
    /// 目的：登记的执行环境策略（按登记序；呈现层照抄，不自己编）。
    pub policies: Vec<SandboxChoice>,
    /// 目的：本机可选的**虚拟根**（`choices` 域 `guests` 的来源，也给界面显示标签）——照抄，不自己编。
    pub guests: Vec<crate::units::business::provision::api::GuestBase>,
    /// 目的：包库里可用的能力名（→ 版本）：界面据此预判"这个虚拟根 + 包库满足不了哪些模块"。
    pub capabilities: BTreeMap<String, Vec<String>>,
}

/// 目的：配置界面里的一个 agent（名字冻结时仍要显示）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConfigAgent {
    pub name: String,
    #[serde(default)]
    pub modules: Vec<String>,
    /// 目的：会话快照里的 MCP 连接成员（编辑会话时保留创建时快照；不在这里改连接清单）。
    #[serde(default)]
    pub connections: Vec<String>,
    #[serde(default)]
    pub model: String,
    /// 目的：人设 / 身份（会话快照；配置界面允许临时改）。
    #[serde(default)]
    pub chara: String,
}

/// 目的：配置界面里的一份权限视图（生效态 + 可选档位 + 收窄提示）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct PermissionView {
    /// 目的：生效档位 id。
    pub profile: crate::units::pure::permission::api::ProfileId,
    /// 目的：用户标签。
    pub label: String,
    /// 目的：一句话说明。
    pub summary: String,
    /// 目的：生效的共享区归属（读 / 写范围与黑名单）。
    pub shared: PermissionSharedView,
    /// 目的：这条会话是不是子会话收窄层。
    pub narrowed: bool,
    /// 目的：父档位（子会话）。
    pub parent_profile: Option<crate::units::pure::permission::api::ProfileId>,
    /// 目的：可选档位（前端照抄，不自己编）。
    pub profiles: Vec<crate::units::pure::permission::api::ProfileSpec>,
}

/// 目的：权限视图里的共享区归属。
#[derive(Debug, Clone, serde::Serialize)]
pub struct PermissionSharedView {
    /// 目的：读范围。
    pub read: crate::units::pure::permission::api::ScopeMode,
    /// 目的：写范围（提交的准入门槛）。
    pub write: crate::units::pure::permission::api::ScopeMode,
    /// 目的：黑名单（会话自己追加的条目；没有全局硬底线）。
    pub deny: Vec<String>,
}

/// 目的：会话配置视图（配置界面用）：身份与冻结标记 + 可改项 + 运行能力事实。
#[derive(Debug, Clone, serde::Serialize)]
pub struct SessionConfig {
    pub sid: String,
    /// 目的：根 agent 名（界面展示用；会话不再有类型）。
    pub agent: String,
    /// 目的：会话已经开过（流水里有内容）= agent 名单与形态冻结。
    pub started: bool,
    pub agents: Vec<ConfigAgent>,
    /// 目的：这条会话的执行环境声明（策略 + 参数 + 定版）：界面照抄当前值，改也是整份提交。
    pub sandbox: crate::units::business::sandbox::api::SandboxDecl,
    /// 目的：执行环境是否随主会话（子会话为 true）：界面不渲染选择，后端拒绝子会话改。
    pub sandbox_locked: bool,
    /// 目的：这条会话是否使用独立工作树：配置界面只读展示，创建后不能改。
    pub worktree: bool,
    /// 目的：可选执行环境表（登记项 + 每项可用性 / 缺什么 / 能不能补），与本工作台 `sandbox_choices` 同源。
    pub choices: SandboxChoices,
    /// 目的：这条会话当前生效的联网档位（由它的 `AccessPlan` 决定，只读展示）。
    pub net: bool,
    /// 目的：当前生效的会话权限（档位 / reach / decision / 共享区范围）。
    pub permission: PermissionView,
    /// 目的：思考强度（工作根会话级）：当前档 + 可选档与不可用原因。
    pub thinking: ThinkingView,
    /// 目的：跟踪的**约定文档名单**（工作根会话级，相对路径，顺序即注入顺序）：配置界面的「上下文」区据此显示。
    pub context_docs: Vec<String>,
    /// 目的：本机能不能承载**当前执行环境**：界面据此决定"开始"能不能点。
    pub sandbox_ready: bool,
    /// 目的：承载不了时缺什么（空 = 齐了）。
    pub sandbox_missing: Vec<String>,
    /// 目的：运行能力报告（模块声明 / 包库可用 / 缺包 / 虚拟机档诊断 / 拒收原因）。
    pub runtime: RuntimeReport,
    /// 目的：依赖文件夹（把运行包放进这里；真实路径，给用户看）。
    pub runtimes_dir: String,
}

/// 目的：编辑提交（配置界面用）：改模块、模型、执行环境、定版与网络。
///   名字与形态不在这里——会话一旦开过（流水有内容）它们就冻结了。
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionEdit {
    pub agents: Vec<ConfigAgent>,
    /// 目的：整份执行环境声明（策略 + 参数 + 定版）；`policy` 留空 = 保留当前的策略。
    pub sandbox: crate::units::business::sandbox::api::SandboxDecl,
    /// 目的：会话级网络档位层（根 ceiling / 子 narrowing）。`None` = 保留现值。
    #[serde(default)]
    pub permission: Option<crate::units::pure::permission::api::PermissionLayer>,
    /// 目的：会话级共享区归属（根覆盖 / 子收窄）。`None` = 保留现值。
    #[serde(default)]
    pub shared: Option<crate::units::pure::permission::api::SharedEdit>,
}

/// 目的：上下文「继续」只在后端判断确实有断点时出现（单 agent 上一轮被打断 / 协作泵没走完）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ContinueView {
    /// 目的：断点种类：`turn`（上一轮被打断，继续重开一轮）/ `collab`（恢复协作）。
    pub kind: String,
    /// 目的：按钮文字（后端给，前端不按 kind 自己编）。
    pub label: String,
    /// 目的：为什么出现（按钮 title 与续跑记录用）。
    pub reason: String,
}

/// 目的：会话列表视图。
#[derive(Debug, Clone, serde::Serialize)]
pub struct SessionView {
    pub sid: String,
    /// 目的：根 agent 名（界面展示用；会话不再有类型）。
    pub agent: String,
    pub done: bool,
    /// 目的：这条会话记的执行环境策略 id（`host` / `vm` / 其它已登记策略）：打开时据此提示"环境已变"。
    pub sandbox: String,
    /// 目的：记的执行环境**现在还能不能承载**（本机策略恒真）。为假时前端打开前给提示，但不拦打开。
    pub sandbox_ready: bool,
    /// 目的：承载不了时缺什么（空 = 齐了）。
    pub sandbox_missing: Vec<String>,
    /// 目的：所选执行环境策略声明的能力 id（与 `/api/tiers` 的 `decl.capabilities` 同源），界面据此决定显示哪些控件。
    /// 约束：空 = 策略没有声明任何能力；界面不按策略 id 猜，只读这份声明。
    #[serde(default)]
    pub sandbox_capabilities: Vec<String>,
    /// 目的：生效权限档位 id（状态栏显示；子会话可能是收窄后的档）。
    pub permission_profile: String,
    /// 目的：生效权限档位标签。
    pub permission_label: String,
    /// 目的：思考强度（工作根会话级）：状态栏 chip 的文字与菜单都用它。
    pub thinking: ThinkingView,
    /// 目的：这条工作跟踪的**约定文档名单**（工作根下的相对路径，顺序即注入顺序）：配置页据此显示与编辑。
    /// 约束：总是出现（空 = 不跟踪任何约定文档）；它是工作根会话级事实，子会话沿根共享同一份。
    pub context_docs: Vec<String>,
    /// 目的：这条会话是不是带收窄层（子会话）。
    pub permission_narrowed: bool,
    /// 目的：子会话的父档位（根为空）；权限快速切换据此禁用更高档。
    pub permission_parent: Option<String>,
    /// 目的：**这条会话此刻在跑吗**（生成中）：界面据此把「发送/继续」换成「停止」并显示占位动画。
    ///   它是**对账副本**：运行态的唯一真相是推的 `SessionEvent::Working`（短暂、不落盘）；
    ///   这份快照供界面在"本页对这条会话还没有实时知识"时对齐——刚刷新页面、事件台裁掉一段后
    ///   重连、别人建的会话（见 docs/session/session-model.md 二之二）。
    pub running: bool,
    /// 目的：**这条工作有「本次需求」吗**：前端据此决定要不要渲染「改需求」按钮——
    ///   没有就**根本不渲染**（不是灰着）。这是领域事实（有没有需求行），不是"模式"。
    pub can_update_task: bool,
    /// 目的：运行态（`active` / `stopped` / `archived`）：**持久事实**，与短暂的 `running` 分开。
    ///   界面据此标出"已暂停 / 已关闭"（这类会话不会再被派发或唤醒）。
    pub run: String,
    /// 目的：当前等用户裁决的**队首那张**（None = 没有）：**快照形态**，与推的 `decision_card` 同源。
    ///   刷新页面时界面照样画得出那张卡；推的那条只是增量（队列里后面的几张在 waiting 里）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pending: Option<serde_json::Value>,
    /// 目的：上下文「继续」按钮（None = 不显示）；前端只按它渲染，不自己判断末条/协作泵。
    #[serde(rename = "continue", skip_serializing_if = "Option::is_none")]
    pub continue_action: Option<ContinueView>,
    /// 目的：最近一次模型调用的上下文用量（只对 `Session::Single` 有：single / proxy / agent 子会话）。
    /// 约束：协作主会话没有一条持续发给模型的对话，因此没有这个字段。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<crate::units::business::transcript::api::ContextUsage>,
    /// 目的：这条会话**累计**的模型花费（跨回合、跨压缩；回档不清零）：面板显示累计输入 / 输出与缓存命中。
    /// 约束：总是出现（全零 = 还没调用过模型）；只累计供应商精确报回的调用，估算不进。
    pub usage_totals: crate::units::business::session_model::api::UsageTotals,
    /// 目的：最近一次 shell 的运行状态（状态栏卡片）；没跑过 shell 就是 null。
    /// 约束：总是出现（null = 没有）——前端据此清掉回档已经截掉的旧快照。
    pub shell: Option<crate::units::business::agentloop::api::ShellLive>,
    /// 目的：这一会话所在**工作区**的 id（整棵树同一个 id）：界面按它分组，**不拿它当路径**。
    #[serde(default)]
    pub workspace_id: String,
    /// 目的：工作区给人看的名字（与 id 通常相同）：侧栏与删除确认文案直接用它。
    #[serde(default)]
    pub workspace_name: String,
    /// 目的：本会话是否使用独立工作树（界面据此说明有没有自己的分支 / 检出）。
    #[serde(default = "default_worktree")]
    pub worktree: bool,
    /// 目的：工作区共享区是外部目录时的绝对路径；None = 产品内布局（界面不显示路径，只说"产品内"）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace_root: Option<String>,
    /// 目的：这条会话支持哪些能力位（如 `versions`）：前端按位决定渲不渲染版本入口。
    /// 约束：由会话的工作树开关派生，**不按有没有存档推断**；空 = 一个都不渲染。
    #[serde(default)]
    pub capabilities: Vec<String>,
    /// 目的：工作区记录已不在（被删 / 手工挪走）：界面标红、禁止打开（记录本身还在，只是它的工作区没了）。
    #[serde(default)]
    pub workspace_missing: bool,
}

/// 目的：工作区清单里的一项（新建会话选"加入哪个工作区"、侧栏分组、删除确认文案都用它）。
/// 约束：只报事实（记录 + 挂在下面的会话树），不替界面判断该不该删。
#[derive(Debug, Clone, serde::Serialize)]
pub struct WorkspaceView {
    /// 目的：工作区 id（会话 `meta.workspace.id` 引用的就是它）。
    pub id: String,
    /// 目的：给人看的显示名（可重名、可与 id 不同；认工作区用 id）。
    pub name: String,
    /// 目的：共享区是外部目录时的绝对路径；None = 产品内布局。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<String>,
    /// 目的：挂在这个工作区下的会话树名（树名 = 根会话名）：界面据此显示"几棵树"、说明删工作区回收什么。
    #[serde(default)]
    pub trees: Vec<String>,
    /// 目的：建工作区的秒级时间戳（列表稳定排序用）。
    pub created_at: i64,
    /// 目的：外部根失联（记录还在但目录被移走 / 删除）：界面标失联、共享区操作会如实报错；产品内恒 false。
    #[serde(default)]
    pub root_missing: bool,
}

/// 目的：工作区领域状态——同一份工作区快照版本 + 由它派生的工作区视图（树名 / 根失联同版本）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct WorkspaceStateView {
    /// 目的：工作区记录 / 树名目录索引 / 根失联 / 损坏记录的公共版本。
    pub version: u64,
    /// 目的：工作区视图清单（记录、树名与失联事实均取自同一份快照）。
    pub workspaces: Vec<WorkspaceView>,
    /// 目的：损坏工作区记录 / 清点失败的错误态；其他有效工作区仍随同一快照返回。
    pub error: Option<String>,
}

/// 目的：思考强度视图：当前选择 + 共同默认档 + 可选档（状态栏与配置页共用一份事实）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ThinkingView {
    /// 目的：会话自己的选择（None = 没选过，跟随模型默认）。
    pub level: Option<String>,
    /// 目的：这组模型共同的默认档（None = 没有统一默认：各模型各自默认或都不指定）。
    pub default_level: Option<String>,
    /// 目的：给人看的当前档（会话选择，否则共同默认；没有可显示的档时是「各模型默认 / 未设置」）。
    pub label: String,
    /// 目的：可选档（只列这组模型都登记了的档；按全局目录顺序）。
    pub options: Vec<OptionView>,
    /// 目的：现在这组模型/目录有什么要注意的（空 = 正常）。
    pub note: String,
}

/// 目的：会话文件清单视图（前端 @ 菜单与「长路径缩写」用）：相对清单 + 真实根。
///   根一律是 slash() 书写形式（/ 分隔、无扩展长度前缀）；拿不到根就给空串（前端原样显示，不猜）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct FilesView {
    pub work: Vec<String>,
    pub agents: Vec<FilesAgentView>,
    pub roots: FilesRootsView,
    /// 目的：工作区用量（文件数与总字节）：删除前如实交代"还有多少东西会被一起删"。
    pub usage: crate::units::business::workbench::api::WorkUsage,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct FilesAgentView {
    pub name: String,
    pub files: Vec<String>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct FilesRootsView {
    pub work: String,
    pub agents: Vec<FilesAgentRootView>,
}

#[derive(Debug, Clone, serde::Serialize)]
pub struct FilesAgentRootView {
    pub name: String,
    pub root: String,
}

/// 目的：一次可续传上传的当前进度（中断后用 upload_id 查回 received 接着传）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct UploadTicket {
    pub upload_id: String,
    pub received: u64,
    pub size: u64,
}

/// 目的：一次 guest 启动的全部参数（核心准备好，调用方线程执行）。
/// 约束：字段全部是拥有所有权的数据或 `Arc`——它要跨线程，不能借用核心状态。
pub struct GuestBoot {
    pub(crate) vm: Arc<dyn Vm + Send + Sync>,
    pub(crate) root: PathBuf,
    pub(crate) probe: Arc<dyn HostProbe + Send + Sync>,
    pub(crate) log: Arc<dyn Log + Send + Sync>,
    /// 目的：同时台上限（0 = 不限制）；到上限在 run 里如实拒绝。
    pub(crate) max_guests: u32,
    pub(crate) engine_path: Option<String>,
    pub(crate) share_path: Option<String>,
    pub(crate) shares: Vec<&'static str>,
    pub(crate) lease: String,
    /// 目的：这条会话要拉起的 guest 规格里与会话有关的那几项。
    pub(crate) net: bool,
    pub(crate) plan: ExecPlan,
    pub(crate) sandboxes: Benches,
    /// 目的：拉起之前先停掉同一租约已有的 guest（改配要重建）。
    pub(crate) restart: bool,
}

/// 目的：改配时要等 guest 的那一段——切回本机档只停；切入或留在虚拟机档要起（可能先停旧的）。
pub enum EditGuest {
    /// 起或重建 guest（`restart` = 先停同一租约的旧 guest）。
    Boot(Box<GuestBoot>),
    /// 切回本机档：把旧的 guest 销毁。
    Stop(GuestStop),
}

/// 目的：一次 guest **只读诊断**（慢：要在 guest 里采两轮 /proc 快照）——同样在调用方线程上跑。
/// 约束：只读——不写 guest、不改会话状态；采集与解析的细节在 vm 能力里。
pub struct GuestDiagnose {
    pub(crate) vm: Arc<dyn Vm + Send + Sync>,
    /// 目的：这条会话要诊断的那台 guest 的租约。
    pub(crate) lease: String,
}

/// 目的：一次"启用会话"的两段——核心只判断与准备（可选的一段 guest 启动），慢的那一段在调用方线程上跑。
/// 约束：两个变体都装箱——SessionView / GuestBoot 都比指针大得多，装箱让两个分支体量一致。
pub(crate) enum PreparedActivation {
    /// 会话正在生成：附着即可，不重建、不重启 guest。
    Running(Box<SessionView>),
    /// 可以启用：可选 guest 启动；提交时重建会话并解冻整棵子树。
    Ready(Box<ReadyActivation>),
}

/// 目的：可启用会话的准备结果（装箱后仍要能逐个取字段）。
pub(crate) struct ReadyActivation {
    /// 目的：要启用的会话 id。
    pub(crate) sid: String,
    /// 目的：这一趟要跑的 guest 启动（没有 = 本机档）。
    pub(crate) boot: Option<GuestBoot>,
    /// 目的：本次启动要占的租约（提交失败时据此收掉刚拉起的 guest）。
    pub(crate) lease: Option<String>,
}

/// 目的：工作方法族与两段结果（实现在 `service`，入站面只经这里取）。
pub(crate) use crate::units::business::session_ops::service::{
    PreparedEdit, PreparedSession, SessionOpsService,
};
// 虚拟机稳定挂载根的两条纯计算（会话树根 → 工作区根）：用例直接验它们，不必起 guest。
#[cfg(test)]
pub(crate) use crate::units::business::session_ops::service::guest_job::{
    check_stable_roots, stable_roots,
};

/// 目的：生成收尾消息锚点的执行面：在生成收尾线程上执行，不占核心命令队列。
pub trait AnchorOps: Send + Sync {
    /// 目的：给顶层独立工作树会话记本轮消息锚点；不适用的会话跳过，失败只记日志。
    fn anchor_session(&self, sid: &str);
}

/// 目的：一次人的写版本动作的跨线程目标：工作根、会话、解析后的 agent 与要占住的子树会话集。
/// 约束：由调用线程从落盘事实算出；核心只用 `sids` 做生成态校验与占位，不在这里读盘。
#[derive(Debug, Clone)]
pub struct WorkWriteTarget {
    pub work: String,
    pub sid: String,
    pub agent: String,
    pub sids: Vec<String>,
}

/// 目的：工作台 IO 的执行面：受控 work CLI、只读版本查询与人的写版本动作在调用线程上执行，不占核心命令队列。
pub trait WorkOps: Send + Sync {
    /// 目的：受控执行一条 work CLI 命令（权限由调用方在核心线程算好）。
    fn work_cli(
        &self,
        work: &str,
        agent: &str,
        scope: &crate::units::pure::permission::api::SharedScope,
        args: &[String],
    ) -> Result<solomni_work::api::CliOutcome, String>;
    /// 目的：提交历史（只读）。
    fn work_log(
        &self,
        sid: &str,
        limit: usize,
        before: Option<u64>,
    ) -> Result<crate::units::business::versions::api::WorkLog, String>;
    /// 目的：当前会话树可选的提交历史工作树（只读）。
    fn work_history_targets(
        &self,
        sid: &str,
    ) -> Result<Vec<crate::units::business::versions::api::WorkHistoryTarget>, String>;
    /// 目的：某棵选中工作树的提交历史页码页（只读）。
    fn work_history_page(
        &self,
        sid: &str,
        target: &str,
        page: usize,
        page_size: usize,
        view: Option<&str>,
    ) -> Result<crate::units::business::versions::api::WorkHistoryPage, String>;
    /// 目的：一条提交的详情（只读）。
    fn work_commit_view(
        &self,
        sid: &str,
        commit: u64,
    ) -> Result<crate::units::business::versions::api::CommitDetail, String>;
    /// 目的：一条提交里某个文件的内容预览（只读）。
    fn work_commit_file(
        &self,
        sid: &str,
        commit: u64,
        path: &str,
    ) -> Result<crate::units::business::versions::api::CommitFileView, String>;
    /// 目的：会话工作副本的四参照状态（只读）。
    fn work_status(
        &self,
        sid: &str,
        agent: Option<&str>,
    ) -> Result<crate::units::business::versions::api::WorkStatus, String>;
    /// 目的：四个范围的文件级差异（只读）。
    fn work_diff(
        &self,
        sid: &str,
        agent: Option<&str>,
        req: &crate::units::business::versions::api::DiffRequest,
    ) -> Result<crate::units::business::versions::api::DiffReport, String>;
    /// 目的：算一次人的写版本动作的工作根 / agent / 子树会话集（只读落盘事实，调用线程执行）。
    fn work_write_target(&self, sid: &str, agent: Option<&str>) -> Result<WorkWriteTarget, String>;
    /// 目的：一个工作根下的整棵子树会话 id（写版本前在核心侧占住这些会话，防生成插入）。
    fn work_subtree_sids(&self, root: &str) -> Vec<String>;
    /// 目的：暂存工作副本路径（写类）：版本库写入在调用线程执行。
    fn work_add(
        &self,
        target: &WorkWriteTarget,
        paths: &[String],
    ) -> Result<crate::units::business::versions::api::AddReport, String>;
    /// 目的：把暂存区提交成会话分支上的一条提交（写类）。
    fn work_commit_staged(
        &self,
        target: &WorkWriteTarget,
        message: &str,
    ) -> Result<crate::units::business::versions::api::CommitReport, String>;
    /// 目的：把会话分支提交推送进主线（写类）。
    fn work_push_branch(
        &self,
        target: &WorkWriteTarget,
        accept_main_loss: &[String],
    ) -> Result<crate::units::business::versions::api::PushReport, String>;
    /// 目的：拉取主线变化进会话分支（写类）。
    fn work_pull(
        &self,
        target: &WorkWriteTarget,
    ) -> Result<crate::units::business::versions::api::PullReport, String>;
    /// 目的：采纳工作树当前内容成主线提交（写类）。
    fn work_sync(
        &self,
        target: &WorkWriteTarget,
        paths: &[String],
    ) -> Result<crate::units::business::versions::api::SyncReport, String>;
    /// 目的：按路径丢弃未提交改动（写类）。
    fn work_restore(
        &self,
        target: &WorkWriteTarget,
        paths: &[String],
    ) -> Result<crate::units::business::versions::api::RestoreReport, String>;
    /// 目的：读写 `.workignore`（写类）。
    fn work_ignore(
        &self,
        target: &WorkWriteTarget,
        op: &str,
        patterns: &[String],
    ) -> Result<crate::units::business::versions::api::IgnoreReport, String>;
    /// 目的：重建一个工作根的历史为一个提交（写类）。
    fn work_history_squash(
        &self,
        work: &str,
        req: &crate::units::business::versions::api::HistorySquashRequest,
    ) -> Result<crate::units::business::versions::api::HistorySquashReport, String>;
    /// 目的：一个会话可引用的产物相对路径索引（只读，调用线程执行）。
    fn work_artifact_index(&self, sid: &str) -> Result<Vec<String>, String>;
}

/// 目的：会话树的一行（只读投影；不含转录正文）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct SessionTreeRow {
    /// 目的：会话 id（即工作名/落盘目录名）。
    pub session: String,
    /// 目的：父会话 id；None = 这棵树的顶层。
    pub parent: Option<String>,
    /// 目的：根 agent 名（与历史列表同一口径）。
    pub agent: String,
    /// 目的：持久运行态（active / stopped / archived）。
    pub run: String,
    /// 目的：此刻是否在生成。
    pub running: bool,
}

/// 目的：一棵会话树的只读视图（给人类 CLI 与 agent 会话工具共用）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct SessionTreeView {
    /// 目的：工作根（顶层会话名）：整棵树只有一个 work/。
    pub root: String,
    /// 目的：请求树时指定的会话 id（目标 / 调用者自己）。
    pub session: String,
    /// 目的：树序平铺行（父在前、子在后）。
    pub sessions: Vec<SessionTreeRow>,
}

/// 目的：主（顶层）会话清单的一行（只读投影）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct SessionListRow {
    /// 目的：会话 id（即工作名/落盘目录名）。
    pub session: String,
    /// 目的：根 agent 名。
    pub agent: String,
    /// 目的：所在工作区 id。
    pub workspace: String,
    /// 目的：持久运行态（active / stopped / archived）。
    pub run: String,
    /// 目的：此刻是否在生成。
    pub running: bool,
}

/// 目的：全部主（顶层）会话的只读清单。
#[derive(Debug, Clone, serde::Serialize)]
pub struct SessionListView {
    pub sessions: Vec<SessionListRow>,
}

/// 目的：工作的入站契约：建工作、会话配置与编辑、文件与提交历史，以及运行报告与核心推荐。
///   呈现层按屏幕只取这一面；启用 / 改需求 / 回档 / 停止在 `runtime::api::RuntimeOps`。
pub trait SessionOps: Send + Sync {
    /// 目的：建工作——回包是（会话与名单）+ **事件台头部**，开场事实只进事件台（命令不携带事实）。
    /// 约束：呈现侧建会话统一走动作表（`create_session`）；这一格保留给契约测试与其它调用方，
    /// 二进制 crate 里没有调用点会被 dead_code 误报（见 rules/testing/quality-isolation.md 的 allow 清单）。
    #[allow(dead_code)]
    fn create_work(&self, spec: SessionSpec) -> Result<(SessionOpened, u64), String>;
    fn config(&self, sid: &str) -> Result<SessionConfig, String>;
    fn edit(&self, sid: &str, edit: SessionEdit) -> Result<(), String>;
    /// 目的：开始一次可续传上传；返回 None = 同名已存在（由用户决定覆盖或改名）。
    /// 约束：size 不得超过单文件上限；分片大小上限用 `upload_chunk` 的报错如实表达。
    fn upload_begin(
        &self,
        sid: &str,
        name: &str,
        size: u64,
        overwrite: bool,
    ) -> Result<Option<UploadTicket>, String>;
    /// 目的：给进行中的上传追加一段（offset 必须等于已收到字节数）；返回最新进度。
    fn upload_chunk(
        &self,
        upload_id: &str,
        offset: u64,
        bytes: &[u8],
    ) -> Result<UploadTicket, String>;
    /// 目的：查询上传进度（中断后续传从这里取 received）。
    fn upload_status(&self, upload_id: &str) -> Result<UploadTicket, String>;
    /// 目的：完成上传：流式写进共享区并做成一次 user 提交；返回 false = 同名已存在且未选覆盖。
    /// 约束：name 可改（改名上传）；同名时调用方显式 overwrite = true 才覆盖。
    fn upload_finish(
        &self,
        upload_id: &str,
        name: Option<&str>,
        overwrite: bool,
    ) -> Result<bool, String>;
    /// 目的：放弃一次上传并清掉暂存。
    fn upload_abort(&self, upload_id: &str) -> Result<(), String>;
    fn files(&self, sid: &str) -> Result<FilesView, String>;
    /// 目的：查某行消息的锚点提交号（fork 用）；没有 = None。
    #[allow(dead_code)]
    fn work_anchor_at(&self, sid: &str, line: u64) -> Result<Option<u64>, String>;
    #[allow(dead_code)]
    fn exists(&self, sid: &str) -> Result<bool, String>;
    /// 目的：**在世会话 × 历史的并集**（界面上的会话列表）：只有会话中心同时知道两边，所以归这里。
    /// 约束：调用方必须传入自己刚取到的那一份 `HistorySnapshot`，列表 / 损坏条目 / 会话视图共享同一版本；
    ///   `only` 指定时只组装并发回该会话。落盘历史的列表 / 打开 / 删除归 `session::api::HistoryOps`。
    fn session_views(
        &self,
        snapshot: std::sync::Arc<HistorySnapshot>,
        only: Option<&str>,
    ) -> Result<Vec<SessionView>, String>;
    /// 目的：运行包与执行环境的运行报告（只报事实）。
    fn runtime_report(
        &self,
        sandbox: &crate::units::business::sandbox::api::SandboxDecl,
    ) -> Result<RuntimeReport, String>;
    /// 目的：新建工作时的**执行环境选择**（策略表 + guest 侧策略可用性与逐项前置）。
    /// 与「开始」的校验同源（同一把 `SandboxPolicies::readiness` 尺子），界面照抄，不自己编话。
    /// `root` = 要落的工作区共享区根（外部目录 = Some）：靠写访问控制项成立的围栏不能拥有外部目录，据此标不可选。
    /// `worktree` = 这次是否使用独立工作树（Some）：独立工作树要围栏，不合的档标不可选并给拒因。
    fn sandbox_choices(
        &self,
        root: Option<&std::path::Path>,
        worktree: Option<bool>,
    ) -> Result<SandboxChoices, String>;
    /// 目的：某个执行环境策略缺的依赖**怎么补**（逐条的下载清单）；`ids` 为空 = 现在缺的那些。
    /// 约束：只有策略自己登记了补齐器才成立；没有 = 如实拒绝（不是所有策略都需要装东西）。
    fn fix_plan(
        &self,
        policy: &str,
        ids: &[String],
    ) -> Result<Vec<crate::units::pure::exec_model::api::FixStep>, String>;
    /// 目的：按策略起补齐作业（`ids` 为空 = 现在缺的那些）。
    fn fix_start(&self, policy: &str, ids: Vec<String>) -> Result<(), String>;
    /// 目的：工作区清单（含挂在下面的会话树）：界面据此让人"加入已有工作区"，
    ///   也据此说明删工作区会回收什么（还有树时删不掉）。
    fn workspaces(&self) -> Result<Vec<WorkspaceView>, String>;
    /// 目的：工作区领域状态（版本 + 同快照视图）；默认实现给测试替身沿用无版本清单。
    fn workspace_state(&self) -> Result<WorkspaceStateView, String> {
        Ok(WorkspaceStateView {
            version: 0,
            workspaces: self.workspaces()?,
            error: None,
        })
    }
    /// 目的：按根解析要复用的工作区（快速对话先查工作区）：外部根按 `by_root`，无根按产品默认工作区固定 id。
    /// 返回：None = 这个根还没有工作区（要新建）；Some = 复用候选（含策略，供执行环境过滤与预选）。
    fn workspace_at(&self, root: Option<&std::path::Path>)
    -> Result<Option<WorkspaceView>, String>;
    /// 目的：把启动目录收成外部工作区根（"在哪个目录启动就用哪个目录"，建会话前判一次）。
    /// 约束：与建会话时的 `resolve` 同一条阶梯但**不探可写**；不建目录、不落盘；不判执行环境档位
    ///   （档位兼容性留到建会话 / 选执行环境时判）。Err 是「为什么不能当工作区」的整句文案，
    ///   调用方据此回退到产品内 work/ 并说明。
    fn ambient_workspace(&self, raw: &std::path::Path) -> Result<PathBuf, String>;
    /// 目的：工作区共享区的本机落点路径（终端默认目录用）：外部根或产品内 work/，由 workspace 单元解析。
    fn workspace_shared_root(&self, workspace: &str) -> Result<PathBuf, String>;
}

/// 目的：本单元拥有的 命令声明（`commands.yaml`）；组合根的 `catalog` 显式收取后拼进 `CommandBook`。
pub fn commands() -> Result<Vec<solomni_cli::Command>, String> {
    let book = solomni_cli::CommandBook::from_yaml(include_str!("commands.yaml"))
        .map_err(|e| format!("session_ops 的 命令声明非法：{e}"))?;
    Ok(book.commands().to_vec())
}
