//! 目的：vm 单元的用例与端口持有者。
//! 管：持 VmEngine / ShareBackend（R12），按租约管理 guest 生命周期
//!   （guest 与共享凭据同生共死；每次执行前后走共享的同步钩子）。
//! 不管：纯逻辑（domain/）、运行包库与选包（packages）；适配器（detail/）由组合根构造。
//! 联动：端口在 ports.rs；被 api::Vm 的调用方消费。

pub mod job;

use crate::kernel::api::host_probe::FileStamp;
use crate::kernel::api::host_probe::file_stamp;
use crate::kernel::api::types::ToolOutcome;
use crate::units::business::vm::api::Vm;
use crate::units::business::vm::domain::guest::{
    self as guest, GuestMount, GuestOs, GuestRun, GuestSpec, OutputLimit,
};
use crate::units::business::vm::ports::{GuestVm, ShareBackend, ShareGuard, VmEngine};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

/// 目的：一个租约的活体——guest、共享后端与它的凭据、它要同步的挂载清单。
struct Lease {
    vm: Box<dyn GuestVm>,
    /// 这**一台** guest 实际用的共享后端：同步走它（不同租约可以是不同的档）。
    share: Arc<dyn ShareBackend + Send + Sync>,
    guard: Box<dyn ShareGuard>,
    mounts: Vec<GuestMount>,
    /// 启动时实际装载的运行包（id@version）：新子会话据此判断要不要重建。
    packages: Vec<String>,
    /// 这份 guest 是什么 OS：命令路径按它译成 guest 拼法。
    os: GuestOs,
    /// 模块入口的本地副本（(模块, 入口) → (文件戳, guest 落点)）：没变就不重复复制。
    execs: BTreeMap<(String, String), (FileStamp, String)>,
}

/// 目的：虚拟机档单元——持 VM 引擎与**已实现的全部共享后端**，按会话租约管理 guest。
pub struct VmService {
    engine: Arc<dyn VmEngine + Send + Sync>,
    /// 已实现的共享后端（按优先序持有）：起 guest 时按 GuestSpec.shares 挑第一个落得上的。
    shares: Vec<Arc<dyn ShareBackend + Send + Sync>>,
    /// 租约 → 该租约的活体。每个活体自己一把锁：表锁只用来取/插，执行在**该租约自己的锁**下跑。
    guests: Mutex<BTreeMap<String, Arc<Mutex<Lease>>>>,
}

impl VmService {
    /// 目的：组合根专用——把已实现的共享后端都交进来（选哪一个不在这里定）。
    pub fn new(
        engine: Arc<dyn VmEngine + Send + Sync>,
        shares: Vec<Arc<dyn ShareBackend + Send + Sync>>,
    ) -> VmService {
        VmService {
            engine,
            shares,
            guests: Mutex::new(BTreeMap::new()),
        }
    }

