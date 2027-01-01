//! 目的：会话的成员工具面——一个成员这一回合能调什么（系统工具 + 自己模块的外部工具）。
//! 管：`MemberTools`（工具面 + 执行面）、只含值的 `ToolFace`、按模块汇总的工具表（`tool_table` / `service_ops_for_modules`）与 shell 现场视图。
//! 不管：工具总表与会话类型声明（在 tools 与 session_model）；工具执行（在 `units::business::tools`）。
//! 联动：由 `session.rs` 装配进会话；执行经 `crate::units::business::sandbox::api::Sandbox`。

use crate::kernel::api::clock;
use crate::units::business::shell::api::ShellFacts;
use crate::units::business::transcript::api::Content;
use solomni_cli::{required_param_labels, required_usage_named};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

/// 目的：shell 最近一次运行的状态（前端状态栏卡片用）：命令、起止、退出码与回执预览。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct ShellLive {
    /// 目的：命令原文。
    pub command: String,
    /// 目的：cwd（私有沙箱）。
    pub cwd: String,
    /// 目的：开始时间（Unix 秒）。
    pub started_at: u64,
    /// 目的：结束时间；None = 仍在跑。
    pub finished_at: Option<u64>,
    /// 目的：本次执行耗时（秒）；运行中为 None。实况取自结构化事实，回放也读同一份事实。
    #[serde(default)]
    pub elapsed_secs: Option<u64>,
    /// 目的：本次耗时里围栏准备占的秒数（本机档首调用写 ACL 常常是大头）；不足一秒 / 虚拟机档为 None。
    #[serde(default)]
    pub fence_prep_secs: Option<u64>,
    /// 目的：退出码（超时 / 停止 / 拿不到时为 None）。
    pub exit_code: Option<i32>,
    /// 目的：结束状态（exit / timeout / stopped / signal）；None = 运行中、没执行或没跑成。
    #[serde(default)]
    pub status: Option<String>,
    /// 目的：成败；None = 仍在跑。
    pub ok: Option<bool>,
    /// 目的：回执预览（最多 4000 字符；完整回执在转录的 shell 工具行）。
    pub output: String,
    /// 目的：true = 从转录派生（回放 / 重建），不是本次进程的运行槽：此时没有起止墙钟时间，
    ///   耗时与 cwd 取自工具行的结构化事实，不解析回执正文。
    #[serde(default)]
    pub historical: bool,
}

/// 目的：一个会话的 shell 实时状态槽——工具循环写、状态栏快照读。
#[derive(Debug, Default)]
pub struct ShellSlot(std::sync::Mutex<Option<ShellLive>>);

impl ShellSlot {
    /// 目的：开始一次 shell：覆盖上一次的状态，等到 finish 才写结束时间 / 退出码。
    pub fn start(&self, command: &str, cwd: &str) {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        *g = Some(ShellLive {
            command: command.to_string(),
            cwd: cwd.to_string(),
            started_at: clock::now_secs(),
            finished_at: None,
            elapsed_secs: None,
            fence_prep_secs: None,
            exit_code: None,
            status: None,
            ok: None,
            output: String::new(),
            historical: false,
        });
    }

    /// 目的：收尾一次 shell：写结束时间、成败与回执预览（超过 4000 字符截断）。
    /// 参数：`facts` = 执行层当场算好的结构化事实（耗时 / 围栏准备 / 退出码 / 状态）；
    ///   `None` = 这次没走到执行层（如围栏拒绝），退出码与状态如实留空、耗时回落本次墙钟。
    pub fn finish(&self, facts: Option<&ShellFacts>, ok: bool, output: &str) {
        let mut g = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let Some(s) = g.as_mut() else {
            return;
        };
        let end = clock::now_secs();
        s.finished_at = Some(end);
        match facts {
            Some(facts) => {
                s.elapsed_secs = Some(facts.elapsed_secs());
                s.fence_prep_secs = facts.fence_prep_secs();
                s.exit_code = facts.exit_code;
                s.status = facts.status.clone();
            }
            None => {
                s.elapsed_secs = Some(end.saturating_sub(s.started_at));
                s.fence_prep_secs = None;
                s.exit_code = None;
                s.status = None;
            }
        }
        s.ok = Some(ok);
        s.output = output.chars().take(4000).collect();
    }

    /// 目的：整体替换快照（重建 / 回档按转录回填；None = 清掉）。
    pub fn set(&self, live: Option<ShellLive>) {
        *self.0.lock().unwrap_or_else(|e| e.into_inner()) = live;
    }

