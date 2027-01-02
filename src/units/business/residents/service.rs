//! 目的：常驻服务与核心级 MCP 连接的注册表与生命周期——统一管理 API 的实现。
//! 管：适配器与连接登记处、运行中的模块服务与连接实例、用户开关、租约回收；操作定义的批准基线 / 待确认 / 已拒绝状态与调用期授权门。
//! 不管：任何协议（全在适配器）；进程与围栏（在 kernel，随真实适配器接入）；
//!   启停开关（归 modules：用户覆盖 ?? 作者默认）；本单元只按有效值跑；信任文档的文件机制（在 home）。
//! 联动：api 见 `api.rs`，端口见 `ports.rs`，纯逻辑见 `domain/`；由 `main.rs` 装配。

use crate::kernel::api::fence::{FencePlan, FenceRunPolicy, NetPolicy};
use crate::kernel::api::types::AskOutcome;
use crate::kernel::api::watch::Watch;
use crate::kernel::ports::{AskUser, FenceHost, Log, ask_user};
use crate::units::business::catalog::modules::api::{Module, Modules, Roster, ServiceDecl};
use crate::units::business::catalog::packages::api as pkgs;
use crate::units::business::catalog::secrets::api::SecretOps;
use crate::units::business::residents::api::{
    Operation, OperationRecord, Receipt, ResidentOps, ServiceDetail, ServiceState, ServiceView,
};
use crate::units::business::residents::domain::connection::ConnectionBook;
use crate::units::business::residents::domain::operations::{
    candidate_digest, diff, record, validate_unique,
};
use crate::units::business::residents::domain::trust::{
    OPT_ACCEPT, OPT_KEEP_OLD, OpVerdict, ServiceApproval, ServiceTrust, approval_state, judge,
    service_ask,
};
use crate::units::business::residents::ports::{
    ConnectionAdapter, ConnectionRefs, ConnectionStore, LaunchSpec, OperationsRefresh,
    ServiceAdapter, ServiceInstance, ServiceTrustStore,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

mod connection;
mod definitions;
use definitions::ResidentsModelState;
pub(crate) use definitions::{ResidentsSnapshot, ResidentsTiming};

/// 目的：定位键——模块 id 与服务名的组合（两个模块可以声明同名服务）。
fn key(module: &str, name: &str) -> String {
    format!("{}/{}", module, name)
}

/// 目的：module.yaml 的静态声明操作（未就绪 / 无基线时的声明面）。
fn declared_ops(decl: &ServiceDecl) -> Vec<Operation> {
    decl.operations
        .iter()
        .map(|(op, d)| Operation {
            name: op.clone(),
            description: d.desc.clone(),
            parameters: d.parameters.clone(),
        })
        .collect()
}

/// 一个运行中的实例（连同它的会话租约）。
struct Running {
    instance: Box<dyn ServiceInstance>,
    /// 目的：上次成功发现 / 刷新得到的操作清单（当前发现）。
    operations: Vec<Operation>,
    adapter: String,
    /// 目的：实例的**归属租约**（启动时传入；空 = 进程级，按会话回收不碰它），不是围栏生效租约。
    lease: String,
    /// 目的：这个实例的围栏（停止/崩溃时按它释放本容器授权）；只对 `fenced` 档生效。
    fence: FencePlan,
    /// 目的：是否经 OS 围栏（`permissions.run: fenced`）。`full` 档不释放任何围栏授权。
    fenced: bool,
    /// 目的：刷新 / 验证失败的如实原因（非 None = 该服务的调用冻结到下一次成功验证）。
    refresh_problem: Option<String>,
    /// 目的：连接启动时的定义摘要；当前定义摘要不同 = 待显式重启应用，外部变化不自动停/重启。
    config_fingerprint: Option<String>,
}

/// 运行中实例的只读快照（刷新后）。
struct Live {
    operations: Vec<Operation>,
    refresh_problem: Option<String>,
}

/// 一次调用第一步的结果。
enum CallStep {
    Finished(Result<Receipt, String>),
    Ask,
}

/// 当前状态对一个待确认候选的重新判定结果。
enum Current {
    Allowed,
    Candidate(CurrentCandidate),
    FinishedErr(String),
}

struct CurrentCandidate {
    approval: Option<ServiceApproval>,
    discovered: Vec<Operation>,
    digest: String,
}

/// 同服务单飞的提问占位守卫（drop 时释放）。
struct AskGuard<'a> {
    svc: &'a ResidentsService,
    key: String,
}