    /// 目的：这次启动的共享后端候选：GuestSpec.shares 有就按它（按 id 认），没有就按本 service 持有的用户档。
    /// 约束：候选只收本 service 真持有的那些——传进来的 id 认不出就跳过（不 new 别人的适配器）。
    /// 约束：空候选只返回**非 emergency** 档；copy 只有在 GuestSpec.shares 显式写出时才可能被选中。
    fn candidates(&self, want: &[&'static str]) -> Vec<Arc<dyn ShareBackend + Send + Sync>> {
        if want.is_empty() {
            return self
                .shares
                .iter()
                .filter(|s| !s.is_emergency())
                .cloned()
                .collect();
        }
        want.iter()
            .filter_map(|id| self.shares.iter().find(|s| s.id() == *id).cloned())
            .collect()
    }
}

impl VmService {
    /// 目的：一次 guest 执行（可带 per-agent 围栏）——共享同步与命令通道在同一把租约锁下。
    fn run_guest(
        &self,
        lease: &str,
        run: &GuestRun,
        fence: Option<&crate::kernel::api::fence::FencePlan>,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> ToolOutcome {
        let entry = match self.guests.lock() {
            Ok(guests) => guests.get(lease).cloned(),
            Err(_) => return fail("guest 表锁坏了"),
        };
        let Some(entry) = entry else {
            return fail(&format!("这次会话没有活着的 guest（租约 {}）", lease));
        };
        // 全局表锁只用来取 entry；执行在该租约自己的锁下跑——跨租约因此真并行（同一租约仍串行）。
        let mut held = entry.lock().unwrap_or_else(|e| e.into_inner());
        let held = &mut *held;
        let translated =
            crate::units::business::vm::domain::guest::translate_run(run, held.os, &held.mounts);
        if let Err(why) = held.share.sync_in(held.vm.channel(), &held.mounts) {
            return fail(&format!("共享同步（进去）失败：{}", why));
        }
        let out = match fence {
            Some(fence) => {
                let mut access = crate::units::business::vm::domain::guest::GuestAccess::from_fence(
                    fence,
                    held.os,
                    &held.mounts,
                );
                // 本地执行卷的家目录只给 shell：模块工具的 HOME 是模块 userdata（它用 HOME 下的 config.json）。
                if !run.local_home {
                    access.exec_home.clear();
                }
                // 只读挂载的包前缀（/opt/...）也要进 per-agent 允许集：命令经 /usr/local/bin
                // 的软链调用包内解释器时，Landlock 检查的是目标路径。
                for m in &held.mounts {
                    if m.read_only && !m.guest.is_empty() {
                        access.ro_tree.push(m.guest.clone());
                    }
                }
                access.ro_tree.sort();
                access.ro_tree.dedup();
                held.vm
                    .channel()
                    .exec_fenced_cancellable(&translated, &access, cancel)
            }
            None => held.vm.channel().exec(&translated),
        };
        if let Err(why) = held.share.sync_out(held.vm.channel(), &held.mounts) {
            return fail(&format!("共享同步（回来）失败：{}", why));
        }
        out
    }
}

impl Vm for VmService {
    fn guest_start(&self, spec: &GuestSpec) -> Result<(), String> {
        if !self.engine.supports(&spec.image) {
            return Err(format!("引擎 {} 承载不了这份 guest 镜像", self.engine.id()));
        }
        // 选档在**这一刻**做：候选里第一个落得到这台引擎 + 这份 guest 上的就用它。
        // 因此同一进程里不同租约可以用不同的档，补齐作业装完共享工具后下一次启动就用上（不必重启）。
        let candidates = self.candidates(&spec.shares);
        let mut tried: Vec<&'static str> = Vec::new();
        let mut chosen: Option<Arc<dyn ShareBackend + Send + Sync>> = None;
        for share in &candidates {
            tried.push(share.id());
            if share.supports(self.engine.id(), &spec.image) {
                chosen = Some(Arc::clone(share));
                break;
            }
        }
        let Some(share) = chosen else {
            return Err(format!(
                "这份 guest 落不到引擎 {} 的任何共享后端上（试过：{}）",
                self.engine.id(),
                if tried.is_empty() {
                    "没有候选".to_string()
                } else {
                    tried.join("、")
                }
            ));
        };
        let (plan, guard) =
            share.prepare(self.engine.id(), &spec.mounts, spec.share_path.as_deref())?;
        // 拉起放在表锁之外：boot 要等 agent 起来（有界但可能要几十秒），别把别的租约的执行挡在表锁后面。
        let vm = self.engine.boot(spec, &plan)?;
        let entry = Arc::new(Mutex::new(Lease {
            vm,
            share,
            guard,
            mounts: spec.mounts.clone(),
            packages: Vec::new(),
            os: spec.image.os,
            execs: BTreeMap::new(),
        }));
        let previous = self
            .guests
            .lock()
            .map_err(|_| "guest 表锁坏了".to_string())?
            .insert(spec.lease.clone(), entry);
        // 同一租约重启：等它的在途执行收尾，再销毁旧的（幂等）。
        if let Some(old) = previous {
            stop_lease(&old);
        }
        Ok(())
    }

    fn guest_run(&self, lease: &str, run: &GuestRun) -> ToolOutcome {
        self.run_guest(lease, run, None, None)
    }

    fn guest_run_fenced(
        &self,
        lease: &str,
        run: &GuestRun,
        fence: &crate::kernel::api::fence::FencePlan,
    ) -> ToolOutcome {
        self.run_guest(lease, run, Some(fence), None)
    }

