//! 目的：转录相命令的 handler 注册表——建立的固定表把“命令 id → 实现”放在一处，不再在分派里写长 match。
//! 管：`CliContext`（一次调用已有的入站面与全局修饰）和 `HandlerRegistry<CliContext, (dyn System + 'static)>` 的绑定。
//! 不管：词法与参数校验（已由 `Op` 派生）、业务规则（各单元）、终端渲染（`commands` / `flows` 继续负责）。
//! 联动：`shell` 在 `Op` 校验后按 id 查表；`commands` / `flows` 提供具体实现；契约在 `solomni-cli`。

use super::commands::{
    config_cmd, diagnose_cmd, explain_cmd, prompts_cmd, resident_cmd, secret_cmd, workspace_cmd,
};
use super::flows::{collab_flow, core_flow, model_flow, provider_flow, proxy_flow, single_flow};
use super::shell;
use crate::presentation::faces::Faces;
use crate::units::business::system::api::System;
use crate::units::business::tools::api::{Op, usage_named};
use serde_json::Value;
use solomni_cli::{HandlerRegistry, Outcome};

/// 目的：一次转录相命令的 handler 上下文：呈现层拿到的入站面 + 这次调用的全局修饰。
pub(super) struct CliContext {
    pub(super) faces: Faces,
    pub(super) opts: shell::Opts,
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

type CoreRegistry = HandlerRegistry<CliContext, dyn System>;

/// 目的：取得启动时固定好的命令 handler 表（首次取用构造，此后只读）。
pub(super) fn registry() -> &'static CoreRegistry {
    static REGISTRY: std::sync::OnceLock<CoreRegistry> = std::sync::OnceLock::new();
    REGISTRY.get_or_init(build)
}

/// 目的：已绑定的命令 id（覆盖门禁读）：专门 handler 与通用 tool 动作都在内。
#[cfg(test)]
pub(super) fn registered_ids() -> Vec<&'static str> {
    registry().ids()
}

/// 目的：组合根式显式装配：专门 handler 逐条绑定，然后所有尚未绑定的 `tool: true` 命令共用通用动作 handler。
fn build() -> CoreRegistry {
    let mut registry: CoreRegistry = HandlerRegistry::new();
    let bind =
        |registry: &mut CoreRegistry,
         id: &str,
         run: fn(&CliContext, &(dyn System + 'static), &Op, &Value) -> Outcome| {
            registry
                .bind(id, run)
                .unwrap_or_else(|e| panic!("命令 handler 注册失败：{}", e));
        };
    bind(&mut registry, "single", single_handler);
    bind(&mut registry, "collab", collab_handler);
    bind(&mut registry, "proxy", proxy_handler);
    bind(&mut registry, "provider", provider_handler);
    bind(&mut registry, "model", model_handler);
    bind(&mut registry, "core", core_handler);
    bind(&mut registry, "resident", resident_handler);
    bind(&mut registry, "secret", secret_handler);
    bind(&mut registry, "config", config_handler);
    bind(&mut registry, "workspace", workspace_handler);
    bind(&mut registry, "diagnose", diagnose_handler);
    bind(&mut registry, "explain", explain_handler);
    bind(&mut registry, "prompts", prompts_handler);
    let book = super::catalog::command_book().unwrap_or_else(|e| panic!("命令声明非法：{}", e));
    for cmd in book.commands() {
        if cmd.tool && !registry.contains(&cmd.name) {
            registry
                .bind(cmd.name.clone(), tool_handler)
                .unwrap_or_else(|e| panic!("通用动作 handler 注册失败：{}", e));
        }
    }
    registry
}

fn usage(op: &Op) -> String {
    usage_named(op, &op.cli.join(" "))
}

fn single_handler(
    ctx: &CliContext,
    system: &(dyn System + 'static),
    _op: &Op,
    args: &Value,
) -> Outcome {
    single_flow(&ctx.faces, system, args, &ctx.opts)
}

fn collab_handler(
    ctx: &CliContext,
    _system: &(dyn System + 'static),
    _op: &Op,
    args: &Value,
) -> Outcome {
    collab_flow(&ctx.faces, args, &ctx.opts);
    Outcome::Done(0)
}

fn proxy_handler(
    ctx: &CliContext,
    system: &(dyn System + 'static),
    _op: &Op,
    _args: &Value,
) -> Outcome {
    proxy_flow(&ctx.faces, system, None, &ctx.opts)
}

fn provider_handler(
    ctx: &CliContext,
    _system: &(dyn System + 'static),
    op: &Op,
    args: &Value,
) -> Outcome {
    Outcome::Done(provider_flow(&ctx.faces, args, ctx.opts.json, &usage(op)))
}

fn model_handler(
    ctx: &CliContext,
    _system: &(dyn System + 'static),
    op: &Op,
    args: &Value,
) -> Outcome {
    Outcome::Done(model_flow(&ctx.faces, args, ctx.opts.json, &usage(op)))
}

fn core_handler(
    ctx: &CliContext,
    _system: &(dyn System + 'static),
    _op: &Op,
    args: &Value,
) -> Outcome {
    Outcome::Done(core_flow(&ctx.faces, args, ctx.opts.json))
}

fn resident_handler(
    ctx: &CliContext,
    _system: &(dyn System + 'static),
    op: &Op,
    args: &Value,
) -> Outcome {
    Outcome::Done(resident_cmd(&ctx.faces, args, ctx.opts.json, &usage(op)))
}

fn secret_handler(
    ctx: &CliContext,
    _system: &(dyn System + 'static),
    op: &Op,
    args: &Value,
) -> Outcome {
    Outcome::Done(secret_cmd(&ctx.faces, args, ctx.opts.json, &usage(op)))
}

fn config_handler(
    ctx: &CliContext,
    _system: &(dyn System + 'static),
    op: &Op,
    args: &Value,
) -> Outcome {
    Outcome::Done(config_cmd(&ctx.faces, args, ctx.opts.json, &usage(op)))
}

fn workspace_handler(
    ctx: &CliContext,
    _system: &(dyn System + 'static),
    op: &Op,
    args: &Value,
) -> Outcome {
    Outcome::Done(workspace_cmd(
        &ctx.faces,
        args,
        ctx.opts.json,
        ctx.opts.interactive,
        &usage(op),
    ))
}

fn diagnose_handler(
    ctx: &CliContext,
    _system: &(dyn System + 'static),
    op: &Op,
    args: &Value,
) -> Outcome {
    Outcome::Done(diagnose_cmd(&ctx.faces, args, ctx.opts.json, &usage(op)))
}

fn explain_handler(
    ctx: &CliContext,
    _system: &(dyn System + 'static),
    op: &Op,
    args: &Value,
) -> Outcome {
    Outcome::Done(explain_cmd(&ctx.faces, args, ctx.opts.json, &usage(op)))
}

fn prompts_handler(
    ctx: &CliContext,
    _system: &(dyn System + 'static),
    _op: &Op,
    args: &Value,
) -> Outcome {
    Outcome::Done(prompts_cmd(&ctx.faces, args, ctx.opts.json))
}

/// 目的：未另行注册的 `tool: true` 命令：把已解析参数作为一次用户动作交给 runtime 单元的通用 handler。
fn tool_handler(
    ctx: &CliContext,
    _system: &(dyn System + 'static),
    op: &Op,
    args: &Value,
) -> Outcome {
    crate::units::business::runtime::api::cli_action_handler(ctx, op, args)
}