impl Drop for AskGuard<'_> {
    fn drop(&mut self) {
        let mut asking = self.svc.asking.lock().unwrap_or_else(|e| e.into_inner());
        asking.remove(&self.key);
    }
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
    /// 目的：操作信任记录的落盘端口（只有这里持有，R12）。
    trust_store: Arc<dyn ServiceTrustStore + Send + Sync>,
    /// 目的：正在进行的操作定义裁决（同服务单飞；提问期间不持运行锁）。
    asking: Mutex<BTreeSet<String>>,
    /// 目的：MCP 连接登记处落盘端口；None = 本装配没有连接（测试替身 / 未注入）。
    connection_store: Option<Arc<dyn ConnectionStore + Send + Sync>>,
    /// 目的：MCP 连接协议适配器（由组合根构造）；None = 不可启动连接。
    connection_adapter: Option<Arc<dyn ConnectionAdapter + Send + Sync>>,
    /// 目的：连接被 agent 引用的事实端口（删除连接前检查）。
    connection_refs: Option<Arc<dyn ConnectionRefs + Send + Sync>>,
    /// 目的：运行中的连接实例（id → 实例与当前发现）。
    running_connections: Mutex<BTreeMap<String, Running>>,
    /// 目的：起过但已结束的连接（id → (如实原因, 会话租约)）。
    failed_connections: Mutex<BTreeMap<String, (String, String)>>,
    timing: ResidentsTiming,
    inner: Mutex<ResidentsModelState>,
    wake: Condvar,
    hint_epoch: Arc<AtomicU64>,
    watches: Mutex<Vec<Watch>>,
    watched: Mutex<Vec<PathBuf>>,
}

/// 目的：校验连接登记依赖当前模块清单（id 冲突 / 模块清单错误）；返回当前模块快照版本。
fn validate_connections(
    modules: &Arc<dyn Modules + Send + Sync>,
    book: &ConnectionBook,
) -> Result<u64, String> {
    let state = modules.state_view();
    if let Some(error) = &state.error {
        return Err(format!("模块清单错误，无法校验 MCP 连接定义：{error}"));
    }
    for (id, config) in book {
        config
            .validate(id)
            .map_err(|e| format!("mcp-connections.yaml 配置非法：{e}"))?;
        if state.roster.modules.iter().any(|m| &m.manifest.id == id) {
            return Err(format!(
                "mcp-connections.yaml 配置非法：连接 id {id} 与模块 id 冲突"
            ));
        }
    }
    Ok(state.version)
}

fn make_snapshot(
    trust: ServiceTrust,
    book: ConnectionBook,
    module_version: u64,
    version: u64,
) -> ResidentsSnapshot {
    ResidentsSnapshot {
        version,
        trust,
        book,
        error: None,
        module_version,
    }
}

