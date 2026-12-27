//! 目的：系统维护与自检单元的用例实现——把各单元的用例面组合成启动相命令要的一次调用。
//! 管：SystemService 的依赖字段、System 的逐条实现、写操作的确认门槛与失败码（Fault）。
//! 不管：回执排版（在 presentation/cli/boot.rs）、端口适配器构造（在组合根）、各单元内部规则。
//! 联动：entry::assembly::system 注入依赖；presentation/cli/boot.rs 与 Web 的维护入口消费。

use std::path::PathBuf;
use std::sync::Arc;

use serde_json::Value;

use crate::units::business::catalog::modules::api::Modules;
use crate::units::business::catalog::packages::api::BaseFacts;
use crate::units::business::maintenance::builds::api::{Builds, Built, Target};
use crate::units::business::maintenance::storage::api::{
    CleanKind, CleanOutcome, CleanRequest, GcReport, Storage,
};
use crate::units::business::provision::api::Provision;
use crate::units::business::system::api::{
    BuildRequest, EnsureRequest, Facts, Fault, FenceFacts, GcRequest, ResetRequest, SetupMode,
    SetupOps, System, UpdateRequest,
};
use crate::units::pure::exec_model::api::JobState;

/// 目的：系统维护单元的依赖面——全部由组合根注入（能力自己不构造别的单元的适配器）。
pub struct SystemDeps {
    /// 目的：产品根（自检要读 `data/.home` 与 `.tools` 的现场事实）。
    pub root: PathBuf,
    /// 目的：存储盘面（盘点与清理经它）。
    pub storage: Arc<dyn Storage>,
    pub provision: Arc<dyn Provision>,
    pub builds: Arc<dyn Builds>,
    pub modules: Arc<dyn Modules>,
    /// 目的：基础工具链事实（组合根在装配期算好；自检与启动报告共用）。
    pub toolchains: BaseFacts,
    /// 目的：全局出站网络开关（模块构建要不要放行由它与模块声明取交集）。
    pub net: bool,
    /// 目的：虚拟机档外部工具的位置事实——组合根注入（与界面同一份口径），自检现算不缓存。
    pub vm_tools: Arc<dyn Fn() -> crate::units::business::vm::api::VmTools + Send + Sync>,
}

/// 目的：系统维护与自检的唯一实现。
pub struct SystemService {
    deps: SystemDeps,
    /// 目的：直读宿主的那几项事实——能力不碰探针，只经这个端口取。
    facts: Arc<dyn Facts>,
    /// 目的：便携维护（用户 PATH 与围栏机器级预授）——写注册表与 ACL 的实现在 detail。
    setup: Arc<dyn SetupOps>,
}

impl SystemService {
    /// 目的：按组合根注入的依赖、宿主事实端口与便携维护端口装一次（实现由单元入口装配）。
    pub fn with_facts(
        deps: SystemDeps,
        facts: Arc<dyn Facts>,
        setup: Arc<dyn SetupOps>,
    ) -> SystemService {
        SystemService { deps, facts, setup }
    }

    /// 目的：按调用方给的本机围栏事实出自检（用例注入合成值，免得再触发一次围栏自检）。
    pub fn doctor_with(&self, fence: FenceFacts) -> Value {
        let tools = (self.deps.vm_tools)();
        self.facts.doctor(
            &self.deps.root,
            &tools,
            self.deps.storage.as_ref(),
            &self.deps.toolchains,
            fence,
        )
    }

    /// 目的：本机围栏能力事实（生产路径只取一次）。
    pub fn fence(&self) -> FenceFacts {
        self.facts.fence()
    }
}

impl System for SystemService {
    fn doctor(&self) -> Value {
        self.doctor_with(self.fence())
    }

    fn storage(&self) -> Result<Value, Fault> {
        let report = self.deps.storage.report().map_err(Fault::from)?;
        serde_json::to_value(report)
            .map_err(|e| Fault::failed(format!("空间报告序列化失败：{}", e)))
    }

    fn gc(&self, req: GcRequest) -> Result<CleanOutcome, Fault> {
        match req.kind.as_deref() {
            None => Ok(CleanOutcome::Report(
                self.deps.storage.gc(req.confirm).map_err(Fault::from)?,
            )),
            Some(kind) => {
                let kind = CleanKind::parse(kind).map_err(Fault::usage)?;
                let clean = CleanRequest {
                    kind,
                    id: req.guest,
                    module: req.module,
                    confirm: req.confirm,
                };
                self.deps.storage.clean(&clean).map_err(Fault::from)
            }
        }
    }

    fn provision(&self) -> Result<Value, Fault> {
        let deps = self.deps.provision.status().map_err(Fault::from)?;
        let missing: Vec<&str> = deps
            .iter()
            .filter(|d| !d.present)
            .map(|d| d.id.as_str())
            .collect();
        Ok(serde_json::json!({
            "platform": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "missing": missing,
            "deps": deps,
        }))
    }

    fn ensure(&self, req: EnsureRequest, on_line: &mut dyn FnMut(&str)) -> Result<(), Fault> {
        if !req.confirm {
            return Err(Fault::usage(
                "会从网络下载并写进项目内。确认后加 --yes（先用 --provision 看清单）。",
            ));
        }
        match req.spec.as_deref() {
            Some(spec) if !spec.trim().is_empty() => self
                .deps
                .provision
                .ensure_spec(spec, on_line)
                .map_err(Fault::from),
            _ => self
                .deps
                .provision
                .ensure(&[], on_line)
                .map_err(Fault::from),
        }
    }