    /// 目的：读一份快照；没有运行过 shell 就是 None。
    pub fn get(&self) -> Option<ShellLive> {
        self.0.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// 目的：从内容日志派生最近一次 shell 的状态（回放 / 重建用）：命令、cwd、耗时、成败、退出码与回执预览。
/// 约束：只读工具行的结构化字段（tool.name / tool.args / tool.shell / tool.output），不解析正文；
///   只在折叠之外的行里找（留档过的行不算「最近一次」）；参数里没有命令（调用没解析出来）或没有结构化事实的行跳过。
pub fn last_shell(content: &Content) -> Option<ShellLive> {
    let mut found = None;
    for line in content.folded_away().lines() {
        let Some(tool) = line.tool.as_ref() else {
            continue;
        };
        if tool.name != "shell" || !tool.module.is_empty() {
            continue;
        }
        let args: serde_json::Value = serde_json::from_str(&tool.args).unwrap_or_default();
        let command = args
            .get("command")
            .and_then(|c| c.as_str())
            .unwrap_or("")
            .to_string();
        if command.is_empty() {
            continue;
        }
        // 结构化事实是唯一来源：没有它的行不算「最近一次 shell」。
        let Some(facts) = tool.shell.as_ref() else {
            continue;
        };
        found = Some(ShellLive {
            command,
            cwd: facts.cwd.clone(),
            started_at: 0,
            finished_at: None,
            elapsed_secs: Some(facts.elapsed_secs()),
            fence_prep_secs: facts.fence_prep_secs(),
            exit_code: facts.exit_code,
            status: facts.status.clone(),
            ok: Some(tool.ok),
            output: tool.output.chars().take(4000).collect(),
            historical: true,
        });
    }
    found
}

/// 目的：一个模块的外部工具环境：模块目录（外部工具进程的 cwd）+ 它声明的工具表 + 已启动常驻服务的操作。
///   cwd 必须落在声明它的模块里（命令形如 python tools/x.py，是相对模块根写的）。
#[derive(Debug, Clone)]
pub struct ModuleTools {
    pub root: PathBuf,
    /// 目的：模块级用法（module.yaml 的 system）——只在工具 help 里出现，不再常驻身份块。
    pub system: String,
    /// 目的：模块的一句话摘要（module.yaml 的 brief）——工具卡的组说明。
    pub brief: String,
    /// 目的：这一组是不是核心级 MCP 连接（而不是模块）——只影响展示分组与帮助字段，不影响授权。
    pub connection: bool,
    /// 目的：工具名 → 启动命令（模块作者在 module.yaml 的 tools.<名字>.command 里声明）。
    pub commands: BTreeMap<String, String>,
    /// 目的：工具名 → 一句话摘要（含没有参数契约的工具：books 为空时仍要有 desc）。
    pub descs: BTreeMap<String, String>,
    /// 目的：工具名 → 参数契约（只含**声明了** params 的工具；没声明的工具不校验）。
    pub books: BTreeMap<String, solomni_cli::ToolSchema>,
    /// 目的：声明了 parallel 的工具名（只读、无副作用；同一回复里的多个可并发调用会真的并发跑）。
    pub parallel: BTreeSet<String>,
    /// 目的：常驻服务进工具面的操作——工具名（`<服务>.<操作>`）→ 它属于哪个服务的哪个操作；
    ///   由 runtime 装配工具面时按 `ResidentOps::services()` 的**暴露面**现填（就绪且有批准基线就是已批准定义；
    ///   未就绪或无基线时是 module.yaml 静态声明；适配器发现但未批准的定义不进这里）。
    pub services: BTreeMap<String, ServiceOp>,
}

/// 目的：一个已启动常驻服务提供的操作（模型侧按 `<服务>.<操作>` 寻址）。
#[derive(Debug, Clone)]
pub struct ServiceOp {
    /// 目的：模型侧的工具名（`<服务>.<操作>`），也是它在模块工具面里的键。
    pub tool: String,
    /// 目的：该模块里的服务名（module.yaml 的 services.<名>）。
    pub service: String,
    /// 目的：服务自己发现的操作名。
    pub op: String,
    /// 目的：给人/模型看的一句话说明（服务给的，可能为空）。
    pub description: String,
    /// 目的：参数契约——服务给的 **JSON Schema 原样**（可能为空）；核心不校验，只声明给模型。
    pub parameters: Option<serde_json::Value>,
    /// 目的：这一操作属于核心级 MCP 连接（调用转 `connection_call`）；false = 模块声明的常驻服务。
    pub connection: bool,
}

/// 目的：工具卡的一项——给模型看的 id、组与一句话摘要（参数与用法不在卡里，按需 help）。
#[derive(Debug, Clone, serde::Serialize)]
pub struct ToolInfo {
    pub id: String,
    pub group: String,
    pub summary: String,
    /// 目的：必填参数的显示标签（具名带 `--`、位置写 `<name>`）——工具卡第二行只提示必填项。
    #[serde(skip)]
    pub required: Vec<String>,
    /// 目的：shell-only 工具卡主行的**只含必填参数**的完整 CLI 形态（含 `solomni` 前缀）。
    ///   无必填参数时就是 `solomni <path>`；完整可选参数仍走 --schema / --help。
    #[serde(skip)]
    pub required_cli: String,
    /// 目的：shell-only 工具卡上的人读 CLI 前缀（不含 solomni）；非 shell-only 不消费。
    #[serde(skip)]
    pub cli_path: String,
}

/// 目的：成员工具面里**只有值**的那一半：来自 module.yaml（按模块分组的放行表）+ 本成员的沙箱与身份。
///   无端口、无锁、无共享状态——只读工具面的函数收它，装配与执行仍走 `MemberTools`。
#[derive(Debug, Clone)]
pub struct ToolFace {
    /// 目的：这条通道的工具调用形态：envelope = 手写信封（任何供应商都能用）；native = 供应商结构化槽位。
    ///   **两套互斥**：native 就不解析信封、正文里的信封也不执行（但如实记失败行）。
    pub mode: crate::units::pure::registry_model::api::ToolMode,
    /// 目的：模块 id → 该模块的（目录, 工具表）；系统工具不走这里。
    pub modules: BTreeMap<String, ModuleTools>,

    /// 目的：本成员的沙箱：shell 的 cwd 与寻址依据（权限收口在 runtime）。
    pub bench: crate::units::business::workbench::api::Bench,
    /// 目的：工具说明块的标题模板（来自提示词段 `tools_this_turn`；变量 `{{tools}}`）。
    /// 约束：只存指令模板；运行时回执由各自产生它们的代码返回。
    pub tools_this_turn: String,
    /// 目的：系统工具（回报 / shell / 元工具）的参数契约（来自 `各单元的 commands.yaml`）：说明与校验都按它来。
    ///   它属于**工具面**，不属于沙箱——沙箱只管路径。
    pub builtin_tools: solomni_cli::ToolBook,
    /// 目的：唯一命令目录：shell-only 的真实 CLI 语法解析与工具卡派生读它（与 --help 同源）。
    pub commands: solomni_cli::CommandBook,
    /// 目的：模块 id → 它缺的运行包能力（本档位下该模块的工具不执行；空表 = 都能执行）。
    pub unavailable: BTreeMap<String, Vec<String>>,
    /// 目的：本成员工具进程的围栏（可达范围 + 断网）：策略在 runtime 派生，机制在 ProcessRunner 适配层安装。
    pub fence: crate::kernel::api::fence::FencePlan,
    /// 目的：本会话的访问计划（隔离与围栏要求）：执行面按它决定装不装机制。
    pub access: crate::units::business::sandbox::api::AccessPlan,
    /// 目的：这一席实际执行目标的 guest OS；None = 本机档。
    /// 约束：shell-only 的 shim 前缀与路径按它选，不按宿主编译平台猜。
    pub guest_os: Option<crate::units::business::sandbox::api::GuestOs>,
    /// 目的：模块 id → 该模块隐私字段的注入项（env 名 → 值）；起进程时只走环境，不进命令行。
    pub module_env: std::collections::BTreeMap<String, Vec<(String, String)>>,
    /// 目的：本机档运行包的生效 PATH（由 packages 计划给出；虚拟机档 / 没有包 = None）。
    /// 目的：shell 的只读工具链根：项目内基础 profile + 该 agent 模块的运行包根。
    /// 约束：只进 shell 的 per-call 围栏；模块工具的放行仍走它自己的命令解释器基线。
    pub runtime_roots: Vec<PathBuf>,
    /// 目的：**会话能力面**——这一席真能调的全部 id（由会话装配机按开放配置与已装模块合成）。
    ///   授权、tool_call 网关与 CLI 工具门都读这一份；**不随模式收窄**。
    pub allowed: Vec<String>,
    /// 目的：**原生声明面**——按模式从能力面投影出的 tools[] 子集（standard=核心工具，
    ///   shell-only=仅 shell，envelope=空）。声明变不会改授权；两者是两份不同的读者。
    pub declared: Vec<String>,
    /// 目的：工具卡的素材——按能力面顺序带着 id / group / 一句话摘要。
    ///   卡只讲“有什么”；参数 schema 与长用法走 tool_help。
    pub catalog: Vec<ToolInfo>,
    /// 目的：工具说明块的素材（模块工具 / 模块工具参数）：装配期算一次，随回合注入。
    pub notes: crate::units::business::agentloop::api::ToolNotes,
}

/// 目的：成员的工具执行环境：工具面（值）+ 注入的执行端口 + 本成员的活状态。
#[derive(Clone)]
pub(crate) struct MemberTools {
    /// 目的：工具面（值部分）：这一回合的工具面与身份（见 `ToolFace`）。
    pub face: ToolFace,
    /// 目的：llm 用例面（**不持它的端口**，R12）：手写信封不合法时问它能不能按无歧义的写法修好。
    pub llm: Arc<dyn crate::units::business::llm::api::Llm + Send + Sync>,
    /// 目的：运行日志：模型输出被长度截断这类"看不见的事实"要落盘，供事后确定问题。
    pub log: Arc<dyn crate::kernel::ports::Log + Send + Sync>,
    /// 目的：这一席的执行面（本机 / 虚拟机都由策略给）：shell 与模块工具都经它跑，引擎不认识档位。
    pub exec: Arc<dyn crate::units::business::sandbox::api::Sandbox + Send + Sync>,
    /// 目的：常驻服务的统一管理面——模块的 `services` 操作经它调用（**不持它的端口**，R12）。
    pub residents: Arc<dyn crate::units::business::residents::api::ResidentOps + Send + Sync>,
    /// 目的：这一席的回合边界钩子（版本化工作台才有）：写后自动存档、批末采纳按它调。
    /// 约束：None = 这一席没有工作台策略（核心核实用途、不版本化的策略）；引擎不认识版本库。
    pub driver: Option<Arc<dyn crate::units::business::workbench::api::BenchDriver>>,
    /// 目的：上下文判定面（始终有）：约定文档。
    pub context: Arc<dyn crate::units::business::context::api::ContextHooks>,
    /// 目的：这个会话最近一次 shell 的实时状态（状态栏卡片）；没有 shell 的席为 None。
    pub shell_live: Option<Arc<ShellSlot>>,
    /// 目的：**回复 id 计数器**：一次模型回复一个号，跨重启单调（重建时按转录里的最大值续号）。
    ///   转录行靠它分组（哪几行属于同一次回复），会话靠它按回复原子回档。
    pub reply_seq: u64,
    /// 目的：**当前行锚**：值 = 下一条转录行的 id。会话每生成一行就推进它；工具执行者（如 work_commit）
    ///   据此把共享区提交点钉到那一行，回档才能按行精确物化共享区。
    pub line: Arc<std::sync::atomic::AtomicU64>,
    /// 目的：**核心自有工具**的执行者（按名字认领）：内置与模块之外的第三类不再是特例——
    ///   循环只问“这一回合的工具面里有没有它、谁认领它”（见 `kernel::ports::ToolHandler`）。
    ///   空 = 这一席没有这类工具（讨论席与普通执行席都是空）。
    pub handlers: Vec<Arc<dyn crate::units::pure::exec_model::api::ToolHandler>>,
    /// 目的：提示词面（换席时现拼说明块的素材）：**不持它的端口**（R12）。
    pub prompt: Arc<dyn crate::units::business::prompt::api::Prompt>,
    /// 目的：授权端口：这一次调用准不准（装配时注入默认策略；与"在不在场上"分开）。
    pub policy: Arc<dyn crate::units::business::agentloop::domain::policy::Policy>,
}

impl MemberTools {
    /// 目的：取下一个回复 id（一次模型回复调用一次）。
    pub(crate) fn next_reply(&mut self) -> u64 {
        self.reply_seq += 1;
        self.reply_seq
    }

    /// 目的：工具卡（L1 稳定前缀）——按组列“有什么”：id 与一行摘要。
    ///   参数 schema 与长用法不在卡里；它们走 tool_help / --help --json。
    /// 约束：读会话能力面（allowed）；标准 / 信封列 canonical id，shell-only 派生为人读 solomni CLI 前缀。
    ///   shell-only 不列标准模式专用的元工具；工具卡与提示词共用同一份能力面，不另造名单。
    pub(crate) fn tool_card_block(&self) -> String {
        if self.face.allowed.is_empty() {
            return "这一席没有可调的工具。".to_string();
        }
        let infos = if self.face.catalog.is_empty() {
            fallback_catalog(&self.face)
        } else {
            self.face.catalog.clone()
        };
        let shell_only =
            self.face.mode == crate::units::pure::registry_model::api::ToolMode::ShellOnly;
        let mut groups: BTreeMap<String, Vec<&ToolInfo>> = BTreeMap::new();
        for info in &infos {
            if shell_only && crate::units::pure::tool_names::api::is_meta(&info.id) {
                continue;
            }
            groups.entry(info.group.clone()).or_default().push(info);
        }
        let body = groups
            .into_iter()
            .map(|(group, items)| {
                let mut lines = vec![format!("[{}]", group)];
                for item in items {
                    let summary = first_line(&item.summary);
                    if shell_only && item.id != crate::units::pure::tool_names::api::SHELL {
                        let path = item.cli_path.as_str();
                        let cli = if item.required_cli.is_empty() {
                            format!("solomni {path}")
                        } else {
                            item.required_cli.clone()
                        };
                        if summary.is_empty() {
                            lines.push(format!("- {cli}"));
                        } else {
                            lines.push(format!("- {cli} — {summary}"));
                        }
                        // 参数细节只在有必填项时提示；逐命令重复 --schema 已由 usage 段统一教过。
                        if !item.required.is_empty() {
                            lines.push(format!("  必填参数：{}", item.required.join("、")));
                        }
                    } else if summary.is_empty() {
                        lines.push(format!("- {}", item.id));
                    } else {
                        lines.push(format!("- {} — {}", item.id, summary));
                    }
                }
                lines.join("\n")
            })
            .collect::<Vec<_>>()
            .join("\n");
        self.face.tools_this_turn.replace("{{tools}}", &body)
    }

    /// 目的：工具使用说明（L1 稳定前缀）——会话机制 + 本模式的调用协议。
    ///   标准/信封指向 tool_search / tool_help / tool_call；shell-only 指向人读 solomni CLI 与 --schema。
    pub(crate) fn tool_usage_block(&self) -> String {
        use crate::units::business::prompt::api::Segment;
        use crate::units::pure::registry_model::api::ToolMode;
        let mechanism = self.prompt.mechanism(&self.face.allowed).trim().to_string();
        let usage = match self.face.mode {
            ToolMode::Standard => self.prompt.text(Segment::ToolCallingNative),
            ToolMode::Envelope => self.prompt.text(Segment::ToolCallingEnvelope),
            ToolMode::ShellOnly => self.prompt.text(Segment::ToolCallingShellOnly),
        };
        let mut out = String::new();
        if !mechanism.is_empty() {
            out.push_str(&format!("== 这一席 ==\n{}\n", mechanism));
        }
        out.push_str(usage.trim());
        out
    }

    /// 目的：工具查询元工具的回执（tool_search / tool_help 都是只读，不改会话状态）。
    pub(crate) fn meta_outcome(
        &self,
        name: &str,
        args_json: &str,
    ) -> crate::kernel::api::types::ToolOutcome {
        use crate::kernel::api::types::ToolOutcome;
        use crate::units::pure::tool_names::api::{TOOL_HELP, TOOL_SEARCH};
        let args = match tool_args_object(args_json) {
            Ok(a) => a,
            Err(e) => return ToolOutcome::new(false, e),
        };
        if name == TOOL_SEARCH {
            let query = args.get("query").and_then(|v| v.as_str()).unwrap_or("");
            return ToolOutcome::new(true, self.search_json(query));
        }
        if name == TOOL_HELP {
            return match args.get("id").and_then(|v| v.as_str()) {
                Some(id) => match self.help_json(id) {
                    Ok(s) => ToolOutcome::new(true, s),
                    Err(e) => ToolOutcome::new(false, e),
                },
                None => ToolOutcome::new(false, "tool_help 需要 id 参数（工具 id）".to_string()),
            };
        }
        ToolOutcome::new(false, format!("不是查询元工具：{}", name))
    }

    /// 目的：tool_search 的 JSON 回执——匹配 id / 组 / 摘要 / 参数说明（读能力面，不读全量总表）。
    pub(crate) fn search_json(&self, query: &str) -> String {
        let infos = if self.face.catalog.is_empty() {
            fallback_catalog(&self.face)
        } else {
            self.face.catalog.clone()
        };
        let terms: Vec<String> = query
            .split_whitespace()
            .map(|s| s.to_lowercase())
            .filter(|s| !s.is_empty())
            .collect();
        let mut rows = Vec::new();
        for info in &infos {
            let hay = self.help_json(&info.id).unwrap_or_default().to_lowercase();
            if terms.iter().all(|term| hay.contains(term.as_str())) {
                rows.push(serde_json::json!({
                    "id": info.id,
                    "group": info.group,
                    "summary": first_line(&info.summary),
                }));
            }
        }
        serde_json::to_string_pretty(&serde_json::json!({
            "query": query,
            "matches": rows,
        }))
        .unwrap_or_default()
    }

    /// 目的：一张工具的完整用法（JSON）：id / 组 / 摘要 / 参数 schema / 模块级用法 / 补丁指南。
    /// 约束：只给本会话能力面（allowed）里的 id；help 与原生声明同源（同一 schema，不另写说明）。
    pub(crate) fn help_json(&self, id: &str) -> Result<String, String> {
        use crate::units::business::prompt::api::Segment;
        use crate::units::pure::tool_names::api;
        if !self.face.allowed.iter().any(|t| t == id) {
            return Err(format!(
                "这一席没有工具 {}：不在本会话能力面里，不能查它的用法。",
                id
            ));
        }
        let info = self
            .face
            .catalog
            .iter()
            .chain(fallback_catalog(&self.face).iter())
            .find(|i| i.id == id)
            .cloned();
        let mut doc = serde_json::Map::new();
        doc.insert("id".to_string(), serde_json::json!(id));
        if let Some(info) = &info {
            doc.insert("group".to_string(), serde_json::json!(info.group));
            doc.insert(
                "summary".to_string(),
                serde_json::json!(first_line(&info.summary)),
            );
        }
        let kind = if api::is_builtin(id)
            || self.face.commands.boundary_of(id) == Some(solomni_cli::Boundary::FencedProcess)
        {
            "builtin"
        } else if self.face.commands.boundary_of(id) == Some(solomni_cli::Boundary::HostCli) {
            "host_cli"
        } else if id.contains('.') {
            if id
                .split_once('.')
                .and_then(|(m, _)| self.face.modules.get(m))
                .is_some_and(|m| m.connection)
            {
                "connection"
            } else {
                "module"
            }
        } else {
            "action"
        };
        doc.insert("kind".to_string(), serde_json::json!(kind));
        if let Some(schema) = self.face.builtin_tools.get(id) {
            doc.insert("description".to_string(), serde_json::json!(schema.desc));
            doc.insert(
                "params".to_string(),
                serde_json::to_value(&schema.params).unwrap_or(serde_json::Value::Null),
            );
            doc.insert("parallel".to_string(), serde_json::json!(schema.parallel));
        }
        if let Some((module, name)) = id.split_once('.')
            && let Some(mt) = self.face.modules.get(module)
        {
            doc.insert(
                "module".to_string(),
                serde_json::json!({
                    "id": module,
                    "brief": mt.brief,
                    "usage": mt.system,
                    "rules": self.prompt.text(Segment::ModuleRules).trim(),
                }),
            );
            if mt.connection {
                doc.insert(
                    "connection".to_string(),
                    serde_json::json!({
                        "id": module,
                        "brief": mt.brief,
                        "rules": self.prompt.text(Segment::ModuleRules).trim(),
                    }),
                );
            }
            if let Some(schema) = mt.books.get(name) {
                doc.insert("description".to_string(), serde_json::json!(schema.desc));
                doc.insert(
                    "params".to_string(),
                    serde_json::to_value(&schema.params).unwrap_or(serde_json::Value::Null),
                );
                doc.insert("parallel".to_string(), serde_json::json!(schema.parallel));
            } else if let Some(op) = mt.services.get(name) {
                doc.insert("description".to_string(), serde_json::json!(op.description));
                if let Some(parameters) = &op.parameters {
                    doc.insert("params".to_string(), parameters.clone());
                }
            } else if let Some(desc) = mt.descs.get(name) {
                doc.insert("description".to_string(), serde_json::json!(desc));
            }
        }
        if id.contains('.')
            && (!self.face.notes.module_tools.is_empty()
                || !self.face.notes.module_tool_params.is_empty())
        {
            doc.insert(
                "module_tools".to_string(),
                serde_json::json!(self.face.notes.module_tools),
            );
            doc.insert(
                "module_tool_params".to_string(),
                serde_json::json!(self.face.notes.module_tool_params),
            );
        }
        serde_json::to_string_pretty(&serde_json::Value::Object(doc))
            .map_err(|e| format!("工具帮助序列化失败：{}", e))
    }
}

/// 目的：读一个工具参数的 JSON 对象；tool_search / tool_help 只收这一种形状。
fn tool_args_object(args_json: &str) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let v: serde_json::Value =
        serde_json::from_str(args_json).map_err(|e| format!("参数不是合法 JSON：{}", e))?;
    match v {
        serde_json::Value::Object(m) => Ok(m),
        _ => Err("参数必须是一个 JSON 对象".to_string()),
    }
}

/// 目的：tool_call 的入参拆成 (module, name, args_json)——id 是能力面的 canonical id。
///   模块工具 id = <module>.<tool>（服务操作可以是 <module>.<service>.<op>：只拆第一段）。
pub(crate) fn parse_tool_call(args_json: &str) -> Result<(Option<String>, String, String), String> {
    let args = tool_args_object(args_json)?;
    let id = args
        .get("id")
        .and_then(|v| v.as_str())
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "tool_call 需要 id 参数（字符串，取工具卡里的 canonical id）".to_string())?;
    let inner = match args.get("args") {
        None => serde_json::json!({}),
        Some(serde_json::Value::Object(m)) => serde_json::Value::Object(m.clone()),
        Some(_) => {
            return Err("tool_call 的 args 必须是 JSON 对象（省略 = {}）".to_string());
        }
    };
    let (module, name) = match id.split_once('.') {
        Some((m, n)) if !m.is_empty() && !n.is_empty() => (Some(m.to_string()), n.to_string()),
        Some(_) => return Err(format!("tool_call 的 id 不合法：{}", id)),
        None => (None, id.to_string()),
    };
    Ok((
        module,
        name,
        serde_json::to_string(&inner).unwrap_or_else(|_| "{}".to_string()),
    ))
}