impl ResidentsService {
    /// 目的：组合根专用——注入适配器注册表、模块入站面、隐秘字段面、围栏释放端口与信任存储。
    /// 错误：信任文档（services-trust.yaml）读不出来或损坏——fail-closed，装配失败并如实报错。
    pub fn new(
        adapters: Vec<Arc<dyn ServiceAdapter + Send + Sync>>,
        modules: Arc<dyn Modules + Send + Sync>,
        secrets: Arc<dyn SecretOps + Send + Sync>,
        fence: Arc<dyn FenceHost + Send + Sync>,
        trust_store: Arc<dyn ServiceTrustStore + Send + Sync>,
    ) -> Result<ResidentsService, String> {
        let timing = ResidentsTiming::default();
        let trust = trust_store.load()?;
        let module_version = validate_connections(&modules, &ConnectionBook::new())?;
        let snapshot = make_snapshot(trust, ConnectionBook::new(), module_version, 1);
        let mut map = BTreeMap::new();
        for a in adapters {
            map.insert(a.id().to_string(), a);
        }
        let service = ResidentsService {
            adapters: map,
            modules,
            secrets,
            running: Mutex::new(BTreeMap::new()),
            failed: Mutex::new(BTreeMap::new()),
            host: None,
            fence,
            log: Arc::new(crate::kernel::ports::NoopLog),
            trust_store,
            asking: Mutex::new(BTreeSet::new()),
            connection_store: None,
            connection_adapter: None,
            connection_refs: None,
            running_connections: Mutex::new(BTreeMap::new()),
            failed_connections: Mutex::new(BTreeMap::new()),
            timing,
            inner: Mutex::new(ResidentsModelState {
                snapshot: Some(Arc::new(snapshot)),
                loading: false,
                reconciled_epoch: 0,
                last_reconcile: Instant::now(),
                pending_invalid: None,
            }),
            wake: Condvar::new(),
            hint_epoch: Arc::new(AtomicU64::new(0)),
            watches: Mutex::new(Vec::new()),
            watched: Mutex::new(Vec::new()),
        };
        service.register_watches(service.trust_store.watch_roots());
        Ok(service)
    }

    /// 目的：测试可缩短稳定窗口 / 对账节拍（重建窄监听）。
    #[allow(dead_code)]
    pub(crate) fn with_timing(
        mut self,
        timing: ResidentsTiming,
    ) -> Result<ResidentsService, String> {
        self.timing = timing;
        self.watches
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        self.watched
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clear();
        let trust_roots = self.trust_store.watch_roots();
        self.register_watches(trust_roots);
        if let Some(store) = &self.connection_store {
            let roots = store.watch_roots();
            self.register_watches(roots);
        }
        Ok(self)
    }

    /// 目的：组合根注入核心级 MCP 连接登记处 / 适配器 / 引用事实端口；加载并校验 mcp-connections.yaml。
    /// 错误：文件非法 / id 与模块冲突 / 配置不合法——装配失败（fail-closed）。
    pub fn with_connections(
        mut self,
        store: Arc<dyn ConnectionStore + Send + Sync>,
        adapter: Arc<dyn ConnectionAdapter + Send + Sync>,
        refs: Arc<dyn ConnectionRefs + Send + Sync>,
    ) -> Result<ResidentsService, String> {
        let book = store.load()?;
        let module_version = validate_connections(&self.modules, &book)?;
        self.connection_store = Some(store);
        self.connection_adapter = Some(adapter);
        self.connection_refs = Some(refs);
        {
            let mut st = self.inner.lock().unwrap_or_else(|e| e.into_inner());
            let base = st.snapshot.as_ref().expect("常驻服务初始快照已装载");
            let mut next = (**base).clone();
            next.book = book;
            next.module_version = module_version;
            st.snapshot = Some(Arc::new(next));
        }
        if let Some(store) = &self.connection_store {
            let roots = store.watch_roots();
            self.register_watches(roots);
        }
        Ok(self)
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

    /// 目的：把一次刷新结果应用到运行态：成功且合法的清单替换当前发现并解除冻结；
    ///   失败或非法清单只记下原因（冻结调用），不把旧清单当“已验证”。
    fn refresh(run: &mut Running) {
        match run.instance.take_refreshed_operations() {
            OperationsRefresh::NoChange => {}
            OperationsRefresh::Refreshed(ops) => match validate_unique(&ops) {
                Ok(()) => {
                    run.operations = ops;
                    run.refresh_problem = None;
                }
                Err(e) => {
                    run.refresh_problem = Some(format!("服务交回的操作清单非法：{}", e));
                }
            },
            OperationsRefresh::Failed(e) => {
                run.refresh_problem = Some(format!("操作清单刷新失败：{}", e));
            }
        }
    }

    /// 目的：刷新并拍下一个运行中实例的快照（不持运行锁返回）。
    fn refresh_live(&self, k: &str) -> Option<Live> {
        let mut running = self.running.lock().expect("锁");
        let run = running.get_mut(k)?;
        Self::refresh(run);
        Some(Live {
            operations: run.operations.clone(),
            refresh_problem: run.refresh_problem.clone(),
        })
    }

    fn reason_for(&self, decl: &ServiceDecl) -> String {
        if self.adapters.contains_key(&decl.adapter) {
            String::new()
        } else {
            format!(
                "未知适配器：{}（可用：{}）",
                decl.adapter,
                self.adapter_ids()
            )
        }
    }

    /// 目的：当前状态（Ready / Failed / Disabled / Stopped）与失败原因（没有失败时为空）。
    fn state_for(&self, module: &str, name: &str, live: bool) -> (ServiceState, String) {
        if live {
            return (ServiceState::Ready, String::new());
        }
        let k = key(module, name);
        if let Some((why, _)) = self.failed.lock().expect("锁").get(&k) {
            return (ServiceState::Failed(why.clone()), why.clone());
        }
        if !self.modules.service_enabled(module, name) {
            (ServiceState::Disabled, String::new())
        } else {
            (ServiceState::Stopped, String::new())
        }
    }

    /// 目的：尝试取得同服务提问单飞占位；别的线程正在问同一服务时返回 None。
    fn begin_ask(&self, k: &str) -> Option<AskGuard<'_>> {
        let mut asking = self.asking.lock().unwrap_or_else(|e| e.into_inner());
        if !asking.insert(k.to_string()) {
            return None;
        }
        drop(asking);
        Some(AskGuard {
            svc: self,
            key: k.to_string(),
        })
    }

