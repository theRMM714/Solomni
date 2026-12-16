//! 目的：机制端口——全项目共享的机制接口。
//! 管：`Log` / `ToolHandler` / `HostProbe` / `AskUser` 等端口的 trait 定义与它们的纯数据形态。
//! 不管：机制实现（文件、时间戳、目录在 `detail/`）；谁在什么时机调用（策略在调用方）；某个单元私有的端口（那是它自己的 `ports.rs`）。
//! 联动：实现见 `crates/kernel/src/kernel/detail/`；按 R12 的例外全项目共享，不属于任何单元。

/// 目的：运行日志的级别，按严重性从低到高排列；输出端按自己的阈值筛选。
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum LogLevel {
    /// 目的：开发排查细节（预期内的跳过、重复状态）。
    Debug,
    /// 目的：正常运行的事实。
    Info,
    /// 目的：意外但还能继续的情况。
    Warn,
    /// 目的：这次操作没完成。
    Error,
}

impl LogLevel {
    /// 目的：日志行里显示的中文级别名（与文件日志的行标签一致）。
    pub fn label(self) -> &'static str {
        match self {
            LogLevel::Debug => "调试",
            LogLevel::Info => "信息",
            LogLevel::Warn => "警告",
            LogLevel::Error => "错误",
        }
    }
}

/// 目的：运行日志端口（四级写 + 旧日志清理）。
/// 约束：日志这块盘（`data/logs`）是机制私产——写的文件名由实现决定，删也只能经本端口。
pub trait Log: Send + Sync {
    fn debug(&self, at: &str, msg: &str);
    fn info(&self, at: &str, msg: &str);
    fn warn(&self, at: &str, msg: &str);
    fn error(&self, at: &str, msg: &str);
    /// 目的：删掉一份**不是本次运行**的旧日志（清理空间用）。
    /// 参数：`name` = 日志目录下的文件名，不含目录。
    /// 返回：删掉为 true；是本次运行那份、或删不掉为 false。
    /// 约束：默认不删——无声日志与测试替身没有盘；只有 `FileLog` 覆盖。
    fn purge(&self, name: &str) -> bool {
        let _ = name;
        false
    }
}

/// 目的：测试与纯逻辑场景的无声日志（不落任何盘）。
pub struct NoopLog;
impl Log for NoopLog {
    fn debug(&self, _at: &str, _msg: &str) {}
    fn info(&self, _at: &str, _msg: &str) {}
    fn warn(&self, _at: &str, _msg: &str) {}
    fn error(&self, _at: &str, _msg: &str) {}
}

use crate::kernel::contracts::fence::{FenceBlocked, FencePlan, FenceRunPolicy};
use crate::kernel::contracts::run::RunOutcome;
use crate::kernel::contracts::types::{Ask, AskOutcome};
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::time::Duration;

/// 目的：模型侧路径 ↔ 宿主路径的翻译（虚拟机档 guest ↔ 宿主；本机档恒等）。
/// 约束：**只翻译，不做安全判断**——翻译结果仍要过允许根校验（`workspace::Sandbox::resolve`）。
/// 约束：认不出本环境写法的路径回 None（调用方按"不是本环境的写法"如实拒绝）；
///   虚拟机档只认 guest 写法，宿主绝对路径不再直通。
pub trait PathCodec: Send + Sync + std::fmt::Debug {
    /// 模型给的路径 → 宿主路径；认不出回 None。
    fn to_host(&self, raw: &str) -> Option<PathBuf>;
    /// 宿主路径 → 该环境里给模型看的写法（回执与允许根清单用）。
    fn to_view(&self, host: &Path) -> String;
}

