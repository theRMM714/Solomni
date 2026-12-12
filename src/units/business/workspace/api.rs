//! 目的：工作区单元的入站面——其它单元与呈现层只准用这里（不许碰 `domain` / `ports`）。
//! 管：`Workspace` 用例 trait（记录、共享区寻址、会话树布局，以及建 / 加入 / 清点 / 删工作区）、
//!   席的工作面组装（`seat_benches` 与它的参数对象）、共享区归属规则（`edit_of` / `edit_params` / `scope_from`）、
//!   @ 改写用的引用根（`ref_roots`）、外部根策略（`roots`）。
//! 不管：工作面本身的形状与寻址语义（`mechanism` 契约单元 `workbench`）；版本化用例（`versions`）；落盘机制（`detail/`）。
//! 联动：实现见 `service.rs`；`tools` / `agentloop` 只认 `workbench` 的形状，`turn` 用本面组装每席的工作面。

/// 目的：工作区实体（`workspace.yaml` 的形状）——会话按 `id` 引用工作区，呈现层按它渲染。
#[allow(unused_imports)] // 入站面：记录给调用方与测试取用
pub use crate::units::business::workspace::domain::entity::{WorkSnip, WorkspaceTop};

/// 目的：工作区目录内的布局常量与路径函数（共享区落点、版本库、会话树）——落盘断言与探针只经这里拼。
#[allow(unused_imports)] // 入站面：布局常量给测试与呈现层取用
pub use crate::units::business::workspace::domain::topology;

/// 目的：把会话落盘的策略参数解释成生效归属——值类型与规则在 `permission`，参数形状只在本单元解释。
#[allow(unused_imports)] // 入站面：参数函数给调用方与测试取用
pub use crate::units::business::workspace::domain::scope::{edit_of, edit_params, scope_from};

/// 目的：席的工作面组装入口与它的参数对象——`turn` 取好事实后转调，工作面清单的唯一构造点。
#[allow(unused_imports)] // 入站面：组装函数给调用方与测试取用
pub use crate::units::business::workspace::domain::seats::{
    ModuleDir, SeatFacts, SeatPlan, seat_benches,
};

/// 目的：外部工作区根的策略（判定 / 创建校验 / 加载复检）——建工作区与重开时只经这里取。
#[allow(unused_imports)] // 入站面：策略函数给调用方与测试取用
pub use crate::units::business::workspace::service::roots::{
    ambient, policy, product_root, recheck, resolve,
};

/// 目的：不版本化的工作区策略（共享区可写）——组合根接策略表时与 `versions` 的 versioned 一起接。
#[allow(unused_imports)] // 入站面：策略给组合根取用
pub use crate::units::business::workspace::service::plain::plain_policy;

/// 目的：用户输入里 @ 引用要的根（共享区 + 本会话的路径翻译器）——协作 / 主持人的话用它改写。
/// 参数：`boxes` = 这次工作的每席工作面清单。
/// 约束：private 恒为 None——这些入口没有"自己的沙箱"（与说话人无关的共读文本）。
pub fn ref_roots(
    boxes: &crate::units::business::workbench::api::Benches,
) -> crate::units::business::prompt::api::RefRoots {
    crate::units::business::prompt::api::RefRoots {
        work: boxes.shared.clone(),
        private: None,
        path_codec: boxes.codec.clone(),
    }
}

/// 目的：新建一个工作区的入参（建会话时没指定已存在的工作区：绑了根按根复用 / 按目录名新开，产品内按给名新开）。
/// 约束：`policy` 必须是 `workbench` 登记表里的键；`root` 是外部根（要过 `roots::resolve`）。
#[derive(Debug, Clone, Default)]
pub struct WorkspaceSpec {
    /// 目的：显示名请求；`None` = 取外部根的目录名（此时 `root` 必须有值）。
    /// 约束：只作显示名（可重名），不作标识；产品内工作区必须给（它没有目录名可取）。
    pub name: Option<String>,
    /// 目的：工作台策略 id：决定铺局、围栏要求与共享区可写性。
    pub policy: String,
    /// 目的：外部根；`None` = 共享区在产品内（`data/workspaces/<id>/work`）。
    pub root: Option<std::path::PathBuf>,
}

/// 目的：建工作区时需要的环境事实（校验外部根要它们，本单元不自己去探宿主）。
pub struct PlaceCtx<'a> {
    /// 目的：产品根（规范化后的安装根）：外部根不能与它互相包含。
    pub product: &'a std::path::Path,
    /// 目的：这次要建的会话跑在哪一侧（本机 / 虚拟机）：外部根的判定按它分档。
    pub side: crate::units::pure::exec_model::api::Side,
    /// 目的：宿主探针（规范化、元数据、可写探测）。
    pub probe: &'a dyn crate::kernel::ports::HostProbe,
}

