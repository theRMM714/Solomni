//! 目的：虚拟机档就绪判定的适配器边界用例（宿主探针替身驱动）。
//! 管：平台提示、组合表、共享档选择、工具/guest 就绪与拒绝文案。
//! 不管：真实宿主探测（`kernel::detail::HostProbeAdapter`）；虚拟机启动与共享后端（T4/T5）。
//! 联动：`src/units/business/vm/domain/exec.rs`；替身 `tests::doubles::FixedProbe`。

use crate::tests::doubles::FixedProbe;
use crate::units::business::sandbox::api::{GuestClients, GuestImage, GuestOs};
#[cfg(target_os = "linux")]
use crate::units::business::vm::domain::exec::share_requirement;
use crate::units::business::vm::domain::exec::{
    Need, SMBD_BIN, VIRTIOFSD_BIN, VmInputs, capability_refusal, copy_share_setting,
    default_combos, dep, effective_combo_label, host_verified, hypervisor_hint, hypervisor_how,
    hypervisor_kind, refusal_text, share_available, share_carries, share_chain, share_how,
    share_tool_of, tier_readiness, tier_refusal, tool_fault, top_user_combo, vm_requirements,
};
use crate::units::business::vm::domain::tool::{ToolPath, VmTools};
use crate::units::pure::exec_model::api::{Fix, FixKind, Requirement, Side, TargetSpec};
use std::path::{Path, PathBuf};

fn default_tools() -> VmTools {
    VmTools {
        qemu: ToolPath::default(),
        share: ToolPath::default(),
    }
}

#[test]
fn platform_hints_and_dependency_ids_are_platform_specific() {
    if cfg!(windows) {
        assert_eq!(hypervisor_kind(), "Windows 虚拟机平台");
        assert!(hypervisor_hint().contains("虚拟机平台"));
        assert!(hypervisor_how().contains("VirtualMachinePlatform"));
    } else if cfg!(target_os = "linux") {
        assert_eq!(hypervisor_kind(), "Linux KVM（/dev/kvm）");
        assert!(hypervisor_hint().contains("/dev/kvm"));
        assert!(hypervisor_how().contains("/dev/kvm"));
    } else if cfg!(target_os = "macos") {
        assert_eq!(hypervisor_kind(), "macOS 虚拟化框架");
        assert!(hypervisor_hint().contains("macOS 11"));
        assert!(hypervisor_how().contains("macOS 11"));
    } else {
        assert_eq!(hypervisor_kind(), "未知");
        assert!(hypervisor_hint().contains("没有接入"));
        assert!(hypervisor_how().contains("未接入"));
    }
    assert_eq!(
        dep("vm.qemu"),
        vec![format!("vm.qemu.{}", std::env::consts::OS)],
        "依赖 id 必须带宿主平台后缀"
    );
    assert!(share_how("smb").contains("smbd"));
    assert!(share_how("virtiofs").contains("virtiofsd"));
    assert!(share_how("9p").contains("共享档"));
}

#[test]
fn verified_hosts_and_combo_tables_are_pinned() {
    assert!(host_verified("linux"));
    assert!(host_verified("windows"));
    assert!(!host_verified("macos"), "macOS 还没真机验收，不是已验平台");
    assert!(!host_verified("plan9"));

    let combos = |host: &str| -> Vec<(&'static str, &'static str)> {
        default_combos(host)
            .iter()
            .map(|c| (c.engine, c.share))
            .collect()
    };
    assert_eq!(combos("linux"), vec![("qemu", "virtiofs"), ("qemu", "9p")]);
    assert_eq!(combos("macos"), vec![("vz", "virtiofs"), ("qemu", "9p")]);
    assert_eq!(combos("windows"), vec![("qemu", "smb")]);
    assert!(combos("plan9").is_empty(), "没登记的平台不给伪组合");
}

#[test]
fn copy_share_setting_only_accepts_the_copy_token() {
    assert!(copy_share_setting(Some("copy")));
    assert!(copy_share_setting(Some("  COPY  ")), "大小写与空白都归一");
    assert!(!copy_share_setting(Some("copycat")));
    assert!(!copy_share_setting(Some("")));
    assert!(!copy_share_setting(None));
}

