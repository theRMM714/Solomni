//! 目的：运行时（`usecase`）的入站契约：呈现层与核心之间的唯一通道（见 docs/presentation/contracts.md）。
//! 管：`RuntimeOps`（启用 / 改需求 / 回档 / 停止）、动作词汇与 `CommandOps`、`LogOps`，以及呈现层要用的内核词汇（`i18n` / `Note` / `Severity`）。
//!   别处单元的形状一律不在这里转出：呈现层直接 import 定义它的那个 `api`。
//! 不管：建工作与视图（`session_ops::api::SessionOps`）、回合推进（`turn::api::TurnOps`）、HTTP / JSON / 路由（呈现层的传输事）。
//! 联动：命令经 `Handle` 在核心自己的线程上执行；`entry/faces.rs` 把每个窄契约交给呈现层。

/// 目的：核心手柄（`service::handle::Handle`）：呈现层只经 `entry/faces.rs` 的 `Faces` 拆面用它发命令。
pub(crate) use crate::units::business::runtime::service::Handle;

/// 目的：回执说明的稳定码、类型化参数与轻重：呈现层按它上色与渲染，不解析回执正文。
pub use crate::kernel::api::note::Note;
pub use crate::kernel::api::note::Severity;
/// 目的：文案目录与语言协商：呈现层按设置里的语言取词表，按稳定码取文本（不在界面复制词表）。
#[allow(unused_imports)] // 契约面：呈现层按需取文案目录
pub use crate::units::business::i18n::api;
use crate::units::business::session_ops::api::SessionView;
use crate::units::business::turn::turn::api::{Advance, Output};

/// 目的：运行时自己的用例：启用、改需求、中断、停止——它们要同时碰会话中心、历史生命周期与宿主的作业表，
///   只有 runtime 拿得到，所以归这里；身体只有编排，不含任何下层用例的实现。
pub trait RuntimeOps: Send + Sync {
    /// 目的：启用一条历史会话：从盘上重建、确保 guest、解冻整棵子树；**不产生模型调用**。
    fn activate(&self, sid: &str) -> Result<SessionView, String>;
    /// 目的：改需求：同样返回完整重放。
    fn update_task(&self, sid: &str, text: &str) -> Result<Vec<serde_json::Value>, String>;
    /// 目的：中断——取消整棵子树里正在跑的生成、作废等裁决的队；**不动运行态**（派发与唤醒照常）。
    /// 返回：**实际停下的会话**（空 = 本来就没在跑）。
    fn interrupt(&self, sid: &str) -> Vec<String>;
    /// 目的：停止会话——先把整棵子树落成 `stopped`（拦住后续派发与唤醒），再中断正在跑的生成。
    /// 返回：**实际停下的会话**；「继续」（`TurnOps::continue_flow`）是它的逆操作。
    fn stop(&self, sid: &str) -> Vec<String>;
}

/// 目的：日志面：呈现层与 CLI 的埋点入口（**只转发，不做任何判定**）。
///   呈现层因此拿不到端口对象、也不依赖 kernel（见 docs/architecture/direction.md）。
pub trait LogOps: Send + Sync {
    fn info(&self, at: &str, msg: &str);
    // 入口契约发布给前端的三个级别；warn 暂无调用点（呈现层的降级提示走它），先留着这一格。
    #[allow(dead_code)]
    fn warn(&self, at: &str, msg: &str);
    fn error(&self, at: &str, msg: &str);
}

// ---------- 动作（声明在 各单元的 cli_commands.yaml；分发归 runtime） ----------
/// 目的：一次动作的**调用者身份**——授权判据（动作表 `callers`）的输入。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Caller {
    /// 目的：人经呈现层（CLI / Web）调用。
    User,
    /// 目的：会话里的某个身份（模型经工具调用发起）：参与者 id + 它所在的工作与会话。
    Role {
        role: String,
        work: String,
        agent: String,
    },
}

/// 目的：一次动作请求——动作 id + **已解析的参数对象** + 调用者身份 + 输出方式。
/// 约束：参数校验、授权、执行、审计都在 `CommandOps::act` 一处完成；两个适配器只负责造出它。
#[derive(Debug, Clone)]
pub struct CommandCall {
    pub id: String,
    pub args: serde_json::Value,
    pub caller: Caller,
    pub out: Output,
}