    /// 目的：在权威盘面快照上写信任记录并发布新版本（落盘失败不改内存 / 版本）。
    fn commit_trust(
        &self,
        base: &ResidentsSnapshot,
        next_trust: ServiceTrust,
    ) -> Result<(), String> {
        self.trust_store.save(&next_trust)?;
        self.publish_write(base, next_trust, base.book.clone(), base.module_version);
        Ok(())
    }

    fn approve_current(
        &self,
        module: &str,
        name: &str,
        discovered: &[Operation],
    ) -> Result<(), String> {
        let expected = self.snapshot()?.version;
        let base = self.preflight_write(expected)?;
        let mut next = base.trust.clone();
        next.approve(module, name, discovered)?;
        self.commit_trust(&base, next)
    }

    fn reject_current(&self, module: &str, name: &str, digest: &str) -> Result<(), String> {
        let expected = self.snapshot()?.version;
        let base = self.preflight_write(expected)?;
        let mut next = base.trust.clone();
        next.reject(module, name, digest);
        self.commit_trust(&base, next)
    }

    /// 目的：在运行锁之外按当前状态重新判定一个待确认操作（问卡前 / 问卡后都用，过期候选不写回）。
    fn current_candidate(
        &self,
        k: &str,
        module: &str,
        name: &str,
        op: &str,
    ) -> Result<Current, String> {
        let mut running = self.running.lock().expect("锁");
        let Some(run) = running.get_mut(k) else {
            return Ok(Current::FinishedErr(format!("服务 {} 不可用：未启动", k)));
        };
        Self::refresh(run);
        if run.refresh_problem.is_some() {
            return Ok(Current::FinishedErr(format!(
                "服务 {} 的操作 {} 当前不可用：操作定义刷新验证失败，已冻结该服务的调用直到验证成功（详情见管理面）",
                k, op
            )));
        }
        let discovered = run.operations.clone();
        let adapter = run.adapter.clone();
        let trust_snapshot = self.snapshot()?;
        if let Some(error) = &trust_snapshot.error {
            return Ok(Current::FinishedErr(format!(
                "常驻服务信任文件错误：{}（调用已冻结，修复并刷新后重试）",
                error
            )));
        }
        let approval = trust_snapshot.trust.approval(module, name).cloned();
        match judge(approval.as_ref(), &discovered, op)? {
            OpVerdict::Allowed => Ok(Current::Allowed),
            OpVerdict::Denied { affected: false } => Ok(Current::FinishedErr(format!(
                "服务（适配器 {}）没有操作 {}",
                adapter, op
            ))),
            OpVerdict::Denied { affected: true } => {
                let digest = candidate_digest(&discovered)?;
                if approval
                    .as_ref()
                    .is_some_and(|a| a.rejected().contains(&digest))
                {
                    return Ok(Current::FinishedErr(format!(
                        "服务 {} 的操作 {} 当前不可用：操作定义与已批准基线不一致，且用户已选择保留旧清单",
                        k, op
                    )));
                }
                Ok(Current::Candidate(CurrentCandidate {
                    approval,
                    discovered,
                    digest,
                }))
            }
        }
    }