/// 目的：产品默认工作区的**固定 id**——无外部根启动时的稳定复用键。
/// 约束：它没有外部根（共享区在 data/workspaces/default/work/），`by_root` 的复用键只认外部根，
///   所以默认工作区按这个固定 id 复用（`ensure_default`），不靠根反查；id 在 `create` 里被保留，
///   用户同名工作区会自动让位（dedup 成 default-2）。一个产品至多一个默认工作区，策略首建后固定。
pub const DEFAULT_WORKSPACE_ID: &str = "default";

/// 目的：工作区的**用例面**（`service.rs` 实现）：台账（建 / 加入 / 清点 / 删）、记录、共享区，以及挂在它下面的会话树。
/// 约束：出站端口（`WorkspaceStore`）**只由它持有**（R12）；版本化用例在 `versions::api::Versions`。
///   删除只撤工作区自己的东西（授权、目录、台账），**绝不删外部根**；上面还有会话树时拒绝删。
pub trait Workspace: Send + Sync {
    /// 目的：新建一个工作区：写记录、铺目录骨架（可选 `.work`）；`id` 是内部存储键（根目录名 / 给名 + 静默去重后缀），
    ///   `name` 是显示名（给名或根目录名）。
    /// 错误：名字非法 / 策略不在册 / 外部根不合规 / 该根已有工作区（一根一工作区）时如实报错；铺目录失败会先把记录撤掉。
    /// 为什么把策略表当参数传：铺局形状（要不要 `.work`）与策略校验都是工作台策略表的事实，
    ///   而策略表要用版本化用例、版本化用例要用本单元——由调用方（已有策略表的一侧）传进来，
    ///   本单元就不必回指策略表，组合根也不用绕成环。
    fn create(
        &self,
        spec: &WorkspaceSpec,
        place: &PlaceCtx<'_>,
        bench: &dyn crate::units::business::workbench::api::BenchPolicies,
    ) -> Result<WorkspaceTop, String>;
    /// 目的：加入一个已存在的工作区（**外部根相同就复用**：路径文本或落点身份任一相同），不存在则按 `create` 新建；
    ///   产品内工作区没有复用键，每次新建（显示名允许重名，不能按名字认）。
    /// 错误：复用到的工作区策略与入参不一致时如实报错（改策略只能删掉重建）。
    fn ensure(
        &self,
        spec: &WorkspaceSpec,
        place: &PlaceCtx<'_>,
        bench: &dyn crate::units::business::workbench::api::BenchPolicies,
    ) -> Result<WorkspaceTop, String>;
    /// 目的：确保**产品默认工作区**存在（无外部根启动的复用键）：已存在就复用（策略必须一致），否则建一个固定 id 的内部工作区。
    /// 约束：默认工作区共享区在产品内（data/workspaces/default/work/），没有外部根、不进 `by_root` 索引；
    ///   策略首建后固定，要换只能删掉重建（与「一根一工作区」同口径）。一个产品至多一个。
    /// 错误：策略与已有默认工作区不一致；登记或共享区布局建不起来（建一半会撤掉记录）。
    fn ensure_default(
        &self,
        policy: &str,
        bench: &dyn crate::units::business::workbench::api::BenchPolicies,
    ) -> Result<WorkspaceTop, String>;
    /// 目的：按外部根反查工作区（规范化路径文本或落点身份任一相同）——一根一工作区的复用键。
    /// 返回：`None` = 这个根还没有工作区；根取不到落点身份时只按路径文本认。
    fn by_root(&self, root: &std::path::Path) -> Result<Option<WorkspaceTop>, String>;
    /// 目的：改显示名（允许重名）——id 是内部存储键不动，会话按 id 的引用不受影响。
    /// 错误：工作区不存在或名字不合法时如实报错。
    fn rename(&self, workspace: &str, name: &str) -> Result<WorkspaceTop, String>;
    /// 目的：换外部根（目录在产品外被改名 / 移动后接回绑定）：落点身份相同 = 无缝换绑；身份不同须 `confirm` 显式确认。
    /// 约束：一根一工作区（新根已是别的工作区的根时拒绝）；产品内工作区没有外部根可换；
    ///   会话树与版本库都在产品侧，换根只改共享区指向。
    /// 错误：工作区不存在 / 新根不合规 / 新根被占用 / 身份不同且未确认时如实报错。
    fn rebind_root(
        &self,
        workspace: &str,
        root: &std::path::Path,
        place: &PlaceCtx<'_>,
        confirm: bool,
    ) -> Result<WorkspaceTop, String>;
    /// 目的：外部根是否失联（记录还在但目录被移走 / 删除）：清单标记失联态用；共享区操作另会如实报错。
    /// 约束：产品内共享区与记录不存在都回 false（后者是会话级的 workspace_missing）。
    fn root_missing(&self, workspace: &str) -> bool;
    /// 目的：共享区的本机落点路径（寻址用：如「在文件夹显示」）；外部根失联时如实报错。
    fn shared_root(&self, workspace: &str) -> Result<std::path::PathBuf, String>;
    /// 目的：清点全部工作区（按标识稳定排序）——呈现层的工作区清单按它画。
    fn list(&self) -> Result<Vec<WorkspaceTop>, String>;
    /// 目的：删掉一个工作区——上面还有会话树时拒绝；否则撤授权、删目录、销台账。
    /// 错误：工作区不存在或还有树时如实报错。
    fn remove(&self, workspace: &str) -> Result<(), String>;
    /// 目的：读一个工作区的记录（会话按 `meta.workspace.id` 引用它）。
    /// 错误：工作区不存在时如实报错（记录被删 = 会话的工作区已失效）。
    fn top(&self, workspace: &str) -> Result<WorkspaceTop, String>;
    /// 目的：原样落一条工作区记录（不铺目录、不写授权）：把**记录与目录已经对得上**的工作区接回来。
    /// 约束：日常建 / 加入工作区走 `create` / `ensure`；这里只补台账，不给新目录补授权。
    #[allow(dead_code)] // 只有测试装配直接用：生产路径建工作区一律走 create / ensure
    fn record(&self, top: &WorkspaceTop) -> Result<(), String>;
    /// 目的：该工作区的工作台策略 id（围栏要求与共享区可写性都由它决定）。
    fn policy(&self, workspace: &str) -> Result<String, String>;
    /// 目的：反查一棵会话树属于哪个工作区。
    /// 约束：树名就是根会话名，而会话名全局唯一（一个名字只有一个会话目录），所以这层反查成立；
    ///   只给"手上只有树名"的调用面用（版本化的寻址），日常路径都直接带着工作区 id。
    fn tree_top(&self, tree: &str) -> Result<WorkspaceTop, String>;
    /// 目的：该工作区的共享区是不是外部目录（只读记录，不判存在）。
    fn is_external(&self, workspace: &str) -> bool;
    /// 目的：拿住该工作区共享区的**跨会话写闸**；`None` = 产品内共享区（已有按工作区 / 版本库的锁）。
    /// 约束：同一工作区的多棵会话树共用同一把锁；guard 要活到这次操作结束。
    fn shared_lock_path(&self, workspace: &str) -> Result<Option<std::path::PathBuf>, String>;
    /// 目的：界面投喂：把文件写进共享区（文件名由调用方净化）。
    fn write_work(&self, workspace: &str, name: &str, bytes: &[u8]) -> Result<(), String>;
    /// 目的：共享区下是否已有同名文件（上传同名冲突判定）。
    fn work_has(&self, workspace: &str, name: &str) -> bool;
    /// 目的：读共享区（主副本）里一个斜杠相对路径的正文，最多取 `cap` 字节（约定文档注入用它）。
    /// 约束：路径按组件拼，不许空组件 / `.` / `..`，不合法 = `Err`；文件不在或不是普通文件 = `Ok(None)`；
    ///   读不动（权限、IO）如实 `Err`，不静默当成没有。
    fn read_work(&self, workspace: &str, rel: &str, cap: u64) -> Result<Option<WorkSnip>, String>;
    /// 目的：工作区下已有的会话树名（`trees/` 下的目录名）。
    /// 约束：它是"这个工作区上还有没有会话"的唯一判据——删工作区只在这一列为空时允许；
    ///   「加入已有工作区」与侧栏分组也按它说明"这里挂着几棵树"。
    fn trees(&self, workspace: &str) -> Result<Vec<String>, String>;
    /// 目的：铺一棵会话树：`trees/<树>/` 与每个 agent 的私有沙箱。
    /// 约束：共享区 / 版本库 / 过滤规则属于工作区（建工作区时已铺好，这里不重复）；
    ///   只落目录，不产生会话 / 通道 / guest——建工作的唯一入口在 `work`。
    fn ensure_layout(&self, workspace: &str, tree: &str, agents: &[String]) -> Result<(), String>;
    /// 目的：撤销一次失败的铺树：只删本产品刚建出的空沙箱与空树目录。
    /// 约束：调用方只在会话**从未落盘**时调用；共享区里的用户文件绝不因为一次失败的创建被删。
    fn discard_layout(&self, workspace: &str, tree: &str, agents: &[String]) -> Result<(), String>;
    /// 目的：一棵树的寻址根（共享区 / 树根 / 各 agent 私沙 / 版本库）：布局机制在适配层。
    fn roots(
        &self,
        workspace: &str,
        tree: &str,
        agents: &[String],
    ) -> Result<crate::units::business::workbench::api::WorkRoots, String>;
    /// 目的：列出这棵树可引用的文件（共享区与各 agent 沙箱；相对路径、/ 分隔、排序稳定）。
    fn files(
        &self,
        workspace: &str,
        tree: &str,
        agents: &[String],
    ) -> Result<crate::units::business::workbench::api::WorkFiles, String>;
    /// 目的：统计这棵树的用量（共享区 + 各 agent 沙箱的文件数与总字节）：删除前如实交代用。
    fn usage(
        &self,
        workspace: &str,
        tree: &str,
        agents: &[String],
    ) -> Result<crate::units::business::workbench::api::WorkUsage, String>;
}
