//! 目的：执行档位的纯逻辑——承载判定与就绪检测（这一档现在能不能跑）。
//! 管：虚拟机档的前置条件清单（`Requirement`，含每项怎么补）、共享档选择、本机能否承载虚拟机档。
//! 不管：执行计划与入口诊断（`catalog` 的 `packages` 与 `modules`）、包库与选包（`packages`）、目录遍历与 guest 启动（`detail/` 与 guest 后端）、会话档案（`session`）、实际的工具进程执行（`tools`）。
//! 联动：契约见 docs/vm/README.md 与 RUNTIME_SPEC.md；TargetSpec 是 kernel 的共享形状；被 runtime 与呈现层经 api.rs 消费。

use crate::kernel::ports::HostProbe;
use crate::units::business::sandbox::api::{GuestAgent, GuestImage, GuestOs};
use crate::units::business::vm::domain::tool::{ToolPath, ToolSource, VmTools};
use crate::units::pure::exec_model::api::{Fix, Readiness, Requirement, Side, TargetSpec};
use crate::units::resource::vmstore::api::resolve_guest;
use std::path::Path;

/// 目的：虚拟机监视器不可用时该怎么提示（各平台如实说各自的前置条件）。
pub fn hypervisor_hint() -> &'static str {
    if crate::kernel::api::platform::IS_WINDOWS {
        "本机虚拟机监视器不可用（要启用「虚拟机平台」组件）"
    } else if crate::kernel::api::platform::IS_LINUX {
        "本机虚拟机监视器不可用（要有 /dev/kvm）"
    } else if crate::kernel::api::platform::IS_MACOS {
        "本机虚拟机监视器不可用（需要 macOS 11 及以上）"
    } else {
        "本平台没有接入虚拟机档"
    }
}

/// 目的：一条虚拟机相关依赖在 `dependencies.yaml` 里的 id（带宿主平台后缀）：补齐时按它找条目。
fn dep(base: &str) -> Vec<String> {
    vec![format!("{}.{}", base, std::env::consts::OS)]
}

/// 目的：虚拟机档检测的入参：两件外部工具的位置事实（登记值 + 项目内补齐）+ 宿主探测端口。
pub struct VmInputs<'a> {
    /// 目的：这一对工具的位置事实；来源与优先级见 domain::tool。
    pub tools: &'a VmTools,
    /// 目的：本机事实探测（读环境、查路径存在性都在它后面，见 ports::HostProbe）。
    pub probe: &'a dyn HostProbe,
}

/// 目的：QEMU 可执行文件名（各平台同名；平台扩展名由适配层的探测实现处理）。
pub const QEMU_BIN: &str = "qemu-system-x86_64";