/// 目的：卡里的一行摘要——取第一行，别把多行说明塞进索引。
fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or("").trim().to_string()
}

/// 目的：测试替身或不完整面（没有 catalog 元数据）的卡兜底：按允许 id 直接给 id + 摘要。
fn fallback_catalog(face: &ToolFace) -> Vec<ToolInfo> {
    face.allowed
        .iter()
        .map(|id| {
            let (group, summary) = if let Some(schema) = face.builtin_tools.get(id) {
                ("工具".to_string(), first_line(&schema.desc))
            } else if let Some((module, name)) = id.split_once('.') {
                let mt = face.modules.get(module);
                let is_connection = mt.is_some_and(|m| m.connection);
                (
                    if is_connection {
                        format!("MCP 连接 {}", module)
                    } else {
                        format!("模块 {}", module)
                    },
                    mt.and_then(|m| m.descs.get(name).cloned())
                        .or_else(|| {
                            mt.and_then(|m| m.services.get(name).map(|s| s.description.clone()))
                        })
                        .unwrap_or_default(),
                )
            } else {
                ("其他".to_string(), String::new())
            };
            let cli_path = shell_cli_spelling(id, None, &face.modules);
            let params = face.builtin_tools.get(id).and_then(|s| s.params.as_ref());
            let required = required_param_labels(params);
            let required_cli = required_usage_named(params, &format!("solomni {cli_path}"));
            ToolInfo {
                id: id.clone(),
                group,
                summary,
                cli_path,
                required_cli,
                required,
            }
        })
        .collect()
}