    fn guest_run_fenced_cancellable(
        &self,
        lease: &str,
        run: &GuestRun,
        fence: &crate::kernel::api::fence::FencePlan,
        cancel: Option<&std::sync::atomic::AtomicBool>,
    ) -> ToolOutcome {
        self.run_guest(lease, run, Some(fence), cancel)
    }

    /// 目的：把模块入口复制进 guest 本地副本（共享盘不承载执行位）；同一文件没变就复用上次的落点。
    /// 约束：只接受模块内的相对入口；失败如实拒绝，不回退到共享路径执行。
    fn stage_exec(
        &self,
        lease: &str,
        module: &str,
        host: &std::path::Path,
        entry: &str,
    ) -> Result<String, String> {
        let rel = entry.trim_start_matches("./").replace('\\', "/");
        if rel.is_empty()
            || rel
                .split('/')
                .any(|s| s.is_empty() || s == "." || s == "..")
        {
            return Err(format!(
                "模块入口不合法（只能是模块内的相对路径）：{}",
                entry
            ));
        }
        let stamp =
            file_stamp(host).map_err(|e| format!("读不到模块入口（{}）：{}", host.display(), e))?;
        let Some(entry) = self.guests.lock().ok().and_then(|g| g.get(lease).cloned()) else {
            return Err(format!("这次会话没有活着的 guest（租约 {}）", lease));
        };
        let mut held = entry.lock().unwrap_or_else(|e| e.into_inner());
        let held = &mut *held;
        if let Some((cached, dest)) = held.execs.get(&(module.to_string(), rel.clone()))
            && *cached == stamp
        {
            return Ok(dest.clone());
        }
        let dest = guest::staged_entry_path(module, &rel);
        let src = guest::guest_path(host, held.os, &held.mounts);
        let out = held.vm.channel().exec(&GuestRun {
            command: guest::stage_script(&src, &dest),
            args_json: "{}".to_string(),
            env: Vec::new(),
            cwd: String::new(),
            timeout_secs: 30,
            output_limit: OutputLimit::Head,
            local_home: false,
        });
        if !out.ok {
            return Err(format!("把模块入口落进 guest 失败：{}", out.output.trim()));
        }
        held.execs
            .insert((module.to_string(), rel), (stamp, dest.clone()));
        Ok(dest)
    }

    fn guest_packages(&self, lease: &str) -> Option<Vec<String>> {
        let entry = self.guests.lock().ok()?.get(lease).cloned()?;
        let held = entry.lock().unwrap_or_else(|e| e.into_inner());
        Some(held.packages.clone())
    }

    fn guest_set_packages(&self, lease: &str, packages: Vec<String>) {
        let Some(entry) = self.guests.lock().ok().and_then(|g| g.get(lease).cloned()) else {
            return;
        };
        let mut held = entry.lock().unwrap_or_else(|e| e.into_inner());
        held.packages = packages;
    }

