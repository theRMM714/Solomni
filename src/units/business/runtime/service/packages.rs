//! 目的：运行包管理的用例——列已装、安装/卸载的检查与执行、占用判定。
//! 管：把 packages 的清单事实、content 的槽位文件面与 history/residents/modules 的占用事实合成一次结果。
//! 不管：磁盘路径与原子搬移（content）、清单校验与包库（catalog::packages）、CLI/Web 排版（呈现层）。
//! 联动：`RuntimePackageOps` 的实现在这里，由组合根装配进 `Faces.runtime_packages`。

use super::*;
use crate::units::business::catalog::packages::api::PackageManifest;
use crate::units::resource::content::api::{ContentInstall, SlotRecord, Staged};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;
use std::time::Duration;

/// 目的：运行包管理用例的依赖面（组合根注入；不持别人的端口）。
pub struct RuntimePackageDeps {
    pub install: Arc<dyn ContentInstall + Send + Sync>,
    pub packages: Arc<dyn Packages + Send + Sync>,
    pub modules: Arc<dyn Modules + Send + Sync>,
    pub history: Arc<dyn History + Send + Sync>,
    pub residents: Arc<dyn crate::units::business::residents::api::ResidentOps + Send + Sync>,
}

pub struct RuntimePackageService {
    deps: RuntimePackageDeps,
}

impl RuntimePackageService {
    pub fn new(deps: RuntimePackageDeps) -> RuntimePackageService {
        RuntimePackageService { deps }
    }

    /// 目的：能力 → 声明它的模块 id（只来自模块清单的 runtimes 声明）。
    fn declarers(&self) -> BTreeMap<String, Vec<String>> {
        let roster = self.deps.modules.roster();
        let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for m in &roster.modules {
            for cap in &m.manifest.runtimes {
                out.entry(cap.clone())
                    .or_default()
                    .push(m.manifest.id.clone());
            }
        }
        out
    }

    /// 目的：现在被占用的能力 → 占用者标签（在世会话、就绪/已启用常驻服务，含 requires 传递闭包）。
    /// 跨进程：读的是**落盘**会话（run = active）与模块的已启用服务，所以别的进程同样算数。
    fn capability_users(&self) -> Result<BTreeMap<String, Vec<String>>, String> {
        let roster = self.deps.modules.roster();
        let mut module_caps: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for m in &roster.modules {
            module_caps.insert(m.manifest.id.clone(), m.manifest.runtimes.clone());
        }
        let mut out: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        let mut add = |cap: &str, label: &str| {
            if !cap.trim().is_empty() {
                out.entry(cap.to_string())
                    .or_default()
                    .insert(label.to_string());
            }
        };
        // 会话：盘上 run = active（跨进程，保守：激活着但还没加载的也算占用）。
        for hv in self.deps.history.list()? {
            if hv.run != RunState::Active {
                continue;
            }
            let meta =
                self.deps.history.meta(&hv.name).map_err(|e| {
                    format!("读不到会话「{}」的元信息，无法判定占用：{}", hv.name, e)
                })?;
            let label = format!("会话「{}」", hv.name);
            for module in &meta.modules {
                if let Some(caps) = module_caps.get(module) {
                    for cap in caps {
                        add(cap, &label);
                    }
                }
            }
        }
        // 常驻服务：本进程 Ready 的；以及盘上已启用的（别的进程可能正在跑）。
        let mut seen_services: BTreeSet<(String, String)> = BTreeSet::new();
        if let Ok(views) = self.deps.residents.services() {
            for v in views {
                if v.state == crate::units::business::residents::api::ServiceState::Ready {
                    seen_services.insert((v.module.clone(), v.name.clone()));
                    if let Some(caps) = module_caps.get(&v.module) {
                        let label = format!("常驻服务 {}/{}", v.module, v.name);
                        for cap in caps {
                            add(cap, &label);
                        }
                    }
                }
            }
        }
        for m in &roster.modules {
            for name in m.manifest.services.keys() {
                if !self.deps.modules.service_enabled(&m.manifest.id, name) {
                    continue;
                }
                if seen_services.contains(&(m.manifest.id.clone(), name.clone())) {
                    continue;
                }
                let label = format!("常驻服务 {}/{}（已启用）", m.manifest.id, name);
                for cap in &m.manifest.runtimes {
                    add(cap, &label);
                }
            }
        }
        // requires 传递闭包：删掉被依赖的包同样会断，算占用（标签复制自触发它的使用者）。
        let lib = self.deps.packages.library();
        let mut queue: Vec<String> = out.keys().cloned().collect();
        while let Some(cap) = queue.pop() {
            let Some(labels) = out.get(&cap).cloned() else {
                continue;
            };
            for p in &lib.packages {
                if p.id != cap {
                    continue;
                }
                for req in &p.requires {
                    let before = out.get(req).map(|s| s.len()).unwrap_or(0);
                    let entry = out.entry(req.clone()).or_default();
                    for l in &labels {
                        entry.insert(l.clone());
                    }
                    if entry.len() > before {
                        queue.push(req.clone());
                    }
                }
            }
        }
        Ok(out
            .into_iter()
            .map(|(k, v)| (k, v.into_iter().collect()))
            .collect())
    }

