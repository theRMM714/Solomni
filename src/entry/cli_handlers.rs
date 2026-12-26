//! 目的：组合根显式拼出的转录相 CLI handler 注册表（固定、一次构建、之后只读）。
//! 管：runtime 的专门 / 通用动作 handler 与呈现层的三个会话流 UI handler 的绑定顺序；装配失败即 panic。
//! 不管：handler 语义（runtime 与 presentation/cli）、词法校验（`Op`）、业务 API 装配（`assembly_boot`）。
//! 联动：`boot_tail` 把 `registry()` 交给 `cli::run` / `shell::run_words`；覆盖门禁查 `registry().ids()`。

use crate::presentation::cli::handlers::{
    CoreRegistry, create_session_handler, exit_handler, filetools_handler, modules_handler,
    proxy_handler, rescan_handler, single_handler, web_handler, work_cli_handler,
};
use solomni_cli::HandlerRegistry;

/// 目的：组合根唯一一份 CLI handler 注册表（首次取用时显式构造，之后只读）。
pub(crate) fn registry() -> &'static CoreRegistry {
    static REGISTRY: std::sync::OnceLock<CoreRegistry> = std::sync::OnceLock::new();
    REGISTRY.get_or_init(build)
}

/// 目的：显式绑定：runtime 两个注册入口 + presentation 的三条会话流。
/// 约束：顺序固定——先专门 handler，runtime 再把所有 `tool: true` 的命令补上通用动作 handler。
fn build() -> CoreRegistry {
    let mut registry: CoreRegistry = HandlerRegistry::new();
    crate::units::business::runtime::api::register_command_handlers(&mut registry)
        .unwrap_or_else(|e| panic!("runtime CLI handler 注册失败：{}", e));
    let filetools = crate::units::business::filetools::api::commands()
        .unwrap_or_else(|e| panic!("filetools 命令声明非法：{}", e));
    for cmd in filetools {
        registry
            .bind(cmd.name.clone(), filetools_handler)
            .unwrap_or_else(|e| panic!("filetools CLI handler 注册失败：{}", e));
    }
    let versions = crate::units::business::versions::api::commands()
        .unwrap_or_else(|e| panic!("versions 命令声明非法：{}", e));
    for cmd in versions
        .into_iter()
        .filter(|c| c.name.starts_with("work_cli_"))
    {
        registry
            .bind(cmd.name.clone(), work_cli_handler)
            .unwrap_or_else(|e| panic!("work CLI handler 注册失败：{}", e));
    }
    registry
        .bind("single", single_handler)
        .unwrap_or_else(|e| panic!("single handler 注册失败：{}", e));
    registry
        .bind("proxy", proxy_handler)
        .unwrap_or_else(|e| panic!("proxy handler 注册失败：{}", e));
    registry
        .bind("modules", modules_handler)
        .unwrap_or_else(|e| panic!("modules handler 注册失败：{}", e));
    registry
        .bind("rescan", rescan_handler)
        .unwrap_or_else(|e| panic!("rescan handler 注册失败：{}", e));
    registry
        .bind("web", web_handler)
        .unwrap_or_else(|e| panic!("web handler 注册失败：{}", e));
    registry
        .bind("exit", exit_handler)
        .unwrap_or_else(|e| panic!("exit handler 注册失败：{}", e));
    registry
        .bind("create_session", create_session_handler)
        .unwrap_or_else(|e| panic!("create_session handler 注册失败：{}", e));
    let book = crate::presentation::cli::catalog::command_book()
        .unwrap_or_else(|e| panic!("命令声明非法：{}", e));
    crate::units::business::runtime::api::register_action_handlers(&mut registry, book)
        .unwrap_or_else(|e| panic!("通用动作 handler 注册失败：{}", e));
    registry
}