/// 目的：已就绪服务**只保留这个 agent 工具面里的模块**——服务清单是全局的，
///   未分配给它的模块服务不该出现在提示词里（写了也调不动，只会把模型带偏）。
pub fn service_ops_for_modules(
    started: BTreeMap<String, Vec<ServiceOp>>,
    modules: &[crate::units::business::catalog::modules::api::Module],
) -> BTreeMap<String, Vec<ServiceOp>> {
    let allowed: BTreeSet<&str> = modules.iter().map(|m| m.manifest.id.as_str()).collect();
    started
        .into_iter()
        .filter(|(id, _)| allowed.contains(id.as_str()))
        .collect()
}

/// 目的：standard 的完整 schema 声明集（确认过的核心工具 + 三个查询/调用元工具）。
///   注意：这不是能力面，只是原生声明槽的投影；授权读 allowed。
fn is_core_tool(id: &str) -> bool {
    matches!(
        id,
        "shell" | "submit_report" | "tool_search" | "tool_help" | "tool_call"
    )
}

/// 目的：模式 → 原生声明子集：standard 核心工具；shell-only 只声明 shell（其余走 CLI 门）；envelope 无声明。
///   可调集合（allowed）不随模式变：授权、tool_call 与 CLI 门都读 allowed（shell-only 的 CLI 卡另外隐藏标准专用元工具）。
pub fn declared_for(
    mode: crate::units::pure::registry_model::api::ToolMode,
    allowed: &[String],
    commands: &solomni_cli::CommandBook,
) -> Vec<String> {
    use crate::units::pure::registry_model::api::ToolMode;
    match mode {
        ToolMode::Standard => allowed
            .iter()
            .filter(|id| {
                is_core_tool(id.as_str())
                    || commands.boundary_of(id) == Some(solomni_cli::Boundary::FencedProcess)
            })
            .cloned()
            .collect(),
        ToolMode::ShellOnly => allowed
            .iter()
            .filter(|id| id.as_str() == "shell")
            .cloned()
            .collect(),
        ToolMode::Envelope => Vec::new(),
    }
}

