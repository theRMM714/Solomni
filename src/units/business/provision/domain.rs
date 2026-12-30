//! 目的：provision 的领域模型与纯规则——清单行、宿主筛选、安装身份与 pin 解析。
//! 管：Dep / ToolchainSpec / GuestProfile 类型，内嵌 dependencies.yaml 与 links.yaml 的解析，
//!   路径落点（under）、宿主筛选（for_host）、安装身份指纹（install_identity）与宿主工具位置（tool_location）。
//! 不管：网络、磁盘与进程（在 detail）；装什么、按什么顺序装（在 service）。
//! 联动：service 与 detail 都只读这里的类型与纯函数。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 清单与台账在构建期嵌进二进制：分发的二进制不依赖仓库里的文件，读到的仍是同一份真相。
const DEPS_YAML: &str = include_str!("../../../../dependencies.yaml");
const LINKS_YAML: &str = include_str!("../../../../links.yaml");

#[derive(Debug, Clone, Deserialize)]
struct DepsFile {
    deps: Vec<Dep>,
}

/// 目的：缺省安装方式——解归档。
pub(crate) fn default_kind() -> String {
    "archive".to_string()
}

/// 目的：一条依赖——它是什么、装到哪、怎么判在场、从哪来、怎么装。
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct Dep {
    pub id: String,
    pub os: String,
    pub arch: String,
    pub install: String,
    pub probe: String,
    pub source: String,
    /// 目的：安装方式：archive（默认，解归档）/ appimage / file（单文件直下）/ guest-rootfs（多步构造）/
    ///   toolchain（基础工具链：装进 .tools/toolchains 并登记 active.json）。
    #[serde(default = "default_kind")]
    pub kind: String,
    /// 目的：归属的虚拟根名（只有 guest 类条目有）；一个虚拟根可以由多条条目共同装。
    #[serde(default)]
    pub guest: Option<String>,
    /// 目的：kind: toolchain 的载荷；缺了就是清单写错（安装时如实拒绝，不猜版本或布局）。
    #[serde(default)]
    pub toolchain: Option<ToolchainSpec>,
    /// 目的：Linux 虚拟根构造用的发行版族（只有 guest-rootfs 有）；没有声明 = 没有构造配方。
    #[serde(default)]
    pub family: Option<String>,
    /// 目的：解包时剥掉归档里的前 N 段目录（便携包常带一层包装目录）；缺省 0。
    #[serde(default)]
    pub strip: usize,
    #[serde(default)]
    pub size_mb: u64,
    /// 目的：这条依赖的归档 / 单文件 sha256（64 位十六进制）——**与它守护的那条连接写在同一条**：
    ///   自托管 release 资产写在这里，链接类源写在 `links.yaml` 的 `<键>.sha256`。
    ///   空 = 没 pin（`latest` 这种会随上游滚动的源只能这样），如实不校验，不假装验过。
    #[serde(default)]
    pub sha256: String,
    #[serde(default)]
    pub note: String,
}

/// 目的：基础工具链条目的载荷（kind: toolchain）——装哪个工具、什么版本、哪些 bin 目录进 active.json。
#[derive(Debug, Clone, Deserialize, PartialEq, Eq)]
pub struct ToolchainSpec {
    /// 目的：active.json 的工具 id（python / node / cc / pwsh）。
    pub tool: String,
    /// 目的：安装布局与 active.json 里的版本（Zig 是 Zig 的版本，MinGW 是 GCC 的版本）。
    pub version: String,
    /// 目的：宿主目标名（与 install 路径同一套写法）；安装时与当前宿主比对，不符即拒绝。
    #[serde(default)]
    pub target: Option<String>,
    /// 目的：相对安装目录的 bin 目录（按顺序写进 active.json；启动期把它们前置到 PATH）。
    #[serde(default)]
    pub bins: Vec<String>,
    /// 目的：装完是否写 cc / gcc / g++ / clang 包装——Zig 包用它把 zig cc 装成常规编译器名。
    #[serde(default)]
    pub wrappers: bool,
    /// 目的：Node 工具链还要用自带 npm 装的 TypeScript 固定版本（空 = 不装）。
    #[serde(default)]
    pub typescript: Option<String>,
}

