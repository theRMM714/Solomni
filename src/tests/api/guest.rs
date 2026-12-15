//! 目的：guest 诊断动作——只给人，报告原样带出，缺 guest 如实拒绝。
//! 管：目录可见性、报告字段映射、缺 lease 的错误。
//! 不管：虚拟机档实现（`src/tests/vm/`）、动作分发（`tools.rs`）。
//! 联动：`src/units/business/vm/domain/diagnose.rs` 与 `src/units/business/runtime/api/action.rs`。

use super::super::builders::{agent_meta, sample_diagnosis, seed_session, vm_spec};
use super::super::doubles::InMemoryHistory;
use super::super::doubles::module_of;
use super::super::{ops_with, ops_with_vm};
use crate::units::business::runtime::api::{Caller, CommandCall, CommandResult};
use crate::units::business::session_model::api::{PROXY, SINGLE};
use crate::units::business::turn::turn::api::Output;
use std::sync::Arc;

struct DiagnosingVm {
    report: crate::units::business::vm::api::GuestDiagnosis,
}

impl crate::units::business::vm::api::Vm for DiagnosingVm {
    fn guest_start(
        &self,
        _spec: &crate::units::business::vm::api::GuestSpec,
    ) -> Result<(), String> {
        Ok(())
    }

    fn guest_run(
        &self,
        _lease: &str,
        _run: &crate::units::business::vm::api::GuestRun,
    ) -> crate::kernel::api::types::ToolOutcome {
        crate::kernel::api::types::ToolOutcome::new(false, "替身不跑命令".to_string())
    }

    fn guest_run_fenced(
        &self,
        _lease: &str,
        _run: &crate::units::business::vm::api::GuestRun,
        _fence: &crate::kernel::api::fence::FencePlan,
    ) -> crate::kernel::api::types::ToolOutcome {
        crate::kernel::api::types::ToolOutcome::new(false, "替身不跑命令".to_string())
    }

    fn stage_exec(
        &self,
        _lease: &str,
        _module: &str,
        _host: &std::path::Path,
        entry: &str,
    ) -> Result<String, String> {
        Ok(entry.to_string())
    }

    fn guest_packages(&self, _lease: &str) -> Option<Vec<String>> {
        None
    }

    fn guest_set_packages(&self, _lease: &str, _packages: Vec<String>) {}

    fn guest_wait_agent(&self, _lease: &str, _timeout: std::time::Duration) -> bool {
        false
    }

    fn guest_stop(&self, _lease: &str) {}

    fn guest_leases(&self) -> Vec<String> {
        Vec::new()
    }

    fn guest_diagnose(
        &self,
        _lease: &str,
    ) -> Result<crate::units::business::vm::api::GuestDiagnosis, String> {
        Ok(self.report.clone())
    }
}

#[test]
fn guest_diagnose_is_user_only_in_the_catalog() {
    let (_h, faces) = ops_with(vec![module_of("a")], Vec::new());
    let cat = faces.commands.list(&Caller::User, None).expect("动作目录");
    let entry = cat
        .iter()
        .find(|a| a.id == "guest_diagnose")
        .expect("人该在目录里看到诊断动作");
    assert!(
        entry
            .params
            .iter()
            .any(|p| p.name == "session_id" && p.required),
        "{:?}",
        entry
            .params
            .iter()
            .map(|p| (&p.name, p.required))
            .collect::<Vec<_>>()
    );

    let role = Caller::Role {
        role: "executor".to_string(),
        work: "w".to_string(),
        agent: "a".to_string(),
    };
    let cat = faces.commands.list(&role, None).expect("命令目录");
    assert!(
        cat.iter().any(|a| a.id == "guest_diagnose"),
        "命令目录不再按调用者身份隐藏"
    );
    let err = faces
        .commands
        .execute(CommandCall {
            id: "guest_diagnose".to_string(),
            args: serde_json::json!({ "session_id": "w" }),
            caller: role,
            out: Output::Final,
        })
        .unwrap_err();
    assert!(!err.contains("不接受这个调用者"), "{}", err);
}

#[test]
fn guest_diagnose_returns_the_guest_report_and_names_missing_guests() {
    let hist = Arc::new(InMemoryHistory::new());
    seed_session(
        &hist,
        "vmw",
        SINGLE,
        vec![agent_meta("a", &["a"], None)],
        vm_spec(),
    );
    seed_session(
        &hist,
        "hostw",
        SINGLE,
        vec![agent_meta("a", &["a"], None)],
        Default::default(),
    );
    seed_session(&hist, "p", PROXY, Vec::new(), vm_spec());
    let vm: Arc<dyn crate::units::business::vm::api::Vm + Send + Sync> = Arc::new(DiagnosingVm {
        report: sample_diagnosis("vmw"),
    });
    let (_h, faces) = ops_with_vm(vec![module_of("a")], Arc::clone(&hist), vm);

    match faces
        .commands
        .execute(CommandCall {
            id: "guest_diagnose".to_string(),
            args: serde_json::json!({ "session_id": "vmw" }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("诊断虚拟机档会话")
    {
        CommandResult::Done(v) => {
            assert_eq!(v.get("lease").and_then(|x| x.as_str()), Some("vmw"));
            assert_eq!(v.get("process_total").and_then(|x| x.as_u64()), Some(1));
            assert_cpu_and_memory_sections(&v);
            let procs = v
                .get("processes")
                .and_then(|x| x.as_array())
                .expect("进程表");
            assert_eq!(
                procs[0].get("comm").and_then(|x| x.as_str()),
                Some("probe"),
                "{v}"
            );
            assert_eq!(
                procs[0].get("rss_kb").and_then(|x| x.as_u64()),
                Some(2048),
                "{v}"
            );
        }
        _ => panic!("诊断要给结构化结果"),
    }

    // 本机档：没有 guest 可诊断。
    let err = faces
        .commands
        .execute(CommandCall {
            id: "guest_diagnose".to_string(),
            args: serde_json::json!({ "session_id": "hostw" }),
            caller: Caller::User,
            out: Output::Final,
        })
        .unwrap_err();
    assert!(err.contains("本机档"), "{}", err);

    // 代理根：虚拟机档与子工作共用顶层那台 guest，本身就可诊断（不再指向子工作）。
    let v = match faces
        .commands
        .execute(CommandCall {
            id: "guest_diagnose".to_string(),
            args: serde_json::json!({ "session_id": "p" }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("代理根虚拟机档可诊断")
    {
        CommandResult::Done(v) => v,
        _ => panic!("诊断要给结构化结果"),
    };
    assert_cpu_and_memory_sections(&v);
}

fn assert_cpu_and_memory_sections(v: &serde_json::Value) {
    assert!(
        v.get("memory")
            .and_then(|m| m.get("total_kb"))
            .and_then(|x| x.as_u64())
            .is_some(),
        "内存段：{v}"
    );
    assert!(
        v.get("cpu")
            .and_then(|c| c.get("idle_percent"))
            .and_then(|x| x.as_f64())
            .is_some(),
        "CPU 段：{v}"
    );
    assert!(
        v.get("loadavg").and_then(|l| l.as_array()).is_some(),
        "负载段：{v}"
    );
    assert!(
        v.get("mounts").and_then(|m| m.as_array()).is_some(),
        "挂载段：{v}"
    );
}