/// 目的：把能力面投影成工具卡素材——优先取命令目录的 group / brief；模块工具按模块分组。
///   分组只是展示：真正可调的是 ids（能力面），本函数不授权、不补造未在面里的 id。
pub fn catalog_of(
    ids: &[String],
    modules: &BTreeMap<String, ModuleTools>,
    commands: &solomni_cli::CommandBook,
) -> Vec<ToolInfo> {
    ids.iter()
        .map(|id| {
            if let Some(cmd) = commands.commands().iter().find(|c| &c.name == id) {
                let cli_path = shell_cli_spelling(id, Some(commands), modules);
                let params = cmd.params.as_ref();
                return ToolInfo {
                    id: id.clone(),
                    group: cmd.group.clone(),
                    summary: first_line(&cmd.brief),
                    required_cli: required_usage_named(params, &format!("solomni {cli_path}")),
                    required: required_param_labels(params),
                    cli_path,
                };
            }
            if let Some((module, name)) = id.split_once('.')
                && let Some(mt) = modules.get(module)
            {
                let summary = mt
                    .descs
                    .get(name)
                    .cloned()
                    .or_else(|| mt.books.get(name).map(|s| s.desc.clone()))
                    .or_else(|| mt.services.get(name).map(|s| s.description.clone()))
                    .unwrap_or_default();
                let cli_path = shell_cli_spelling(id, Some(commands), modules);
                let params = mt.books.get(name).and_then(|s| s.params.as_ref());
                return ToolInfo {
                    id: id.clone(),
                    group: if mt.connection {
                        format!("MCP 连接 {}", module)
                    } else {
                        format!("模块 {}", module)
                    },
                    summary: first_line(&summary),
                    required_cli: required_usage_named(params, &format!("solomni {cli_path}")),
                    required: required_param_labels(params),
                    cli_path,
                };
            }
            let cli_path = shell_cli_spelling(id, Some(commands), modules);
            ToolInfo {
                id: id.clone(),
                group: "其他".to_string(),
                summary: String::new(),
                required_cli: format!("solomni {cli_path}"),
                required: Vec::new(),
                cli_path,
            }
        })
        .collect()
}