/// 目的：目录里一条参数的呈现形态（前端与 CLI 照它生成输入，不硬编码参数名）。
/// 约束：这里只是**同一份声明**的投影——表单的缺省值、上下界、枚举与位置序号都从声明来。
#[derive(Debug, Clone, serde::Serialize)]
pub struct CommandParamView {
    pub name: String,
    pub ty: String,
    pub required: bool,
    pub desc: String,
    /// 目的：缺省值（表单留空时用）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default: Option<serde_json::Value>,
    /// 目的：数值下界 / 上界（含）。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub min: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max: Option<f64>,
    /// 目的：可选值清单（枚举）：前端该渲染成下拉而不是自由输入。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub values: Option<Vec<String>>,
    /// 目的：位置参数序号（1 起）：没有就用具名输入。
    #[serde(skip_serializing_if = "Option::is_none")]
    pub positional: Option<u32>,
}

impl CommandParamView {
    /// 目的：从参数声明投影出一份呈现形态（两个目录入口共用，避免字段各写一遍）。
    pub fn of(name: &str, p: &crate::units::pure::registry_model::api::Param) -> Self {
        CommandParamView {
            name: name.to_string(),
            ty: p.ty.name().to_string(),
            required: p.required,
            desc: p.desc.clone(),
            default: p.default.clone(),
            min: p.min,
            max: p.max,
            values: p.values.clone(),
            positional: p.positional,
        }
    }
}

/// 目的：动作目录里的一条——**这个调用者此刻能做什么**。前端据此渲染，不写第二份动作清单。
#[derive(Debug, Clone, serde::Serialize)]
pub struct CommandView {
    pub id: String,
    pub desc: String,
    pub params: Vec<CommandParamView>,
    /// 目的：这个调用者此刻能不能调（授权通过 + 此刻适用）。
    pub available: bool,
    /// 目的：不能调时的原因（能调时为空）。
    pub reason: String,
}

/// 目的：动作面的入站面——目录 + 分发。
pub trait CommandOps: Send + Sync {
    /// 目的：目录：给这个调用者能看到的动作（含此刻可用性）。`sid` = 当前会话上下文。
    fn list(&self, caller: &Caller, sid: Option<&str>) -> Result<Vec<CommandView>, String>;
    /// 目的：分发一次动作：参数校验 → 按 `callers` 授权 → 执行 → 审计，各只有一处。
    fn execute(&self, call: CommandCall) -> Result<CommandResult, String>;
}

/// 目的：动作结果：生成类只回**事件台头部序号**（事实在事件台上，订阅者自己按 since 取）；
///   回档 / 改需求给完整重放（那是快照，不是增量事实）；其余给一份结构化结果（如 `{ok:true}`）。
#[derive(Debug)]
pub enum CommandResult {
    Advanced(Advance),
    Replayed(Vec<serde_json::Value>),
    Done(serde_json::Value),
}

/// 目的：宿主工具门（人直接跑内置工具）：与 agent 的内置执行面共用 `ToolExec`，只是没有会话与围栏。
pub trait HostToolOps: Send + Sync {
    /// 目的：按内置工具 id 与 JSON 参数执行一次；工作目录是调用方进程的 cwd。
    fn run_builtin(
        &self,
        id: &str,
        args_json: &str,
        cwd: &std::path::Path,
    ) -> Result<serde_json::Value, String>;
}

/// 目的：没有接宿主工具门时的空实现（测试装配与只读路由）。
#[allow(dead_code)] // 测试装配与只读路由用；生产组合根总注入真实实现
pub struct NoHostTools;

impl HostToolOps for NoHostTools {
    fn run_builtin(
        &self,
        _id: &str,
        _args_json: &str,
        _cwd: &std::path::Path,
    ) -> Result<serde_json::Value, String> {
        Err("没有接宿主工具门".to_string())
    }
}

/// 目的：通用 CLI 动作 handler 要的宿主：命令执行面、回执语言、是否 `--json` 与输出 sink。
/// 约束：本单元只定义窄契约并做决定；终端怎么落行、语言怎么选由呈现层适配。
pub trait CliActionHost {
    /// 目的：动作分发的唯一入口（授权与审计都在它内部）。
    fn action_commands(&self) -> &dyn CommandOps;
    /// 目的：回执文案按当前设置的语言渲染。
    fn receipt_lang(&self) -> crate::units::business::i18n::api::Lang;
    /// 目的：是否把结构化结果原样打成 JSON。
    fn json_output(&self) -> bool;
    /// 目的：输出一行人读文本（终端适配层决定去转录区还是 stdout）。
    fn emit_line(&self, line: &str);
}

