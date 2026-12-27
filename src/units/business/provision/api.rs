//! 目的：依赖补齐单元的入站契约——状态、虚拟根清单、作业快照与两条动作；DTO 是呈现层序列化的形状。
//! 管：Provision trait 与 DepStatus / GuestBase DTO、宿主工具取法的 HostTool 词表与 `vm_tools` / `vm_tools_report`（设置值→位置事实→现状报表）、未接入的 NoProvision；作业快照 `JobState` 是共享形状，家在 `src/units/pure/exec_model/`。
//! 不管：清单怎么解析、怎么下载（在 service）。
//! 联动：`presentation::faces::Faces.provision` 持它；Web 的 setup 路由与 CLI 探针都经它；runtime 的"选虚拟机"经 `guest_bases` 取候选。

use crate::units::business::vm::api::{ToolPath, VmTools};
use crate::units::pure::exec_model::api::JobState;
use serde::Serialize;

/// 目的：一条长驻子进程（`--doctor` 与界面"现在在跑什么"）：它是产品亲手起的，还是上次留下的。
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ProcInfo {
    pub pid: u32,
    /// 目的：还活着吗（账上有、进程没了 = 上次没收干净的死条目）。
    pub alive: bool,
    /// 目的：用途（guest / share:virtiofs / share:smb / resident）。
    pub purpose: String,
    /// 目的：归属（租约 = 会话名；共享则记落点）。
    pub owner: String,
    /// 目的：起的时间（unix 秒）。
    pub since: u64,
    /// 目的：父死子亡这一层没挂上（核心被强杀时这条会留成孤儿）。
    pub orphan_risk: bool,
    /// 目的：没挂上的原因（正常时为空）。
    pub guard_note: Option<String>,
}

/// 目的：一条依赖在本机的状态（给界面看：缺什么、装到哪、从哪来）。
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct DepStatus {
    pub id: String,
    /// 目的：归属的虚拟根名（只有 guest 类条目有；其余为空）。
    pub guest: Option<String>,
    pub present: bool,
    /// 目的：探针在场、但装的不是当前清单那一版（pin 升级或布局改过后还没重装）。
    pub stale: bool,
    pub install: String,
    pub probe: String,
    pub source: String,
    pub url: Option<String>,
    pub size_mb: u64,
    pub note: String,
}

/// 目的：清单里的一个**虚拟根**（虚拟机档的候选）——名字 + 本机能不能跑 + 装没装 + 装到哪。
/// 约束：列表里绝大多数信息由清单条目归并而来（一个虚拟根可以由多条条目共同装：镜像 + 运行期编排）；
///   `label` 只给界面显示，取镜像画像的 `id`（缺画像就退名字）。
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct GuestBase {
    /// 目的：虚拟根名（清单 `guest` 字段；也是会话 `TargetSpec.guest` 存的值）。
    pub guest: String,
    /// 目的：给人看的显示名（镜像 `guest.yaml` 的 `id`，例如 debian-13-…；缺画像时退名字）。
    pub label: String,
    /// 目的：guest 的操作系统（`guest.yaml` 的 os；缺画像按 linux）。
    pub os: String,
    pub arch: String,
    /// 目的：这个虚拟根**自证过的**运行能力（`guest.yaml` 的 runtimes）：界面据此说明它自带什么。
    pub runtimes: Vec<String>,
    /// 目的：本机的清单条目是否都在场（缺哪条 = 还没装完，`missing` 列出来）。
    pub ready: bool,
    /// 目的：没就绪时缺哪几条（条目 id）；就绪时为空。
    pub missing: Vec<String>,
    /// 目的：装到产品根下的哪一格（相对路径；诊断与日志用，界面按需显示）。
    pub install: String,
}

/// 目的：要取路径的宿主工具词表——调用方只说"哪个工具"，前缀与兜底规则留在补齐面里。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostTool {
    /// 目的：虚拟机监视器（qemu）。
    Qemu,
    /// 目的：共享目录守护进程（virtiofsd）。
    Virtiofsd,
    /// 目的：SMB helper（smbd）。
    Smbd,
}