/// 目的：**提问端口**——需要用户裁决的机制（围栏、工具执行层，今后任何 yes/no）经它推一条问题，
///   并**阻塞**等回答（走会话的**统一裁决通道**：同一条队、同一张卡、同一条回答命令）。
/// 约束：它是全项目共享的机制接口（R12 的例外，与 `Log` / `ToolHandler` 同一类）；
///   实现方负责**阻塞**、把用户选中的**选项 id** 原样带回，并在没有可回答的前端时按 fail-closed 收场。
pub trait AskUser: Send + Sync {
    /// 目的：把这条问题推给用户并**阻塞**等他答（不设超时——不点不继续）。
    /// 参数：`ask` = 谁在问 + 消息三段 + 选项集 + 机制载荷；选项集**不得为空**（契约禁止置灰）。
    /// 返回：**这次照哪个选项办、或为什么没办**——用户答的、没人答的、用户停止的、
    ///   构不出可用选项的，各自如实分开（见 `AskOutcome`）；"为什么"由端口自己落进会话。
    // 这套机制只在 Windows 的容器围栏里用（unix 没有 prepare_fence 这一步）：unix 侧无使用点，如实放行死代码。
    #[allow(dead_code)]
    fn ask(&self, ask: &Ask) -> AskOutcome;

    /// 目的：停掉这个会话（发起方决定不再继续时用，例如构不出可用选项之后）。
    /// 参数：`why` = 哪一环做不下去、要补什么（请求方给的原话，写进那条警告）。
    /// 约束：端口自己不在空选项集时停会话——`AskOutcome::NoOptions` 只回事实，停不停由发起方决定。
    fn halt(&self, why: &str);
}

/// 目的：一次提问的**统一入口**——有前端就问它，没前端就回"没人答"（发起方按失败处置）。
/// 约束：没有默认项这一说：没人答就是失败，不静默改写；
///   发起方只该用 `AskOutcome::decided` 取结果，不必逐态 match。
// 这套机制只在 Windows 的容器围栏里用（unix 没有 prepare_fence 这一步）：unix 侧无使用点，如实放行死代码。
#[allow(dead_code)]
pub fn ask_user(port: Option<&dyn AskUser>, ask: &Ask) -> AskOutcome {
    match port {
        Some(p) => p.ask(ask),
        None => AskOutcome::NoAnswer,
    }
}

/// 目的：本机路径的元数据事实——端口只回答"在不在、是不是目录"；读不到是 IO 错误，由调用方决定文案。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HostMetadata {
    /// 目的：这个路径是目录。
    pub is_dir: bool,
}

pub trait HostProbe: Send + Sync {
    /// 这个路径存在且是文件。
    fn is_file(&self, path: &Path) -> bool;
    /// 这个路径存在且是目录。
    fn is_dir(&self, path: &Path) -> bool;
    /// 把路径规范化成真实路径（目录联接、映射盘、verbatim 前缀都在这里被解析掉）；读不到给 IO 错误。
    fn canonicalize(&self, path: &Path) -> std::io::Result<PathBuf>;
    /// 读一个路径的元数据事实；读不到给 IO 错误。
    fn host_metadata(&self, path: &Path) -> std::io::Result<HostMetadata>;
    /// 在这个目录下建删一个探针文件，验证它**真的可写**；建不了给 IO 错误。
    fn probe_writable(&self, dir: &Path) -> std::io::Result<()>;
    /// 这个路径存在、是文件、且**能直接执行**（unix 看可执行位；别的平台按"是文件"）。
    /// 缺省按 `is_file`——不知道可执行位的适配器照旧可用。
    fn is_executable(&self, path: &Path) -> bool {
        self.is_file(path)
    }
    /// PATH 上有没有这个可执行文件（只查存在性，不执行它；平台扩展名由适配层处理）。
    fn has_exe(&self, name: &str) -> bool;
    /// 当前进程的 PATH（合成生效 PATH 的尾部事实；服务层不许自己读环境变量）。
    fn path(&self) -> std::ffi::OsString;
    /// 本机能不能起硬件虚拟化（只问事实，不起任何虚拟机）。
    fn hypervisor_available(&self) -> bool;
    /// 读一个小文本文件（清单这类）的全文；读不到（不在场或不可读）给 None。
    fn read_text(&self, _path: &Path) -> Option<String> {
        None
    }
}

