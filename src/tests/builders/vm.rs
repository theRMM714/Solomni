//! 目的：虚拟机档的测试脚手架——造一份"看起来正常"的诊断报告。
//! 管：`GuestDiagnosis` 与它嵌套结构的样例值。
//! 不管：诊断的采集与解析（`src/units/business/vm/domain/diagnose.rs`）、档位与就绪（`exec.rs` 的 `vm_spec`）。
//! 联动：`src/tests/api/guest.rs` 的诊断动作用例。

use crate::units::business::vm::domain::diagnose as va;

/// 目的：一份可断言的诊断报告——一个忙进程、半用内存、八五空闲、单条 overlay 根挂载。
/// 约束：字段逐个手写（这些类型只有 `Serialize`，不能反序列化造）；`GuestDiagnosis` 加字段时同步这里。
pub(crate) fn sample_diagnosis(lease: &str) -> crate::units::business::vm::api::GuestDiagnosis {
    va::GuestDiagnosis {
        lease: lease.to_string(),
        uptime_secs: 1234.5,
        loadavg: [0.5, 0.4, 0.3],
        process_total: 1,
        truncated: false,
        processes: vec![va::GuestProcess {
            pid: 42,
            ppid: 1,
            state: "R".to_string(),
            cpu_percent: 12.5,
            rss_kb: 2048,
            etime_secs: 30,
            comm: "probe".to_string(),
            args: "probe --busy".to_string(),
        }],
        memory: va::GuestMemory {
            total_kb: 2_097_152,
            available_kb: 1_048_576,
            free_kb: 524_288,
            buffers_kb: 1024,
            cached_kb: 4096,
            swap_total_kb: 0,
            swap_free_kb: 0,
            used_percent: 50.0,
        },
        cpu: va::GuestCpu {
            user: 100,
            nice: 0,
            system: 50,
            idle: 900,
            iowait: 5,
            irq: 0,
            softirq: 1,
            steal: 0,
            idle_percent: 85.0,
        },
        mounts: vec![va::GuestMountInfo {
            source: "overlay".to_string(),
            target: "/".to_string(),
            fstype: "overlay".to_string(),
            total_kb: 4_194_304,
            free_kb: 2_097_152,
        }],
        guest: va::GuestMeta {
            kernel: "6.1.0".to_string(),
            nproc: 2,
        },
    }
}
