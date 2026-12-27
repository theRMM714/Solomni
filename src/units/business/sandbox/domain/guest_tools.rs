//! 目的：guest-tools 独立工具层的安装清单与版本指针。
//! 管：安装层 manifest 形状、版本号安全校验、当前版本的读写位置、与基础镜像的兼容判定。
//! 不管：工具层怎么构建（provision 的 guest-tools 构建入口）；内核如何强制权限（guest helper）。
//! 联动：sandbox::image::classify_base 把已安装且兼容的 manifest runtimes 并入 GuestImage；session_ops 起 guest 时把兼容工具盘叠到基础盘上。

use crate::kernel::ports::HostProbe;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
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

/// 目的：固定频道地址上的小 manifest——声明 guest 基础虚拟根、guest-tools 与 solomni-mini 的当前发布；
///  各部件仍按自己的 hash / 兼容约束筛选，发版 workflow 只改自己那一段。
#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GuestToolsChannel {
    pub schema: u32,
    /// 目的：每次发布递增的频道代数；宿主用它判“有没有新版本”，不按版本字符串猜。
    pub generation: u64,
    #[serde(default)]
    pub targets: BTreeMap<String, GuestToolsChannelTarget>,
    /// 目的：基础虚拟根（key = guest 名，如 debian-13）；sha256 是发布 tar.xz 的内容校验。
    #[serde(default)]
    pub guests: BTreeMap<String, ChannelArtifact>,
    /// 目的：独立 Linux solomni-mini（key = target，如 linux-x86_64）；sha256 是其中的 solomni 可执行文件。
    #[serde(default)]
    pub solomni_mini: BTreeMap<String, ChannelArtifact>,
}

/// 目的：频道中基础虚拟根 / solomni-mini 的发布事实；下载与本地 hash 对账都用同一组字段。
#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ChannelArtifact {
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
    /// 目的：可执行文件自身（解包后）的 sha256；solomni-mini 用来对账本地 guest-cli，基础镜像留空。
    #[serde(default)]
    pub binary_sha256: String,
}

#[allow(dead_code)]
impl ChannelArtifact {
    /// 目的：字段完整且 hash 是 64 位十六进制、size 非零，才是可用的更新候选。
    pub fn valid(&self) -> bool {
        safe_version(&self.version)
            && !self.url.trim().is_empty()
            && self.size > 0
            && self.sha256.len() == 64
            && self.sha256.bytes().all(|b| b.is_ascii_hexdigit())
            && (self.binary_sha256.is_empty()
                || (self.binary_sha256.len() == 64
                    && self.binary_sha256.bytes().all(|b| b.is_ascii_hexdigit())))
    }
}

/// 目的：频道里一个 target 的一条发布——版本、下载地址、字节校验与兼容约束都在这里。
#[allow(dead_code)]
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GuestToolsChannelTarget {
    pub version: String,
    pub url: String,
    pub sha256: String,
    pub size: u64,
    pub base_abi: String,
    pub protocol: u32,
    pub min_host: String,
    /// 目的：同一版本的安装清单（runtimes / path / target 事实）；与 qcow2 一起用各自的 hash pin 住。
    #[serde(default)]
    pub manifest_url: String,
    #[serde(default)]
    pub manifest_sha256: String,
}

#[allow(dead_code)]
impl GuestToolsChannel {
    /// 目的：从频道里取一个可用于当前 (target, base ABI, host) 的候选——结构、协议、ABI、宿主版本全满足才算。
    pub fn compatible_target(
        &self,
        target: &str,
        base_abi: &str,
        host_version: &str,
    ) -> Option<&GuestToolsChannelTarget> {
        if self.schema != GUEST_TOOLS_SCHEMA {
            return None;
        }
        let entry = self.targets.get(target)?;
        if entry.protocol != GUEST_TOOLS_PROTOCOL || entry.base_abi != base_abi {
            return None;
        }
        if !safe_version(&entry.version) || entry.url.trim().is_empty() || entry.size == 0 {
            return None;
        }
        if entry.manifest_url.trim().is_empty()
            || entry.manifest_sha256.len() != 64
            || !entry.manifest_sha256.bytes().all(|b| b.is_ascii_hexdigit())
        {
            return None;
        }
        if entry.sha256.len() != 64 || !entry.sha256.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        version_at_least(host_version, &entry.min_host).then_some(entry)
    }

    /// 目的：当前 guest 的基础虚拟根频道候选；hash / size / version 不完整时不返回。
    pub fn guest_target(&self, guest: &str) -> Option<&ChannelArtifact> {
        if self.schema != GUEST_TOOLS_SCHEMA {
            return None;
        }
        self.guests.get(guest).filter(|a| a.valid())
    }

