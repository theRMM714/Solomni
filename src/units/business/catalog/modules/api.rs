//! 目的：模块子业务的入站面——契约类型与只读/用例两个 trait。
//! 管：`ModulesOps`（只读清单事实与启停有效值）与 `Modules`（用例）两个 trait，清单视图 `RosterView`，以及契约类型与入口判定的重导出。
//! 不管：参数声明的形状（在 `registry_model`）、清单来源机制与端口（在 `ports.rs` / `detail/`）、消费方怎么使用这些事实。
//! 联动：实现见 `service.rs`；其它单元与呈现层只经这里引用模块事实（R1）；启停语义见 docs/modules/README.md。

#[allow(unused_imports)]
pub use crate::units::business::catalog::modules::domain::config::{
    ConfigDecl, ConfigField, ConfigGroup, ConfigType, ShowIf, check_value, declared_values,
    merge_values, strip_defaults,
};
pub use crate::units::business::catalog::modules::domain::entry::{
    EntryProblem, MissingEntry, missing_entries_for, runs_on_target,
};
#[allow(unused_imports)]
// 目的：入口候选只有用例在核（bin 本体只经 missing_entries_for 用它）。
pub use crate::units::business::catalog::modules::domain::module::{
    BuildDecl, FS_READ_DOMAINS, FS_WRITE_DOMAINS, FsPerms, Module, ModuleManifest, NET_MODES,
    OperationDecl, Permissions, RUN_MODES, Roster, ServiceDecl, ToolDecl, check_build,
    check_config, check_module_id, check_permissions, check_runtimes, check_services, check_tools,
    check_version, entry_candidates, local_entry,
};

/// 目的：清单的只读视图：清单事实 + 每个可用模块及其服务的**有效**启停，一次取齐（消费方不必再逐个往返）。
/// 约束：`switches` 与 `roster.modules` 一一对应、顺序一致；启停有效值与 `module_enabled` / `service_enabled` 同一个判据。
#[derive(Debug, Clone)]
pub struct RosterView {
    /// 目的：清单事实（可用 / 待信任 / 拒收）。
    pub roster: Roster,
    /// 目的：可用模块的启停，顺序与 `roster.modules` 一致。
    pub switches: Vec<ModuleSwitch>,
}

/// 目的：一个模块的启停：模块本身与它声明的每个服务的有效值（模块停用 ⇒ 服务一律 false）。
#[derive(Debug, Clone)]
pub struct ModuleSwitch {
    /// 目的：模块 id。
    pub id: String,
    /// 目的：模块的**有效**启用（用户覆盖 ?? 作者默认）。
    pub enabled: bool,
    /// 目的：服务名 → **有效**启用（模块停用 ⇒ false；否则用户覆盖 ?? 作者默认）。只含模块声明的服务。
    pub services: std::collections::BTreeMap<String, bool>,
}

/// 目的：模块领域状态——同一份快照版本下的清单、信任划分、启停与错误态。
#[derive(Debug, Clone)]
pub struct ModulesStateView {
    /// 目的：清单 / 启停 / 信任 / 错误态的共享快照版本。
    pub version: u64,
    /// 目的：已按信任划分的清单（可用 / 待信任 / 拒收）。
    pub roster: Roster,
    /// 目的：可用模块的启停，顺序与 `roster.modules` 一致。
    pub switches: Vec<ModuleSwitch>,
    /// 目的：稳定窗口后的状态 / 信任 / 配置非法错误态。
    pub error: Option<String>,
    /// 目的：同一快照内各声明配置模块的原始覆盖（非秘密）；配置读取与版本绑定同源。
    pub configs:
        std::collections::BTreeMap<String, std::collections::BTreeMap<String, serde_json::Value>>,
}

/// 目的：版本冲突的稳定机器码：业务错误以固定前缀携带，HTTP 信封转成 `code`；前端只认码，不解析中文文案。
pub const VERSION_CONFLICT_CODE: &str = "version_conflict";
const VERSION_CONFLICT_MARKER: &str = "[version_conflict] ";

/// 目的：构造带稳定冲突标记的错误文本（调用方写失败 / 旧的 expected_version）。
pub fn version_conflict(message: impl AsRef<str>) -> String {
    format!("{VERSION_CONFLICT_MARKER}{}", message.as_ref())
}

/// 目的：从错误文本剥离冲突标记；不是版本冲突 = None。
pub fn version_conflict_message(error: &str) -> Option<&str> {
    error.strip_prefix(VERSION_CONFLICT_MARKER)
}

