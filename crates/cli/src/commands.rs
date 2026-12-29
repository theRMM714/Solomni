//! 目的：命令面——产品对外暴露的每一条命令都声明在 `各单元的 commands.yaml`（转录相 `core` 与启动相 `boot` 共用一张表）。
//! 管：读表、校验表的骨架（名字与别名唯一、分组与说明不缺）、投影成 `Op`。
//! 不管：写法（由参数声明派生，见 `op.rs`）、手册怎么排版（`presentation/cli/catalog.rs`）、命令怎么执行（各相自己的分派）。
//! 联动：`op.rs` 把这张表投影成 op 书；`presentation/cli` 的手册与补全、`src/tests/commands.rs` 的覆盖门禁都读 op 书。

use crate::op::Executor;
use crate::params::Param;
use serde::Deserialize;

fn default_visibility() -> String {
    "user".to_string()
}
/// 目的：命令在哪一相执行。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    /// 装配核心之前直接执行，跑完退出（用长旗语形式调用：`--gc`）。
    Boot,
    /// 转录中心里输入（`single <agent名…>`）。
    Core,
}

/// 目的：这条命令要不要常驻运行时（存储自动任务、常驻服务、视图盘与围栏授权）。
/// 约束：只改一次性命令的启动路径，不改命令语义；判据只有这一处，不另立名单。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Runtime {
    /// 跑完即回：不占视图盘、不起后台任务、不拉起常驻服务、免围栏授权（只读或只动产品自己的 .home）。
    #[default]
    None,
    /// 要常驻运行时：进会话/生成、Web、常驻服务、模块工具调用。
    Services,
}

/// 目的：这条命令的**执行边界**：宿主可信进程内 / 必须经执行面起受围子进程 / 只由宿主 CLI 根前适配。
/// 约束：与 `executor` 的落点正交；`agent: true` 的命令不许声明 `host_cli`，`fenced_process` 必须是 agent 工具。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Boundary {
    /// 宿主进程内（核心线程 / 引擎 / UI / boot）：可信代码，不经过 OS 围栏。
    #[default]
    InProcess,
    /// 必须经执行面起受围子进程（host 的 FencePlan；VM 档由 guest 边界替代）。
    FencedProcess,
    /// 只由宿主 CLI 根前适配：不装配核心、不进 tool 面（独立 work CLI 等）。
    HostCli,
}

impl Boundary {
    /// 目的：声明与回执里用的名字。
    pub fn name(self) -> &'static str {
        match self {
            Boundary::InProcess => "in_process",
            Boundary::FencedProcess => "fenced_process",
            Boundary::HostCli => "host_cli",
        }
    }
}

/// 目的：一条命令的声明。
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Command {
    pub name: String,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub group: String,
    pub phase: Phase,
    /// 目的：手册里的一行说明。
    pub brief: String,
    /// 目的：这条命令有写操作，需要 `--yes` 才算数（缺省只预览或只报状态）。
    #[serde(default)]
    pub confirm: bool,
    /// 目的：`--json` 时的机器回执字段（给手册用；回执本身由呈现层排版）。
    #[serde(default)]
    pub json: Option<String>,
    /// 目的：参数契约（与动作面同一个形状）：位置序号、可选值、类型、缺省值都写在这里。
    ///   约束：写法（usage）、手册、补全与校验全部从它派生，不再手写字符串。
    #[serde(default)]
    pub params: Option<std::collections::BTreeMap<String, Param>>,
    /// 目的：最后一步落在哪（core / system / ui）：声明与解析共用，只有执行入口不同。
    #[serde(default)]
    pub executor: Executor,
    /// 目的：要不要常驻运行时（缺省 none）：分派点据此决定占不占视图盘、起不起后台任务与常驻服务。
    #[serde(default)]
    pub runtime: Runtime,
    /// 目的：执行边界（in_process / fenced_process / host_cli）。与 executor 的落点正交，必须逐条声明。
    pub boundary: Boundary,
    #[serde(default)]
    pub cli: Vec<String>,
    /// 目的：完整说明（工具/动作沿用旧 desc；命令缺省用 brief）。
    #[serde(default)]
    pub desc: Option<String>,
    /// 目的：人类表面（CLI / Web / 动作分发）能不能调用这条命令。
    pub human: bool,
    /// 目的：agent 表面（模型工具面与用户 agent 可选系统工具目录）能不能使用这条命令。
    pub agent: bool,
    /// 目的：引擎/策略注入的工具（工作台策略的 `work_*`、压缩回合的 `compact`、节点回报的 `submit_report`）；
    /// 进入 agent 工具总表与授权面，但不由用户自由组合。
    #[serde(default)]
    pub engine: bool,
    /// 目的：工具是否声明可并发执行。
    #[serde(default)]
    pub parallel: bool,
    /// 目的：可见性：user / internal / local。
    #[serde(default = "default_visibility")]
    #[allow(dead_code)]
    pub visibility: String,
}

/// 目的：整张命令表（文件顺序即手册顺序；分组按首次出现排）。
#[derive(Debug, Clone, Default)]
pub struct CommandBook {
    commands: Vec<Command>,
    internal: Vec<InternalFlag>,
    resources: std::collections::BTreeMap<String, String>,
}

/// 目的：一条**内部协议旗语**的声明：只给测试、探针与守门子进程用，不进命令面、不进菜单与补全。
/// 约束：`usage` 必须以 `--<name>` 开头；手册 `--help --all` 与入口分派都读它做双向对账。
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InternalFlag {
    pub name: String,
    pub usage: String,
    pub brief: String,
}