    /// 目的：当前目标的 solomni-mini 频道候选；hash / size / version 不完整时不返回。
    pub fn solomni_mini_target(&self, target: &str) -> Option<&ChannelArtifact> {
        if self.schema != GUEST_TOOLS_SCHEMA {
            return None;
        }
        self.solomni_mini.get(target).filter(|a| a.valid())
    }
}

/// 目的：判断宿主版本是否达到 manifest 的 min_host；只认可点分的十进制版本。
#[allow(dead_code)]
pub fn version_at_least(host: &str, min: &str) -> bool {
    fn parts(v: &str) -> Option<Vec<u64>> {
        let mut out = Vec::new();
        for p in v.split('.') {
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            out.push(p.parse().ok()?);
        }
        (!out.is_empty()).then_some(out)
    }
    let (Some(mut h), Some(mut n)) = (parts(host), parts(min)) else {
        return false;
    };
    let len = h.len().max(n.len());
    h.resize(len, 0);
    n.resize(len, 0);
    h >= n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channel() -> GuestToolsChannel {
        GuestToolsChannel {
            schema: GUEST_TOOLS_SCHEMA,
            generation: 7,
            guests: BTreeMap::new(),
            solomni_mini: BTreeMap::new(),
            targets: BTreeMap::from([(
                "linux-x86_64".to_string(),
                GuestToolsChannelTarget {
                    version: "0.1.0-abc".to_string(),
                    url: "https://example.invalid/tools.qcow2".to_string(),
                    sha256: "a".repeat(64),
                    size: 10,
                    base_abi: "debian-13".to_string(),
                    protocol: GUEST_TOOLS_PROTOCOL,
                    min_host: "0.1.0".to_string(),
                    manifest_url: "https://example.invalid/guest-tools.json".to_string(),
                    manifest_sha256: "b".repeat(64),
                },
            )]),
        }
    }

    #[test]
    fn channel_filters_incompatible_targets_and_requires_host_min() {
        let mut c = channel();
        assert!(
            c.compatible_target("linux-x86_64", "debian-13", "0.1.0")
                .is_some()
        );
        assert!(
            c.compatible_target("linux-aarch64", "debian-13", "0.1.0")
                .is_none()
        );
        assert!(
            c.compatible_target("linux-x86_64", "debian-12", "0.1.0")
                .is_none()
        );
        assert!(
            c.compatible_target("linux-x86_64", "debian-13", "0")
                .is_none()
        );
        c.targets.get_mut("linux-x86_64").unwrap().min_host = "9.0.0".to_string();
        assert!(
            c.compatible_target("linux-x86_64", "debian-13", "0.1.0")
                .is_none()
        );
        assert!(version_at_least("0.10.0", "0.9.9"));
        assert!(!version_at_least("0.1.x", "0.1.0"));
    }

    #[test]
    fn channel_rejects_a_bare_or_malformed_hash() {
        let mut c = channel();
        c.targets.get_mut("linux-x86_64").unwrap().sha256 = "abc".to_string();
        assert!(
            c.compatible_target("linux-x86_64", "debian-13", "0.1.0")
                .is_none()
        );
    }

    #[test]
    fn channel_exposes_guest_and_mini_artifacts_only_when_hashes_are_well_formed() {
        let mut c = channel();
        c.guests.insert(
            "debian-13".to_string(),
            ChannelArtifact {
                version: "debian-13-20261217-2695".to_string(),
                url: "https://example.invalid/guest.tar.xz".to_string(),
                sha256: "c".repeat(64),
                size: 100,
                binary_sha256: String::new(),
            },
        );
        c.solomni_mini.insert(
            "linux-x86_64".to_string(),
            ChannelArtifact {
                version: "0.1.0-abc".to_string(),
                url: "https://example.invalid/mini.tar.gz".to_string(),
                sha256: "d".repeat(64),
                size: 20,
                binary_sha256: "e".repeat(64),
            },
        );
        assert_eq!(c.guest_target("debian-13").unwrap().size, 100);
        assert_eq!(
            c.solomni_mini_target("linux-x86_64").unwrap().binary_sha256,
            "e".repeat(64)
        );
        c.solomni_mini
            .get_mut("linux-x86_64")
            .unwrap()
            .binary_sha256 = "not-a-hash".to_string();
        assert!(c.solomni_mini_target("linux-x86_64").is_none());
    }
}
