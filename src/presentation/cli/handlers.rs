//! 目的：转录相命令的 handler 注册表——建立的固定表把“命令 id → 实现”放在一处，不再在分派里写长 match。
//! 管：`CliContext`（一次调用已有的入站面与全局修饰）和 `HandlerRegistry<CliContext, (dyn System + 'static)>` 的绑定。
//! 不管：词法与参数校验（已由 `Op` 派生）、业务规则（各单元）、终端渲染（`commands` / `flows` 继续负责）。
//! 联动：`shell` 在 `Op` 校验后按 id 查表；`commands` / `flows` 提供具体实现；契约在 `solomni-cli`。

use super::flows::{proxy_flow, single_flow};
use super::shell;
use crate::presentation::faces::Faces;
use crate::units::business::runtime::api::CliActionHost;
use crate::units::business::system::api::System;
use crate::units::business::tools::api::Op;
use serde_json::Value;
use solomni_cli::{HandlerRegistry, Outcome};

/// 目的：一次转录相命令的 handler 上下文：呈现层拿到的入站面 + 这次调用的全局修饰。
pub(crate) struct CliContext {
    pub(super) faces: Faces,
    pub(super) opts: shell::Opts,
    /// 目的：组合根构造并注入的固定 handler 表（会话流里递归输入仍查同一份）。
    pub(super) handlers: &'static CoreRegistry,
}

impl crate::units::business::runtime::api::CliActionHost for CliContext {
    fn action_commands(&self) -> &dyn crate::units::business::runtime::api::CommandOps {
        &*self.faces.commands
    }

    fn receipt_lang(&self) -> crate::units::business::i18n::api::Lang {
        super::commands::receipt_lang(&self.faces)
    }

    fn json_output(&self) -> bool {
        self.opts.json
    }

    fn emit_line(&self, line: &str) {
        super::write_out(format_args!("{}", line), true);
    }
}

impl crate::units::business::runtime::api::CliCommandHost for CliContext {
    fn module_ops(&self) -> &dyn crate::units::business::catalog::modules::api::ModulesOps {
        &*self.faces.modules
    }

    fn secret_ops(&self) -> &dyn crate::units::business::catalog::secrets::api::SecretOps {
        &*self.faces.secrets
    }

    fn resident_ops(&self) -> &dyn crate::units::business::residents::api::ResidentOps {
        &*self.faces.residents
    }

    fn session_ops(&self) -> &dyn crate::units::business::session_ops::api::SessionOps {
        &*self.faces.session_ops
    }

    fn runtime_package_ops(&self) -> &dyn crate::units::business::runtime::api::RuntimePackageOps {
        &*self.faces.runtime_packages
    }

    fn registry_ops(&self) -> &dyn crate::units::business::catalog::registry::api::RegistryOps {
        &*self.faces.registry
    }

    fn provider_line(&self, p: &crate::units::pure::registry_model::api::ProviderView) -> String {
        super::view::provider_line(p)
    }

    fn model_line(
        &self,
        m: &crate::units::pure::registry_model::api::ModelView,
        core: Option<&str>,
    ) -> String {
        super::view::model_line(m, core)
    }

    fn explain_lines(&self, report: &Value) -> Vec<String> {
        super::view::explain_lines(report)
    }

    fn terminal_line(&self, line: &str) {
        super::term::line(line)
    }

    fn interactive(&self) -> bool {
        self.opts.interactive
    }

    fn prompt(&self, text: &str) -> String {
        super::flows::prompt(text)
    }
}

pub(crate) type CoreRegistry = HandlerRegistry<CliContext, dyn System>;