/// 目的：虚拟机档的**机器能力**清单（**只读事实，不起任何虚拟机**）——与某条会话无关。
/// 约束：为什么做成清单：用户看到的必须是"缺哪几项、每项怎么补"，而不是一句笼统的"前置条件不具备"。
/// 约束：虚拟根属于**会话选型**，不在这里；含虚拟根的严格判据见 tier_readiness。
pub fn vm_requirements(vm: &VmInputs<'_>) -> Vec<Requirement> {
    let hyper = vm.probe.hypervisor_available();
    let combo = effective_combo_label(&vm.tools.share, vm.probe);
    let hyper_detail = if hyper {
        format!(
            "本机虚拟机监视器可用（{}）；虚拟机档只走硬件加速，不退回软件模拟",
            hypervisor_kind()
        )
    } else {
        format!(
            "{}；虚拟机档只走硬件加速，不退回软件模拟",
            hypervisor_hint()
        )
    };
    let mut out = Vec::new();
    // 这一项是虚拟机档**唯一**的硬件前提：只用硬件加速，没有就不成立（不退回软件模拟）。
    out.push(if hyper {
        Requirement::met("hypervisor", "虚拟机监视器", hyper_detail)
    } else {
        Requirement::unmet(
            "hypervisor",
            "虚拟机监视器",
            hyper_detail,
            Fix::host_setting(hypervisor_how()),
        )
    });
    // guest 本体：产品侧的后端与执行分派已就位；**逐平台**真机验收通过后才放开。
    // 约束：这是"验过没有"的事实，不是环境探测——环境项是上面的 hypervisor / qemu / 虚拟根。
    {
        let verified = guest_backend_verified();
        let detail = if verified {
            if copy_share_enabled() {
                "guest 后端已就位，本平台已通过真机验收（当前共享档为开发/应急 copy）".to_string()
            } else if combo == "未定" {
                "guest 后端已就位，本平台已通过真机验收；用户共享档当前不可用".to_string()
            } else {
                format!("guest 后端已就位，本平台默认组合 {} 已通过真机验收", combo)
            }
        } else if copy_share_enabled() {
            "guest 后端已就位，但本平台尚未真机验收；当前共享档为开发/应急 copy（就绪项判否）"
                .to_string()
        } else if combo == "未定" {
            "guest 后端已就位，但本平台尚未真机验收（就绪项判否）".to_string()
        } else {
            format!(
                "guest 后端已就位，但本平台默认组合 {} 尚未真机验收（就绪项判否）",
                combo
            )
        };
        out.push(if verified {
            Requirement::met("guest", "guest 后端验收", detail)
        } else {
            let why = if copy_share_enabled() || combo == "未定" {
                "在该平台真机上跑通一次 vm 档工具后再放开（现状与验收见 tests/macos/gaps.yaml）"
                    .to_string()
            } else {
                format!(
                    "在该平台真机上跑通一次 vm 档工具（默认组合 {}）后再放开（现状与验收见 tests/macos/gaps.yaml）",
                    combo
                )
            };
            Requirement::unmet(
                "guest",
                "guest 后端验收",
                detail,
                Fix::blocked(why),
            )
        });
    }
    // 共享档：**硬前置**——用户链为空就判否；copy 只在开发/应急开关下出现。
    out.push(share_requirement(&vm.tools.share, vm.probe));
    // QEMU：不预置、不分发（可由 setup 脚本装进项目内）。没登记就看项目内那份，再兜底 PATH。
    out.push(qemu_requirement(&vm.tools.qemu, vm.probe));
    out
}

/// 本机虚拟机监视器的类型（如实说清是哪一种，不笼统说"虚拟化可用"）。
fn hypervisor_kind() -> &'static str {
    if crate::kernel::api::platform::IS_WINDOWS {
        "Windows 虚拟机平台"
    } else if crate::kernel::api::platform::IS_LINUX {
        "Linux KVM（/dev/kvm）"
    } else if crate::kernel::api::platform::IS_MACOS {
        "macOS 虚拟化框架"
    } else {
        "未知"
    }
}

/// 目的：已通过真机验收的宿主平台（**数据，不是平台 cfg**）——新平台验收后在这里加一行，并同步对应平台的缺口账（tests/<平台>/gaps.yaml）。
const VERIFIED_HOSTS: &[&str] = &["linux", "windows"];

/// 目的：给定宿主平台名（std::env::consts::OS），这个平台的 guest 后端是否已真机验收。
pub fn host_verified(host: &str) -> bool {
    VERIFIED_HOSTS.contains(&host)
}

/// 目的：一个可选的后端组合（引擎 + 共享后端）——按平台排成回退链，前面的排前。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Combo {
    pub engine: &'static str,
    pub share: &'static str,
}

const LINUX_COMBOS: &[Combo] = &[
    Combo {
        engine: "qemu",
        share: "virtiofs",
    },
    Combo {
        engine: "qemu",
        share: "9p",
    },
];
const MACOS_COMBOS: &[Combo] = &[
    Combo {
        engine: "vz",
        share: "virtiofs",
    },
    Combo {
        engine: "qemu",
        share: "9p",
    },
];
const WINDOWS_COMBOS: &[Combo] = &[Combo {
    engine: "qemu",
    share: "smb",
}];
/// 未列出的平台没有已实现的用户共享档——虚拟机档如实不可用，不拿 emergency 档兜底。
const FALLBACK_COMBOS: &[Combo] = &[];