#[test]
fn share_tool_and_carries_cover_every_share_and_client() {
    assert_eq!(share_tool_of("virtiofs"), Some(VIRTIOFSD_BIN));
    assert_eq!(share_tool_of("smb"), Some(SMBD_BIN));
    assert_eq!(share_tool_of("9p"), None);
    assert_eq!(share_tool_of("copy"), None);
    assert_eq!(share_tool_of("nfs"), None);

    let all = GuestClients {
        nine_p: true,
        virtio_fs: true,
        cifs: true,
    };
    let mut img = GuestImage::linux("g", PathBuf::from("/g/rootfs.qcow2"), None, None);
    img.clients = all;
    for share in ["virtiofs", "9p", "smb", "copy"] {
        assert!(share_carries(share, "qemu", &img));
        assert!(!share_carries(share, "vz", &img));
    }
    assert!(!share_carries("nfs", "qemu", &img), "未知共享档一律 false");
    let mut no_virtio = img.clone();
    no_virtio.clients.virtio_fs = false;
    assert!(!share_carries("virtiofs", "qemu", &no_virtio));
    let mut no_9p = img.clone();
    no_9p.clients.nine_p = false;
    assert!(!share_carries("9p", "qemu", &no_9p));
    let mut no_cifs = img.clone();
    no_cifs.clients.cifs = false;
    assert!(!share_carries("smb", "qemu", &no_cifs));

    let mut win = img.clone();
    win.os = GuestOs::Windows;
    assert!(
        !share_carries("copy", "qemu", &win),
        "copy 脚本只支持 Linux guest"
    );
    let mut mac = img.clone();
    mac.os = GuestOs::Macos;
    assert!(
        !share_carries("copy", "qemu", &mac),
        "copy 脚本只支持 Linux guest"
    );
}

#[test]
fn tool_fault_names_the_route_and_why_in_every_case() {
    let mut probe = FixedProbe::default();
    assert_eq!(
        tool_fault(&ToolPath::default(), Need::Present, &probe),
        "PATH 上没有，项目内也没有补齐"
    );
    let registered = ToolPath::new(Some("/reg/qemu"), None);
    assert_eq!(
        tool_fault(&registered, Need::Present, &probe),
        "登记的 /reg/qemu 不在场，项目内也没有补齐"
    );

    probe.files.push(PathBuf::from("/reg/qemu"));
    probe.not_executable.push(PathBuf::from("/reg/qemu"));
    assert_eq!(
        tool_fault(&registered, Need::Runnable, &probe),
        "登记的 /reg/qemu 不能执行，项目内也没有补齐"
    );
    assert_eq!(
        tool_fault(&registered, Need::Present, &probe),
        "登记的 /reg/qemu 不能用，项目内也没有补齐"
    );

    let both = ToolPath::new(Some("/reg/qemu"), Some("/prov/qemu"));
    let text = tool_fault(&both, Need::Present, &probe);
    assert!(
        text.contains("项目内补齐的那份在 /prov/qemu（清空登记即可改用）"),
        "{text}"
    );
    probe.files.push(PathBuf::from("/prov/qemu"));
    assert_eq!(
        tool_fault(
            &ToolPath::new(None, Some("/prov/qemu")),
            Need::Present,
            &probe
        ),
        "项目内补齐的那份不能用：/prov/qemu"
    );
}

