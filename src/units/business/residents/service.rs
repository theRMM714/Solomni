//! 目的：常驻服务的注册表与生命周期——统一管理 API 的实现。
//! 管：适配器注册表、运行中的实例、用户开关、租约回收；只认适配器端口与 `Workspace::roster` 的清单事实。
//! 不管：任何协议（全在适配器）；进程与围栏（在 kernel，随真实适配器接入）；
//!   启停开关（归 modules：用户覆盖 ?? 作者默认）；本单元只按有效值跑。
//! 联动：api 见 `api.rs`，端口见 `ports.rs`；由 `main.rs` 装配。

use crate::kernel::api::fence::{FencePlan, FenceRunPolicy, NetPolicy};
use crate::kernel::ports::{FenceHost, Log};
use crate::units::business::catalog::modules::api::{Module, Modules, Roster, ServiceDecl};
use crate::units::business::catalog::packages::api as pkgs;
use crate::units::business::catalog::secrets::api::SecretOps;
use crate::units::business::residents::api::{
    Operation, Receipt, ResidentOps, ServiceState, ServiceView,
};
use crate::units::business::residents::ports::{LaunchSpec, ServiceAdapter, ServiceInstance};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// 目的：定位键——模块 id 与服务名的组合（两个模块可以声明同名服务）。
fn key(module: &str, name: &str) -> String {
    format!("{}/{}", module, name)
}

/// 一个运行中的实例（连同它的会话租约）。
struct Running {
    instance: Box<dyn ServiceInstance>,
    operations: Vec<Operation>,
    adapter: String,
    /// 目的：实例的**归属租约**（启动时传入；空 = 进程级，按会话回收不碰它），不是围栏生效租约。
    lease: String,
    /// 目的：这个实例的围栏（停止/崩溃时按它释放本容器授权）；只对 `fenced` 档生效。
    fence: FencePlan,
    /// 目的：是否经 OS 围栏（`permissions.run: fenced`）。`full` 档不释放任何围栏授权。
    fenced: bool,
}

/// 目的：常驻服务单元——持适配器注册表与运行态，按统一 API 答话。
pub struct ResidentsService {
    adapters: BTreeMap<String, Arc<dyn ServiceAdapter + Send + Sync>>,
    modules: Arc<dyn Modules + Send + Sync>,
    /// 隐秘字段面：起服务时解析注入项，回执出口按已知值脱敏。
    secrets: Arc<dyn SecretOps + Send + Sync>,
    /// 运行中的实例（key = 模块/服务）。
    running: Mutex<BTreeMap<String, Running>>,
    /// 起过、但进程已经结束的服务（key = 模块/服务 → (如实原因, 会话租约)）：
    /// 崩溃检测的落点——如实标失败，不装作还在跑。
    failed: Mutex<BTreeMap<String, (String, String)>>,
    /// 目的：本机档的运行包面（包库 + 宿主事实）；没有注入 = 不装载运行包。
    host: Option<(
        Arc<dyn pkgs::Packages + Send + Sync>,
        Arc<dyn crate::kernel::ports::HostProbe + Send + Sync>,
    )>,
    /// 目的：围栏授权释放端口（停止 / 崩溃时撤本容器 SID 的 ACE 与 profile）；只由组合根注入。
    fence: Arc<dyn FenceHost + Send + Sync>,
    /// 目的：运行日志（围栏释放失败等事实写这里）。
    log: Arc<dyn Log + Send + Sync>,
}

impl ResidentsService {
    /// 目的：组合根专用——注入适配器注册表与模块入站面（取清单与启停有效值）。
    pub fn new(
        adapters: Vec<Arc<dyn ServiceAdapter + Send + Sync>>,
        modules: Arc<dyn Modules + Send + Sync>,
        secrets: Arc<dyn SecretOps + Send + Sync>,
        fence: Arc<dyn FenceHost + Send + Sync>,
    ) -> ResidentsService {
        let mut map = BTreeMap::new();
        for a in adapters {
            map.insert(a.id().to_string(), a);
        }
        ResidentsService {
            adapters: map,
            modules,
            secrets,
            running: Mutex::new(BTreeMap::new()),
            failed: Mutex::new(BTreeMap::new()),
            host: None,
            fence,
            log: Arc::new(crate::kernel::ports::NoopLog),
        }
    }

    /// 目的：组合根注入运行日志；未注入时走 `NoopLog`。
    pub fn with_log(mut self, log: Arc<dyn Log + Send + Sync>) -> ResidentsService {
        self.log = log;
        self
    }