/// 目的：某个宿主平台上按"性能优先"排好的组合顺序（回退在后面）；未列出的平台用兜底表。
pub fn default_combos(host: &str) -> &'static [Combo] {
    match host {
        "linux" => LINUX_COMBOS,
        "macos" => MACOS_COMBOS,
        "windows" => WINDOWS_COMBOS,
        _ => FALLBACK_COMBOS,
    }
}

/// 目的：本平台的 guest 后端是否已经过真机验收。
/// 约束：记录的是"验过没有"的事实，不是环境探测。
fn guest_backend_verified() -> bool {
    host_verified(std::env::consts::OS)
}

/// 目的：用户可选的共享后端（组合选择与就绪说明**共用同一份**，避免"说要验 A、实际跑 B"）。
/// 约束：copy 不在此列——它是开发/应急通道，只有进程级隐藏开关开启时才参与选档。
pub const USER_SHARES: &[&str] = &["9p", "virtiofs", "smb"];

/// 目的：进程级开发/应急开关的环境变量；取值为 `copy`（不区分大小写）时才启用 copy。
pub const COPY_SHARE_ENV: &str = "SOLOMNI_VM_SHARE";

/// 目的：这个进程是否显式打开了 copy 应急通道。
/// 约束：只在入口层读一次；普通用户进程不设置它，copy 因此不装配、不参与选档。
pub fn copy_share_enabled() -> bool {
    let raw = crate::kernel::api::env::var(COPY_SHARE_ENV);
    copy_share_setting(raw.as_deref())
}

/// 目的：把环境变量的原始值翻成"开没开"（纯函数，测试不用改进程环境）。
pub(crate) fn copy_share_setting(raw: Option<&str>) -> bool {
    raw.map(|v| v.trim().eq_ignore_ascii_case("copy"))
        .unwrap_or(false)
}

/// 目的：共享档 virtiofs 要用的外部守护进程名（探测 PATH 与设置登记都用它；只支持 Rust 版 CLI）。
pub const VIRTIOFSD_BIN: &str = "virtiofsd";

/// 目的：共享档 smb 要用的外部 helper 名（探测 PATH 与设置登记都用它；Windows 上补 .exe 由宿主探测处理）。
pub const SMBD_BIN: &str = "smbd";

/// 目的：某个共享档要用的外部工具名（None = 不需要外部工具）。
pub fn share_tool_of(share: &str) -> Option<&'static str> {
    match share {
        "virtiofs" => Some(VIRTIOFSD_BIN),
        "smb" => Some(SMBD_BIN),
        _ => None,
    }
}

/// 目的：这个共享档能不能承载这台引擎上的这份 guest（纯事实）。
/// 约束：适配器的 `supports` 与起 guest 前的就绪判据共用这一份，避免"说 A 跑 B"。
pub fn share_carries(share: &str, engine: &str, guest: &GuestImage) -> bool {
    match share {
        "virtiofs" => engine == "qemu" && guest.clients.virtio_fs,
        "9p" => engine == "qemu" && guest.clients.nine_p,
        "smb" => engine == "qemu" && guest.clients.cifs,
        // copy 是开发/应急通道：脚本是 POSIX（/bin/sh、/tmp、tar -C），只对 Linux guest 成立；
        // 它不参与用户链，只有 SOLOMNI_VM_SHARE=copy 时才进候选。
        "copy" => {
            engine == "qemu" && matches!(guest.agent, GuestAgent::Qga) && guest.os == GuestOs::Linux
        }
        _ => false,
    }
}

/// 目的：这一项要判到哪一步——有只要在场的，有非得能直接跑起来才算的。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Need {
    /// 目的：文件在场即可（QEMU 交给它自己的启动流程报错）。
    Present,
    /// 目的：必须能直接执行（共享 helper 是最后一步才用的，不能到启动那步才炸）。
    Runnable,
}

/// 目的：一份位置事实的最后结论——用哪份、够不够用。
enum Chosen {
    /// 目的：可用：落地的路径 + 来源。
    Usable(String, ToolSource),
    /// 目的：登记值 / 项目内那份在场，但没到"能用"那一步。
    Unusable,
    /// 目的：两份都没有，PATH 上也没有。
    Missing,
}