    /// 目的：一次调用在当前运行锁下一次完成“刷新 → 判定 →（放行时）调用 → 调用后再刷新”。
    fn try_call_once(
        &self,
        k: &str,
        module: &str,
        name: &str,
        op: &str,
        args: &serde_json::Value,
        ask_available: bool,
    ) -> CallStep {
        let mut running = self.running.lock().expect("锁");
        let Some(run) = running.get_mut(k) else {
            let last = self.failed.lock().expect("锁").get(k).cloned();
            let why = match last {
                Some((why, _)) => {
                    format!("服务 {} 不可用：进程已结束（上次：{}）", k, why)
                }
                None => format!("服务 {} 不可用：未启动", k),
            };
            return CallStep::Finished(Err(why));
        };
        Self::refresh(run);
        if run.refresh_problem.is_some() {
            return CallStep::Finished(Err(format!(
                "服务 {} 的操作 {} 当前不可用：操作定义刷新验证失败，已冻结该服务的调用直到验证成功（详情见管理面）",
                k, op
            )));
        }
        let discovered = run.operations.clone();
        let adapter = run.adapter.clone();
        let approval = self
            .current_snapshot()
            .trust
            .approval(module, name)
            .cloned();
        let verdict = match judge(approval.as_ref(), &discovered, op) {
            Ok(v) => v,
            Err(e) => {
                return CallStep::Finished(Err(format!("服务 {} 的操作清单非法：{}", k, e)));
            }
        };
        match verdict {
            OpVerdict::Allowed => {
                let receipt = match run.instance.call(op, args) {
                    Ok(output) => Receipt { ok: true, output },
                    Err(e) => Receipt {
                        ok: false,
                        output: e,
                    },
                };
                // 调用后检查刷新：服务可能在这次调用里改了自己的定义。
                Self::refresh(run);
                let alive = run.instance.is_alive();
                let lease = run.lease.clone();
                let dead = if !alive { running.remove(k) } else { None };
                drop(running);
                if let Some(mut dead) = dead {
                    dead.instance.stop();
                    // 崩溃摘除同样要释放本实例的围栏授权；失败只记日志（残留由启动对账兜底）。
                    let _ = self.release_instance(&dead);
                    self.failed
                        .lock()
                        .expect("锁")
                        .insert(k.to_string(), ("服务进程已结束".to_string(), lease));
                }
                let output = match self.secrets.redact(module, &receipt.output) {
                    Ok(output) => output,
                    Err(e) => return CallStep::Finished(Err(e)),
                };
                CallStep::Finished(Ok(Receipt {
                    ok: receipt.ok,
                    output,
                }))
            }
            OpVerdict::Denied { affected: false } => {
                CallStep::Finished(Err(format!("服务（适配器 {}）没有操作 {}", adapter, op)))
            }
            OpVerdict::Denied { affected: true } => {
                let digest = match candidate_digest(&discovered) {
                    Ok(d) => d,
                    Err(e) => {
                        return CallStep::Finished(Err(format!(
                            "服务 {} 的操作清单非法：{}",
                            k, e
                        )));
                    }
                };
                if approval
                    .as_ref()
                    .is_some_and(|a| a.rejected().contains(&digest))
                {
                    return CallStep::Finished(Err(format!(
                        "服务 {} 的操作 {} 当前不可用：操作定义与已批准基线不一致，且用户已选择保留旧清单",
                        k, op
                    )));
                }
                if !ask_available {
                    return CallStep::Finished(Err(format!(
                        "服务 {} 的操作 {} 当前未获准调用：操作定义待用户确认（请在管理面查看并确认）",
                        k, op
                    )));
                }
                CallStep::Ask
            }
        }
    }
}