    /// 目的：释放一个 `fenced` 实例的围栏授权（只撤本容器 SID 的 ACE/profile，不动同租约其它调用）。
    fn release_instance(&self, run: &Running) -> Result<(), String> {
        if !run.fenced {
            return Ok(());
        }
        self.fence.release_call(&run.fence).inspect_err(|e| {
            self.log.warn(
                "residents::fence",
                &format!("常驻服务围栏授权释放未完成（{}）：{}", run.fence.tag, e),
            );
        })
    }

    /// 目的：组合根注入本机档运行包面（包库 + 宿主探测）；服务起进程时按宿主目标取 PATH/只读根。
    pub fn with_host_runtime(
        mut self,
        packages: Arc<dyn pkgs::Packages + Send + Sync>,
        probe: Arc<dyn crate::kernel::ports::HostProbe + Send + Sync>,
    ) -> ResidentsService {
        self.host = Some((packages, probe));
        self
    }

    /// 目的：适配器名一览（未知适配器时如实列出可用项）。
    fn adapter_ids(&self) -> String {
        self.adapters.keys().cloned().collect::<Vec<_>>().join("、")
    }

    /// 目的：按清单定位模块与服务声明；缺失时如实报错。
    fn locate<'a>(
        roster: &'a Roster,
        module: &str,
        name: &str,
    ) -> Result<(&'a Module, &'a ServiceDecl), String> {
        let m = roster
            .modules
            .iter()
            .find(|m| m.manifest.id == module)
            .ok_or_else(|| format!("清单里没有模块 {}", module))?;
        let d = m
            .manifest
            .services
            .get(name)
            .ok_or_else(|| format!("模块 {} 没有声明服务 {}", module, name))?;
        Ok((m, d))
    }
}

impl ResidentOps for ResidentsService {
    fn services(&self) -> Result<Vec<ServiceView>, String> {
        let roster = self.modules.roster();
        let running = self.running.lock().expect("锁");
        let mut out = Vec::new();
        for m in &roster.modules {
            // 运行档来自清单权限面（缺省 = fenced）；界面与信任卡片据此如实展示。
            let run = if m
                .manifest
                .permissions
                .as_ref()
                .map(|p| p.runs_full())
                .unwrap_or(false)
            {
                "full"
            } else {
                "fenced"
            };
            for (name, decl) in &m.manifest.services {
                let k = key(&m.manifest.id, name);
                let mut reason = String::new();
                if !self.adapters.contains_key(&decl.adapter) {
                    reason = format!(
                        "未知适配器：{}（可用：{}）",
                        decl.adapter,
                        self.adapter_ids()
                    );
                }
                let failed = self.failed.lock().expect("锁");
                // 未就绪也把静态声明的操作交给工具面：运行时状态不影响“有没有这个工具”。
                let declared: Vec<Operation> = decl
                    .operations
                    .iter()
                    .map(|(op, d)| Operation {
                        name: op.clone(),
                        description: d.desc.clone(),
                        parameters: d.parameters.clone(),
                    })
                    .collect();
                let (state, operations) = if let Some(run) = running.get(&k) {
                    (ServiceState::Ready, run.operations.clone())
                } else if let Some((why, _)) = failed.get(&k) {
                    (ServiceState::Failed(why.clone()), declared)
                } else if !self.modules.service_enabled(&m.manifest.id, name) {
                    (ServiceState::Disabled, declared)
                } else {
                    (ServiceState::Stopped, declared)
                };
                drop(failed);
                out.push(ServiceView {
                    module: m.manifest.id.clone(),
                    name: name.clone(),
                    adapter: decl.adapter.clone(),
                    state,
                    operations,
                    reason,
                    run: run.to_string(),
                });
            }
        }
        Ok(out)
    }