/// 目的：解析内嵌的依赖清单。
pub fn deps() -> Result<Vec<Dep>, String> {
    let parsed: DepsFile =
        yaml_serde::from_str(DEPS_YAML).map_err(|e| format!("dependencies.yaml 非法：{}", e))?;
    Ok(parsed.deps)
}

/// 目的：解析内嵌的下载源台账（扁平的 键: https://…）。
pub fn links() -> Result<BTreeMap<String, String>, String> {
    yaml_serde::from_str(LINKS_YAML).map_err(|e| format!("links.yaml 非法：{}", e))
}

/// 目的：把 source 解析成可下载的 URL——`release:<tag>/<资产名>` 走自托管包，其余按 links.yaml 的键。
pub fn source_url(source: &str, links: &BTreeMap<String, String>) -> Result<String, String> {
    if let Some(asset) = source.strip_prefix("release:") {
        // 优先用调用方给的台账（用例注入本地源）；生产传的就是内嵌那份，结果一致。
        let base = links
            .get("release.base")
            .cloned()
            .or_else(|| link("release.base"))
            .ok_or_else(|| "links.yaml 缺 release.base".to_string())?;
        return Ok(format!("{}/{}", base.trim_end_matches('/'), asset));
    }
    links
        .get(source)
        .cloned()
        .ok_or_else(|| format!("links.yaml 里没有这个键：{}", source))
}

/// 目的：按台账键取 URL——Rust 侧与 Node 侧读同一份台账；这里也是台账消费点（T0 扫 `link("键")`）。
pub(crate) fn link(key: &str) -> Option<String> {
    links().ok().and_then(|m| m.get(key).cloned())
}

/// 目的：按组件把清单里的相对路径落到产品根下（不用字符串拼分隔符）。
pub(crate) fn under(root: &Path, rel: &str) -> PathBuf {
    let mut out = root.to_path_buf();
    for seg in rel.split('/').filter(|s| !s.is_empty()) {
        out.push(seg);
    }
    out
}
/// 目的：一个虚拟根画像里我们要的几项（id / os / arch / runtimes）。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct GuestProfile {
    pub id: Option<String>,
    pub os: Option<String>,
    pub arch: Option<String>,
    /// 目的：画像里声明的运行能力（内联列表 `runtimes: [python, node, cc, gcc]`；缺画像 = 空）。
    pub runtimes: Vec<String>,
}
/// 目的：本机（os/arch）要用的依赖清单（含 `any`）。
pub fn for_host(deps: &[Dep], os: &str, arch: &str) -> Vec<Dep> {
    deps.iter()
        .filter(|d| (d.os == os || d.os == "any") && (d.arch == arch || d.arch == "any"))
        .cloned()
        .collect()
}

/// 目的：宿主目标名——与清单 `toolchain.target`、安装布局同一套写法（windows-x86_64 等）。
pub(crate) fn host_target() -> String {
    format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
}

/// 目的：这条依赖是不是基础工具链（运行前提：每次启动都要读 active.json）。
pub(crate) fn is_toolchain(dep: &Dep) -> bool {
    dep.kind == "toolchain"
}
/// 目的：安装身份的模式版本——安装布局或判定口径变了就加一，让所有旧安装自动算作过期。
const INSTALL_SCHEMA: u32 = 1;

/// 目的：一条依赖「装出来是什么」——安装目录与探针，都相对产品根、用 `/` 书写。
/// 约束：落点是**位置**不是内容：同一份东西换个位置装，身份不变（见 install_identity）。
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Placement {
    pub install: String,
    pub probe: String,
}

/// 目的：从清单条目取落点。
pub fn placement_of(dep: &Dep) -> Placement {
    Placement {
        install: dep.install.clone(),
        probe: dep.probe.clone(),
    }
}