    /// 目的：每个 (能力, 版本) 被哪些会话定版（只作示警，不做拒绝）。
    fn pinned_versions(&self) -> Result<BTreeMap<(String, String), Vec<String>>, String> {
        let mut out: BTreeMap<(String, String), Vec<String>> = BTreeMap::new();
        for hv in self.deps.history.list()? {
            let meta = self.deps.history.meta(&hv.name)?;
            for (cap, ver) in &meta.sandbox.pins {
                out.entry((cap.clone(), ver.clone()))
                    .or_default()
                    .push(format!("会话「{}」", hv.name));
            }
        }
        Ok(out)
    }

    fn slots_map(&self) -> Result<BTreeMap<(String, String), SlotRecord>, String> {
        let mut out = BTreeMap::new();
        for s in self.deps.install.slots()? {
            out.insert((s.id.clone(), s.version.clone()), s);
        }
        Ok(out)
    }

    fn packages_json(&self) -> Result<Value, String> {
        let lib = self.deps.packages.library();
        let slots = self.slots_map()?;
        let declarers = self.declarers();
        let users = self.capability_users()?;
        let pinned = self.pinned_versions()?;
        let mut rows = Vec::new();
        for p in &lib.packages {
            let slot = slots.get(&(p.id.clone(), p.version.clone()));
            let rec = slot.and_then(|s| s.record.clone());
            rows.push(json!({
                "id": p.id,
                "version": p.version,
                "bytes": slot.map(|s| s.bytes).unwrap_or(0),
                "files": slot.map(|s| s.files).unwrap_or(0),
                "installedAt": rec.as_ref().map(|r| r.installed_at),
                "source": rec.as_ref().map(|r| r.source.clone()),
                "sha256": rec.as_ref().map(|r| r.sha256.clone()),
                "sourceSha256": rec.as_ref().and_then(|r| r.source_sha256.clone()),
                "manual": rec.is_none(),
                "declarers": declarers.get(&p.id).cloned().unwrap_or_default(),
                "usedBy": users.get(&p.id).cloned().unwrap_or_default(),
                "pinnedBy": pinned.get(&(p.id.clone(), p.version.clone())).cloned().unwrap_or_default(),
            }));
        }
        Ok(json!({
            "dir": self.deps.packages.runtimes_dir().to_string_lossy(),
            "packages": rows,
            "rejected": lib.rejected,
        }))
    }

    /// 目的：一次暂存包的检查结果（安装预览与实际安装共用同一份判据）。
    fn plan_staged(
        &self,
        staged: &Staged,
    ) -> Result<(PackageManifest, Vec<String>, Vec<String>, bool), String> {
        let manifest =
            crate::units::business::catalog::packages::api::inspect_package_dir(&staged.root)
                .map_err(|e| format!("这个来源不是一个合法的运行包：{}", e))?;
        let lib = self.deps.packages.library();
        let mut problems = Vec::new();
        let mut warnings = Vec::new();
        let mut already = false;
        if let Some(slot) = self
            .slots_map()?
            .get(&(manifest.id.clone(), manifest.version.clone()))
        {
            match &slot.record {
                Some(rec) if rec.sha256 == staged.sha256 => already = true,
                Some(rec) => problems.push(format!(
                    "{}@{} 已经装过且内容不同（已装 {}，来源 {}）；先卸载旧版本再装",
                    manifest.id, manifest.version, rec.sha256, staged.sha256
                )),
                None => problems.push(format!(
                    "{}@{} 已存在但没有安装记录（手工投放），不能判断内容；先卸载再装",
                    manifest.id, manifest.version
                )),
            }
        }
        for req in &manifest.requires {
            if lib.versions_of(req).is_empty() {
                warnings.push(format!("requires 声明的能力 {} 现在没有可用运行包", req));
            }
        }
        if manifest
            .payload_for(&crate::units::business::catalog::packages::api::Target::host())
            .is_none()
        {
            warnings.push("这个包没有本机档的载荷（只有虚拟机档可用）".to_string());
        }
        Ok((manifest, problems, warnings, already))
    }