/// 目的：按"登记值 → 项目内补齐 → PATH"的顺序判这一项，给出结论（唯一判据）。
/// 约束：登记了就以登记的为准——不因为项目内那份更顺眼就偷偷换掉用户的选择。
fn choose(tool: &ToolPath, name: &str, need: Need, probe: &dyn HostProbe) -> Chosen {
    if let Some((p, src)) = tool.pick() {
        let path = Path::new(p);
        let ok = match need {
            Need::Present => probe.is_file(path),
            Need::Runnable => probe.is_executable(path),
        };
        return if ok {
            Chosen::Usable(p.to_string(), src)
        } else {
            Chosen::Unusable
        };
    }
    if probe.has_exe(name) {
        return Chosen::Usable(name.to_string(), ToolSource::Path);
    }
    Chosen::Missing
}

/// 目的：工具不可用时的现状一句话——把"试过哪条路、那条路上有没有东西"如实写出来。
/// 约束：文案直接给出修法（清空登记即可改用项目内那份），不让用户自己猜优先级。
fn tool_fault(tool: &ToolPath, need: Need, probe: &dyn HostProbe) -> String {
    let why = |p: &str| {
        if !probe.is_file(Path::new(p)) {
            "不在场"
        } else if need == Need::Runnable && !probe.is_executable(Path::new(p)) {
            "不能执行"
        } else {
            "不能用"
        }
    };
    match (tool.registered.as_deref(), tool.provisioned.as_deref()) {
        (Some(r), Some(q)) => format!(
            "登记的 {} {}；项目内补齐的那份在 {}（清空登记即可改用）",
            r,
            why(r),
            q
        ),
        (Some(r), None) => format!("登记的 {} {}，项目内也没有补齐", r, why(r)),
        (None, Some(q)) => format!("项目内补齐的那份{}：{}", why(q), q),
        (None, None) => "PATH 上没有，项目内也没有补齐".to_string(),
    }
}

/// 目的：这次启动**可试**的用户共享后端 id，按本平台"性能优先"的顺序；工具不在场的档不列。
/// 参数：host = 宿主平台（std::env::consts::OS 的取值）；share_tool = 本平台共享工具的位置事实；probe = 宿主事实。
/// 约束：只判"用户档 + 工具能用"（share_available）；copy 不在用户链里，由 `copy_share_enabled` 单独决定。
/// 约束：落不落到这台引擎 / 这份 guest 上由 `share_carries` 判——选档发生在起 guest 那一刻，不是装配期定一次。
/// 约束：引擎恒按 qemu 筛（当前唯一已实现引擎）；返回空表 = 本平台没有可试的用户共享档。
pub fn share_chain(host: &str, share_tool: &ToolPath, probe: &dyn HostProbe) -> Vec<&'static str> {
    default_combos(host)
        .iter()
        .filter(|c| c.engine == "qemu" && share_available(c.share, share_tool, probe))
        .map(|c| c.share)
        .collect()
}

/// 目的：某个用户共享档在不在场：先要是用户档，再要它要的外部工具在场（不需要工具的档恒在场）。
/// 约束：组合选择（组合根）与就绪说明共用这一份，避免"说要验 A、实际跑 B"；copy 不在用户档里。
pub fn share_available(share: &str, share_tool: &ToolPath, probe: &dyn HostProbe) -> bool {
    if !USER_SHARES.contains(&share) {
        return false;
    }
    match share_tool_of(share) {
        None => true,
        Some(name) => matches!(
            choose(share_tool, name, Need::Runnable, probe),
            Chosen::Usable(..)
        ),
    }
}

/// 目的：本平台用户链**实际会选**的组合标签（"引擎/共享"）；开发/应急开关打开时标出 copy。
fn effective_combo_label(share_tool: &ToolPath, probe: &dyn HostProbe) -> String {
    if copy_share_enabled() {
        return "qemu/copy（应急）".to_string();
    }
    share_chain(std::env::consts::OS, share_tool, probe)
        .first()
        .map(|share| format!("qemu/{share}"))
        .unwrap_or_else(|| "未定".to_string())
}