    fn start(&self, module: &str, name: &str, lease: &str) -> Result<Vec<Operation>, String> {
        let roster = self.modules.roster();
        let (m, decl) = Self::locate(&roster, module, name)?;
        let k = key(module, name);
        if !self.modules.service_enabled(module, name) {
            return Err(format!("服务 {} 未启用：先启用再启动", k));
        }
        {
            let running = self.running.lock().expect("锁");
            if let Some(run) = running.get(&k) {
                return Ok(run.operations.clone());
            }
        }
        let adapter = self.adapters.get(&decl.adapter).ok_or_else(|| {
            format!(
                "未知适配器：{}（可用：{}）",
                decl.adapter,
                self.adapter_ids()
            )
        })?;
        // 权限档：缺省 fenced（模块作用域固定围栏）；显式 run: full 是宿主权限例外。
        let declared_full = m
            .manifest
            .permissions
            .as_ref()
            .map(|p| p.runs_full())
            .unwrap_or(false);
        if !declared_full && let Some(perms) = &m.manifest.permissions {
            // 常驻服务没有会话 / 工作区 / 调用方 agent 上下文：这些域在 fenced 服务上给不了，如实拒绝不静默忽略。
            if perms.reads_workspace() {
                return Err(format!(
                    "模块 {} 的常驻服务 {} 声明了 permissions.fs.read: workspace：常驻服务没有工作区上下文，fenced 档给不了；需要读共享区请显式写 permissions.run: full",
                    module, name
                ));
            }
            if perms.touches_agent() {
                return Err(format!(
                    "模块 {} 的常驻服务 {} 声明了 permissions.fs 的 agent 域：常驻服务没有调用方 agent 沙箱，fenced 档给不了；需要访问调用方沙箱请显式写 permissions.run: full",
                    module, name
                ));
            }
        }
        // 该模块已配置的隐秘字段：只经环境变量注入该服务进程（值不进命令行）。
        let env = self.secrets.resolve(module)?;
        // 服务围栏：模块作用域固定授予（模块目录只读 + userdata 可写），默认断网；无常驻服务的会话/工作区上下文。
        let mut fence = crate::units::business::sandbox::api::plan_for_service(
            &m.root,
            m.private.as_deref(),
            module,
        );
        // 租约语义：归属租约（启动时传入；空 = 进程级）用于按会话回收；围栏生效租约对进程级实例取一次性唯一租约。
        let owner_lease = lease.to_string();
        fence.lease = if declared_full {
            owner_lease.clone()
        } else if owner_lease.is_empty() {
            crate::kernel::api::fence::call_lease(&format!("resident/{}/{}", module, name))
        } else {
            owner_lease.clone()
        };
        fence.net = NetPolicy::Off;
        fence.tag = format!("resident/{}/{}", module, name);
        // 本机档的运行包：与模块工具同一把尺子（HostProbe 提供事实，packages 给计划）。
        let (path, roots) = if let Some((packages, probe)) = &self.host {
            let current_path = probe.path();
            let base = packages.base();
            let facts = pkgs::Facts {
                probe: &pkgs::HostExec(&**probe),
                current_path: &current_path,
                base: &base.active,
                host_fallback: &base.fallback,
            };
            let plan = pkgs::plan_host(
                &crate::units::pure::exec_model::api::TargetSpec::default(),
                std::slice::from_ref(m),
                &packages.library(),
                pkgs::PinPolicy::First,
                &facts,
            );
            if !plan.problems.is_empty() {
                return Err(pkgs::diagnose_text(&plan.problems));
            }
            (plan.path, plan.roots)
        } else {
            (None, Vec::new())
        };
        fence.extend_read_tree(roots);
        let policy = if declared_full {
            // 显式宿主权限例外：不做任何 OS 围栏。
            FenceRunPolicy {
                unfenced: true,
                ..Default::default()
            }
        } else {
            // 对齐会话本机围栏：要求的每一项都必须真装上，机制不可用就起不来（fail-closed）。
            FenceRunPolicy {
                require_fs: true,
                require_net: true,
                require_tree: true,
                require_env: true,
                allow_degraded: false,
                unfenced: false,
            }
        };
        let spec = LaunchSpec {
            module: module.to_string(),
            name: name.to_string(),
            command: decl.command.clone(),
            cwd: m.root.clone(),
            options: decl.options.clone(),
            env,
            path,
            fence: fence.clone(),
            policy,
        };
        let (instance, operations) = adapter.start(&spec)?;
        // 重新启动清掉上一次的失败态。
        self.failed.lock().expect("锁").remove(&k);
        self.running.lock().expect("锁").insert(
            k,
            Running {
                instance,
                operations: operations.clone(),
                adapter: decl.adapter.clone(),
                lease: owner_lease,
                fence,
                fenced: !declared_full,
            },
        );
        Ok(operations)
    }

    fn stop(&self, module: &str, name: &str) -> Result<(), String> {
        let k = key(module, name);
        self.failed.lock().expect("锁").remove(&k);
        let removed = self.running.lock().expect("锁").remove(&k);
        if let Some(mut run) = removed {
            run.instance.stop();
            self.release_instance(&run)?;
        }
        Ok(())
    }