/// 目的：台账里的一条记录——装的是哪份内容（身份）+ 装在哪（落点），两件事分开存。
/// 约束：判「装好了」只看身份与探针在场；位置变了只搬家，内容变了才重装。
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub identity: String,
    pub placement: Placement,
}

/// 目的：一条依赖「按当前清单装出来应该是什么」的指纹：清单字段 + pin 的 sha256 + 工具链载荷。
/// 约束：纯函数，不碰网络与磁盘；pin 与校验闸用同一个来源（`dep.sha256` 或 `links.yaml` 的 `<source>.sha256`）；
///   不含安装目录与探针——位置不是内容，换了位置不该触发重下。
pub(crate) fn install_identity(dep: &Dep) -> String {
    let pin = pinned_sha256(dep, &links().unwrap_or_default()).unwrap_or_default();
    let tool = dep
        .toolchain
        .as_ref()
        .map(|t| {
            let ts = t
                .typescript
                .as_deref()
                .map(|v| format!("|typescript={v}"))
                .unwrap_or_default();
            format!(
                "{}|{}|{}|{}|{}{}",
                t.tool,
                t.version,
                t.target.clone().unwrap_or_default(),
                t.bins.join(","),
                t.wrappers,
                ts
            )
        })
        .unwrap_or_default();
    let material = format!(
        "schema={}\nid={}\nkind={}\nsource={}\npin={}\nguest={}\nfamily={}\nsize={}\ntoolchain={}\n",
        INSTALL_SCHEMA,
        dep.id,
        dep.kind,
        dep.source,
        pin,
        dep.guest.clone().unwrap_or_default(),
        dep.family.clone().unwrap_or_default(),
        dep.size_mb,
        tool
    );
    crate::kernel::api::hash::content_hash(material.as_bytes())
}

/// 目的：一个宿主工具的位置事实——登记值优先，其次本机清单里**已装好**那条的绝对路径（probe 相对产品根）。
/// 约束：生产与测试替身共用这一份，免得"判据一套、替身另一套"。
pub fn tool_location(
    tool: crate::units::business::provision::api::HostTool,
    registered: &str,
    root: &Path,
    status: &[crate::units::business::provision::api::DepStatus],
) -> crate::units::business::vm::api::ToolPath {
    use crate::units::business::provision::api::HostTool;
    let prefix = match tool {
        HostTool::Qemu => "vm.qemu.",
        HostTool::Virtiofsd => "vm.virtiofsd.",
        HostTool::Smbd => "vm.smbd.",
    };
    let provisioned = status
        .iter()
        .find(|d| d.present && d.id.starts_with(prefix))
        .map(|d| root.join(&d.probe).to_string_lossy().into_owned());
    crate::units::business::vm::api::ToolPath::new(Some(registered), provisioned.as_deref())
}

/// 目的：这条依赖 pin 的 sha256——**校验值与它守护的那条连接写在同一条**：
///   自托管 release 资产在清单条目里（`sha256:`），链接类源在 `links.yaml` 的 `<source>.sha256`。
/// 返回：小写十六进制；没 pin 给 None（`latest` 这种会滚动的源只能这样，如实不校验）。
pub(crate) fn pinned_sha256(dep: &Dep, links: &BTreeMap<String, String>) -> Option<String> {
    let own = dep.sha256.trim();
    if !own.is_empty() {
        return Some(own.to_ascii_lowercase());
    }
    links
        .get(&format!("{}.sha256", dep.source))
        .map(|v| v.trim().to_ascii_lowercase())
}

