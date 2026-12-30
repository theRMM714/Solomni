//! 目的：安装台账与在场判定——把 `.vm/state/deps.json` 与探针落盘成 Ledger 的实现。
//! 管：台账读写、安装身份比对、清旧安装、guest.yaml 画像读取、工具链 active.json 登记。
//! 不管：什么时候重装、装什么（在 service 的编排里）；下载与解包（在 fetch / install）。
//! 联动：组合根构造 `FileLedger` 注入 service；本文件只经 domain 的纯规则算身份。

use crate::kernel::api::fs as kfs;
use crate::units::pure::layout::api as layout;
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use crate::units::business::provision::domain::{
    Dep, Entry, GuestProfile, Placement, host_target, install_identity, is_toolchain, join_rel,
    placement_of, under,
};
use crate::units::business::provision::ports::Ledger;

/// 目的：文件台账——产品根下的 `.vm/state/deps.json`。
pub struct FileLedger {
    root: PathBuf,
}

impl FileLedger {
    pub fn new(root: &Path) -> FileLedger {
        FileLedger {
            root: root.to_path_buf(),
        }
    }
}

/// 目的：读虚拟根画像里的 `id` / `os` / `arch` / `runtimes`（`guest.yaml`；不在场 = 空画像）。
/// 约束：只读几个扁平标量与一个内联列表，不引 YAML 依赖。
pub(crate) fn read_guest_profile(base: &Path) -> GuestProfile {
    let Ok(text) = fs::read_to_string(layout::guest_spec(base)) else {
        return GuestProfile::default();
    };
    let mut p = GuestProfile::default();
    for raw in text.lines() {
        let line = raw.trim();
        if line.starts_with('#') {
            continue;
        }
        let Some((k, v)) = line.split_once(':') else {
            continue;
        };
        let v = v.trim().trim_matches('"');
        if v.is_empty() {
            continue;
        }
        match k.trim() {
            "id" => p.id = Some(v.to_string()),
            "os" => p.os = Some(v.to_string()),
            "arch" => p.arch = Some(v.to_string()),
            "runtimes" => {
                p.runtimes = v
                    .trim_matches(['[', ']'])
                    .split(',')
                    .map(|s| s.trim().trim_matches('"'))
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
                    .collect();
            }
            _ => {}
        }
    }
    p
}

/// 目的：这条依赖的 probe 是否已在场（文件或目录；与 status 的判据同一把尺子）。
pub(crate) fn probe_present(root: &Path, dep: &Dep) -> bool {
    let p = under(root, &dep.probe);
    p.is_file() || p.is_dir()
}

/// 目的：台账落点——产品根下 `.vm/state/deps.json`。
pub(crate) fn ledger_path(root: &Path) -> PathBuf {
    crate::units::resource::vmstore::api::paths(root).ledger()
}