impl ResidentOps for ResidentsService {
    fn residents_version(&self) -> u64 {
        self.current_snapshot().version
    }

    fn residents_error(&self) -> Option<String> {
        self.current_snapshot().error.clone()
    }

    fn services(&self) -> Result<Vec<ServiceView>, String> {
        let roster = self.modules.roster();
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
                let reason = self.reason_for(decl);
                let live = self.refresh_live(&k);
                let declared = declared_ops(decl);
                let approval = self
                    .current_snapshot()
                    .trust
                    .approval(&m.manifest.id, name)
                    .cloned();
                let (state, _) = self.state_for(&m.manifest.id, name, live.is_some());
                // 暴露面：运行中且已确认过基线 → 已批准定义；未就绪或无基线 → module.yaml 静态声明。
                // 适配器发现但未获批准的新定义只留在运行态（待用户确认），绝不进模型工具面。
                let operations = match (&live, &approval) {
                    (Some(_), Some(a)) if a.has_baseline() => a
                        .operations()
                        .values()
                        .map(|r| r.operation.clone())
                        .collect(),
                    _ => declared,
                };
                let approval_state = approval_state(
                    approval.as_ref(),
                    live.as_ref().map(|l| l.operations.as_slice()),
                )?;
                out.push(ServiceView {
                    module: m.manifest.id.clone(),
                    name: name.clone(),
                    adapter: decl.adapter.clone(),
                    state,
                    operations,
                    reason,
                    run: run.to_string(),
                    approval: approval_state,
                    refresh_problem: live.and_then(|l| l.refresh_problem),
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
        let (mut instance, operations) = adapter.start(&spec)?;
        // 重复操作名是非法候选：fail-closed，不进入运行态。
        if let Err(e) = validate_unique(&operations) {
            instance.stop();
            let run = Running {
                instance,
                operations: Vec::new(),
                adapter: decl.adapter.clone(),
                lease: owner_lease,
                fence,
                fenced: !declared_full,
                refresh_problem: None,
                config_fingerprint: None,
            };
            let _ = self.release_instance(&run);
            return Err(format!("服务 {} 交回的操作清单非法：{}", k, e));
        }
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
                refresh_problem: None,
                config_fingerprint: None,
            },
        );
        // 这里只发现并记下当前清单；基线的建立 / 更新必须由用户显式确认（approve），开机拉起也不例外。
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
        out.extend(self.start_enabled_connections());
        out
    }