/// 目的：把两段相对路径拼起来（统一用 `/` 书写，与清单同一套写法）；空段忽略，不产生 `//`。
pub(crate) fn join_rel(base: &str, rel: &str) -> String {
    let mut out = base.trim_end_matches('/').to_string();
    for seg in rel.split('/').filter(|s| !s.is_empty()) {
        out.push('/');
        out.push_str(seg);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::business::provision::api::{DepStatus, HostTool};
    use std::path::Path;

    fn dep(id: &str, present: bool, probe: &str) -> DepStatus {
        DepStatus {
            id: id.to_string(),
            guest: None,
            present,
            stale: false,
            install: String::new(),
            probe: probe.to_string(),
            source: String::new(),
            url: None,
            size_mb: 0,
            note: String::new(),
        }
    }

    /// 目的：位置事实两条路——登记值原样保留，项目内那份回成绝对路径；空登记 = 没登记。
    #[test]
    fn tool_location_keeps_registration_and_absolutizes_the_provisioned_one() {
        let root = Path::new("/p");
        let status = vec![dep(
            "vm.qemu.linux",
            true,
            "data/.vm/qemu/bin/qemu-system-x86_64",
        )];
        let t = tool_location(HostTool::Qemu, "  ", root, &status);
        assert_eq!(t.registered, None, "空白登记按没登记处理");
        let want = root.join("data/.vm/qemu/bin/qemu-system-x86_64");
        assert_eq!(
            t.provisioned.as_deref(),
            Some(want.to_string_lossy().as_ref())
        );
        let t = tool_location(HostTool::Qemu, "C:\\tools\\qemu.exe", root, &status);
        assert_eq!(t.registered.as_deref(), Some("C:\\tools\\qemu.exe"));
        assert_eq!(t.pick().map(|(p, _)| p), Some("C:\\tools\\qemu.exe"));
    }

    /// 目的：没装好、或装的是别的工具（前缀不匹配）时不给项目内那份，免得指向不存在的文件。
    #[test]
    fn tool_location_reports_nothing_when_the_dependency_is_absent() {
        let root = Path::new("/p");
        let status = vec![dep(
            "vm.qemu.linux",
            false,
            "data/.vm/qemu/bin/qemu-system-x86_64",
        )];
        assert_eq!(
            tool_location(HostTool::Qemu, "", root, &status).provisioned,
            None
        );
        let status = vec![dep(
            "vm.virtiofsd.linux",
            true,
            "data/.vm/virtiofsd/virtiofsd",
        )];
        assert_eq!(
            tool_location(HostTool::Smbd, "", root, &status).provisioned,
            None
        );
        let want = root.join("data/.vm/virtiofsd/virtiofsd");
        assert_eq!(
            tool_location(HostTool::Virtiofsd, "", root, &status)
                .provisioned
                .as_deref(),
            Some(want.to_string_lossy().as_ref())
        );
    }

    /// 目的：造一条清单条目（纯规则用例的夹具，只关心被测字段）。
    fn entry(id: &str, kind: &str, install: &str, probe: &str) -> Dep {
        Dep {
            id: id.to_string(),
            os: "any".to_string(),
            arch: "any".to_string(),
            install: install.to_string(),
            probe: probe.to_string(),
            source: "release:x".to_string(),
            kind: kind.to_string(),
            guest: None,
            toolchain: None,
            family: None,
            strip: 0,
            size_mb: 0,
            sha256: String::new(),
            note: String::new(),
        }
    }

    /// 目的：安装身份跟着清单走——pin / 载荷变了身份就变，没变就稳定。
    #[test]
    fn install_identity_follows_the_manifest() {
        let dep = entry("vm.qemu.x", "archive", ".t/q", ".t/q/bin");
        let base = install_identity(&dep);
        assert_eq!(base, install_identity(&dep), "同一份清单身份稳定");
        let mut pinned = dep.clone();
        pinned.sha256 = "a".repeat(64);
        assert_ne!(base, install_identity(&pinned), "pin 变了身份要变");
        let mut resized = dep.clone();
        resized.size_mb = 999;
        assert_ne!(base, install_identity(&resized), "体积变了身份要变");
        let mut moved = dep.clone();
        moved.install = ".t/elsewhere".to_string();
        moved.probe = ".t/elsewhere/bin".to_string();
        assert_eq!(base, install_identity(&moved), "只换位置不算换了内容");
    }

    /// 目的：安装身份与脚本侧 env.js 逐字节同口径——同一份合成清单两侧必须算出同一指纹。
    ///   env.js 装完工具链按这个身份写台账，产品按它判「已装」；口径漂了就是重复下载。
    ///   钉住常量与 `tests/env-bootstrap.mjs` 的工具链身份用例共享；材料布局变更时两侧同步更新。
    #[test]
    fn install_identity_is_pinned_across_languages() {
        let mut dep = entry(
            "toolchain.python.pin-test",
            "toolchain",
            "test/install",
            "test/install/probe",
        );
        dep.source = "test.source".to_string();
        dep.sha256 = "ab".repeat(32);
        dep.size_mb = 48;
        dep.toolchain = Some(ToolchainSpec {
            tool: "python".to_string(),
            version: "9.9.9".to_string(),
            target: Some("test-target".to_string()),
            bins: vec!["bin".to_string(), "sbin".to_string()],
            wrappers: false,
            typescript: None,
        });
        assert_eq!(
            install_identity(&dep),
            "c936afade0b996008570b9bd08a26bcb0e085ebe2ed14581635f2ea4f9d8c043",
            "身份材料布局要与 env.js 的 installIdentity 逐字节一致"
        );
        let mut with_ts = dep.clone();
        with_ts.id = "toolchain.node.ts-test".to_string();
        with_ts.size_mb = 36;
        with_ts.toolchain = Some(ToolchainSpec {
            tool: "node".to_string(),
            version: "9.9.9".to_string(),
            target: Some("test-target".to_string()),
            bins: vec!["bin".to_string()],
            wrappers: false,
            typescript: Some("7.1.2".to_string()),
        });
        assert_eq!(
            install_identity(&with_ts),
            "cf507413aeb7a9073bca8a03ae2f375113170fcb2c23136f97999e0feb53b5db",
            "Node 的 typescript 版本也要进身份，且与 env.js 同口径"
        );
    }

    /// 目的：pin 的来源二选一——清单条目的 `sha256` 优先，链接类源回落到 `links.yaml` 的 `<source>.sha256`。
    #[test]
    fn pin_comes_from_the_manifest_entry_or_the_ledger_pair() {
        let from_ledger = "D5DB".repeat(16);
        let links = BTreeMap::from([(
            "smbd.windows.sha256".to_string(),
            format!("  {}  ", from_ledger),
        )]);
        let mut dep = Dep {
            id: "x".to_string(),
            os: "windows".to_string(),
            arch: "x86_64".to_string(),
            install: "data/.vm/x".to_string(),
            probe: "data/.vm/x/x.exe".to_string(),
            source: "smbd.windows".to_string(),
            kind: "file".to_string(),
            guest: None,
            family: None,
            toolchain: None,
            strip: 0,
            size_mb: 1,
            sha256: String::new(),
            note: String::new(),
        };
        assert_eq!(
            pinned_sha256(&dep, &links).as_deref(),
            Some(from_ledger.to_ascii_lowercase().as_str()),
            "链接类源回落到台账里成对的那条（去掉首尾空白、转小写）"
        );
        let own = "E96F".repeat(16);
        dep.sha256 = own.clone();
        assert_eq!(
            pinned_sha256(&dep, &links).as_deref(),
            Some(own.to_ascii_lowercase().as_str()),
            "清单条目自己的 pin 优先"
        );
        dep.source = "guest.debian.linux".to_string();
        dep.sha256 = String::new();
        assert_eq!(pinned_sha256(&dep, &links), None, "都没 pin = 不校验");
    }

    /// 目的：debian-13 有两种同源归档——唯一的基础虚拟根 + 独立的 guest-tools 层；两者都按 64 位 sha256 钉住。
    #[test]
    fn manifest_declares_shared_guest_and_guest_tools_baselines() {
        let all = deps().expect("清单可解析");
        let guests: Vec<&Dep> = all
            .iter()
            .filter(|d| d.guest.as_deref() == Some("debian-13"))
            .collect();
        assert_eq!(
            guests.len(),
            2,
            "基础虚拟根只一条；guest-tools 独立层另有一条同 guest 的归档"
        );
        let dep = guests
            .iter()
            .find(|d| d.id == "vm.guest.debian-13")
            .expect("基础虚拟根条目");
        assert_eq!(dep.os, "any", "两平台都消费同一份");
        assert_eq!(dep.kind, "archive");
        assert!(dep.source.starts_with("release:guest/"), "{}", dep.source);
        assert_eq!(dep.sha256.len(), 64, "自托管资产要按 64 位 sha256 钉住");
        assert!(dep.sha256.bytes().any(|b| b != b'0'), "占位 sha 不算 pin");
        let tools = guests
            .iter()
            .find(|d| d.id == "vm.guest-tools.debian-13")
            .expect("guest-tools 基线条目");
        assert_eq!(tools.kind, "archive");
        assert!(
            tools
                .source
                .starts_with("release:guest-tools/linux-x86_64/"),
            "{}",
            tools.source
        );
        assert_eq!(tools.sha256.len(), 64);
        assert_eq!(tools.probe, "data/.vm/guest/debian-13/tools/current.json");
    }

    /// 目的：内嵌清单与台账必须自洽——每条依赖的下载源都解析得成 https。
    #[test]
    fn embedded_manifest_and_links_resolve() {
        let deps = deps().expect("清单可解析");
        assert!(
            deps.iter().any(|d| d.id == "vm.qemu.linux"),
            "Linux QEMU 要在清单里"
        );
        let links = links().expect("台账可解析");
        for d in &deps {
            let url = source_url(&d.source, &links)
                .unwrap_or_else(|e| panic!("{} 的下载源解析不了：{}", d.id, e));
            assert!(
                url.starts_with("https://"),
                "{} 的源不是 https：{}",
                d.id,
                url
            );
        }
        let q = deps.iter().find(|d| d.id == "vm.qemu.linux").unwrap();
        assert!(q.source.starts_with("release:"), "自托管包用 release: 前缀");
        let v = deps
            .iter()
            .find(|d| d.id == "vm.virtiofsd.linux")
            .expect("virtiofsd 在清单里");
        assert_eq!(
            v.strip, 3,
            "zip 里 target/<三斜杠>/release/<bin> 四段，剥 3 段"
        );
    }

    /// 目的：自托管 release 源带版本 tag——`release:<tag>/<资产>` 拼成可下载 URL。
    #[test]
    fn release_source_carries_the_release_tag() {
        let all = links().expect("台账可解析");
        let base = all.get("release.base").expect("台账有 release.base");
        assert_eq!(
            source_url("release:virtiofsd/1.14.0/a.bin", &all).expect("要拼得出 URL"),
            format!("{}/virtiofsd/1.14.0/a.bin", base.trim_end_matches('/')),
            "tag 要原样保留在 URL 里"
        );
    }

    /// 目的：清单按本机 os/arch 筛（含 any）；平台不匹配的不出现。
    #[test]
    fn host_filter_selects_only_this_platform() {
        let all = deps().expect("清单可解析");
        let linux = for_host(&all, "linux", "x86_64");
        let ids: Vec<&str> = linux.iter().map(|d| d.id.as_str()).collect();
        assert!(ids.contains(&"vm.qemu.linux") && ids.contains(&"vm.virtiofsd.linux"));
        assert!(!ids.contains(&"vm.qemu.windows"), "windows 条目不该出现");
        assert!(
            ids.contains(&"vm.guest.debian-13"),
            "shared guest 在 linux 上"
        );
        let windows = for_host(&all, "windows", "x86_64");
        let wids: Vec<&str> = windows.iter().map(|d| d.id.as_str()).collect();
        assert!(
            wids.contains(&"vm.guest.debian-13"),
            "同一 shared guest 也在 windows 上"
        );
    }
}