/// 目的：补齐端口的适配器——执行环境策略按它把"缺的依赖 id"补上。
pub fn fixer(
    provision: std::sync::Arc<dyn Provision + Send + Sync>,
) -> std::sync::Arc<dyn crate::units::pure::exec_model::api::Fixer> {
    std::sync::Arc::new(crate::units::business::provision::fixer::ProvisionFixer::new(provision))
}

/// 目的：依赖补齐的入站用例面——状态、虚拟根清单、宿主工具取法、作业快照、起作业、取消。
pub trait Provision: Send + Sync {
    /// 目的：设置→安装与更新页的 guest-tools 状态：已装版本 + 频道兼容候选。默认未接入。
    fn guest_tools_status(&self) -> Result<serde_json::Value, String> {
        Err("guest-tools 更新未接入".to_string())
    }
    /// 目的：设置→安装与更新页确认后的安装；confirm=false 不得下载。
    fn guest_tools_install(
        &self,
        _confirm: bool,
        _on_line: &mut dyn FnMut(&str),
    ) -> Result<serde_json::Value, String> {
        Err("guest-tools 更新未接入".to_string())
    }
    /// 目的：用户确认更新后清掉产品启动的提醒缓存；默认未接入 = 无操作。
    fn clear_update_check(&self) {}

    /// 目的：设置→安装与更新页确认后，按频道 hash 下载并安装 `solomni-mini`；confirm=false 不得下载。
    fn solomni_mini_install(
        &self,
        _confirm: bool,
        _on_line: &mut dyn FnMut(&str),
    ) -> Result<serde_json::Value, String> {
        Err("solomni-mini 更新未接入".to_string())
    }
    /// 目的：本机依赖状态（缺什么、装到哪、从哪来）。
    fn status(&self) -> Result<Vec<DepStatus>, String>;
    /// 目的：本机的虚拟根清单（虚拟机档的候选；只列本机平台用得上的那些）。
    /// 约束：只是清单事实 + 是否装齐，不做启动判定（那在 `vm` 的档位判据里）。
    fn guest_bases(&self) -> Result<Vec<GuestBase>, String>;
    /// 目的：账上记着的长驻子进程（还活着的 + 还没清掉的死条目），界面与 `--doctor` 用它说"现在在跑什么"。
    fn processes(&self) -> Result<Vec<ProcInfo>, String>;
    /// 目的：当前作业快照。
    fn job(&self) -> JobState;
    /// 目的：起一个补齐作业（ids 空 = 本机全部）；已有作业在跑则拒绝。
    fn start(&self, ids: Vec<String>) -> Result<(), String>;
    /// 目的：请求取消当前作业。
    fn cancel(&self);
    /// 目的：把某个由产品清单构造的虚拟根还原到初始状态（删掉旧 guest 目录，按清单重装镜像与运行期）。
    /// 参数：`guest` = 虚拟根名；`on_line` = 进度行回调。
    /// 错误：不是清单构造的虚拟根、有活跃 guest、删除或重装失败。
    /// 约束：不备份旧目录；失败后可能只剩半成品，下一次还原会从干净目录重来。
    fn reset_guest(&self, guest: &str, on_line: &mut dyn FnMut(&str)) -> Result<(), String>;
    /// 目的：同步补齐（按 id 列表；空 = 本机全部），进度逐行回调。
    fn ensure(&self, ids: &[String], on_line: &mut dyn FnMut(&str)) -> Result<(), String>;
    /// 目的：按 kind 组别名或 id 列表补齐（启动相命令的 `--ensure=<spec>` 写法）。
    fn ensure_spec(&self, spec: &str, on_line: &mut dyn FnMut(&str)) -> Result<(), String>;
    /// 目的：一个宿主工具的**唯一**取法：给出"登记值 + 项目内补齐那份"两份位置事实。
    /// 参数：`registered` 是设置里的原文（空串 = 没登记）；两份都没有时调用方再兜底 PATH。
    /// 约束：每次现算——补完立刻能被判据看见，没有"装完还得重启"这一步。
    fn tool_location(&self, tool: HostTool, registered: &str) -> ToolPath;
}

