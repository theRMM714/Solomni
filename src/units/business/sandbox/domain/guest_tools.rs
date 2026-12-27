//! 目的：guest-tools 独立工具层的安装清单与版本指针。
//! 管：安装层 manifest 形状、版本号安全校验、当前版本的读写位置、与基础镜像的兼容判定。
//! 不管：工具层怎么构建（provision 的 guest-tools 构建入口）；内核如何强制权限（guest helper）。
//! 联动：sandbox::image::classify_base 把已安装且兼容的 manifest runtimes 并入 GuestImage；session_ops 起 guest 时把兼容工具盘叠到基础盘上。

use crate::kernel::ports::HostProbe;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// 目的：安装层 manifest 的当前 schema。
pub const GUEST_TOOLS_SCHEMA: u32 = 1;
/// 目的：宿主与 guest helper 之间的能力协议版本。
pub const GUEST_TOOLS_PROTOCOL: u32 = 1;
/// 目的：guest-tools 的目录名（虚拟根目录下）。
pub const GUEST_TOOLS_DIR: &str = "tools";
/// 目的：当前版本指针的文件名。
pub const GUEST_TOOLS_CURRENT: &str = "current.json";
/// 目的：安装层 manifest 的文件名。
pub const GUEST_TOOLS_MANIFEST: &str = "guest-tools.json";
/// 目的：叠在基础 rootfs 上的只读 qcow2 层文件名。
pub const GUEST_TOOLS_DISK: &str = "guest-tools.qcow2";

/// 目的：guest-tools 安装清单——能力与兼容约束的唯一事实；channel manifest 里的 per-target entry 遵循同一组字段。
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GuestToolsManifest {
    pub schema: u32,
    pub version: String,
    pub generation: u64,
    pub target: String,
    pub base_abi: String,
    pub protocol: u32,
    pub min_host: String,
    #[serde(default)]
    pub runtimes: Vec<String>,
    #[serde(default)]
    pub path: Vec<String>,
    #[serde(default)]
    pub commands: Vec<String>,
}

impl GuestToolsManifest {
    /// 目的：只把它与当前基础镜像/宿主协议比较；调用方再检查 target。
    pub fn compatible(&self, target: &str) -> bool {
        self.schema == GUEST_TOOLS_SCHEMA
            && self.protocol == GUEST_TOOLS_PROTOCOL
            && self.target == target
    }
}

/// 目的：安装层根目录（虚拟根目录下的 tools/）。
pub fn guest_tools_dir(base: &Path) -> PathBuf {
    base.join(GUEST_TOOLS_DIR)
}

/// 目的：安全地把版本号放进路径；拒绝任何目录成分或空版本。
pub fn safe_version(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= 80
        && version != "."
        && version != ".."
        && version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// 目的：一个版本目录。
pub fn version_dir(base: &Path, version: &str) -> PathBuf {
    guest_tools_dir(base).join(version)
}

/// 目的：当前通过原子切换的版本指针文件。
pub fn current_pointer(base: &Path) -> PathBuf {
    guest_tools_dir(base).join(GUEST_TOOLS_CURRENT)
}

/// 目的：一个版本的安装清单。
pub fn manifest_path(base: &Path, version: &str) -> PathBuf {
    version_dir(base, version).join(GUEST_TOOLS_MANIFEST)
}

/// 目的：一个版本的 qcow2 工具层。
pub fn disk_path(base: &Path, version: &str) -> PathBuf {
    version_dir(base, version).join(GUEST_TOOLS_DISK)
}

/// 目的：读取当前版本指针并返回已安装的 manifest；缺文件/坏 JSON/版本不符都按不在场处理。
/// 约束：不静默筛掉不兼容能力——兼容性由调用方用 target 比较；返回的是原样 manifest。
pub fn installed_guest_tools(base: &Path, probe: &dyn HostProbe) -> Option<GuestToolsManifest> {
    let pointer = current_pointer(base);
    let text = probe.read_text(&pointer)?;
    let pointer: serde_json::Value = serde_json::from_str(&text).ok()?;
    let version = pointer.get("version")?.as_str()?;
    if !safe_version(version) {
        return None;
    }
    let text = probe.read_text(&manifest_path(base, version))?;
    let manifest: GuestToolsManifest = serde_json::from_str(&text).ok()?;
    if manifest.version != version || manifest.schema != GUEST_TOOLS_SCHEMA {
        return None;
    }
    Some(manifest)
}

/// 目的：当前安装并且文件在场的工具层盘；没有 manifest 或无该版本盘则 None。
pub fn installed_guest_tools_disk(base: &Path, probe: &dyn HostProbe) -> Option<PathBuf> {
    let manifest = installed_guest_tools(base, probe)?;
    let disk = disk_path(base, &manifest.version);
    probe.is_file(&disk).then_some(disk)
}