/// 目的：所有没有专门 CLI handler 的 `tool: true` 命令共用的 runtime 动作 handler。
/// 约束：参数已由同一条声明校验；这里只造调用、执行、按结果排版退出码。
pub fn cli_action_handler<C: CliActionHost + ?Sized>(
    ctx: &C,
    op: &crate::units::business::tools::api::Op,
    args: &serde_json::Value,
) -> solomni_cli::Outcome {
    let call = CommandCall {
        id: op.id.clone(),
        args: args.clone(),
        caller: Caller::User,
        out: Output::Final,
    };
    solomni_cli::Outcome::Done(action_and_print(
        ctx.action_commands(),
        ctx.receipt_lang(),
        ctx.json_output(),
        call,
        &mut |line| ctx.emit_line(line),
    ))
}

/// 目的：把一次动作的结果按 CLI 习惯交成行并由 sink 输出；返回退出码。
pub fn action_and_print(
    commands: &dyn CommandOps,
    lang: crate::units::business::i18n::api::Lang,
    json: bool,
    call: CommandCall,
    emit: &mut dyn FnMut(&str),
) -> i32 {
    match commands.execute(call) {
        Ok(CommandResult::Done(v)) => {
            let ok = v.get("ok").and_then(|x| x.as_bool()).unwrap_or(true);
            if json {
                emit(&serde_json::to_string_pretty(&v).unwrap_or_default());
                return if ok { 0 } else { 3 };
            }
            if !ok {
                print_receipt(lang, &v, emit);
                return 3;
            }
            if let Some(list) = v.get("operations").and_then(|o| o.as_array()) {
                let names: Vec<&str> = list.iter().filter_map(|x| x.as_str()).collect();
                emit(&format!("[完成] 发现操作：{}", names.join("、")));
                return 0;
            }
            if v.get("output").is_some() || v.get("notes").is_some() {
                print_receipt(lang, &v, emit);
                return 0;
            }
            emit("[完成]");
            0
        }
        Ok(CommandResult::Replayed(events)) => {
            if json {
                emit(
                    &serde_json::to_string_pretty(&serde_json::Value::Array(events))
                        .unwrap_or_default(),
                );
            } else {
                emit("[完成]");
            }
            0
        }
        Ok(CommandResult::Advanced(_)) => {
            emit("[提示] 这条动作需要一条会话才能跑：在 TUI / Web 里用，或让 agent 调");
            2
        }
        Err(e) => {
            emit(&format!("[错误] {}", e));
            1
        }
    }
}

/// 目的：按界面语言渲染一条工具回执（正文原文 + 说明），并按严重度给出成功 / 警告 / 失败标签。
/// 约束：正文由工具进程写出、原样打印；说明按稳定码从目录渲染，不在这里拼句子。
pub fn print_receipt(
    lang: crate::units::business::i18n::api::Lang,
    v: &serde_json::Value,
    emit: &mut dyn FnMut(&str),
) {
    let body = v.get("output").and_then(|s| s.as_str()).unwrap_or("");
    let notes: Vec<Note> = v
        .get("notes")
        .and_then(|n| serde_json::from_value(n.clone()).ok())
        .unwrap_or_default();
    let severity = v
        .get("severity")
        .and_then(|s| serde_json::from_value::<Severity>(s.clone()).ok())
        .unwrap_or(if v.get("ok").and_then(|b| b.as_bool()).unwrap_or(true) {
            Severity::Info
        } else {
            Severity::Error
        });
    let text = crate::units::business::i18n::api::render_receipt(lang, body, &notes);
    if !text.trim().is_empty() {
        emit(&text);
    }
    emit(&format!(
        "[{}]",
        crate::units::business::i18n::api::label(lang, severity)
    ));
}

/// 目的：runtime 自己拥有的 CLI 一次性命令 handler 契约与注册入口（呈现层只实现宿主适配）。
pub use crate::units::business::runtime::cli_commands::{
    CliCommandHost, register_action_handlers, register_command_handlers,
};