/// 目的：模块公地的只读面（呈现层与消费方）——清单事实与启停有效值。
pub trait ModulesOps: Send + Sync {
    /// 目的：模块公地的清单事实（合法模块 + 拒收原因）。
    fn roster(&self) -> Result<Roster, String>;
    /// 目的：清单视图——清单事实与每个可用模块 / 服务的有效启停一次取齐。
    fn roster_view(&self) -> Result<RosterView, String>;
    /// 目的：模块的**有效**启用（用户覆盖 ?? 作者默认；不存在 = false）。
    fn module_enabled(&self, id: &str) -> Result<bool, String>;
    /// 目的：模块配置的有效值（缺省值 + 用户覆盖；不含秘密字段）。没有声明配置 = 报错。
    fn config_values(
        &self,
        id: &str,
    ) -> Result<std::collections::BTreeMap<String, serde_json::Value>, String>;
    /// 目的：模块快照版本（写动作 expected_version 基准与前端增量同步用）。
    fn version(&self) -> u64 {
        0
    }
    /// 目的：模块稳定窗口后的错误态。
    fn load_error(&self) -> Option<String> {
        None
    }
    /// 目的：同一快照版本下的模块领域状态。
    fn state(&self) -> Result<ModulesStateView, String> {
        let view = self.roster_view()?;
        Ok(ModulesStateView {
            version: self.version(),
            roster: view.roster,
            switches: view.switches,
            error: self.load_error(),
            configs: std::collections::BTreeMap::new(),
        })
    }
}

/// 目的：模块子业务的用例面（`service.rs` 实现）——别的单元要清单事实或启停写面，走这里。
pub trait Modules: Send + Sync {
    /// 目的：模块公地：合法模块 + 拒收原因（清单即事实；来源目录有变才重扫，未变复用上次扫描结果）。
    fn roster(&self) -> Roster;
    /// 目的：清单视图——清单事实与每个可用模块 / 服务的有效启停一次取齐。
    fn roster_view(&self) -> RosterView;
    /// 目的：模块的**有效**启用（用户覆盖 ?? 作者默认；不存在 = false）。
    fn module_enabled(&self, id: &str) -> bool;
    /// 目的：服务的**有效**启用（模块停用 ⇒ false；覆盖 ?? 作者默认）。
    fn service_enabled(&self, module: &str, service: &str) -> bool;
    /// 目的：写入模块启用覆盖（落盘）；模块不存在 = 报错。
    fn set_module_enabled(&self, expected_version: u64, id: &str, on: bool) -> Result<(), String>;
    /// 目的：写入服务启用覆盖（落盘）；模块或服务不存在 = 报错。
    fn set_service_enabled(
        &self,
        expected_version: u64,
        module: &str,
        service: &str,
        on: bool,
    ) -> Result<(), String>;
    /// 目的：模块配置的有效值（缺省值 + 用户覆盖；不含秘密字段）。没有声明配置 = 报错。
    fn config_values(
        &self,
        id: &str,
    ) -> Result<std::collections::BTreeMap<String, serde_json::Value>, String>;
    /// 目的：保存非秘密配置覆盖（只写与缺省值不同的项）；模块不存在或值不合法 = 报错。
    fn save_config(
        &self,
        expected_version: u64,
        id: &str,
        values: &std::collections::BTreeMap<String, serde_json::Value>,
    ) -> Result<(), String>;
    /// 目的：清掉非秘密配置覆盖（回到全缺省）；秘密值由调用方另行清理。
    fn reset_config(&self, expected_version: u64, id: &str) -> Result<(), String>;
    /// 目的：把**当前这一版**的第三方模块记为已信任（落盘）；随包模块本来可信，调用是幂等成功。
    fn trust_module(&self, expected_version: u64, id: &str) -> Result<(), String>;
    /// 目的：撤销第三方模块的信任（落盘）；随包模块不能撤销。
    fn untrust_module(&self, expected_version: u64, id: &str) -> Result<(), String>;
    /// 目的：模块快照版本。
    fn version(&self) -> u64 {
        0
    }
    /// 目的：稳定窗口后的状态 / 信任文件非法错误态。
    fn load_error(&self) -> Option<String> {
        None
    }
    /// 目的：同一快照版本下的模块领域状态。
    fn state_view(&self) -> ModulesStateView {
        let view = self.roster_view();
        ModulesStateView {
            version: self.version(),
            roster: view.roster,
            switches: view.switches,
            error: self.load_error(),
            configs: std::collections::BTreeMap::new(),
        }
    }
}
/// 目的：模块源码根（安装根下的 `modules/`）——模块的源码与它自己的构建产物都在各自目录里。
/// 参数：`install` = 产品安装根。
/// 返回：模块源码根；某个模块的构建产物在 `<根>/<id>/build`。
/// 约束：模块私有数据不在这里（在数据根的 `data/modules/<id>/userdata`，归 `content`）。
pub fn source_dir(install: &std::path::Path) -> std::path::PathBuf {
    crate::units::pure::layout::api::modules_src(install)
}

/// 目的：模块 id 不得占用的非命令类保留词（动作 id 前缀 `module.`）。
pub fn reserved_names() -> Vec<String> {
    vec!["module".to_string()]
}

/// 目的：本单元拥有的 命令声明（`commands.yaml`）；组合根的 `catalog` 显式收取后拼进 `CommandBook`。
pub fn commands() -> Result<Vec<solomni_cli::Command>, String> {
    let book = solomni_cli::CommandBook::from_yaml(include_str!("commands.yaml"))
        .map_err(|e| format!("catalog/modules 的 命令声明非法：{e}"))?;
    Ok(book.commands().to_vec())
}