/// 目的：共享档的现状——本平台用户链有没有能用的挂载式后端；没有就如实判否。
/// 约束：这是**硬前置**，不再回退 copy；Linux 缺 virtiofsd 时 9p 仍算可用。
///   "怎么补"写在 how 里；copy 只由开发/应急开关启用，并在 detail 里明确标出。
fn share_requirement(share_tool: &ToolPath, probe: &dyn HostProbe) -> Requirement {
    if copy_share_enabled() {
        return Requirement::met(
            "share",
            "共享档",
            format!(
                "共享档 copy 已由开发/应急开关启用（{}={}）：性能不可用，不参与用户档",
                COPY_SHARE_ENV, "copy"
            ),
        );
    }
    let chain = share_chain(std::env::consts::OS, share_tool, probe);
    let top = top_user_combo();
    if chain.is_empty() {
        let (detail, fix) = match top {
            None => (
                "本平台还没有已实现的用户共享档".to_string(),
                Fix::blocked("换本机档；虚拟机档需要挂载式共享（Linux 9p/virtiofs、Windows smb）"),
            ),
            Some(c) => {
                let detail = match share_tool_of(c.share) {
                    None => format!("共享档 {} 不可用：本平台用户链为空", c.share),
                    Some(_) => format!(
                        "共享档 {} 不可用（{}）：虚拟机档不可用",
                        c.share,
                        tool_fault(share_tool, Need::Runnable, probe)
                    ),
                };
                // 只有清单里真有的那几条才给下载入口；别的平台补不了就如实说。
                let fix = match (
                    c.share,
                    crate::kernel::api::platform::IS_WINDOWS,
                    crate::kernel::api::platform::IS_LINUX,
                ) {
                    ("smb", true, _) => Fix::download(share_how(c.share), dep("vm.smbd")),
                    ("virtiofs", _, true) => Fix::download(share_how(c.share), dep("vm.virtiofsd")),
                    _ => Fix::blocked(share_how(c.share)),
                };
                (detail, fix)
            }
        };
        return Requirement::unmet("share", "共享档", detail, fix);
    }
    let best = chain[0];
    let detail = match top {
        Some(c) if c.share == best => match share_tool_of(best) {
            Some(name) => match choose(share_tool, name, Need::Runnable, probe) {
                Chosen::Usable(p, src) => {
                    format!("共享档 {} 可用（{}：{}）", best, src.label(), p)
                }
                _ => format!("共享档 {} 可用（{}）", best, name),
            },
            None => format!("共享档 {}（不需要外部工具）", best),
        },
        Some(c) => match share_tool_of(c.share) {
            Some(_) => format!(
                "共享档 {} 不可用（{}）：使用 {}",
                c.share,
                tool_fault(share_tool, Need::Runnable, probe),
                best
            ),
            None => format!("共享档 {}（不需要外部工具）", best),
        },
        None => format!("共享档 {} 可用", best),
    };
    Requirement::met("share", "共享档", detail)
}

/// 目的：本平台用户链里性能最高的那一档（copy 不在其中）。
fn top_user_combo() -> Option<&'static Combo> {
    default_combos(std::env::consts::OS)
        .iter()
        .find(|c| c.engine == "qemu" && USER_SHARES.contains(&c.share))
}

/// 目的：用户共享档缺失时怎么补（按平台给可操作的说法，不说"回退 copy"）。
fn share_how(share: &str) -> String {
    match share {
        "smb" => "点「补齐虚拟机依赖」把 smbd 装进项目内（只写项目内，需用户同意），或自行安装 smbd 并放进 PATH / 在设置里登记完整路径；集成环境可用 solomni --provision --ensure --yes。".to_string(),
        "virtiofs" => "点「补齐虚拟机依赖」把 virtiofsd 装进项目内（只写项目内，需用户同意），或自行安装 virtiofsd 并放进 PATH / 在设置里登记完整路径。Linux 没有 virtiofsd 时仍可用 9p；9p 也不可用才禁用 VM 档。".to_string(),
        _ => "点「补齐虚拟机依赖」把所需的共享档装进项目内（只写项目内，需用户同意），或换本机档。".to_string(),
    }
}