    fn plan_json(
        &self,
        manifest: &PackageManifest,
        staged: &Staged,
        problems: &[String],
        warnings: &[String],
        already: bool,
        status: &str,
    ) -> Value {
        let declarers = self.declarers();
        json!({
            "status": status,
            "id": manifest.id,
            "version": manifest.version,
            "kind": manifest.kind,
            "prefix": manifest.prefix,
            "bytes": staged.bytes,
            "files": staged.files,
            "sha256": staged.sha256,
            "sourceSha256": staged.source_sha256,
            "alreadyInstalled": already,
            "problems": problems,
            "warnings": warnings,
            "declarers": declarers.get(&manifest.id).cloned().unwrap_or_default(),
        })
    }
}

impl crate::units::business::runtime::api::RuntimePackageOps for RuntimePackageService {
    fn runtime_package_list(&self) -> Result<Value, String> {
        self.packages_json()
    }

    fn runtime_install(
        &self,
        source: &str,
        sha256: Option<&str>,
        yes: bool,
    ) -> Result<Value, String> {
        let _guard = self.deps.install.lock_install(Duration::from_secs(30))?;
        let staged = self.deps.install.stage(source, sha256)?;
        let checked = self.plan_staged(&staged);
        let (manifest, problems, warnings, already) = match checked {
            Ok(v) => v,
            Err(e) => {
                let _ = self.deps.install.discard_stage(&staged);
                return Err(e);
            }
        };
        if !yes {
            let _ = self.deps.install.discard_stage(&staged);
            return Ok(self.plan_json(&manifest, &staged, &problems, &warnings, already, "preview"));
        }
        if !problems.is_empty() {
            let _ = self.deps.install.discard_stage(&staged);
            return Err(problems.join("\n"));
        }
        if already {
            let _ = self.deps.install.discard_stage(&staged);
            let mut v = self.plan_json(&manifest, &staged, &problems, &warnings, true, "unchanged");
            v["message"] = json!("已安装且内容一致，没有改动");
            return Ok(v);
        }
        if let Err(e) = self
            .deps
            .install
            .commit_stage(&staged, &manifest.id, &manifest.version)
        {
            let _ = self.deps.install.discard_stage(&staged);
            return Err(e);
        }
        Ok(self.plan_json(&manifest, &staged, &problems, &warnings, false, "installed"))
    }

    fn runtime_remove(&self, id: &str, version: &str, yes: bool) -> Result<Value, String> {
        let id = id.trim();
        let version = version.trim();
        if id.is_empty() || version.is_empty() {
            return Err("要同时给包 id 和版本：runtime remove <id> <version>".to_string());
        }
        let slots = self.slots_map()?;
        let Some(slot) = slots.get(&(id.to_string(), version.to_string())) else {
            return Err(format!("没有安装 {}@{}", id, version));
        };
        let users = self
            .capability_users()?
            .get(id)
            .cloned()
            .unwrap_or_default();
        let pinned = self
            .pinned_versions()?
            .get(&(id.to_string(), version.to_string()))
            .cloned()
            .unwrap_or_default();
        let declarers = self.declarers().get(id).cloned().unwrap_or_default();
        let mut warnings = Vec::new();
        if !pinned.is_empty() {
            warnings.push(format!(
                "这些会话定版了它，重新启用时会缺包：{}",
                pinned.join("、")
            ));
        }
        if !declarers.is_empty() {
            warnings.push(format!(
                "这些模块声明了 {}：卸载后它们的新会话会缺这个能力：{}",
                id,
                declarers.join("、")
            ));
        }
        let preview = json!({
            "status": "preview",
            "id": id,
            "version": version,
            "bytes": slot.bytes,
            "files": slot.files,
            "blockers": users,
            "removable": users.is_empty(),
            "warnings": warnings,
        });
        if !yes {
            return Ok(preview);
        }
        if !users.is_empty() {
            return Err(format!(
                "不能卸载 {}@{}：{} 正在使用\n  - {}\n先停止这些会话或停用/停掉常驻服务，再执行",
                id,
                version,
                id,
                users.join("\n  - ")
            ));
        }
        let freed = self.deps.install.remove_slot(id, version)?;
        Ok(json!({
            "status": "removed",
            "id": id,
            "version": version,
            "freedBytes": freed,
            "warnings": warnings,
        }))
    }
}
