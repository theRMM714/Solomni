//! 目的：守门进程的入参形状与命令行拼装（由主程序与探针共用）。
//! 管：FencePlan 的扁平 JSON、`prepared` / `product_home` / `policy` 的缺省规则、launcher 与 `run_fenced` 的执行转交。
//! 不管：围栏怎么装、命令怎么跑——平台差异在 `linux.rs` / `macos.rs` / `windows/` / `other.rs`。
//! 联动：由 `confine.rs` 门面与根/探针的 `--fence-run` 消费；作业 JSON 的字段与 `contracts/fence.rs` 的 `FencePlan` 同步。

use super::{Cause, FENCE_FLAG, Piece, Prepared, Sink, backend};
use crate::kernel::contracts::fence::{FENCE_FAILED, FencePlan};
use std::path::{Path, PathBuf};
use std::process::Command;

/// 目的：守门进程的入参：runtime 的围栏策略 + **外层是否已把本机授权做完** + 产品私有区（台账落点）。
///   授权是改本机目录 ACL 的动作（只有 Windows 的容器围栏需要），所以它不进 runtime 的 `FencePlan`，
///   由适配层随这次执行一起交给守门进程。JSON 是**扁平**的：FencePlan 的字段同层再加 `prepared` 与 `product_home`。
///   字段名刻意不叫 `home`：`FencePlan.home` 是该标签的私有沙箱，这里是产品的台账目录 `data/state/`，两者不是一回事。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FenceJob {
    pub plan: FencePlan,
    pub prepared: bool,
    /// 目的：产品台账目录（`data/state/`）：守门进程把**它建过的容器 profile** 记进这里的台账，供 `--fence-clean` 精确回收。
    ///   守门进程是唯一真正建 profile 的地方，外层只知道"该建"、不知道"建成了"。
    ///   没有台账的调用方（探针）给 `None`：那类 profile 由 `--fence-clean` 的前缀清扫兜底。
    pub product_home: Option<PathBuf>,
    /// 目的：授权台账目录（`data/state/`）——内核对产品盘面无知，落点由外层给。
    pub ledger_dir: Option<PathBuf>,
    /// 目的：外层进程当前生效的路径视图（视图盘）；守门进程直接安装它，不重读记录。
    pub view: Option<crate::kernel::contracts::view::ViewSpec>,
    /// 目的：这一趟的围栏要求与降级许可——机制装不上时据此拒绝或降级。
    pub policy: crate::kernel::contracts::fence::FenceRunPolicy,
    /// 目的：结构化回报的落点文件——父进程建好的回报文件路径（Windows 的主路径；Unix 的探针与跨平台测试也可用它）。
    ///   缺省 = 没点名文件，此时只看 `channel`。
    pub report: Option<String>,
    /// 目的：父进程交代「这一趟确实给了回报通道」，形态标签如 `fd:3`（Unix 的 socketpair 写端已在 spawn 时 dup2 过去）。
    /// 约束：**缺省就是没有通道**，守门侧绝不因为某个 fd 号恰好可用来接手——那会抢走别人拥有的 fd，
    ///   drop 时二次关闭触发 IO-safety abort（`report/unix.rs` 的 `adopt`）。谁建通道谁写这一项。
    pub channel: Option<String>,
    /// 目的：本次要从守门进程环境带进容器环境的变量名（只有名字，值在守门进程的环境里）。
    ///   模块隐秘字段走这条：值不进 argv / 作业 JSON，容器侧按名字从自己的环境里取。
    #[allow(dead_code)]
    pub env_keys: Vec<String>,
}