/// 文件形状：只有一张 `commands` 清单。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    commands: Vec<Command>,
    #[serde(default)]
    internal: Vec<InternalFlag>,
    #[serde(default)]
    resources: std::collections::BTreeMap<String, String>,
}

impl CommandBook {
    /// 目的：组合根把各单元交来的声明拼成一本书，并当场校验整体自洽（重词在这里才看得见）。
    pub fn from_parts(
        commands: Vec<Command>,
        internal: Vec<InternalFlag>,
        resources: std::collections::BTreeMap<String, String>,
    ) -> Result<CommandBook, String> {
        let book = CommandBook {
            commands,
            internal,
            resources,
        };
        let problems = book.problems();
        if problems.is_empty() {
            Ok(book)
        } else {
            Err(format!("命令声明自相矛盾：{}", problems.join("；")))
        }
    }

    /// 目的：从 yaml 文本建表，并当场校验（结构错与内容错都如实报错，不静默放过）。
    pub fn from_yaml(text: &str) -> Result<CommandBook, String> {
        let file: File = yaml_serde::from_str(text)
            .map_err(|e| format!("命令表非法（各单元的 commands.yaml）：{}", e))?;
        let book = CommandBook {
            commands: file.commands,
            internal: file.internal,
            resources: file.resources,
        };
        let problems = book.problems();
        if problems.is_empty() {
            Ok(book)
        } else {
            Err(format!("命令声明自相矛盾：{}", problems.join("；")))
        }
    }

    /// 目的：按命令名查它对模型工具调度声明的执行边界。
    pub fn boundary_of(&self, name: &str) -> Option<Boundary> {
        self.commands
            .iter()
            .find(|cmd| cmd.name == name)
            .map(|cmd| cmd.boundary)
    }

    /// 目的：solomni-mini 可选编的本地 CLI——有 CLI 词法且执行边界不是宿主进程内。
    /// 约束：选编只认声明，不另立名单；当前是 filetools_* 与 work_cli_*。
    pub fn local_cli_commands(&self) -> Vec<&Command> {
        self.commands
            .iter()
            .filter(|cmd| !cmd.cli.is_empty() && cmd.boundary != Boundary::InProcess)
            .collect()
    }

    /// 目的：文件顺序的全部命令（手册与投影都读它）。
    pub fn commands(&self) -> &[Command] {
        &self.commands
    }

    /// 目的：内部协议旗语（`--help --all` 的披露来源；入口分派与 argv 名单对账也读它）。
    pub fn internal(&self) -> &[InternalFlag] {
        &self.internal
    }

    /// 目的：顶层资源/分组说明（`solomni --help` 的一级资源描述）。
    pub fn resources(&self) -> &std::collections::BTreeMap<String, String> {
        &self.resources
    }

    /// 目的：从同一份命令目录投影可执行动作表（人类、agent 与内部协议工具共用参数校验与 schema）。
    pub fn toolbook(&self) -> crate::schema::ToolBook {
        let mut out = crate::schema::ToolBook::new();
        for cmd in &self.commands {
            if !(cmd.agent || cmd.engine) {
                continue;
            }
            out.insert(
                cmd.name.clone(),
                crate::schema::ToolSchema {
                    desc: cmd.desc.clone().unwrap_or_else(|| cmd.brief.clone()),
                    params: cmd.params.clone(),
                    parallel: cmd.parallel,
                },
            );
        }
        out
    }

    /// 目的：用户 agent 可自由组合的系统工具（`agent: true`），按声明顺序。
    /// 约束：工作台策略注入的 `work_*`、引擎注入的协议工具不在这份目录里。
    pub fn agent_tools(&self) -> Vec<&Command> {
        self.commands.iter().filter(|cmd| cmd.agent).collect()
    }

    /// 目的：进入 agent 工具总表的全部命令（`agent || engine`），按声明顺序。
    pub fn tool_commands(&self) -> Vec<&Command> {
        self.commands
            .iter()
            .filter(|cmd| cmd.agent || cmd.engine)
            .collect()
    }

    /// 目的：agent 工具 id 清单（校验用户 agent 的 tools 用）。
    pub fn agent_tool_ids(&self) -> Vec<String> {
        self.agent_tools()
            .into_iter()
            .map(|c| c.name.clone())
            .collect()
    }

    /// 目的：表自身的矛盾（空 = 一切正常）：装配期自检与覆盖门禁读它。
    pub fn problems(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        for cmd in &self.commands {
            if cmd.name.trim().is_empty() {
                out.push("有条命令没写名字".to_string());
                continue;
            }
            if cmd.group.trim().is_empty() {
                out.push(format!("命令 {} 没写分组", cmd.name));
            }
            if cmd.brief.trim().is_empty() {
                out.push(format!("命令 {} 没写一句话说明", cmd.name));
            }
            for name in std::iter::once(&cmd.name).chain(cmd.aliases.iter()) {
                if seen.contains(name) {
                    out.push(format!("名字 {} 重复声明", name));
                } else {
                    seen.push(name.clone());
                }
            }
        }
        let mut internal_seen: Vec<String> = Vec::new();
        for flag in &self.internal {
            if flag.name.trim().is_empty() || flag.brief.trim().is_empty() {
                out.push("内部协议旗语要有名字与一句话说明".to_string());
                continue;
            }
            if !flag.usage.starts_with(&format!("--{}", flag.name)) {
                out.push(format!(
                    "内部协议旗语 {} 的写法没以 --{} 开头",
                    flag.usage, flag.name
                ));
            }
            if internal_seen.contains(&flag.name) {
                out.push(format!("内部协议旗语 {} 重复声明", flag.name));
            } else {
                internal_seen.push(flag.name.clone());
            }
        }
        out
    }
}
