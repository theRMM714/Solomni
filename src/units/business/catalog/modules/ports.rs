//! 目的：模块子业务的出站端口。
//! 管：`ModuleSource`（清单来源与目录戳）、`ModuleStateStore`（启停覆盖落盘）、`ModuleTrustStore`（安装信任落盘）。
//! 不管：目录遍历、目录戳的算法与解析机制（在 `detail/`）；有效值判定与扫描复用策略（在 `service.rs`）。
//! 联动：都只由 `service.rs` 持有（R12）；实现见 `detail/`。
use crate::units::business::catalog::modules::domain::module::Roster;
use crate::units::business::catalog::modules::domain::trust::ModuleTrust;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::Path;
use std::path::PathBuf;
use std::time::SystemTime;

/// 目的：清单来源的**目录戳**：只凭目录元数据（条目名、是否目录、各 `module.yaml` 的修改时间与长度）判断"自上次扫描以来有没有变"，不读任何文件内容。
/// 约束：戳相等 ⇒ 上次的 `scan()` 结果仍可复用；戳不同 ⇒ 必须重扫。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceStamp(Vec<StampEntry>);

/// 目的：目录戳里的一条：一个顶层条目的名字、是否目录，以及它里面 `module.yaml` 的（修改时间，长度）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StampEntry {
    /// 目的：条目名（模块目录名）。
    pub name: String,
    /// 目的：这条是不是目录（非目录的条目不进清单，但要参与比较）。
    pub dir: bool,
    /// 目的：`module.yaml` 的（修改时间，长度）；不是目录或没有这个文件 = `None`。
    pub manifest: Option<(SystemTime, u64)>,
}

impl SourceStamp {
    /// 目的：按条目造一枚戳；条目按名字排好序再给（来源的实现负责排序，比较才是稳定的）。
    pub fn of(entries: Vec<StampEntry>) -> Self {
        SourceStamp(entries)
    }
}

/// 目的：模块清单来源端口。**只有 `service.rs` 持有它**（R12）。
pub trait ModuleSource {
    /// 目的：重扫目录，给出合法模块与拒收原因。
    fn scan(&self) -> Roster;
    /// 目的：目录戳——便宜的变化判据（只读目录元数据，不读文件内容）；戳未变时 `scan()` 的结果可复用。
    fn stamp(&self) -> SourceStamp;
    /// 目的：清单目录的变更订阅根（只读提示；不提供则仅靠周期对账）。
    fn watch_roots(&self) -> Vec<PathBuf> {
        Vec::new()
    }
}

/// 目的：启停覆盖的落盘端口（`.home/modules.yaml`）。**只有 `service.rs` 持有它**（R12）。
pub trait ModuleStateStore: Send + Sync {
    /// 目的：读一份覆盖；文件不存在 = 空。
    fn load(
        &self,
    ) -> Result<crate::units::business::catalog::modules::domain::state::EnabledState, String>;
    /// 目的：写一份覆盖。
    fn save(
        &self,
        state: &crate::units::business::catalog::modules::domain::state::EnabledState,
    ) -> Result<(), String>;
    /// 目的：状态文件所在目录的变更订阅根（内存替身可空）。
    fn watch_roots(&self) -> Vec<PathBuf> {
        Vec::new()
    }
}

/// 目的：第三方模块安装信任的落盘端口（`.home/modules-trust.yaml`）。**只有 `service.rs` 持有它**（R12）。
pub trait ModuleTrustStore: Send + Sync {
    /// 目的：读一份信任记录；文件不存在 = 空。
    fn load(&self) -> Result<ModuleTrust, String>;
    /// 目的：写一份信任记录。
    fn save(&self, state: &ModuleTrust) -> Result<(), String>;
    /// 目的：信任文件所在目录的变更订阅根（内存替身可空）。
    fn watch_roots(&self) -> Vec<PathBuf> {
        Vec::new()
    }
}

/// 目的：模块配置（非秘密值）的落盘端口——`<userdata>/config.json`。**只有 `service.rs` 持有它**（R12）。
///   约束：只存用户显式设过的、与缺省值不同的非秘密字段；秘密值永不经过这里。
pub trait ConfigStore: Send + Sync {
    /// 目的：读一份覆盖值；文件不存在 = `None`。
    fn load(&self, dir: &Path) -> Result<Option<BTreeMap<String, Value>>, String>;
    /// 目的：原子写一份覆盖值（临时文件 + rename）。
    fn save(&self, dir: &Path, values: &BTreeMap<String, Value>) -> Result<(), String>;
    /// 目的：删除覆盖值（回到全缺省）。
    fn remove(&self, dir: &Path) -> Result<(), String>;
}