/// 目的：必要落点授不上时，交给**工具单元的裁决端口**的全部事实（机制不解释业务语义）。
#[cfg_attr(
    not(windows),
    allow(
        dead_code,
        reason = "围栏裁决只在 Windows 有调用点；非 Windows 保留端口形状，调用方无需按平台分叉"
    )
)]
pub struct FenceCase<'a> {
    /// 目的：哪一环授不上、哪个目录、缺什么前提。
    pub blocked: &'a FenceBlocked,
    /// 目的：这次执行是否要求围栏真强制（严格模式）。
    pub strict: bool,
    /// 目的：无围栏跑这一次**真能不能跑起来**（由调用方读盘后喂进来）。
    pub unfenced_possible: bool,
    /// 目的：调用方给的不透明标签（写进裁决信封）。
    pub tag: &'a str,
    /// 目的：这一趟的提问端口；`None` = 没有可回答的前端。
    pub ask: Option<&'a dyn AskUser>,
}

/// 目的：裁决端口对一次“必要落点授不上”的处置结果——机制只原样转交，不解释业务语义。
#[cfg_attr(
    not(windows),
    allow(
        dead_code,
        reason = "围栏裁决只在 Windows 有调用点；非 Windows 保留端口形状，调用方无需按平台分叉"
    )
)]
pub enum FenceVerdict {
    /// 目的：本轮按无围栏执行；`note` 是随回执附上的如实标注。
    Unfenced { note: String },
    /// 目的：这次调用不执行；`output` 是给调用方的回执正文。
    Refused { output: String },
}

/// 目的：围栏裁决端口——必要落点授不上时怎么处置，由**业务层**决定（提问、文案、选项都在那里）。
/// 约束：机制只构造 `FenceCase` 并原样转交结果；没有端口时按 fail-closed 拒绝。
pub trait FenceGate: Send + Sync {
    #[cfg_attr(
        not(windows),
        allow(
            dead_code,
            reason = "围栏裁决只在 Windows 有调用点；非 Windows 保留端口形状，调用方无需按平台分叉"
        )
    )]
    fn decide(&self, case: &FenceCase<'_>) -> FenceVerdict;
}

/// 目的：一次一次性 shell 执行的输入——脚本、按次超时、取消与裁决端口。
/// 约束：脚本是**本环境 shell 语法**；命令的 stdin 不提供交互，脚本本身经 stdin（Unix）或临时文件（Windows）送达。
pub struct ShellRun<'a> {
    /// 目的：这次执行的可达范围与网络。
    pub fence: &'a FencePlan,
    /// 目的：要执行的命令原文（本环境 shell 语法）。
    pub script: &'a str,
    /// 目的：本次超时；到点连根杀整棵树。
    pub timeout: Duration,
    /// 目的：host 取消旗；到点杀整棵树，guest 立即取消不在本端口内。
    pub cancel: Option<&'a AtomicBool>,
    /// 目的：这一趟运行包的生效 PATH（本机档；None = 用围栏白名单里的 PATH）。
    pub path: Option<&'a std::ffi::OsStr>,
    /// 目的：这一趟的提问端口（围栏必要落点授不上时经它问用户；None = 没有可回答的前端）。
    pub ask: Option<&'a dyn AskUser>,
    /// 目的：这一趟的围栏裁决端口（None = 没有裁决能力，机制按 fail-closed 拒绝）。
    pub gate: Option<&'a dyn FenceGate>,
}

