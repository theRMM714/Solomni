//! 目的：会话历史的内存形态——会话元信息与历史视图。
//! 管：`SessionMeta` / `HistoryView` / `RunState` 等落盘事实的类型；
//!   agent 实例（`AgentMeta`）归登记处（`registry::api`），这里只持有快照。
//! 不管：落盘机制（在 `detail/fs_history.rs` 的 `HistoryStore` 实现）；会话状态派生（在 `session.rs`）。
//! 联动：由 `service.rs` 与 `ports.rs` 使用，`api.rs` 对外重导出。

use crate::units::business::session_model::domain::spec::ServiceSpec;
use crate::units::pure::registry_model::api::AgentMeta;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::Arc;

/// 目的：会话元信息：创建工作时由用户决定的身份（形态 / 名单 / 档位 / 归属），
///   加上**此后会被机制改写的运行态**（`run`：暂停 / 关闭）。两者都是落盘事实，
///   是"这条会话是什么、还该不该被驱动"的唯一真相（不在内存里留影子状态）。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SessionMeta {
    pub name: String,
    /// 目的：这条会话的**工具面快照**（创建时定稿，整场不变）。
    ///   它是落盘事实（**不在内存里留影子状态**）：拿不到它就无法重建这条会话。
    pub spec: ServiceSpec,
    /// 目的：本次工作的模块扁平清单（展示用；按 agents 的顺序展开）。
    pub modules: Vec<String>,
    /// 目的：协作：本次需求。
    #[serde(default)]
    pub task: Option<String>,
    pub ts: i64,
    /// 目的：本次工作参与的 agent 实例（模型随 agent 记；名单的唯一真相）。
    #[serde(default)]
    pub agents: Vec<AgentMeta>,
    /// 目的：这条会话要的执行环境：策略 id、定版表与策略自己的参数。
    /// 约束：解释权在策略实现；会话只认事实（下面那格），不读 `params` 里的键。
    ///   **必填**：没有执行环境声明的旧会话拒绝加载，不静默落成「无沙箱」。
    pub sandbox: crate::units::business::sandbox::api::SandboxDecl,
    /// 目的：上面那份声明解析出来的事实（哪一侧、客机是什么）——路径与安装侧据此判定。
    /// 约束：改声明时同一次重新求值（`work` 的改配路径负责），别让两格漂。
    #[serde(default)]
    pub facts: crate::units::business::sandbox::api::SandboxFacts,
    /// 目的：上面两份声明归一化后的访问计划（创建时定稿，执行期只读）。
    /// 约束：与 `sandbox` 同一次求值；缺了它说明 meta 不完整，拒绝加载。
    pub access: crate::units::business::sandbox::api::AccessPlan,
    /// 目的：这条会话要的工作台（策略 id / 外部根 / 策略自己的参数）。
    /// 约束：**必填**——「没自选」由创建链路按策略表解析成具体 id 再落盘，缺了它说明 meta 不完整，拒绝加载。
    ///   外部根只写在工作根上（子会话沿 `parent` 链继承同一个根），创建后不可改；
    ///   `params` 由工作台单元解释，会话不认里面的字段。
    pub workspace: crate::units::business::session_model::domain::workspace::WorkspaceDecl,
    /// 目的：这条会话是否使用**独立工作树**（自己的分支、检出与索引）。
    /// 约束：创建时确定（子会话沿父会话继承，fork 继承），创建后不可改；false = 直接改共享工作树，
    ///   每次原子修改自动提交 main。
    #[serde(default = "default_worktree")]
    pub worktree: bool,
    /// 目的：这条会话的权限层：根是 ceiling，子是 narrowing。全局给默认值，这里只覆盖显式字段。
    #[serde(default)]
    pub permission: crate::units::pure::permission::api::PermissionOverride,

    /// 目的：思考强度（会话级，只记在**工作根**上；子会话沿 parent 链共享同一个值）。
    /// 约束：None = 随模型默认；各模型是否支持由登记处的 thinking 映射决定（不支持的档拒绝切换）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thinking: Option<String>,
    /// 目的：谁编排的（子会话 = 父会话名；顶层会话为空）。
    ///   也是**落点判据**：子会话落在父会话目录的 `children/` 下（可再嵌套）。
    ///   整棵树不论嵌套多少层，**只有顶层一个 `work/`**——所有子会话共用它。
    #[serde(default)]
    pub parent: Option<String>,
    /// 目的：这个子会话服务任务链里的哪个节点（顶层会话为空）。
    #[serde(default)]
    pub node: Option<String>,
    /// 目的：这条会话注入哪些**约定文档**（工作根下的相对路径，顺序即注入顺序）。
    /// 约束：只写在工作根上（子会话沿根继承）；建会话时从创建入参或登记处默认解析出**一份具体名单**落盘，
    ///   之后改登记处不影响这条会话——注入是发生过的事实，回放与实时必须产出同一条请求。
    ///   空 = 不注入（省略不落盘）。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub context_docs: Vec<String>,
    /// 目的：这条会话**累计**的模型花费（跨回合、跨压缩；回档不动它——花出去的钱退不回来）。
    /// 约束：只累计供应商**精确**报回的调用（字符估算不进）；由核心线程在会话交回时累加。
    #[serde(default, skip_serializing_if = "UsageTotals::is_empty")]
    pub usage_totals: UsageTotals,
    /// 目的：multi_node 编排的运行快照（运行号 → MultiRun 的 JSON；形状只有 turn 解释）。
    /// 约束：只有发起 multi_node 的父会话有；重启后 turn 据它恢复未结束的节点。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multi_nodes: Option<serde_json::Value>,
    /// 目的：运行态：停止后不再被派发或唤醒；关闭是终态。缺省（active）= 正常运行。
    ///   它与"这一刻在不在跑"（推的 `Working`，短暂不落盘）是两件事：**它是持久事实**，
    ///   重启/回档后照样成立（见 docs/session/session-model.md 二）。
    #[serde(default, skip_serializing_if = "RunState::is_active")]
    pub run: RunState,
}