#[test]
fn share_chain_filters_by_host_engine_and_tool() {
    let tools = ToolPath::default();
    let empty = FixedProbe::default();
    assert_eq!(share_chain("linux", &tools, &empty), vec!["9p"]);
    assert_eq!(share_chain("macos", &tools, &empty), vec!["9p"]);
    assert!(
        share_chain("windows", &tools, &empty).is_empty(),
        "Windows 缺 smbd 就没有用户共享档"
    );
    assert!(share_chain("plan9", &tools, &empty).is_empty());

    let mut with_virtiofsd = FixedProbe::default();
    with_virtiofsd.exes.push("virtiofsd".to_string());
    assert_eq!(
        share_chain("linux", &tools, &with_virtiofsd),
        vec!["virtiofs", "9p"],
        "Linux 有 virtiofsd 时 virtiofs 排前、9p 兜底"
    );
    assert_eq!(
        share_chain("macos", &tools, &with_virtiofsd),
        vec!["9p"],
        "macOS 的 vz/virtiofs 组合不是 qemu 能试的，不能被并进 qemu 链"
    );
    let mut with_smbd = FixedProbe::default();
    with_smbd.exes.push("smbd".to_string());
    assert_eq!(share_chain("windows", &tools, &with_smbd), vec!["smb"]);
}

#[test]
fn share_available_requires_a_user_share_and_a_runnable_tool() {
    let tools = ToolPath::default();
    let mut probe = FixedProbe::default();
    assert!(share_available("9p", &tools, &probe), "9p 不需要外部工具");
    assert!(!share_available("virtiofs", &tools, &probe));
    assert!(
        !share_available("copy", &tools, &probe),
        "copy 不是用户共享档"
    );
    assert!(!share_available("nfs", &tools, &probe));
    probe.exes.push("virtiofsd".to_string());
    assert!(share_available("virtiofs", &tools, &probe));
    assert!(!share_available("smb", &tools, &probe));
}

#[test]
fn effective_combo_label_reads_the_first_available_user_share() {
    let tools = ToolPath::default();
    let probe = FixedProbe::default();
    let expected = if cfg!(any(target_os = "linux", target_os = "macos")) {
        "qemu/9p"
    } else {
        "未定"
    };
    assert_eq!(effective_combo_label(&tools, &probe), expected);
    if cfg!(target_os = "linux") {
        let mut probe = FixedProbe::default();
        probe.exes.push("virtiofsd".to_string());
        assert_eq!(effective_combo_label(&tools, &probe), "qemu/virtiofs");
    }
}

#[cfg(target_os = "linux")]
#[test]
fn share_requirement_explains_top_choice_and_which_share_is_used() {
    let mut probe = FixedProbe::default();
    let unmet_top = share_requirement(&ToolPath::default(), &probe);
    assert!(unmet_top.met);
    assert!(unmet_top.detail.contains("使用 9p"), "{}", unmet_top.detail);

    probe.exes.push("virtiofsd".to_string());
    let chosen = share_requirement(&ToolPath::default(), &probe);
    assert!(chosen.met);
    assert_eq!(chosen.detail, "共享档 virtiofs 可用（PATH：virtiofsd）");
}
#[test]
fn vm_requirements_reports_machine_facts_with_details_fixes_and_dependency_ids() {
    let mut probe = FixedProbe {
        hypervisor: true,
        ..Default::default()
    };
    let tools = default_tools();
    let inputs = VmInputs {
        tools: &tools,
        probe: &probe,
    };
    let rs = vm_requirements(&inputs);
    let hyper = rs
        .iter()
        .find(|r| r.id == "hypervisor")
        .expect("hypervisor 项");
    assert!(hyper.met);
    let guest = rs.iter().find(|r| r.id == "guest").expect("guest 项");
    let ok = cfg!(any(windows, target_os = "linux"));
    assert_eq!(guest.met, ok, "{}", guest.detail);
    assert!(ok || guest.detail.contains("尚未真机验收"));
    let qemu = rs.iter().find(|r| r.id == "qemu").expect("qemu 项");
    assert!(!qemu.met, "没有 qemu 就不能判 met");
    let wants_download = cfg!(any(windows, target_os = "linux"));
    assert_eq!(
        qemu.fix.kind,
        if wants_download {
            FixKind::Download
        } else {
            FixKind::None
        }
    );
    if wants_download {
        assert_eq!(
            qemu.fix.deps,
            vec![format!("vm.qemu.{}", std::env::consts::OS)]
        );
    }
    if cfg!(target_os = "linux") {
        assert!(
            hyper.detail.contains("Linux KVM（/dev/kvm）"),
            "{}",
            hyper.detail
        );
        assert!(
            guest.detail.contains("默认组合 qemu/9p"),
            "{}",
            guest.detail
        );
    }

    probe.hypervisor = false;
    let rs = vm_requirements(&VmInputs {
        tools: &tools,
        probe: &probe,
    });
    let hyper = rs
        .iter()
        .find(|r| r.id == "hypervisor")
        .expect("hypervisor 项");
    assert!(!hyper.met);
    assert_eq!(hyper.fix.kind, FixKind::HostSetting);
    assert_eq!(hyper.fix.summary, hypervisor_how());
    if cfg!(target_os = "linux") {
        assert!(
            hyper.detail.contains("虚拟机监视器不可用"),
            "{}",
            hyper.detail
        );
    }
}