/// 目的：一次外部进程执行端口——机制（围栏安装、进程拉起、stdin 送参、超时杀树、截断）在适配层。
/// 参数：`fence` = 这次执行的可达范围与网络；`command` = 模块声明的启动命令；`args_json` = 经 stdin 送进去的参数；
///   `env` = 该模块隐私字段的注入项（只经环境变量进进程，**不进命令行**）；
///   `path` = 这一趟的运行包 PATH（本机档；`None` = 用围栏白名单里的 PATH）；`ask` = 这一趟的提问端口
///   （围栏必要落点授不上时经它问用户；`None` = 没有可回答的前端）；`gate` = 这一趟的围栏裁决端口
///   （`None` = 没有裁决能力，机制按 fail-closed 拒绝）。
/// 返回：一次执行的中性结果；成功与否看退出码，细节由适配层如实拼装。
/// 约束：策略（哪个模块能调哪个工具、命令行映射、可达哪些根）由调用方派生后传入；本端口只做机制。
pub trait ProcessRunner: Send + Sync {
    #[allow(clippy::too_many_arguments)]
    fn run(
        &self,
        fence: &FencePlan,
        policy: &crate::kernel::contracts::fence::FenceRunPolicy,
        command: &str,
        args_json: &str,
        env: &[(String, String)],
        path: Option<&std::ffi::OsStr>,
        ask: Option<&dyn AskUser>,
        gate: Option<&dyn FenceGate>,
    ) -> RunOutcome;

    /// 目的：跑一次一次性 shell——平台 shell、按次超时、取消与 head+tail 截断都在适配层。
    /// 约束：围栏按 `policy` 真强制（机制装不上就拒绝）；命令的 stdin 不提供交互。
    fn run_shell(
        &self,
        run: &ShellRun<'_>,
        policy: &crate::kernel::contracts::fence::FenceRunPolicy,
    ) -> RunOutcome;
}

/// 目的：一个**长驻**外部进程会话的规格（起常驻服务用）：围栏 + 命令 + 注入项。
/// 约束：只描述事实；管道、守门进程与杀树机制在 `ServiceHost` 的实现里。
/// 目的：这一趟常驻进程的围栏执行方式（无沙箱档在这里标明不做 OS 围栏）。
pub struct ServiceSpec {
    pub fence: FencePlan,
    pub policy: FenceRunPolicy,
    pub command: String,
    pub env: Vec<(String, String)>,
    /// 目的：这一趟运行包的 PATH（本机档；`None` = 用围栏白名单里的 PATH）。
    pub path: Option<std::ffi::OsString>,
}

/// 目的：一个已拉起的**长驻**进程会话——按行收发与关闭（MCP / ACP 这类按行的协议用它）。
/// 约束：`recv` 阻塞读一行；进程结束（EOF）如实返回错误，不假装拿到空行。
pub trait Service: Send {
    /// 目的：写一行（自动补换行并 flush）。
    fn send(&mut self, line: &str) -> Result<(), String>;
    /// 目的：读一行（不含行尾）；进程已结束 = 错误。
    fn recv(&mut self) -> Result<String, String>;
    /// 目的：关闭这个会话（连根杀进程；可重复调用）。
    fn kill(&mut self);
    /// 目的：这个会话此刻还活着吗（进程结束 / 管道断了 = false）；默认 true，实现按自己掌握的事实回答。
    fn alive(&self) -> bool {
        true
    }
}

/// 目的：**长驻进程**执行端口——起一个守门进程并保住它，供按行协议长跑（与一次性的 `ProcessRunner` 并列）。
pub trait ServiceHost: Send + Sync {
    fn open(&self, spec: &ServiceSpec) -> Result<Box<dyn Service>, String>;
}

/// 目的：围栏授权的**按次**释放端口——一次调用结束，撤它自己写下的 ACE、删它的按次容器 profile 与临时目录。
/// 参数：`spec` = 这一次调用的围栏（`lease` 已按调用唯一）。
/// 返回：撤权/删 profile 失败时如实报错。
/// 约束：调用方只提出请求，不碰任何 ACL；本平台没有按次 profile 时实现为空操作。
pub trait FenceHost: Send + Sync {
    /// 目的：按**会话租约**撤销本进程为该会话写下的授权与 profile（会话改配 / 删除时调用）。
    /// 约束：默认空操作（其它平台没有持久授权）；调用方只提出请求，不碰 ACL。
    fn release_by_lease(&self, _lease: &str) -> Result<(), String> {
        Ok(())
    }