/// 目的：meta 里省略工作树字段时的默认值（保留既有默认：独立工作树）。
pub fn default_worktree() -> bool {
    true
}

/// 目的：**单份约定文档的注入上限**（字节）：超过只注入开头并提示自行读剩余。
/// 约束：取值对齐主流实现的档位（Codex 的 `project_doc_max_bytes` 默认 32768）；
///   它是注入预算的唯一出处，别处不再各写一份。
pub const CONTEXT_DOC_MAX_BYTES: u64 = 32 * 1024;

/// 目的：一条会话**累计**的模型花费（面板读它显示累计输入 / 输出与缓存命中）。
/// 约束：它是账面事实——不随回档、折叠、压缩变化，只累加供应商精确报回的调用；
///   单位是 token；Anthropic 形状的缓存读/写已在 llm 层并进 `prompt`，这里分开记只为算出命中率。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UsageTotals {
    /// 目的：累计的模型调用次数（含压缩调用）。
    pub calls: u64,
    /// 目的：累计输入 token（含命中缓存与写入缓存的部分）。
    pub prompt: u64,
    /// 目的：累计输出 token。
    pub completion: u64,
    /// 目的：累计**命中**前缀缓存的输入 token。
    pub cache_read: u64,
    /// 目的：累计**写进**前缀缓存的输入 token。
    pub cache_creation: u64,
}

impl UsageTotals {
    /// 目的：serde 的 `skip_serializing_if` 用：全零（还没调用过）时不写进 meta.yaml。
    pub fn is_empty(&self) -> bool {
        *self == UsageTotals::default()
    }

    /// 目的：把一次调用的用量并进来（增量由会话在交回核心线程时给出）。
    pub fn add(&mut self, other: UsageTotals) {
        self.calls += other.calls;
        self.prompt += other.prompt;
        self.completion += other.completion;
        self.cache_read += other.cache_read;
        self.cache_creation += other.cache_creation;
    }
}

/// 目的：会话运行态（**持久**事实，落在 meta.yaml）：派发与唤醒都要先过它。
///   它是"这段工作还该不该继续被驱动"的开关，与"此刻有没有一次生成在跑"分开。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    /// 正常：可以被派发与唤醒。
    #[default]
    Active,
    /// 已停止：一切派发与唤醒都不再启动（在跑的那次已被停下）。用户「继续」回到 Active。
    Stopped,
    /// 已归档：从主列表收起，不再被派发或唤醒（「恢复归档」回到 Active）。
    ///   归档不是终态：删除才是终局。
    Archived,
}

impl RunState {
    pub fn as_str(self) -> &'static str {
        match self {
            RunState::Active => "active",
            RunState::Stopped => "stopped",
            RunState::Archived => "archived",
        }
    }
    /// 目的：serde 的 `skip_serializing_if` 用：缺省态不写进 meta.yaml。
    pub fn is_active(&self) -> bool {
        *self == RunState::Active
    }
}

impl SessionMeta {
    /// 目的：把落盘的执行环境声明与事实换成执行选型（计划、就绪、寻址都读这一份派生值）。
    /// 约束：不落盘；改声明时同一次重算 facts，声明与派生值永远同源。
    pub fn target(&self) -> crate::units::pure::exec_model::api::TargetSpec {
        self.sandbox.target(&self.facts)
    }