/// 目的：把一条能力 id 投影成人类 CLI 前缀（不含 solomni）。有 cli 路径的用命令表；
///   会话 work_* 投影回同一个 `work <动词>` 资源词（与独立 work CLI 同一个 CLI 指令；
///   本地/端点由 work 入口的 try_remote 判断）；模块工具用 模块 工具；其余走 tool run。
pub(crate) fn shell_cli_spelling(
    id: &str,
    commands: Option<&solomni_cli::CommandBook>,
    modules: &BTreeMap<String, ModuleTools>,
) -> String {
    if let Some(cmd) = commands.and_then(|book| book.commands().iter().find(|c| c.name == id))
        && !cmd.cli.is_empty()
    {
        return cmd.cli.join(" ");
    }
    if let Some(rest) = id.strip_prefix("work_") {
        return format!("work {}", rest.replace('_', "-"));
    }
    if let Some((module, name)) = id.split_once('.')
        && modules
            .get(module)
            .is_some_and(|mt| mt.commands.contains_key(name))
    {
        return format!("{module} {name}");
    }
    format!("tool run {id}")
}

/// 目的：放行表：模块 id → 该模块的（目录, 工具表）。
///   **包含没有声明任何工具的模块**（命令表为空）——这样报错能区分「没有这个模块」与「这个模块没有这个工具」。
///   跨模块同名工具不再冲突：模块内名字唯一由 map 保证，跨模块由信封里的 module 消歧。
pub fn tool_table(
    modules: &[crate::units::business::catalog::modules::api::Module],
) -> BTreeMap<String, ModuleTools> {
    modules
        .iter()
        .map(|m| {
            (
                m.manifest.id.clone(),
                ModuleTools {
                    root: m.root.clone(),
                    system: m.manifest.system.clone(),
                    brief: m.manifest.brief.clone(),
                    connection: false,
                    commands: m
                        .manifest
                        .tools
                        .iter()
                        .map(|(name, decl)| (name.clone(), decl.command.clone()))
                        .collect(),
                    descs: m
                        .manifest
                        .tools
                        .iter()
                        .map(|(name, decl)| (name.clone(), decl.desc.clone()))
                        .collect(),
                    books: m
                        .manifest
                        .tools
                        .iter()
                        .filter_map(|(name, decl)| decl.schema().map(|s| (name.clone(), s)))
                        .collect(),
                    parallel: m
                        .manifest
                        .tools
                        .iter()
                        .filter(|(_, decl)| decl.parallel)
                        .map(|(name, _)| name.clone())
                        .collect(),
                    // 清单里只有声明；操作是服务跑起来才发现的，由 runtime 装配时填。
                    services: BTreeMap::new(),
                },
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn transcript(lines: serde_json::Value) -> serde_json::Value {
        json!({ "type": "transcript", "lines": lines })
    }

    #[test]
    fn last_shell_reads_command_cwd_and_elapsed_from_the_tool_row() {
        let events = vec![transcript(json!([
            {"id": 0, "speaker": "a", "tool": {"name": "shell", "speaker": "a", "module": "", "ok": true,
             "args": r#"{"command":"first"}"#, "output": "x"}},
            {"id": 1, "speaker": "a", "tool": {"name": "shell", "speaker": "a", "module": "", "ok": true,
             "args": r#"{"command":"npm test"}"#,
             "output": "ok",
             "shell": {"cwd": "/w/a", "elapsed_ms": 7_000, "exit_code": 0, "status": "exit"}}}
        ]))];
        let live = last_shell(&Content::of_events(&events)).expect("要派生最后一条");
        assert_eq!(live.command, "npm test");
        assert_eq!(live.cwd, "/w/a");
        assert_eq!(live.elapsed_secs, Some(7));
        assert_eq!(live.exit_code, Some(0));
        assert_eq!(live.status.as_deref(), Some("exit"));
        assert_eq!(live.ok, Some(true));
        assert!(live.historical);
        assert!(live.finished_at.is_none(), "派生快照不伪造墙钟时间");
    }

    #[test]
    fn last_shell_keeps_a_refused_attempt_as_an_attempt() {
        let events = vec![transcript(json!([
            {"id": 0, "speaker": "a", "tool": {"name": "shell", "speaker": "a", "module": "", "ok": false,
             "args": r#"{"command":"cat ../x"}"#,
             "output": "",
             "shell": {"cwd": "/w", "elapsed_ms": 0}}}
        ]))];
        let live = last_shell(&Content::of_events(&events)).expect("最近一次尝试");
        assert_eq!(live.ok, Some(false));
        assert_eq!(live.cwd, "/w", "落点是尝试的落点，不是结果");
        assert_eq!(live.elapsed_secs, Some(0));
        assert_eq!(live.exit_code, None);
        assert_eq!(live.status, None, "没执行的调用没有结束状态");
    }

    #[test]
    fn last_shell_reads_only_the_structured_facts() {
        let events = vec![transcript(json!([
            {"id": 0, "speaker": "a", "tool": {"name": "shell", "speaker": "a", "module": "", "ok": true,
             "args": r#"{"command":"npm test"}"#,
             "output": "ok",
             "shell": {"cwd": "/w/b", "elapsed_ms": 331_400,
                       "fence_prep_ms": 327_000, "exit_code": 0,
                       "status": "exit", "truncated": true}}}
        ]))];
        let live = last_shell(&Content::of_events(&events)).expect("要派生");
        assert_eq!(live.cwd, "/w/b");
        assert_eq!(live.elapsed_secs, Some(331));
        assert_eq!(live.fence_prep_secs, Some(327));
        assert_eq!(live.exit_code, Some(0));
        assert_eq!(live.status.as_deref(), Some("exit"));
        assert!(live.historical);
    }

    #[test]
    fn last_shell_ignores_rows_without_structured_facts() {
        let events = vec![transcript(json!([
            {"id": 0, "speaker": "a", "tool": {"name": "shell", "speaker": "a", "module": "", "ok": true,
             "args": r#"{"command":"npm test"}"#,
             "output": "ok\n[shell] 退出码 0\n[shell] cwd /w/a · 耗时 7 秒"}}
        ]))];
        assert!(
            last_shell(&Content::of_events(&events)).is_none(),
            "正文里的旧式尾行不再被解析"
        );
    }

    #[test]
    fn last_shell_keeps_fence_prep_only_from_one_second() {
        let row = |ms: u64| {
            transcript(json!([
                {"id": 0, "speaker": "a", "tool": {"name": "shell", "speaker": "a", "module": "", "ok": true,
                 "args": r#"{"command":"x"}"#, "output": "ok",
                 "shell": {"cwd": "/w", "elapsed_ms": 2_000, "fence_prep_ms": ms}}}
            ]))
        };
        assert_eq!(
            last_shell(&Content::of_events(&[row(400)]))
                .unwrap()
                .fence_prep_secs,
            None
        );
        assert_eq!(
            last_shell(&Content::of_events(&[row(1_000)]))
                .unwrap()
                .fence_prep_secs,
            Some(1)
        );
    }
    /// 目的：shell-only 的 work_* 也投影成资源名词+动词（同一个 work CLI 词，不落到 tool run）。
    #[test]
    fn shell_only_work_tools_project_to_the_work_resource_cli() {
        let modules = std::collections::BTreeMap::new();
        assert_eq!(shell_cli_spelling("work_pull", None, &modules), "work pull");
        assert_eq!(
            shell_cli_spelling("work_status", None, &modules),
            "work status"
        );
        assert_eq!(
            shell_cli_spelling("work_push_squash", None, &modules),
            "work push-squash"
        );
    }
}