    fn call(
        &self,
        module: &str,
        name: &str,
        op: &str,
        args: &serde_json::Value,
        ask: Option<&dyn AskUser>,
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
        loop {
            match self.try_call_once(&k, module, name, op, args, ask.is_some()) {
                CallStep::Finished(result) => return result,
                CallStep::Ask => {
                    let Some(ask) = ask else {
                        return Err(format!(
                            "服务 {} 的操作 {} 当前未获准调用：操作定义待用户确认（请在管理面查看并确认）",
                            k, op
                        ));
                    };
                    // 同服务单飞：已有线程在问同一服务时不重复弹卡（也不在 running 锁内提问）。
                    let Some(_guard) = self.begin_ask(&k) else {
                        return Err(format!(
                            "服务 {} 的操作 {} 当前不可用：操作定义正在等待用户裁决",
                            k, op
                        ));
                    };
                    // 问之前按当前状态重判：状态可能在拿到单飞占位前已经变了（别人已答 / 服务已刷新）。
                    let current = match self.current_candidate(&k, module, name, op) {
                        Ok(Current::Allowed) => continue,
                        Ok(Current::FinishedErr(e)) => return Err(e),
                        Ok(Current::Candidate(c)) => c,
                        Err(e) => return Err(e),
                    };
                    let request = service_ask(
                        module,
                        name,
                        current.approval.as_ref(),
                        &current.discovered,
                        &current.digest,
                    )?;
                    let shown = current.digest;
                    let outcome = ask_user(Some(ask), &request);
                    match outcome {
                        AskOutcome::Chosen(id) if id == OPT_ACCEPT => {
                            // 只在候选仍是卡片上那份时写回；过期答案丢弃并按当前状态重判。
                            match self.current_candidate(&k, module, name, op) {
                                Ok(Current::Candidate(c)) if c.digest == shown => {
                                    self.approve_current(module, name, &c.discovered)?;
                                    continue;
                                }
                                Ok(Current::Allowed) => continue,
                                Ok(Current::Candidate(_)) => continue,
                                Ok(Current::FinishedErr(e)) => return Err(e),
                                Err(e) => return Err(e),
                            }
                        }
                        AskOutcome::Chosen(id) if id == OPT_KEEP_OLD => {
                            match self.current_candidate(&k, module, name, op) {
                                Ok(Current::Candidate(c)) if c.digest == shown => {
                                    self.reject_current(module, name, &c.digest)?;
                                    return Err(format!(
                                        "服务 {} 的操作 {} 当前不可用：已按你的选择保留旧清单（当前操作定义未获准）",
                                        k, op
                                    ));
                                }
                                Ok(Current::Allowed) => continue,
                                Ok(Current::Candidate(_)) => continue,
                                Ok(Current::FinishedErr(e)) => return Err(e),
                                Err(e) => return Err(e),
                            }
                        }
                        // NoAnswer / Stopped / NoOptions / 未知选项：一律按保留旧清单收场，但不落盘拒绝候选
                        // （只有用户明确选保留旧清单才持久化），下一次可重新询问。
                        _ => {
                            return Err(format!(
                                "服务 {} 的操作 {} 当前不可用：操作定义待用户确认（未获裁决，按保留旧清单处理）",
                                k, op
                            ));
                        }
                    }
                }
            }
        }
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
        self.reap_connections(lease, &mut errors);
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors.join("；"))
        }
    }

    fn service_detail(&self, module: &str, name: &str) -> Result<ServiceDetail, String> {
        let roster = self.modules.roster();
        let (_m, decl) = Self::locate(&roster, module, name)?;
        let k = key(module, name);
        let live = self.refresh_live(&k);
        let (state, _) = self.state_for(module, name, live.is_some());
        let reason = self.reason_for(decl);
        let approval = self
            .current_snapshot()
            .trust
            .approval(module, name)
            .cloned();
        let declared = declared_ops(decl);
        let approved: Vec<OperationRecord> = approval
            .as_ref()
            .filter(|a| a.has_baseline())
            .map(|a| a.operations().values().cloned().collect())
            .unwrap_or_default();
        let discovered: Vec<OperationRecord> = live
            .as_ref()
            .map(|l| l.operations.iter().map(record).collect())
            .unwrap_or_default();
        let empty = BTreeMap::new();
        let changes = match &live {
            Some(l) => {
                let baseline = approval.as_ref().map(|a| a.operations()).unwrap_or(&empty);
                diff(baseline, &l.operations)?
            }
            None => Vec::new(),
        };
        let approval_state = approval_state(
            approval.as_ref(),
            live.as_ref().map(|l| l.operations.as_slice()),
        )?;
        let candidate_digest = live
            .as_ref()
            .map(|l| candidate_digest(&l.operations))
            .transpose()?;
        let rejected = approval
            .as_ref()
            .map(|a| a.rejected().iter().cloned().collect())
            .unwrap_or_default();
        Ok(ServiceDetail {
            module: module.to_string(),
            name: name.to_string(),
            adapter: decl.adapter.clone(),
            state,
            reason,
            approval: approval_state,
            refresh_problem: live.and_then(|l| l.refresh_problem),
            approved,
            discovered,
            declared,
            changes,
            candidate_digest,
            rejected,
        })
    }

    fn approve_operations(
        &self,
        expected_version: u64,
        module: &str,
        name: &str,
    ) -> Result<ServiceDetail, String> {
        let base = self.preflight_write(expected_version)?;
        let k = key(module, name);
        let discovered = {
            let mut running = self.running.lock().expect("锁");
            let Some(run) = running.get_mut(&k) else {
                return Err(format!("服务 {} 未运行：先启动并发现操作定义，再确认", k));
            };
            Self::refresh(run);
            if let Some(problem) = &run.refresh_problem {
                return Err(format!(
                    "服务 {} 的操作定义刷新验证失败，不能确认：{}",
                    k, problem
                ));
            }
            let discovered = run.operations.clone();
            validate_unique(&discovered)?;
            discovered
        };
        let mut next = base.trust.clone();
        next.approve(module, name, &discovered)?;
        self.commit_trust(&base, next)?;
        self.service_detail(module, name)
    }

    fn keep_old_operations(
        &self,
        expected_version: u64,
        module: &str,
        name: &str,
    ) -> Result<ServiceDetail, String> {
        let base = self.preflight_write(expected_version)?;
        let k = key(module, name);
        let digest = {
            let mut running = self.running.lock().expect("锁");
            let Some(run) = running.get_mut(&k) else {
                return Err(format!("服务 {} 未运行：没有待确认的操作定义", k));
            };
            Self::refresh(run);
            if let Some(problem) = &run.refresh_problem {
                return Err(format!(
                    "服务 {} 的操作定义刷新验证失败，不能保留旧清单：{}",
                    k, problem
                ));
            }
            let discovered = run.operations.clone();
            candidate_digest(&discovered)?
        };
        let mut next = base.trust.clone();
        next.reject(module, name, &digest);
        self.commit_trust(&base, next)?;
        self.service_detail(module, name)
    }

    fn forget_module(&self, expected_version: u64, module: &str) -> Result<(), String> {
        let base = self.preflight_write(expected_version)?;
        let mut next = base.trust.clone();
        next.forget_module(module);
        self.commit_trust(&base, next)
    }

    fn connections(
        &self,
    ) -> Result<Vec<crate::units::business::residents::api::ConnectionView>, String> {
        self.connection_list()
    }

    fn upsert_connection(
        &self,
        expected_version: u64,
        draft: crate::units::business::residents::api::ConnectionDraft,
    ) -> Result<(), String> {
        self.connection_upsert(expected_version, draft)
    }

    fn remove_connection(&self, expected_version: u64, id: &str) -> Result<bool, String> {
        self.connection_remove(expected_version, id)
    }

    fn set_connection_enabled(
        &self,
        expected_version: u64,
        id: &str,
        enabled: bool,
    ) -> Result<(), String> {
        self.connection_set_enabled(expected_version, id, enabled)
    }

    fn connection_start(&self, id: &str, lease: &str) -> Result<Vec<Operation>, String> {
        self.connection_start_impl(id, lease)
    }

    fn connection_stop(&self, id: &str) -> Result<(), String> {
        self.connection_stop_impl(id)
    }

    fn connection_call(
        &self,
        id: &str,
        tool: &str,
        args: &serde_json::Value,
        ask: Option<&dyn crate::kernel::ports::AskUser>,
    ) -> Result<Receipt, String> {
        self.connection_call_impl(id, tool, args, ask)
    }

    fn connection_detail(
        &self,
        id: &str,
    ) -> Result<crate::units::business::residents::api::ConnectionDetail, String> {
        self.connection_detail_impl(id)
    }

    fn connection_approve_operations(
        &self,
        expected_version: u64,
        id: &str,
    ) -> Result<crate::units::business::residents::api::ConnectionDetail, String> {
        self.connection_approve_impl(expected_version, id)
    }

    fn connection_keep_old_operations(
        &self,
        expected_version: u64,
        id: &str,
    ) -> Result<crate::units::business::residents::api::ConnectionDetail, String> {
        self.connection_keep_old_impl(expected_version, id)
    }

    fn forget_connection(&self, expected_version: u64, id: &str) -> Result<(), String> {
        self.forget_connection_trust(expected_version, id)
    }
}
