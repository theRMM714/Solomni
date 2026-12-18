//! 目的：内容盘的入站面——落点派生、私有区，以及运行包安装/卸载的磁盘文件面。
//! 管：`ContentPaths` / `ModuleArea` 的落点；`Content` 的私有区与运行包根；`ContentInstall` 的槽位读写。
//! 不管：模块清单、包语义判断与占用判定（catalog::packages / runtime）；安装实现只在 `service.rs`。
//! 联动：组合根与各业务经它取路径；实现只在 `service.rs`。

pub use crate::units::resource::content::domain::paths::{ContentPaths, ModuleArea};
use std::path::{Path, PathBuf};

/// 目的：按产品安装根造一份落点派生器（纯函数，不碰磁盘）。
/// 参数：`install` 产品安装根。
/// 返回：派生器；`modules_data()`、`area(id)`、`runtimes()`。
pub fn paths(install: &Path) -> ContentPaths {
    ContentPaths::at(install)
}

/// 目的：一份运行包安装记录（`install.json`）：安装器知道的事实，不是作者清单。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct InstallRecord {
    /// 目的：安装来源（命令行给的原样字符串：本地路径或 URL）。
    pub source: String,
    /// 目的：安装内容树的 sha256（不含 install.json）；同版本同内容据此判幂等。
    pub sha256: String,
    /// 目的：归档文件的 sha256（目录来源为 None）。
    #[serde(default)]
    pub source_sha256: Option<String>,
    /// 目的：装入时间（unix 秒）。
    pub installed_at: u64,
}

/// 目的：已装槽位（盘上 `data/runtimes/<id>/<version>/` 一条）：只报事实，不判清单语义。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SlotRecord {
    pub id: String,
    pub version: String,
    pub bytes: u64,
    pub files: u32,
    pub record: Option<InstallRecord>,
}

/// 目的：一次已经下载/解包到暂存区、还没换入的运行包。
#[derive(Debug, Clone)]
pub struct Staged {
    /// 目的：包根（`package.yaml` 所在目录，已在暂存区内）。
    pub root: PathBuf,
    /// 目的：这次暂存的临时目录（`discard` / `commit` 用它清场）。
    pub token_dir: PathBuf,
    /// 目的：来源原样字符串。
    pub source: String,
    /// 目的：来源归档的 sha256（目录来源为 None）。
    pub source_sha256: Option<String>,
    /// 目的：安装内容树的 sha256。
    pub sha256: String,
    /// 目的：暂存完成时间（unix 秒），写进 install.json。
    pub installed_at: u64,
    /// 目的：内容树占用字节数。
    pub bytes: u64,
    /// 目的：内容树文件数。
    pub files: u32,
}

/// 目的：内容盘的入站面：落点 + 私有区 + 运行包根。
/// 约束：不把“该不该删 / 能不能装”的判断收进来——只如实报能不能与为什么不能。
pub trait Content: Send + Sync {
    /// 目的：某个模块的私有区落点。
    /// 参数：`id` 模块 id。
    fn area(&self, id: &str) -> ModuleArea;

    /// 目的：确保某个模块的私有区与 `userdata/` 存在（幂等；产品里唯一的载入即写盘）。
    /// 参数：`id` 模块 id。
    /// 返回：`true` = 私有区可用（建成了或本来就在）；`false` = 建不出来（只读挂载 / 权限不足）。
    fn ensure_userdata(&self, id: &str) -> bool;

    /// 目的：运行包目录（产品数据根下的 `data/runtimes`）。
    fn runtimes(&self) -> PathBuf;
}

/// 目的：运行包在盘上的安装 / 卸载文件面——内容盘唯一的主人；包语义与占用判定不在这里。
/// 约束：`slots` 从目录与 install.json 直接扫出，不信台账；写路径只经本 trait（R12）。
pub trait ContentInstall: Send + Sync {
    /// 目的：盘上全部 `<id>/<version>/` 槽位（含没有 install.json 的手工投放）。
    fn slots(&self) -> Result<Vec<SlotRecord>, String>;
    /// 目的：拿安装锁（同一时刻只有一次安装/卸载；guard drop 释放）。
    fn lock_install(&self, wait: std::time::Duration) -> Result<Box<dyn Send>, String>;
    /// 目的：把来源变成暂存区里的一个包根；不解清单语义、不换入。
    /// 参数：`source` 本地目录 / 本地归档 / https URL；`expect_sha256` 给了就校验来源归档文件。
    fn stage(&self, source: &str, expect_sha256: Option<&str>) -> Result<Staged, String>;
    /// 目的：丢弃一次暂存（幂等）。
    fn discard_stage(&self, staged: &Staged) -> Result<(), String>;
    /// 目的：把已经检查过的暂存包换入 `data/runtimes/<id>/<version>/`（写 install.json 后原子 rename）。
    fn commit_stage(&self, staged: &Staged, id: &str, version: &str) -> Result<(), String>;
    /// 目的：移除一个槽位（先原子改名到 .trash 再删）；返回释放的字节数。
    fn remove_slot(&self, id: &str, version: &str) -> Result<u64, String>;
}