    fn update(&self, req: UpdateRequest, on_line: &mut dyn FnMut(&str)) -> Result<Value, Fault> {
        let status = self
            .deps
            .provision
            .guest_tools_status()
            .map_err(Fault::from)?;
        let available = update_rows(&status);
        let picked = req
            .component
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let (gt, mini) = match picked {
            None | Some("all") => (true, true),
            Some("guest-tools") => (true, false),
            Some("solomni-mini") => (false, true),
            Some(other) => {
                return Err(Fault::usage(format!(
                    "未知更新部件：{other}（可用：guest-tools / solomni-mini / all）"
                )));
            }
        };
        let mut applied: Vec<&str> = Vec::new();
        if req.confirm {
            if gt && status["available"].as_bool() == Some(true) {
                self.deps
                    .provision
                    .guest_tools_install(true, on_line)
                    .map_err(Fault::from)?;
                applied.push("guest-tools");
            }
            if mini && status["solomni_mini"]["available"].as_bool() == Some(true) {
                self.deps
                    .provision
                    .solomni_mini_install(true, on_line)
                    .map_err(Fault::from)?;
                applied.push("solomni-mini");
            }
            if !applied.is_empty() {
                self.deps.provision.clear_update_check();
            }
        }
        Ok(serde_json::json!({
            "available": available,
            "applied": applied,
            "preview": !req.confirm,
        }))
    }

    fn reset(&self, req: ResetRequest, on_line: &mut dyn FnMut(&str)) -> Result<GcReport, Fault> {
        if req.guest.trim().is_empty() {
            return Err(Fault::usage("--reset 要给虚拟根名（清单里的 guest）"));
        }
        if !req.confirm {
            return Err(Fault::usage(
                "还原虚拟根会删除 guest 内状态并重建；确认后加 --yes",
            ));
        }
        let guest = req.guest;
        self.deps
            .provision
            .reset_guest(&guest, on_line)
            .map_err(Fault::from)?;
        let clean = CleanRequest {
            kind: CleanKind::BuildCache,
            id: Some(guest),
            module: None,
            confirm: true,
        };
        match self.deps.storage.clean(&clean) {
            Ok(CleanOutcome::Report(r)) => Ok(r),
            Ok(CleanOutcome::Started(_)) | Err(_) => Ok(GcReport::default()),
        }
    }

    fn build(&self, req: BuildRequest) -> Result<Built, Fault> {
        let roster = self.deps.modules.roster();
        // 目的：构建是用户点名的一次显式动作，不把模块交给 agent；待信任模块也能先编出产物，
        // 信任只挡调用面（待信任的模块不进入 roster.modules，agent 与工具面都看不见）。
        let Some(module) = roster
            .modules
            .iter()
            .chain(roster.pending.iter())
            .find(|m| m.manifest.id == req.module)
        else {
            return Err(Fault::usage(format!(
                "没有模块「{}」（清单被拒收的话见 --doctor）",
                req.module
            )));
        };
        let Some(decl) = module.manifest.build.as_ref() else {
            return Err(Fault::usage(format!(
                "模块「{}」没声明 build 段（模块根 module.yaml 的 build:）",
                req.module
            )));
        };
        let target = match req.guest {
            Some(guest) => Target::Guest(guest),
            None => Target::Host,
        };
        let net = self.deps.net && decl.net;
        self.deps
            .builds
            .build(module, &target, net)
            .map_err(Fault::from)
    }

    fn job(&self) -> JobState {
        self.deps.storage.job()
    }

    fn setup(
        &self,
        mode: SetupMode,
        on_line: &mut dyn FnMut(&str),
        confirm: &mut dyn FnMut(&str) -> bool,
    ) -> Result<Value, Fault> {
        self.setup.apply(mode, on_line, confirm)
    }
}

/// 目的：把 `/api/guest-tools` 同一份状态压成 `system update` 的候选表；guest 基础虚拟根只提示，不在这条命令里替换。
fn update_rows(status: &Value) -> Vec<Value> {
    let mut out = Vec::new();
    if status["available"].as_bool() == Some(true) {
        let installed = status["installed"]["version"].as_str().unwrap_or("未安装");
        let cand = &status["candidate"];
        out.push(serde_json::json!({
            "component": "guest-tools",
            "current": installed,
            "candidate": cand["version"],
            "size": cand["size"],
            "actionable": true,
        }));
    }
    if status["guest"]["available"].as_bool() == Some(true) {
        let cand = &status["guest"]["candidate"];
        out.push(serde_json::json!({
            "component": "guest",
            "current": status["guest"]["sha256"],
            "candidate": cand["version"],
            "size": cand["size"],
            "actionable": false,
            "note": "基础虚拟根快照随产品依赖 pin 升级；system update 不替换它",
        }));
    }
    if status["solomni_mini"]["available"].as_bool() == Some(true) {
        let cand = &status["solomni_mini"]["candidate"];
        out.push(serde_json::json!({
            "component": "solomni-mini",
            "current": status["solomni_mini"]["sha256"],
            "candidate": cand["version"],
            "size": cand["size"],
            "actionable": true,
        }));
    }
    out
}