    fn start_enabled(&self) -> Vec<String> {
        let roster = self.modules.roster();
        let mut out = Vec::new();
        for m in &roster.modules {
            for name in m.manifest.services.keys() {
                if !self.modules.service_enabled(&m.manifest.id, name) {
                    continue;
                }
                let k = format!("{}.{}", m.manifest.id, name);
                match self.start(&m.manifest.id, name, "") {
                    Ok(_) => out.push(format!("[常驻服务] 已拉起 {}", k)),
                    Err(e) => out.push(format!("[常驻服务] {} 拉起失败：{}", k, e)),
                }
            }
        }
        out
    }

    fn call(
        &self,
        module: &str,
        name: &str,
        op: &str,
        args: &serde_json::Value,
    ) -> Result<Receipt, String> {
        let k = key(module, name);
        // 可用性先判（**锁外**，与 start 的锁序一致：modules → running）：回执要如实说明为什么不可用，
        // 模型据此学会不再调它（事实教学，不靠会话侧缓存或刷新）。
        if !self.modules.module_enabled(module) {
            return Err(format!("服务 {} 不可用：模块 {} 已停用", k, module));
        }
        if !self.modules.service_enabled(module, name) {
            return Err(format!("服务 {} 不可用：已停用（需先启用）", k));
        }
        let mut running = self.running.lock().expect("锁");
        if !running.contains_key(&k) {
            // 没在跑：区分"之前崩过"（failed 里有如实原因）与"从没起过"。
            let last = self.failed.lock().expect("锁").get(&k).cloned();
            return Err(match last {
                Some((why, _)) => format!("服务 {} 不可用：进程已结束（上次：{}）", k, why),
                None => format!("服务 {} 不可用：未启动", k),
            });
        }
        let (receipt, alive, lease) = {
            let run = running.get_mut(&k).expect("刚查过存在");
            if !run.operations.iter().any(|o| o.name == op) {
                let names: Vec<&str> = run.operations.iter().map(|o| o.name.as_str()).collect();
                return Err(format!(
                    "服务（适配器 {}）没有操作 {}（可用：{}）",
                    run.adapter,
                    op,
                    names.join("、")
                ));
            }
            let receipt = match run.instance.call(op, args) {
                Ok(output) => Receipt { ok: true, output },
                Err(e) => Receipt {
                    ok: false,
                    output: e,
                },
            };
            // 服务报告操作清单变了（如 MCP tools/list_changed）：就地更新运行态，下一次工具面随之反映。
            if let Some(ops) = run.instance.take_refreshed_operations() {
                run.operations = ops;
            }
            // 崩溃检测：进程已结束就如实标失败，并从运行态摘除（再调用要重新启动）。
            (receipt, run.instance.is_alive(), run.lease.clone())
        };
        let dead = if !alive { running.remove(&k) } else { None };
        drop(running);
        if let Some(mut dead) = dead {
            dead.instance.stop();
            // 崩溃摘除同样要释放本实例的围栏授权；失败只记日志（残留由启动对账兜底）。
            let _ = self.release_instance(&dead);
            self.failed
                .lock()
                .expect("锁")
                .insert(k.clone(), ("服务进程已结束".to_string(), lease));
        }
        // 回执出口按该模块的已知值脱敏（尽力而为；编码 / 变形挡不住，如实写在文档里）。
        let output = self.secrets.redact(module, &receipt.output)?;
        Ok(Receipt {
            ok: receipt.ok,
            output,
        })
    }

    fn reap(&self, lease: &str) -> Result<(), String> {
        let runs: Vec<Running> = {
            let mut running = self.running.lock().expect("锁");
            let keys: Vec<String> = running
                .iter()
                .filter(|(_, r)| r.lease == lease)
                .map(|(k, _)| k.clone())
                .collect();
            keys.into_iter()
                .filter_map(|k| running.remove(&k))
                .collect()
        };
        let mut errors = Vec::new();
        for mut run in runs {
            run.instance.stop();
            if let Err(e) = self.release_instance(&run) {
                errors.push(e);
            }
        }
        // 失败态也按租约回收：会话没了，它的失败记录不该留到下一次会话。
        self.failed
            .lock()
            .expect("锁")
            .retain(|_, (_, lease_of)| lease_of != lease);
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("；"))
        }
    }
}