/// 目的：按设置里那几个登记值取齐虚拟机档的两件外部工具——"哪个平台用哪件"只在这里判一次。
/// 参数：`host_os` = 宿主平台（`std::env::consts::OS` 的取值）；三个登记值是设置里的原文（空串 = 没登记）。
/// 约束：调用方（业务层与自检）都经这里拿，不自己挑字段、不自己判平台，两处口径因此不可能分叉。
pub fn vm_tools(
    provision: &dyn Provision,
    host_os: &str,
    qemu: &str,
    virtiofsd: &str,
    smbd: &str,
) -> VmTools {
    let share = if host_os == "windows" {
        (HostTool::Smbd, smbd)
    } else {
        (HostTool::Virtiofsd, virtiofsd)
    };
    VmTools {
        qemu: provision.tool_location(HostTool::Qemu, qemu),
        share: provision.tool_location(share.0, share.1),
    }
}

/// 目的：两件外部工具的现状报表（界面与自检同读一份）：登记了什么、项目内有没有、这次用哪份、能不能用。
/// 参数：与 `vm_tools` 同一组；`probe` 是宿主探针（判在场与可执行）。
/// 约束：平台差异（共享档用哪件、叫什么叫）仍只在 `vm_tools` 与这里各判一次，别处不再挑字段。
pub fn vm_tools_report(
    provision: &dyn Provision,
    host_os: &str,
    qemu: &str,
    virtiofsd: &str,
    smbd: &str,
    probe: &dyn crate::kernel::ports::HostProbe,
) -> Vec<crate::units::business::vm::api::ToolReport> {
    use crate::units::business::vm::api::{QEMU_BIN, SMBD_BIN, ToolReport, VIRTIOFSD_BIN};
    let tools = vm_tools(provision, host_os, qemu, virtiofsd, smbd);
    let share = if host_os == "windows" {
        ("共享档 helper（SMB）", SMBD_BIN)
    } else {
        ("共享档 helper（virtiofs）", VIRTIOFSD_BIN)
    };
    vec![
        ToolReport::inspect("qemu", "QEMU 可执行文件", QEMU_BIN, &tools.qemu, probe),
        ToolReport::inspect("share", share.0, share.1, &tools.share, probe),
    ]
}

/// 目的：未接入的补齐面——组合根未注入时的默认值；调用如实失败，不假装可用。
pub struct NoProvision;

impl Provision for NoProvision {
    fn status(&self) -> Result<Vec<DepStatus>, String> {
        Err("依赖补齐未接入".to_string())
    }
    fn guest_bases(&self) -> Result<Vec<GuestBase>, String> {
        Err("依赖补齐未接入".to_string())
    }
    fn processes(&self) -> Result<Vec<ProcInfo>, String> {
        Err("依赖补齐未接入".to_string())
    }
    fn job(&self) -> JobState {
        JobState::default()
    }
    fn start(&self, _ids: Vec<String>) -> Result<(), String> {
        Err("依赖补齐未接入".to_string())
    }
    fn cancel(&self) {}
    fn reset_guest(&self, _guest: &str, _on_line: &mut dyn FnMut(&str)) -> Result<(), String> {
        Err("依赖补齐未接入".to_string())
    }
    fn ensure(&self, _ids: &[String], _on_line: &mut dyn FnMut(&str)) -> Result<(), String> {
        Err("依赖补齐未接入".to_string())
    }
    fn ensure_spec(&self, _spec: &str, _on_line: &mut dyn FnMut(&str)) -> Result<(), String> {
        Err("依赖补齐未接入".to_string())
    }
    fn tool_location(&self, _tool: HostTool, _registered: &str) -> ToolPath {
        ToolPath::default()
    }
}