/// 目的：读台账；不在场或坏 JSON 都按空台账（首次安装的常态）。
pub(crate) fn read_ledger(root: &Path) -> BTreeMap<String, Entry> {
    fs::read_to_string(ledger_path(root))
        .ok()
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

/// 目的：写台账——临时文件再改名，中途被杀不会留下半份 JSON。
pub(crate) fn write_ledger(root: &Path, ledger: &BTreeMap<String, Entry>) -> Result<(), String> {
    let file = ledger_path(root);
    let dir = file.parent().ok_or_else(|| "台账没有父目录".to_string())?;
    kfs::ensure_dir(dir)
        .map_err(|fault| format!("建 {} 失败：{}", dir.display(), fault.message))?;
    let text =
        serde_json::to_string_pretty(ledger).map_err(|e| format!("序列化安装台账失败：{}", e))?;
    kfs::write(
        None,
        &file,
        format!("{}\n", text).as_bytes(),
        kfs::Expect::Any,
    )
    .map(|_| ())
    .map_err(|fault| format!("提交 {} 失败：{}", file.display(), fault.message))
}

/// 目的：登记「这条依赖按当前身份装好了」——每装好一条就落一次盘（后面某条失败时前面的成果不丢）。
pub(crate) fn record_installed(root: &Path, dep: &Dep) -> Result<(), String> {
    let mut ledger = read_ledger(root);
    ledger.insert(
        dep.id.clone(),
        Entry {
            identity: install_identity(dep),
            placement: placement_of(dep),
        },
    );
    write_ledger(root, &ledger)
}

/// 目的：把旧落点的产物搬到清单现在写的位置——内容没变、只是位置变了，就不必重下。
/// 参数：`from` 是台账里记的旧落点（相对产品根）。
/// 返回：搬了给 true；旧位置没有东西 / 落点没变也给 false 之外的情形见下——
///   落点没变时给 true（本来就在新位置），旧位置空着时给 false（交给重装）。
/// 约束：先试改名（同卷即时）；跨卷改名失败才退化成复制 + 删源。共享安装目录只搬自己那份探针。
pub(crate) fn relocate(root: &Path, dep: &Dep, from: &Placement) -> Result<bool, String> {
    let to = placement_of(dep);
    if &to == from {
        return Ok(true);
    }
    let old_install = under(root, &from.install);
    let new_install = under(root, &to.install);
    let old_probe = under(root, &from.probe);
    let new_probe = under(root, &to.probe);
    let mut moved = false;
    if old_install != new_install && old_install.is_dir() {
        move_path(&old_install, &new_install)
            .map_err(|e| format!("{}：搬安装目录失败：{}", dep.id, e))?;
        moved = true;
    } else if old_probe != new_probe && (old_probe.is_file() || old_probe.is_dir()) {
        move_path(&old_probe, &new_probe).map_err(|e| format!("{}：搬探针失败：{}", dep.id, e))?;
        moved = true;
    }
    Ok(moved)
}

/// 目的：把一个文件或目录整体挪过去；跨卷时退化成复制 + 删源。
fn move_path(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(dir) = to.parent() {
        kfs::ensure_dir(dir)
            .map_err(|fault| format!("建 {} 失败：{}", dir.display(), fault.message))?;
    }
    if to.exists() {
        kfs::remove_tree(to)
            .map_err(|fault| format!("清 {} 失败：{}", to.display(), fault.message))?;
    }
    if kfs::move_file(from, to).is_ok() {
        return Ok(());
    }
    if from.is_dir() {
        copy_dir(from, to)?;
        kfs::remove_tree(from)
            .map_err(|fault| format!("删 {} 失败：{}", from.display(), fault.message))?;
    } else {
        kfs::copy_file(from, to)
            .map_err(|fault| format!("复制 {} 失败：{}", from.display(), fault.message))?;
        kfs::remove_tree(from)
            .map_err(|fault| format!("删 {} 失败：{}", from.display(), fault.message))?;
    }
    Ok(())
}

/// 目的：递归复制目录（跨卷搬家的兜底路径）。
fn copy_dir(from: &Path, to: &Path) -> Result<(), String> {
    kfs::ensure_dir(to).map_err(|fault| format!("建 {} 失败：{}", to.display(), fault.message))?;
    for entry in fs::read_dir(from).map_err(|e| format!("读 {} 失败：{}", from.display(), e))? {
        let entry = entry.map_err(|e| format!("读 {} 失败：{}", from.display(), e))?;
        let src = entry.path();
        let dst = to.join(entry.file_name());
        if src.is_dir() {
            copy_dir(&src, &dst)?;
        } else {
            kfs::copy_file(&src, &dst)
                .map_err(|fault| format!("复制 {} 失败：{}", src.display(), fault.message))?;
        }
    }
    Ok(())
}

/// 目的：清掉这条依赖自己产出的那份东西——只有身份变了才调；共享同一安装目录的条目只动自己的探针。
pub(crate) fn clear_install(root: &Path, dep: &Dep) -> Result<(), String> {
    let probe = under(root, &dep.probe);
    let install = under(root, &dep.install);
    let target = match dep.kind.as_str() {
        "file" => probe,
        _ => install,
    };
    kfs::remove_tree(&target)
        .map_err(|fault| format!("{}：清旧安装失败：{}", dep.id, fault.message))
}

pub(crate) fn sync_toolchain_active(root: &Path, all: &[Dep]) -> Result<(), String> {
    let target = host_target();
    let mut profile: Vec<String> = Vec::new();
    let mut tools: Vec<serde_json::Value> = Vec::new();
    for dep in all.iter().filter(|d| is_toolchain(d)) {
        let spec = dep
            .toolchain
            .as_ref()
            .ok_or_else(|| format!("{}：kind: toolchain 缺 toolchain 段", dep.id))?;
        if spec.tool.trim().is_empty() || spec.version.trim().is_empty() || spec.bins.is_empty() {
            return Err(format!(
                "{}：toolchain 段的 tool / version / bins 都不能空",
                dep.id
            ));
        }
        if let Some(want) = &spec.target
            && want != &target
        {
            return Err(format!(
                "{}：工具链目标不符（清单 {}，当前 {}）",
                dep.id, want, target
            ));
        }
        if !profile.contains(&spec.tool) {
            profile.push(spec.tool.clone());
        }
        let bins: Vec<String> = spec
            .bins
            .iter()
            .map(|b| {
                let b = b.trim();
                // 空串或 "." 表示安装根本身就是 bin 目录（PowerShell 便携包把 pwsh.exe 放在根）。
                if b.is_empty() || b == "." {
                    dep.install.trim_end_matches('/').to_string()
                } else {
                    join_rel(&dep.install, b)
                }
            })
            .collect();
        let present = bins.iter().all(|b| under(root, b).is_dir());
        if present {
            tools.push(serde_json::json!({
                "id": spec.tool,
                "version": spec.version,
                "bin": bins,
                "env": {},
            }));
        }
    }
    let file = root.join(".tools").join("toolchains").join("active.json");
    let dir = file
        .parent()
        .ok_or_else(|| "active.json 没有父目录".to_string())?;
    kfs::ensure_dir(dir)
        .map_err(|fault| format!("建 {} 失败：{}", dir.display(), fault.message))?;
    let doc = serde_json::json!({ "target": target, "profile": profile, "tools": tools });
    let text = serde_json::to_string_pretty(&doc)
        .map_err(|e| format!("序列化 active.json 失败：{}", e))?;
    kfs::write(
        None,
        &file,
        format!("{}\n", text).as_bytes(),
        kfs::Expect::Any,
    )
    .map(|_| ())
    .map_err(|fault| format!("提交 {} 失败：{}", file.display(), fault.message))
}

impl Ledger for FileLedger {
    fn snapshot(&self) -> BTreeMap<String, Entry> {
        read_ledger(&self.root)
    }

    fn present(&self, dep: &Dep) -> bool {
        probe_present(&self.root, dep)
    }

    fn profile(&self, base: &Path) -> GuestProfile {
        read_guest_profile(base)
    }

    fn record(&self, dep: &Dep) -> Result<(), String> {
        record_installed(&self.root, dep)
    }

    fn clear(&self, dep: &Dep) -> Result<(), String> {
        clear_install(&self.root, dep)
    }

    fn forget(&self, id: &str) -> Result<(), String> {
        let mut ledger = read_ledger(&self.root);
        ledger.remove(id);
        write_ledger(&self.root, &ledger)
    }

    fn sync_active(&self, all: &[Dep]) -> Result<(), String> {
        sync_toolchain_active(&self.root, all)
    }

    fn relocate(&self, dep: &Dep, from: &Placement) -> Result<bool, String> {
        relocate(&self.root, dep, from)
    }
}