    fn guest_wait_agent(&self, lease: &str, timeout: std::time::Duration) -> bool {
        let entry = match self.guests.lock() {
            Ok(guests) => guests.get(lease).cloned(),
            Err(_) => return false,
        };
        let Some(entry) = entry else {
            return false;
        };
        let deadline = std::time::Instant::now() + timeout;
        loop {
            // 每探一次短拿一次租约锁：探针不长时间挡住同一租约的其它调用。
            {
                let mut held = entry.lock().unwrap_or_else(|e| e.into_inner());
                if held.vm.channel().ping() {
                    return true;
                }
            }
            if std::time::Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    }

    fn guest_stop(&self, lease: &str) {
        let entry = match self.guests.lock() {
            Ok(mut guests) => guests.remove(lease),
            Err(_) => None,
        };
        if let Some(entry) = entry {
            stop_lease(&entry);
        }
    }

    fn guest_leases(&self) -> Vec<String> {
        self.guests
            .lock()
            .map(|g| g.keys().cloned().collect())
            .unwrap_or_default()
    }

    /// 目的：一次 guest **只读诊断**——系统动作，走 helper 诊断模式（与 per-agent 围栏同一条通道）。
    /// 约束：不跑共享同步（诊断不进出文件）；失败如实区分原因，绝不返回空诊断。
    fn guest_diagnose(
        &self,
        lease: &str,
    ) -> Result<crate::units::business::vm::api::GuestDiagnosis, String> {
        use crate::units::business::vm::domain::diagnose as diag;
        let entry = self
            .guests
            .lock()
            .map_err(|_| "guest 表锁坏了".to_string())?
            .get(lease)
            .cloned()
            .ok_or_else(|| diag::no_live_guest(lease))?;
        let mut held = entry.lock().unwrap_or_else(|e| e.into_inner());
        let held = &mut *held;
        // Windows / macOS guest 本期没有 helper 诊断模式（只有 Linux guest 装了 helper）。
        if held.os != GuestOs::Linux {
            return Err(diag::not_linux(held.os.as_str()));
        }
        // 只读系统允许集：**不**按 agent 围栏，只给诊断要读的只读根（rw / private / cwd 全空）。
        let access = guest::GuestAccess {
            agent: "guest-diagnose".to_string(),
            rw: Vec::new(),
            ro: Vec::new(),
            ro_tree: ["/proc", "/sys", "/dev", "/etc"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
            private: String::new(),
            exec_home: String::new(),
            cwd: String::new(),
            net: false,
            diagnose: true,
        };
        let run = GuestRun {
            command: String::new(),
            args_json: "{}".to_string(),
            env: Vec::new(),
            cwd: String::new(),
            timeout_secs: diag::DIAGNOSE_TIMEOUT_SECS,
            output_limit: OutputLimit::Head,
            local_home: false,
        };
        let out = held.vm.channel().exec_fenced(&run, &access);
        if out.ok {
            // 支持诊断的 helper 只打一个 JSON；旧 helper 会把空命令交给 /bin/sh（退出 0、输出为空或非 JSON）。
            if !out.output.contains('{') {
                return Err(diag::helper_unavailable(&first_detail(&out.output)));
            }
            return diag::parse_report(&out.output, lease);
        }
        // 超时优先：helper 的机器标记，或宿主外层的等待预算到点。
        if out.output.contains(diag::HELPER_TIMEOUT_MARKER) || out.output.contains("超时") {
            return Err(diag::timed_out());
        }
        // helper 真进了诊断模式、但 Python 侧自己失败（前缀是诊断专用的）：原因在它的原话里。
        if out.output.contains(diag::HELPER_DIAGNOSE_PREFIX) {
            return Err(diag::exec_failed(&first_detail(&out.output)));
        }
        // 失败后的**有界预检**（命令自带 timeout 10）：区分 helper 不在 / 缺 python3 / 通道不通。
        let probe = held.vm.channel().exec(&GuestRun {
            command: diag::probe_command(),
            args_json: "{}".to_string(),
            env: Vec::new(),
            cwd: String::new(),
            timeout_secs: diag::DIAGNOSE_TIMEOUT_SECS,
            output_limit: OutputLimit::Head,
            local_home: false,
        });
        let said = probe.output.trim().to_string();
        if said.contains(diag::PROBE_NO_HELPER) {
            return Err(diag::helper_unavailable(&first_detail(&said)));
        }
        if said.contains(diag::PROBE_NO_PYTHON) {
            return Err(diag::python_missing(&first_detail(&said)));
        }
        if probe.ok && said.contains(diag::PROBE_OK) {
            return Err(diag::exec_failed(&first_detail(&out.output)));
        }
        let detail = first_detail(&said);
        Err(diag::channel_down(if detail.is_empty() {
            "guest 没有回应诊断预检"
        } else {
            &detail
        }))
    }
}

/// 目的：失败现场只留第一行（QGA / helper 的原话，后面的行多是重复输出）。
fn first_detail(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("");
    if line.chars().count() > 200 {
        line.chars().take(200).collect()
    } else {
        line.to_string()
    }
}

/// 目的：销毁一份租约（杀 guest + 放共享凭据）；等它的在途执行收尾，幂等。
fn stop_lease(entry: &Arc<Mutex<Lease>>) {
    let mut held = entry.lock().unwrap_or_else(|e| e.into_inner());
    held.vm.stop();
    held.guard.release();
}

fn fail(why: &str) -> ToolOutcome {
    ToolOutcome::new(false, why.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::api::fence::{FencePlan, NetPolicy};
    use crate::tests::doubles::{FakeEngine, NamedShare};
    use crate::units::business::sandbox::api::GuestImage;
    use crate::units::business::vm::domain::diagnose as va;
    use crate::units::business::vm::ports::{GuestChannel, SharePlan};
    use std::path::PathBuf;
    use std::time::{Duration, Instant};

    fn shares() -> Vec<Arc<dyn ShareBackend + Send + Sync>> {
        vec![Arc::new(NamedShare::new("9p", true))]
    }

    fn spec(lease: &str) -> GuestSpec {
        GuestSpec {
            lease: lease.to_string(),
            image: GuestImage::linux("g", PathBuf::from("/guest/rootfs.qcow2"), None, None),
            mounts: Vec::new(),
            net: false,
            engine_path: None,
            share_path: None,
            shares: Vec::new(),
            seed: None,
            isolated: false,
            cache_disk: None,
            exec_disk: None,
        }
    }

    fn run(command: &str) -> GuestRun {
        GuestRun {
            command: command.to_string(),
            args_json: "{}".to_string(),
            env: Vec::new(),
            cwd: String::new(),
            timeout_secs: 30,
            output_limit: OutputLimit::Head,
            local_home: false,
        }
    }

    #[test]
    fn candidates_skip_emergency_unless_explicitly_named() {
        let svc = VmService::new(
            Arc::new(FakeEngine::new()),
            vec![
                Arc::new(NamedShare::new("9p", true)),
                Arc::new(NamedShare::new("copy", true).emergency()),
            ],
        );
        let ids = |xs: Vec<Arc<dyn ShareBackend + Send + Sync>>| -> Vec<&'static str> {
            xs.iter().map(|s| s.id()).collect()
        };
        assert_eq!(ids(svc.candidates(&[])), vec!["9p"], "空候选必须跳过应急档");
        assert_eq!(ids(svc.candidates(&["9p"])), vec!["9p"]);
        assert_eq!(
            ids(svc.candidates(&["copy"])),
            vec!["copy"],
            "显式点名才允许应急档"
        );
        assert!(
            svc.candidates(&["missing"]).is_empty(),
            "不认识的 id 不许 new 一个别的适配器"
        );
    }

    #[test]
    fn fenced_run_adds_read_only_mount_guest_roots_only() {
        let engine = FakeEngine::new();
        let vm = VmService::new(Arc::new(engine.clone()), shares());
        let mut s = spec("L");
        s.mounts = vec![
            GuestMount {
                host: PathBuf::from("/h/ro"),
                guest: "/mnt/ro".to_string(),
                read_only: true,
            },
            GuestMount {
                host: PathBuf::from("/h/rw"),
                guest: "/mnt/rw".to_string(),
                read_only: false,
            },
            GuestMount {
                host: PathBuf::from("/h/empty"),
                guest: String::new(),
                read_only: true,
            },
        ];
        vm.guest_start(&s).expect("guest_start");
        let fence = FencePlan {
            tag: "agent".to_string(),
            lease: "L".to_string(),
            home: PathBuf::new(),
            cwd: PathBuf::new(),
            grants: Vec::new(),
            net: NetPolicy::Off,
        };
        assert!(vm.guest_run_fenced("L", &run("echo hi"), &fence).ok);
        let recorded = engine
            .calls
            .lock()
            .expect("锁")
            .iter()
            .find(|c| c.starts_with("fenced:"))
            .cloned()
            .expect("应有一次 fenced 执行记录");
        assert!(recorded.contains("/mnt/ro"), "{recorded}");
        assert!(
            !recorded.contains("/mnt/rw"),
            "可写挂载不加入只读树：{recorded}"
        );
        assert!(
            !recorded.contains("/h/empty"),
            "空 guest 路径不加入只读树：{recorded}"
        );
    }

    /// 目的：本地执行卷的家目录只给 shell（local_home）；模块工具仍用模块 userdata 作 HOME。
    #[test]
    fn local_home_goes_only_to_shell_runs() {
        let engine = FakeEngine::new();
        let vm = VmService::new(Arc::new(engine.clone()), shares());
        vm.guest_start(&spec("L")).expect("guest_start");
        let fence = FencePlan {
            tag: "甲".to_string(),
            lease: "L".to_string(),
            home: PathBuf::from("/h/trees/t/s01"),
            cwd: PathBuf::from("/h/trees/t/s01"),
            grants: Vec::new(),
            net: NetPolicy::Off,
        };
        let mut shell = run("echo hi");
        shell.local_home = true;
        assert!(vm.guest_run_fenced("L", &shell, &fence).ok);
        let last = engine
            .calls
            .lock()
            .expect("锁")
            .iter()
            .rev()
            .find(|c| c.starts_with("fenced:"))
            .cloned()
            .expect("要有 fenced 记录");
        assert!(
            last.contains("/var/lib/solomni/work/agents/s01"),
            "shell 要拿 guest 本地执行卷的家目录：{last}"
        );

        let module = run("echo hi");
        assert!(!module.local_home, "模块工具默认不用本地执行卷的家目录");
        assert!(vm.guest_run_fenced("L", &module, &fence).ok);
        let last = engine
            .calls
            .lock()
            .expect("锁")
            .iter()
            .rev()
            .find(|c| c.starts_with("fenced:"))
            .cloned()
            .expect("要有 fenced 记录");
        assert!(
            !last.contains("/var/lib/solomni/work/agents/"),
            "模块工具的 HOME 是模块 userdata，不该被本地执行卷家目录顶掉：{last}"
        );
    }

    #[test]
    fn stage_exec_rejects_entries_outside_the_module() {
        let vm = VmService::new(Arc::new(FakeEngine::new()), shares());
        for bad in ["", "./", "a//b", "a/./b", "a/../b", "a/", "/abs"] {
            let err = vm
                .stage_exec("L", "m", std::path::Path::new("/no/such/file"), bad)
                .expect_err("非法入口必须拒绝");
            assert!(err.contains("模块入口不合法"), "{bad:?} → {err}");
        }
    }

    #[test]
    fn stage_exec_copies_once_per_stamp_and_reports_guest_failure() {
        let dir = crate::tests::scratch("vm-stage-exec");
        let host = dir.join("tool.sh");
        std::fs::write(&host, b"#!/bin/sh\necho hi\n").expect("写宿主角本");

        let engine = FakeEngine::new();
        let vm = VmService::new(Arc::new(engine.clone()), shares());
        vm.guest_start(&spec("L")).expect("guest_start");
        let dest = vm
            .stage_exec("L", "mod", &host, "./bin/tool")
            .expect("stage_exec 应成功");
        assert_eq!(dest, guest::staged_entry_path("mod", "bin/tool"));
        assert_eq!(
            engine
                .calls
                .lock()
                .expect("锁")
                .iter()
                .filter(|c| c.starts_with("run:"))
                .count(),
            1,
            "首次要把入口复制进 guest"
        );

        assert_eq!(
            vm.stage_exec("L", "mod", &host, "bin/tool")
                .expect("缓存命中"),
            dest
        );
        assert_eq!(
            engine
                .calls
                .lock()
                .expect("锁")
                .iter()
                .filter(|c| c.starts_with("run:"))
                .count(),
            1,
            "文件没变时不重复复制"
        );

        let mut failed = FakeEngine::new();
        failed.exec_result = Some(ToolOutcome::new(false, "boom".to_string()));
        let vm2 = VmService::new(Arc::new(failed), shares());
        vm2.guest_start(&spec("F")).expect("guest_start");
        let err = vm2
            .stage_exec("F", "mod", &host, "bin/tool")
            .expect_err("guest 复制失败要如实拒绝");
        assert!(err.contains("把模块入口落进 guest 失败：boom"), "{err}");
    }

    #[test]
    fn guest_packages_roundtrip_and_unknown_lease_is_none() {
        let vm = VmService::new(Arc::new(FakeEngine::new()), shares());
        vm.guest_start(&spec("L")).expect("guest_start");
        assert_eq!(
            vm.guest_packages("L"),
            Some(Vec::new()),
            "刚起的 guest 还没有记运行包"
        );
        vm.guest_set_packages("L", vec!["python@1".to_string()]);
        assert_eq!(vm.guest_packages("L"), Some(vec!["python@1".to_string()]));
        assert_eq!(vm.guest_packages("missing"), None);
    }

    #[test]
    fn guest_leases_are_sorted_and_removed_on_stop() {
        let vm = VmService::new(Arc::new(FakeEngine::new()), shares());
        vm.guest_start(&spec("b")).expect("guest_start b");
        vm.guest_start(&spec("a")).expect("guest_start a");
        assert_eq!(vm.guest_leases(), vec!["a".to_string(), "b".to_string()]);
        vm.guest_stop("a");
        assert_eq!(vm.guest_leases(), vec!["b".to_string()]);
    }

    struct SilentChannel;
    impl GuestChannel for SilentChannel {
        fn exec(&mut self, _run: &GuestRun) -> ToolOutcome {
            ToolOutcome::new(false, "silent".to_string())
        }
        fn ping(&mut self) -> bool {
            false
        }
    }
    struct SilentVm(SilentChannel);
    impl GuestVm for SilentVm {
        fn channel(&mut self) -> &mut dyn GuestChannel {
            &mut self.0
        }
        fn stop(&mut self) {}
    }
    struct SilentEngine;
    impl VmEngine for SilentEngine {
        fn id(&self) -> &'static str {
            "silent"
        }
        fn supports(&self, _guest: &GuestImage) -> bool {
            true
        }
        fn boot(&self, _spec: &GuestSpec, _share: &SharePlan) -> Result<Box<dyn GuestVm>, String> {
            Ok(Box::new(SilentVm(SilentChannel)))
        }
    }

    #[test]
    fn guest_wait_agent_has_a_bounded_timeout_and_fast_success() {
        let vm = VmService::new(Arc::new(SilentEngine), shares());
        vm.guest_start(&spec("L")).expect("guest_start");
        let started = Instant::now();
        assert!(!vm.guest_wait_agent("L", Duration::from_millis(250)));
        assert!(started.elapsed() >= Duration::from_millis(1500));
        assert!(!vm.guest_wait_agent("missing", Duration::from_millis(1)));

        let vm = VmService::new(Arc::new(FakeEngine::new()), shares());
        vm.guest_start(&spec("T")).expect("guest_start");
        assert!(vm.guest_wait_agent("T", Duration::from_millis(1)));
    }

    fn fail_diag(text: &str) -> Option<ToolOutcome> {
        Some(ToolOutcome::new(false, text.to_string()))
    }
    fn ok_diag(text: &str) -> Option<ToolOutcome> {
        Some(ToolOutcome::new(true, text.to_string()))
    }

    fn diagnose_with(
        fenced_output: Option<String>,
        fenced_result: Option<ToolOutcome>,
        exec_result: Option<ToolOutcome>,
    ) -> Result<crate::units::business::vm::api::GuestDiagnosis, String> {
        let engine = FakeEngine {
            fenced_output,
            fenced_result,
            exec_result,
            ..Default::default()
        };
        let vm = VmService::new(Arc::new(engine), shares());
        vm.guest_start(&spec("L")).expect("guest_start");
        vm.guest_diagnose("L")
    }

    #[test]
    fn guest_diagnose_rejects_missing_and_non_linux_guests() {
        let vm = VmService::new(Arc::new(FakeEngine::new()), shares());
        let err = vm.guest_diagnose("missing").expect_err("没活 guest 要拒绝");
        assert!(err.contains("没有活着的 guest"), "{err}");

        let mut s = spec("W");
        s.image.os = GuestOs::Windows;
        vm.guest_start(&s).expect("guest_start");
        let err = vm
            .guest_diagnose("W")
            .expect_err("非 Linux guest 不假装有诊断");
        assert_eq!(
            err,
            crate::units::business::vm::domain::diagnose::not_linux("windows")
        );
    }

    #[test]
    fn guest_diagnose_parses_the_helper_report_and_maps_failure_reasons() {
        let raw = serde_json::json!({
            "uptime_secs": 1234.5,
            "loadavg": [0.1, 0.2, 0.3],
            "process_total": 1,
            "truncated": false,
            "processes": [{ "pid": 1, "ppid": 0, "state": "S", "cpu_percent": 0.0, "rss_kb": 2048, "etime_secs": 30, "comm": "init", "args": "/sbin/init" }],
            "memory": { "total_kb": 1000, "available_kb": 500, "free_kb": 400, "buffers_kb": 10, "cached_kb": 90, "swap_total_kb": 0, "swap_free_kb": 0, "used_percent": 50.0 },
            "cpu": { "user": 1, "nice": 0, "system": 2, "idle": 97, "iowait": 0, "irq": 0, "softirq": 0, "steal": 0, "idle_percent": 97.0 },
            "mounts": [{ "source": "/dev/sda", "target": "/", "fstype": "ext4", "total_kb": 100, "free_kb": 50 }],
            "guest": { "kernel": "6.1", "nproc": 2 }
        }).to_string();
        let engine = FakeEngine {
            fenced_output: Some(raw),
            ..Default::default()
        };
        let vm = VmService::new(Arc::new(engine), shares());
        vm.guest_start(&spec("L")).expect("guest_start");
        let got = vm.guest_diagnose("L").expect("合法 JSON 要能解析");
        assert_eq!(got.lease, "L");
        assert_eq!(got.process_total, 1);
        assert_eq!(got.processes.len(), 1);
        assert_eq!(got.guest.kernel, "6.1");

        // 旧 helper 输出没有 JSON：不能当作空诊断。
        let err = diagnose_with(Some("old helper output".to_string()), None, None)
            .expect_err("没有 JSON 要判助手不可用");
        assert!(err.contains("guest 诊断助手不在或不支持"), "{err}");
        assert!(
            err.contains("old helper output"),
            "错误要带第一行现场：{err}"
        );

        let err = diagnose_with(None, fail_diag(va::HELPER_TIMEOUT_MARKER), None)
            .expect_err("timeout 标记要判超时");
        assert!(err.contains("guest 诊断超时"), "{err}");
        let err = diagnose_with(None, fail_diag("命令超时"), None).expect_err("中文超时也要判超时");
        assert!(err.contains("guest 诊断超时"), "{err}");

        let msg = format!("{}boom", va::HELPER_DIAGNOSE_PREFIX);
        let err = diagnose_with(None, fail_diag(&msg), None)
            .expect_err("helper 自己报的诊断失败要原样透出");
        assert!(
            err.contains("guest 诊断执行失败：solomni-guest-diagnose: boom"),
            "{err}"
        );
    }

    #[test]
    fn guest_diagnose_probe_branches_do_not_confuse_their_markers() {
        let fail = || fail_diag("fail");
        let err = diagnose_with(None, fail(), fail_diag(va::PROBE_NO_HELPER))
            .expect_err("no-helper 预检");
        assert!(err.contains("guest 诊断助手不在或不支持"), "{err}");
        let err = diagnose_with(None, fail(), fail_diag(va::PROBE_NO_PYTHON))
            .expect_err("no-python 预检");
        assert!(err.contains("guest 缺 python3"), "{err}");
        let err = diagnose_with(None, fail(), ok_diag(va::PROBE_OK))
            .expect_err("probe ok 说明是执行失败");
        assert!(err.contains("guest 诊断执行失败：fail"), "{err}");
        let err = diagnose_with(None, fail(), fail_diag(va::PROBE_OK))
            .expect_err("probe 未成功就不能当 preflight ok");
        assert!(
            err.contains("QGA 通道不通"),
            "probe.ok=false 不能误判成 exec_failed：{err}"
        );
        let err = diagnose_with(None, fail(), ok_diag("别的输出"))
            .expect_err("probe ok 但标记不在也不能当 preflight ok");
        assert!(err.contains("QGA 通道不通"), "{err}");
        let err = diagnose_with(None, fail(), fail_diag("")).expect_err("空预检输出");
        assert!(err.contains("guest 没有回应诊断预检"), "{err}");
    }

    #[test]
    fn first_detail_skips_blank_lines_and_truncates_after_200_chars() {
        assert_eq!(first_detail("\n   \n  hello \nworld"), "hello");
        assert_eq!(first_detail("  \n\n"), "");
        let long = "x".repeat(201);
        assert_eq!(first_detail(&long).chars().count(), 200);
        let exact = "y".repeat(200);
        assert_eq!(first_detail(&exact), exact);
    }
}