    /// 目的：允许被派发 / 唤醒吗？停止与归档都拒绝——**运行态的唯一判据只有这一处**
    ///   （派发入口、代理转达、叫醒都问它，不各写一份）。None = 放行。
    pub fn dispatch_refusal(&self) -> Option<String> {
        match self.run {
            RunState::Active => None,
            RunState::Stopped => Some(format!(
                "会话 {} 已停止：先「继续」再派发（停止期间不接受任何派发或唤醒）",
                self.name
            )),
            RunState::Archived => Some(format!(
                "会话 {} 已归档：先「恢复归档」再派发（归档期间不接受任何派发或唤醒）",
                self.name
            )),
        }
    }
}

/// 目的：历史列表条目。
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct HistoryView {
    pub name: String,
    /// 目的：根 agent 名（界面展示用；会话不再有类型）。
    pub agent: String,
    pub ts: i64,
    pub done: bool,
    /// 目的：这条会话记的执行环境声明（meta.yaml 的 sandbox 段；缺字段按默认 = 本机策略读回）。
    ///   列表视图据此提示"环境已变"——**不拦打开**，记录是用户的。
    #[serde(default)]
    pub sandbox: crate::units::business::sandbox::api::SandboxDecl,
    /// 目的：声明解析出来的事实（哪一侧、guest 名）：列表视图与就绪判定读它，不各自重算。
    #[serde(default)]
    pub facts: crate::units::business::sandbox::api::SandboxFacts,
    /// 目的：归一化后的访问计划（展示用；旧视图缺省为无沙箱）。
    #[serde(default)]
    pub access: crate::units::business::sandbox::api::AccessPlan,
    /// 目的：谁编排的（子会话 = 父会话名）：侧栏据此把子会话缩进挂在父会话下。
    #[serde(default)]
    pub parent: Option<String>,
    /// 目的：这一会话所在**工作区**的 id（整棵树同一个 id）；布局与外部根在工作区记录里。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workspace: Option<String>,
    /// 目的：这条记录指的工作区已不在（侧栏标红、禁止打开）；由 work 视图按工作区记录判定。
    #[serde(default)]
    pub workspace_missing: bool,
    /// 目的：运行态（`active` / `stopped` / `archived`）：侧栏据此标出已停止 / 已归档的会话
    ///   （"这一刻在不在跑"是另一回事，见 `SessionView.running`）。
    pub run: RunState,
}

/// 目的：历史列表里一条 meta 读取 / 解析失败的会话记录（列表跳过它，界面按它提示）。
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct DamagedHistoryView {
    /// 目的：会话目录名。
    pub name: String,
    /// 目的：`meta.yaml` 相对历史根的路径（`/` 分隔，不含机器绝对路径）。
    pub path: String,
    /// 目的：读取或解析 `meta.yaml` 的原始错误文案。
    pub error: String,
}

/// 目的：一条已加载会话的领域记录：不可变 meta 与它派生的列表视图（同一次扫描产出，多个读者共享）。
#[derive(Debug, Clone)]
pub struct SessionRecord {
    /// 目的：按名索引到的、已解析且共享的会话元信息。
    pub meta: Arc<SessionMeta>,
    /// 目的：由同一份 meta 与 done 状态派生的历史列表条目。
    pub view: HistoryView,
}

/// 目的：会话域一次加载的不可变快照：版本、有效条目、损坏条目与按名索引的领域记录。
/// 约束：快照只在会话所有者内部构建与替换；读者拿到的 `Arc` 共享同一份结果，不各自重读或重解析。
#[derive(Debug, Clone, Default)]
pub struct HistorySnapshot {
    /// 目的：会话所有者每次成功写盘或外部对账发现可见变化时单调递增的版本号。
    #[allow(dead_code)]
    pub version: u64,
    /// 目的：公共历史输出（`list` 与 `damaged`）的版本；只有这两份内容变化才递增，供会话域读取端点按 `since` 省略未变化的载荷。
    pub catalog_version: u64,
    /// 目的：有效会话视图（按 `ts` 倒序，与原 `list()` 次序一致）。
    pub list: Vec<HistoryView>,
    /// 目的：meta 读取 / 解析失败且已稳定确认的损坏条目（按目录名排序）。
    pub damaged: Vec<DamagedHistoryView>,
    /// 目的：按会话名（列表视图的 `name`）索引的领域记录。
    pub records: BTreeMap<String, SessionRecord>,
}

impl HistorySnapshot {
    /// 目的：按会话名取共享的领域记录（快照里没有 = `None`，不是重新读盘）。
    pub fn record(&self, name: &str) -> Option<&SessionRecord> {
        self.records.get(name)
    }

    /// 目的：按会话名取共享的已解析 meta。
    pub fn meta(&self, name: &str) -> Option<&SessionMeta> {
        self.records.get(name).map(|r| r.meta.as_ref())
    }
}