/// 虚拟机监视器不可用时的解决指引（各平台说各自的办法）。
fn hypervisor_how() -> &'static str {
    if crate::kernel::api::platform::IS_WINDOWS {
        "启用「虚拟机平台」组件（设置 → 应用 → 可选功能；或管理员 PowerShell 执行 dism /online /enable-feature /featurename:VirtualMachinePlatform /all），然后重启"
    } else if crate::kernel::api::platform::IS_LINUX {
        "确认 CPU 虚拟化已在 BIOS/UEFI 打开，且宿主内核提供 /dev/kvm（ls -l /dev/kvm 确认；容器里通常要 --device /dev/kvm）"
    } else if crate::kernel::api::platform::IS_MACOS {
        "升级到 macOS 11 及以上（本机不需要额外安装）"
    } else {
        "本平台未接入虚拟机档"
    }
}

/// QEMU 检测：登记值优先，其次项目内补齐那份，最后看 PATH（依赖不预置、不分发，可由 setup 脚本装进项目内）。
fn qemu_requirement(tool: &ToolPath, probe: &dyn HostProbe) -> Requirement {
    let (met, detail) = match choose(tool, QEMU_BIN, Need::Present, probe) {
        Chosen::Usable(p, src) => (true, format!("QEMU 可用（{}：{}）", src.label(), p)),
        _ => (
            false,
            format!(
                "没有找到 {}（{}）",
                QEMU_BIN,
                tool_fault(tool, Need::Present, probe)
            ),
        ),
    };
    if met {
        return Requirement::met("qemu", "QEMU", detail);
    }
    let how = "在创建向导或配置界面点「补齐虚拟机依赖」把它下载进项目内（只写项目内，需用户同意）；也可自行安装 QEMU 并放进 PATH，或在设置里登记它的完整路径（登记值失效时清空即可恢复自动发现）。集成环境里没有界面时可用 solomni --provision --ensure --yes";
    let fix = if crate::kernel::api::platform::IS_WINDOWS || crate::kernel::api::platform::IS_LINUX
    {
        Fix::download(how, dep("vm.qemu"))
    } else {
        Fix::blocked(how)
    };
    Requirement::unmet("qemu", "QEMU", detail, fix)
}

/// 目的：虚拟根就绪检测——名字认得、那一格目录在场、布局可用（rootfs + 内核或磁盘镜像）。
/// 约束：检测顺序 = 名字合法性 → 在场 → 布局；三种失败给三种可操作的说明，不混成一句。
fn guest_requirement(root: &Path, guest: Option<&str>, probe: &dyn HostProbe) -> Requirement {
    let how = "在创建向导或配置界面点「补齐虚拟机依赖」把虚拟根装进项目内（只写项目内，需用户同意），或换一个已装好的虚拟根；集成环境里没有界面时可用 solomni --provision --ensure --yes";
    let base_fix = || {
        if crate::kernel::api::platform::IS_WINDOWS || crate::kernel::api::platform::IS_LINUX {
            Fix::download(how, dep("vm.guest"))
        } else {
            Fix::blocked(how)
        }
    };
    let name = guest.map(str::trim).filter(|g| !g.is_empty());
    let Some(name) = name else {
        return Requirement::unmet("base", "虚拟根", "没有选定虚拟根", base_fix());
    };
    let dir = match resolve_guest(root, name) {
        Ok(d) => d,
        Err(why) => {
            return Requirement::unmet("base", "虚拟根", why, base_fix());
        }
    };
    if !probe.is_dir(&dir) {
        return Requirement::unmet(
            "base",
            "虚拟根",
            format!("虚拟根「{}」不在场：{}", name, dir.display()),
            base_fix(),
        );
    }
    match crate::units::business::sandbox::api::classify_base(&dir, probe) {
        Ok(b) => {
            let root_kind = "磁盘镜像 rootfs";
            Requirement::met(
                "base",
                "虚拟根",
                format!(
                    "虚拟根「{}」已就位（{}，{}，内核 {}{}）",
                    name,
                    b.id,
                    root_kind,
                    b.kernel
                        .as_deref()
                        .and_then(|k| k.file_name())
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| "自带引导".to_string()),
                    if b.initrd.is_some() { " + initrd" } else { "" }
                ),
            )
        }
        Err(why) => Requirement::unmet(
            "base",
            "虚拟根",
            format!("虚拟根「{}」不可用：{}", name, why),
            base_fix(),
        ),
    }
}