/// 目的：会话流命令的 UI handler（单 agent / 协作 / 代理）——交互全在终端，组合根把它们绑进注册表。
pub(crate) fn single_handler(
    ctx: &CliContext,
    system: &(dyn System + 'static),
    _op: &Op,
    args: &Value,
) -> Outcome {
    single_flow(&ctx.faces, system, args, &ctx.opts, ctx.handlers)
}

pub(crate) fn proxy_handler(
    ctx: &CliContext,
    system: &(dyn System + 'static),
    _op: &Op,
    _args: &Value,
) -> Outcome {
    proxy_flow(&ctx.faces, system, None, &ctx.opts, ctx.handlers)
}

/// 目的：模块清单命令（Ui executor）的呈现 handler：列表渲染用 view 的同一份文本。
pub(crate) fn modules_handler(
    ctx: &CliContext,
    _system: &(dyn System + 'static),
    _op: &Op,
    _args: &Value,
) -> Outcome {
    Outcome::Done(super::shell::modules_cmd(&ctx.faces, ctx.opts.json))
}

/// 目的：模块重扫命令（Ui executor）的呈现 handler：打花名册。
pub(crate) fn rescan_handler(
    ctx: &CliContext,
    _system: &(dyn System + 'static),
    _op: &Op,
    _args: &Value,
) -> Outcome {
    super::view::print_roster(&ctx.faces);
    Outcome::Done(0)
}

/// 目的：`web` 命令的 UI handler：只决定转 Web 的端口 / 提示，不碰业务状态。
pub(crate) fn web_handler(
    ctx: &CliContext,
    _system: &(dyn System + 'static),
    _op: &Op,
    args: &Value,
) -> Outcome {
    match args.get("port").and_then(Value::as_u64) {
        Some(port) => Outcome::Web(port as u16),
        None if ctx.opts.interactive => Outcome::Web(ctx.opts.web_port),
        None => {
            ctx.emit_line("[提示] 命令行上用 --web 起界面（会话里用 /web 转过去）");
            Outcome::Done(0)
        }
    }
}

/// 目的：`exit` 命令的 UI handler：只在转录中心里真正退出。
pub(crate) fn exit_handler(
    ctx: &CliContext,
    _system: &(dyn System + 'static),
    _op: &Op,
    _args: &Value,
) -> Outcome {
    if ctx.opts.interactive {
        Outcome::Exit
    } else {
        Outcome::Done(0)
    }
}

/// 目的：`create_session --mode` 的 TUI 交互快捷入口：按 mode 转对应会话流；没有 mode 时按普通动作执行。
pub(crate) fn create_session_handler(
    ctx: &CliContext,
    system: &(dyn System + 'static),
    op: &Op,
    args: &Value,
) -> Outcome {
    if let Some(mode) = args.get("mode").and_then(Value::as_str) {
        return match mode {
            "single" => single_flow(&ctx.faces, system, args, &ctx.opts, ctx.handlers),
            "proxy" => proxy_flow(&ctx.faces, system, None, &ctx.opts, ctx.handlers),
            other => {
                ctx.emit_line(&format!(
                    "[用法] --mode 只认 single / proxy（收到 {}）",
                    other
                ));
                Outcome::Done(2)
            }
        };
    }
    crate::units::business::runtime::api::cli_action_handler(ctx, op, args)
}

/// 目的：filetools 命令的终端 handler：统一 schema 已校验参数，这里只把结果按文本或 JSON 交回终端。
pub(crate) fn filetools_handler(
    ctx: &CliContext,
    _system: &(dyn System + 'static),
    op: &Op,
    args: &Value,
) -> Outcome {
    let reply = crate::units::business::filetools::api::run(&op.id, args, ctx.opts.json);
    crate::presentation::cli::write_out(format_args!("{}", reply.text), false);
    Outcome::Done(reply.code)
}

/// 目的：独立 work CLI 的终端 handler：统一 schema 已校验参数，按同一份声明重建 old CLI 的 argv 并回显。
pub(crate) fn work_cli_handler(
    ctx: &CliContext,
    _system: &(dyn System + 'static),
    op: &Op,
    args: &Value,
) -> Outcome {
    let (stdout, stderr, code) =
        crate::presentation::cli::work_cli_execute(op, args, ctx.opts.json);
    if !stdout.is_empty() {
        crate::presentation::cli::write_out(format_args!("{}", stdout), false);
    }
    if !stderr.is_empty() {
        crate::presentation::cli::write_err(format_args!("{}", stderr));
    }
    Outcome::Done(code)
}