    /// 目的：撤销一次**一次性调用**（构建 / 独立调用）的围栏授权：撤 ACE、删按次 profile、删按次临时目录。
    /// 约束：默认空操作；会话内的调用**不**走它（授权按会话持有）。
    fn release_call(&self, _spec: &FencePlan) -> Result<(), String> {
        Ok(())
    }
}

/// 目的：用户级 PATH 的一段值：原文 + 注册表类型（REG_EXPAND_SZ 时原文里的 %VAR% 要原样保留）。
// 本批只落地了 Windows 适配器（detail/user_path.rs），非 Windows 构建上如实放行死代码。
#[cfg_attr(not(windows), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PathValue {
    pub text: String,
    /// 目的：写回时是否用 REG_EXPAND_SZ（读进来是什么类型就写回什么类型）。
    pub expand: bool,
}

/// 目的：**用户级 PATH** 的读写端口（便携 PATH 维护用它；测试用替身，不碰真实 HKCU）。
/// 约束：只碰用户级（HKCU）；系统级 PATH 不在本端口范围内；写后由本端口尽力广播环境变更。
// 本批只落地了 Windows 适配器（detail/user_path.rs），非 Windows 构建上如实放行死代码。
#[cfg_attr(not(windows), allow(dead_code))]
pub trait UserPath: Send + Sync {
    /// 目的：读用户 PATH；值不存在按空串返回（不是错误）。
    fn read(&self) -> Result<PathValue, String>;
    /// 目的：按原类型写回用户 PATH。
    fn write(&self, value: &PathValue) -> Result<(), String>;
    /// 目的：尽量让已在跑的资源管理器/终端重新读环境（失败不致命：新进程本来就会读新值）。
    fn broadcast(&self) -> Result<(), String>;
}

/// 目的：一份 shell rc 的写法方言：POSIX 系（`export PATH=`）或 fish（`fish_add_path`）。
#[cfg_attr(not(unix), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RcDialect {
    Posix,
    Fish,
}

/// 目的：一个用户级 shell rc 目标：文件落点与方言。
#[cfg_attr(not(unix), allow(dead_code))]
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RcTarget {
    pub path: PathBuf,
    pub dialect: RcDialect,
}

/// 目的：**用户级 shell rc** 的读写端口（非 Windows 的便携 PATH 存储面；测试用替身，不碰真实 HOME 下的 rc）。
/// 约束：业务只经本端口读写整份文本与删除；标记块的格式、幂等与备份策略都在调用方。
// Windows 没有 rc 形态的用户 PATH（注册表走 UserPath），非 unix 构建上如实放行死代码。
#[cfg_attr(not(unix), allow(dead_code))]
pub trait ShellRc: Send + Sync {
    /// 目的：探测本机可写的 rc 目标（按 `$SHELL` 与 `$HOME`；同址目标去重）。
    /// 返回：空 = 探测不到用户目录或没有可用落点；错误带原因，调用方如实转述，不猜 shell。
    fn targets(&self) -> Result<Vec<RcTarget>, String>;
    /// 目的：读一份 rc 的当前全文。
    /// 返回：文件不存在按 None（不是错误）。
    fn read(&self, target: &RcTarget) -> Result<Option<String>, String>;
    /// 目的：整份写回 rc 文本（父目录与文件按需创建）。
    fn write(&self, target: &RcTarget, text: &str) -> Result<(), String>;
    /// 目的：删掉一份 rc 文件（只用于撤除「由我们创建」的目标）。
    /// 约束：不存在按成功；实现不删目录，只删这个文件。
    fn remove(&self, target: &RcTarget) -> Result<(), String>;
}