/// 目的：会话级共享判据——这份 guest 的客户端里，有没有本平台用户链能承载的一档。
/// 返回 None = 虚拟根不在场/布局不可用（由 guest 项报错）；不重复报同一件事。
fn guest_share_requirement(
    root: &Path,
    guest: Option<&str>,
    share_tool: &ToolPath,
    probe: &dyn HostProbe,
) -> Option<Requirement> {
    let name = guest.map(str::trim).filter(|g| !g.is_empty())?;
    let dir = resolve_guest(root, name).ok()?;
    if !probe.is_dir(&dir) {
        return None;
    }
    let image = crate::units::business::sandbox::api::classify_base(&dir, probe).ok()?;
    let chain: Vec<&'static str> = if copy_share_enabled() {
        vec!["copy"]
    } else {
        share_chain(std::env::consts::OS, share_tool, probe)
    };
    let usable: Vec<&'static str> = chain
        .into_iter()
        .filter(|share| share_carries(share, "qemu", &image))
        .collect();
    if usable.is_empty() {
        let mut declared: Vec<&str> = Vec::new();
        if image.clients.nine_p {
            declared.push("9p");
        }
        if image.clients.virtio_fs {
            declared.push("virtiofs");
        }
        if image.clients.cifs {
            declared.push("cifs");
        }
        let declared = if declared.is_empty() {
            "未声明任何共享客户端".to_string()
        } else {
            declared.join("、")
        };
        let why = if copy_share_enabled() {
            "开发/应急 copy 只支持 Linux guest；换 Linux 虚拟根，或关掉 SOLOMNI_VM_SHARE=copy 后用用户档。"
        } else {
            "在 guest.yaml 的 clients 里声明 9p 或 virtiofs（Windows 宿主用 cifs），或换默认虚拟根。"
        };
        return Some(Requirement::unmet(
            "share-guest",
            "guest 共享客户端",
            format!(
                "这份 guest 没有本平台用户共享档能承载的客户端（已声明：{}）；虚拟机档无法挂载工作区",
                declared
            ),
            Fix::blocked(why),
        ));
    }
    Some(Requirement::met(
        "share-guest",
        "guest 共享客户端",
        format!("guest 可用共享档：{}", usable.join("、")),
    ))
}

/// 目的：机器能力不足时的可读拒绝理由（与 tier_refusal 同一套文案，判据只到机器能力）。
pub fn capability_refusal(vm: &VmInputs<'_>) -> Option<String> {
    refusal_text("虚拟机档现在不可用", &vm_requirements(vm))
}

/// 目的：一台机器/一条会话缺项时的同一套拒绝文案（缺几项就列几项，不各自编话）。
fn refusal_text(what: &str, requirements: &[Requirement]) -> Option<String> {
    let unmet: Vec<&str> = requirements
        .iter()
        .filter(|r| !r.met)
        .map(|r| r.detail.as_str())
        .collect();
    if unmet.is_empty() {
        return None;
    }
    Some(format!(
        "{}（{}）：请换本机档，或在创建向导 / 配置界面的「虚拟机档前置」里点「补齐虚拟机依赖」把缺的装进项目内",
        what,
        unmet.join("；")
    ))
}

/// 目的：本机能不能承载这个档位（**只读事实，不碰任何东西**）。
/// 约束：虚拟机档的前置条件不具备时，虚拟机档**不允许创建或改入**——这是用户环境问题，不是选型问题；
/// 约束：界面的"能不能点"与「开始」的校验走同一个函数，两处不会各说各话。
/// 约束：判据**只有一份**：机器能力清单（vm_requirements）+ 这条会话选的虚拟根；逐项都满足才算承载得了。
pub fn tier_readiness(
    root: &Path,
    spec: &TargetSpec,
    tools: &VmTools,
    probe: &dyn HostProbe,
) -> Readiness {
    if spec.side != Side::Guest {
        return Readiness::default();
    }
    let mut requirements = vm_requirements(&VmInputs { tools, probe });
    // 虚拟根是这条会话的选型，不是机器能力：保存 /「开始」时才要求它。
    requirements.push(guest_requirement(root, spec.guest.as_deref(), probe));
    // 共享档也按这台 guest 再判一次：用户链里有档可用，不代表这份 guest 声明了对应客户端。
    if let Some(share) = guest_share_requirement(root, spec.guest.as_deref(), &tools.share, probe) {
        requirements.push(share);
    }
    Readiness { requirements }
}

