//! 目的：转录相命令的 handler 注册表——建立的固定表把“命令 id → 实现”放在一处，不再在分派里写长 match。
//! 管：`CliContext`（一次调用已有的入站面与全局修饰）和 `HandlerRegistry<CliContext, (dyn System + 'static)>` 的绑定。
//! 不管：词法与参数校验（已由 `Op` 派生）、业务规则（各单元）、终端渲染（`commands` / `flows` 继续负责）。
//! 联动：`shell` 在 `Op` 校验后按 id 查表；`commands` / `flows` 提供具体实现；契约在 `solomni-cli`。

use super::flows::{collab_flow, proxy_flow, single_flow};
use super::shell;
use crate::presentation::faces::Faces;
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

pub(crate) fn collab_handler(
    ctx: &CliContext,
    _system: &(dyn System + 'static),
    _op: &Op,
    args: &Value,
) -> Outcome {
    collab_flow(&ctx.faces, args, &ctx.opts);
    Outcome::Done(0)
}

pub(crate) fn proxy_handler(
    ctx: &CliContext,
    system: &(dyn System + 'static),
    _op: &Op,
    _args: &Value,
) -> Outcome {
    proxy_flow(&ctx.faces, system, None, &ctx.opts, ctx.handlers)
}