/// 目的：本单元拥有的 CLI 声明（`cli_commands.yaml`），由组合根的 `catalog::command_book()` 收进唯一命令簿。
pub fn cli_commands() -> Result<Vec<solomni_cli::Command>, String> {
    let book = solomni_cli::CommandBook::from_yaml(include_str!("cli_commands.yaml"))
        .map_err(|e| format!("runtime 的 CLI 声明非法：{e}"))?;
    Ok(book.commands().to_vec())
}

/// 目的：运行包管理的用例面——列已装、预览/安装、预览/卸载（人经 CLI / Web 用，不进模型工具表）。
/// 约束：返回值是给 CLI 与 Web 共用的 JSON 形状；`yes=false` 只做检查/预览、不改盘。
pub trait RuntimePackageOps: Send + Sync {
    /// 目的：已装运行包与占用/定版事实（按 Library 的清单事实合并 install.json）。
    fn runtime_package_list(&self) -> Result<serde_json::Value, String>;
    /// 目的：安装（`yes=false` 只返回检查计划）；`sha256` 给了就校验来源归档文件。
    fn runtime_install(
        &self,
        source: &str,
        sha256: Option<&str>,
        yes: bool,
    ) -> Result<serde_json::Value, String>;
    /// 目的：卸载一个精确版本（`yes=false` 只返回预览与占用者）。
    fn runtime_remove(
        &self,
        id: &str,
        version: &str,
        yes: bool,
    ) -> Result<serde_json::Value, String>;
}

/// 目的：没有注入运行包管理面时的空实现（测试装配与只读路由用）。
pub struct NoRuntimePackages;

impl RuntimePackageOps for NoRuntimePackages {
    fn runtime_package_list(&self) -> Result<serde_json::Value, String> {
        Err("运行包管理未接入".to_string())
    }
    fn runtime_install(
        &self,
        _source: &str,
        _sha256: Option<&str>,
        _yes: bool,
    ) -> Result<serde_json::Value, String> {
        Err("运行包管理未接入".to_string())
    }
    fn runtime_remove(
        &self,
        _id: &str,
        _version: &str,
        _yes: bool,
    ) -> Result<serde_json::Value, String> {
        Err("运行包管理未接入".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    struct FakeCommands;

    impl CommandOps for FakeCommands {
        fn list(&self, _caller: &Caller, _sid: Option<&str>) -> Result<Vec<CommandView>, String> {
            Ok(Vec::new())
        }

        fn execute(&self, call: CommandCall) -> Result<CommandResult, String> {
            assert_eq!(call.id, "demo");
            assert_eq!(call.args, serde_json::json!({ "n": 1 }));
            Ok(CommandResult::Done(serde_json::json!({
                "ok": true,
                "output": "正文",
                "notes": []
            })))
        }
    }

    struct Host {
        json: bool,
        lines: RefCell<Vec<String>>,
    }

    impl CliActionHost for Host {
        fn action_commands(&self) -> &dyn CommandOps {
            &FakeCommands
        }

        fn receipt_lang(&self) -> crate::units::business::i18n::api::Lang {
            crate::units::business::i18n::api::Lang::source()
        }

        fn json_output(&self) -> bool {
            self.json
        }

        fn emit_line(&self, line: &str) {
            self.lines.borrow_mut().push(line.to_string());
        }
    }

    fn demo_op() -> crate::units::business::tools::api::Op {
        let book = solomni_cli::CommandBook::from_yaml(
            "commands:\n  - name: demo\n    group: test\n    phase: core\n    brief: 演示\n",
        )
        .expect("夹具声明可解析");
        solomni_cli::OpBook::from_commands(&book).ops()[0].clone()
    }

    #[test]
    fn cli_action_handler_runs_the_tool_action() {
        let host = Host {
            json: false,
            lines: RefCell::new(Vec::new()),
        };
        let out = cli_action_handler(&host, &demo_op(), &serde_json::json!({ "n": 1 }));
        assert_eq!(out, solomni_cli::Outcome::Done(0));
        let lines = host.lines.borrow();
        assert!(lines.iter().any(|line| line.contains("正文")), "{lines:?}");
    }

    #[test]
    fn cli_action_handler_honours_json_output() {
        let host = Host {
            json: true,
            lines: RefCell::new(Vec::new()),
        };
        let out = cli_action_handler(&host, &demo_op(), &serde_json::json!({ "n": 1 }));
        assert_eq!(out, solomni_cli::Outcome::Done(0));
        let lines = host.lines.borrow();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].contains("\"output\""), "{lines:?}");
    }
}