/// 目的：虚拟机档的可读拒绝理由（创建与编辑共用同一把尺子）。
pub fn tier_refusal(
    root: &Path,
    spec: &TargetSpec,
    tools: &VmTools,
    probe: &dyn HostProbe,
) -> Option<String> {
    refusal_text(
        "虚拟机档现在不可用",
        &tier_readiness(root, spec, tools, probe).requirements,
    )
}

/// 目的：虚拟机档的并发准入——每台 guest 都是实打实的资源（固定 `-m 2048 -smp 2`），
///   到上限就如实拒绝；**同一租约重启不占新名额**；上限 0 = 不限制。
pub fn admit_guest(running: &[String], lease: &str, max: u32) -> Result<(), String> {
    if max == 0 || running.iter().any(|l| l == lease) {
        return Ok(());
    }
    if running.len() >= max as usize {
        return Err(format!(
            "虚拟机档同时最多 {} 台（现在 {} 台）：先删掉、或把别的虚拟机档会话切回本机档",
            max,
            running.len()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tests::doubles::FixedProbe;
    use crate::units::business::sandbox::api::{GuestClients, GuestImage};
    use crate::units::pure::exec_model::api::FixKind;
    use std::path::PathBuf;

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
            assert!(
                hypervisor_hint().contains("虚拟机平台"),
                "{}",
                hypervisor_hint()
            );
            assert!(
                hypervisor_how().contains("VirtualMachinePlatform"),
                "{}",
                hypervisor_how()
            );
        } else if cfg!(target_os = "linux") {
            assert_eq!(hypervisor_kind(), "Linux KVM（/dev/kvm）");
            assert!(
                hypervisor_hint().contains("/dev/kvm"),
                "{}",
                hypervisor_hint()
            );
            assert!(
                hypervisor_how().contains("/dev/kvm"),
                "{}",
                hypervisor_how()
            );
        } else if cfg!(target_os = "macos") {
            assert_eq!(hypervisor_kind(), "macOS 虚拟化框架");
            assert!(
                hypervisor_hint().contains("macOS 11"),
                "{}",
                hypervisor_hint()
            );
            assert!(
                hypervisor_how().contains("macOS 11"),
                "{}",
                hypervisor_how()
            );
        } else {
            assert_eq!(hypervisor_kind(), "未知");
            assert!(
                hypervisor_hint().contains("没有接入"),
                "{}",
                hypervisor_hint()
            );
            assert!(hypervisor_how().contains("未接入"), "{}", hypervisor_how());
        }
        assert_eq!(
            dep("vm.qemu"),
            vec![format!("vm.qemu.{}", std::env::consts::OS)],
            "依赖 id 必须带宿主平台后缀"
        );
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
            assert!(
                share_carries(share, "qemu", &img),
                "{share} 该能承载 qemu guest"
            );
            assert!(
                !share_carries(share, "vz", &img),
                "{share} 不能挂到别的引擎"
            );
        }
        assert!(!share_carries("nfs", "qemu", &img), "未知共享档一律 false");
        let mut no_virtio = img.clone();
        no_virtio.clients.virtio_fs = false;
        assert!(
            !share_carries("virtiofs", "qemu", &no_virtio),
            "guest 没声明 virtio-fs 客户端就不能挂"
        );
        let mut no_9p = img.clone();
        no_9p.clients.nine_p = false;
        assert!(
            !share_carries("9p", "qemu", &no_9p),
            "guest 没声明 9p 客户端就不能挂"
        );
        let mut no_cifs = img.clone();
        no_cifs.clients.cifs = false;
        assert!(
            !share_carries("smb", "qemu", &no_cifs),
            "guest 没声明 cifs 客户端就不能挂"
        );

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
        assert!(guest.met);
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
}