impl FenceJob {
    pub fn to_json(&self) -> String {
        let mut fields = serde_json::to_value(&self.plan)
            .expect("FencePlan 一定序列化为对象")
            .as_object()
            .cloned()
            .expect("FencePlan 一定序列化为对象");
        fields.insert(
            "prepared".to_string(),
            serde_json::Value::Bool(self.prepared),
        );
        fields.insert(
            "product_home".to_string(),
            serde_json::to_value(&self.product_home).unwrap_or(serde_json::Value::Null),
        );
        fields.insert(
            "ledger_dir".to_string(),
            serde_json::to_value(&self.ledger_dir).unwrap_or(serde_json::Value::Null),
        );
        fields.insert(
            "view".to_string(),
            serde_json::to_value(&self.view).unwrap_or(serde_json::Value::Null),
        );
        fields.insert(
            "policy".to_string(),
            serde_json::to_value(self.policy).unwrap_or(serde_json::Value::Null),
        );
        fields.insert(
            "report".to_string(),
            serde_json::to_value(&self.report).unwrap_or(serde_json::Value::Null),
        );
        fields.insert(
            "channel".to_string(),
            serde_json::to_value(&self.channel).unwrap_or(serde_json::Value::Null),
        );
        fields.insert(
            "env_keys".to_string(),
            serde_json::to_value(&self.env_keys).unwrap_or(serde_json::Value::Null),
        );
        serde_json::Value::Object(fields).to_string()
    }

    pub fn from_json(text: &str) -> Result<FenceJob, String> {
        #[derive(serde::Deserialize)]
        struct Raw {
            #[serde(flatten)]
            plan: FencePlan,
            /// 缺了这一项 = 调用方没说清有没有授权，如实报错（不默认成"有"）。
            prepared: bool,
            /// 缺省 = 没有台账可落（探针、别的调用方）；这不是"忘记传"，所以允许缺省。
            #[serde(default)]
            product_home: Option<PathBuf>,
            #[serde(default)]
            ledger_dir: Option<PathBuf>,
            #[serde(default)]
            view: Option<crate::kernel::contracts::view::ViewSpec>,
            /// 缺省 = 旧探针/旧调用方：按“允许降级”处理（不改变既有降级路径的语义）。
            #[serde(default)]
            policy: crate::kernel::contracts::fence::FenceRunPolicy,
            /// 缺省 = 没点名回报文件；有没有通道只看 `channel`。
            #[serde(default)]
            report: Option<String>,
            /// 缺省 = 本次没有回报通道（旧调用方与探针本来就没有）。绝不拿「fd 恰好可用」当有通道。
            #[serde(default)]
            channel: Option<String>,
            /// 缺省 = 本次没有要带进容器的注入项（旧调用方与探针）。只有名字，没有值。
            #[serde(default)]
            env_keys: Vec<String>,
        }
        serde_json::from_str::<Raw>(text)
            .map(|raw| FenceJob {
                plan: raw.plan,
                prepared: raw.prepared,
                product_home: raw.product_home,
                ledger_dir: raw.ledger_dir,
                view: raw.view,
                policy: raw.policy,
                report: raw.report,
                channel: raw.channel,
                env_keys: raw.env_keys,
            })
            .map_err(|e| format!("围栏参数非法：{}", e))
    }
}

/// 目的：组装守门进程的命令行：工具命令作为**数据**传递（不拼进 shell 字符串，杜绝注入）。
pub fn launcher(exe: &Path, job: &FenceJob, command: &str) -> Command {
    let mut cmd = Command::new(exe);
    cmd.arg(FENCE_FLAG)
        .arg(job.to_json())
        .arg("--")
        .arg(command);
    cmd
}

/// 目的：守门进程内：装围栏 → 跑命令 → 返回退出码；过程中的事实写进回报通道。
/// 约束：拿不到通道（接不上）就只剩退出码，父进程按「未知」处理——不在这里编造结论。
pub fn run_fenced(job: &FenceJob, command: &str) -> i32 {
    let report = Sink::attach(job.report.as_deref(), job.channel.as_deref());
    // 回环中继是**本机**能力（Windows 看容器，Linux 看建不建得出 netns）：落不下去就拒绝执行，
    // 不降级成「按 off 跑」——那会把宿主回环上的一切（含产品端口）一起送出去。
    if job.plan.net.is_local() && !backend().local_relay() {
        report.refused(Piece::Net, Cause::NoRelay);
        return FENCE_FAILED;
    }
    backend().run(
        &job.plan,
        Prepared {
            prepared: job.prepared,
            root: job.product_home.as_deref(),
            ledger_dir: job.ledger_dir.as_deref(),
            view: job.view.as_ref(),
            env_keys: &job.env_keys,
        },
        command,
        &job.policy,
        &report,
    )
}