#[test]
fn tier_readiness_needs_a_guest_and_the_base_fix_follows_the_platform() {
    let probe = FixedProbe {
        hypervisor: true,
        ..Default::default()
    };
    let tools = default_tools();
    let spec = TargetSpec {
        side: Side::Guest,
        guest: None,
        ..Default::default()
    };
    let readiness = tier_readiness(Path::new("/nonexistent"), &spec, &tools, &probe);
    let base = readiness
        .requirements
        .iter()
        .find(|r| r.id == "base")
        .expect("base 项");
    assert!(!base.met);
    assert_eq!(base.detail, "没有选定虚拟根");
    let wants_download = cfg!(any(windows, target_os = "linux"));
    assert_eq!(
        base.fix.kind,
        if wants_download {
            FixKind::Download
        } else {
            FixKind::None
        }
    );
    if wants_download {
        assert_eq!(
            base.fix.deps,
            vec![format!("vm.guest.{}", std::env::consts::OS)]
        );
    }
    let host = TargetSpec {
        side: Side::Host,
        ..Default::default()
    };
    assert!(
        tier_readiness(Path::new("/nonexistent"), &host, &tools, &probe)
            .requirements
            .is_empty()
    );
}

#[test]
fn refusal_texts_explain_only_unmet_requirements() {
    let probe = FixedProbe::default();
    let tools = default_tools();
    let vm = VmInputs {
        tools: &tools,
        probe: &probe,
    };
    let text = capability_refusal(&vm).expect("缺前置时必须有拒绝理由");
    assert!(text.contains("虚拟机档现在不可用"), "{text}");
    assert!(text.contains("请换本机档"), "{text}");
    let spec = TargetSpec {
        side: Side::Guest,
        guest: None,
        ..Default::default()
    };
    let text = tier_refusal(Path::new("/nonexistent"), &spec, &tools, &probe)
        .expect("缺虚拟根时必须有拒绝理由");
    assert!(text.contains("没有选定虚拟根"), "{text}");
    let host = TargetSpec {
        side: Side::Host,
        ..Default::default()
    };
    assert!(tier_refusal(Path::new("/nonexistent"), &host, &tools, &probe).is_none());
    assert!(refusal_text("x", &[Requirement::met("a", "a", "ok")]).is_none());
    let msg = refusal_text("x", &[Requirement::unmet("a", "a", "缺A", Fix::none())])
        .expect("有 unmet 就必须有理由");
    assert!(msg.starts_with("x（缺A）"), "{msg}");
    assert!(msg.contains("把缺的装进项目内"), "{msg}");
}

#[test]
fn top_user_combo_picks_the_performance_first_user_share_for_this_host() {
    let got = top_user_combo().map(|c| c.share);
    if cfg!(target_os = "linux") {
        assert_eq!(got, Some("virtiofs"));
    } else if cfg!(target_os = "macos") {
        assert_eq!(
            got,
            Some("9p"),
            "macOS 的首选 vz 不是 qemu 链，qemu 的 9p 才是用户组合"
        );
    } else if cfg!(windows) {
        assert_eq!(got, Some("smb"));
    } else {
        assert_eq!(got, None);
    }
}
