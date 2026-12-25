//! 目的：启动相的最后一段——命令行分派、Web 与 CLI 主循环（由启动步骤表之后的入口调用）。
//! 管：`Booted` 这一份装配结果的消费；`run` 返回退出码（入口负责释放视图盘租约后退出）。
//! 不管：装配（入口）、常驻服务拉起（启动步骤表）、各呈现层的内部实现。
//! 联动：`src/main.rs` 装配完调用；`presentation::cli` 与 `entry::web` 是本段的出口。

use crate::kernel::api::fence::FenceAuthority;
use crate::presentation::cli::argv::Flags;
use crate::presentation::faces::Faces;
use std::sync::Arc;

/// 目的：启动相交出来的装配结果——尾部只消费它，不再自己拼装。
pub(crate) struct Booted<'a> {
    /// 目的：入站面（CLI / Web / 命令行三处共用一份）。
    pub faces: Faces,
    /// 目的：系统维护面（命令行命令与转录相共用）。
    pub system: crate::units::business::system::service::SystemService,
    /// 目的：运行核心的句柄（允许工具级裁决卡）。
    pub handle: crate::units::business::runtime::api::Handle,
    /// 目的：围栏授权事实（Web 状态页读它）。
    pub authority: Arc<FenceAuthority>,
    /// 目的：围栏与能力的事实报告（Web 状态页读它）。
    pub fence_report: crate::entry::startup::FenceReport,
    /// 目的：本次运行的旗语（只读）。
    pub flags: &'a Flags,
    /// 目的：进程日志（常驻服务的拉起结论写这里）。
    pub log: Arc<dyn crate::kernel::ports::Log + Send + Sync>,
    /// 目的：常驻服务面（进程级租约，不属于任何会话）。
    pub residents: Arc<dyn crate::units::business::residents::api::ResidentOps + Send + Sync>,
    /// 目的：这次运行要不要拉起常驻服务（一次性命令不拉）。
    pub runtime_needed: bool,
}

/// 目的：跑完启动相的最后一段，返回进程退出码。
/// 约束：不在此处释放视图盘租约——入口拿到退出码后先 `release_now()` 再退出。
pub(crate) fn run(b: Booted<'_>) -> i32 {
    // 常驻服务启动：作为启动相的一步走步骤表（失败只记结论，不打断启动）。
    let residents_step =
        crate::units::pure::boot::api::run(vec![crate::units::pure::boot::api::Step::new(
            crate::units::pure::boot::api::Phase::Residents,
            "residents",
            || {
                if b.runtime_needed {
                    for line in b.residents.start_enabled() {
                        b.log.info("main::residents", &line);
                    }
                }
                crate::units::pure::boot::api::Status::Done
            },
        )]);
    if residents_step.has_problems() {
        b.log.warn("main::residents", &residents_step.problems());
    }
    b.handle.allow_tool_cards();
    // 启动目录当外部工作区：整趟只判一次，命令行的会话与转录中心里开的会话都用它。
    let startup = crate::presentation::cli::startup_workspace(&b.faces, b.flags.no_workspace);
    // 命令行上点名了一条转录相命令或模块工具：与转录中心走同一处分派，跑完就退。
    if !b.flags.positionals.is_empty() {
        let opts = crate::presentation::cli::shell::Opts {
            json: b.flags.json,
            help: b.flags.help,
            version: b.flags.version,
            schema: b.flags.schema,
            interactive: false,
            web_port: b
                .flags
                .port
                .unwrap_or(crate::presentation::web::DEFAULT_PORT),
            workspace: startup.workspace,
            workspace_skip: startup.skip,
            no_version_control: b.flags.no_version_control,
            sandbox: b.flags.sandbox.clone(),
        };
        let words: Vec<&str> = b.flags.positionals.iter().map(String::as_str).collect();
        return match crate::presentation::cli::shell::run_words(
            &b.faces,
            &b.system,
            &words,
            &opts,
            crate::entry::cli_handlers::registry(),
        ) {
            crate::presentation::cli::shell::Outcome::Done(code) => code,
            crate::presentation::cli::shell::Outcome::Web(port) => {
                crate::entry::web::serve_web(
                    b.faces.clone(),
                    port,
                    &b.fence_report,
                    Some(Arc::clone(&b.authority)),
                );
                0
            }
            crate::presentation::cli::shell::Outcome::Exit => 0,
        };
    }
    if b.flags.web {
        crate::entry::web::serve_web(
            b.faces,
            b.flags
                .port
                .unwrap_or(crate::presentation::web::DEFAULT_PORT),
            &b.fence_report,
            Some(Arc::clone(&b.authority)),
        );
        return 0;
    }
    // CLI 里输入 web 可直接转入 Web，无需重启进程（入站面可克隆，两份呈现共用同一个核心）。
    // 在 Web 里按 Ctrl+C = **回到 CLI**（web::serve 收到中断就正常返回）；在 CLI 提示符下再按 = 退出。
    loop {
        match crate::presentation::cli::run(
            b.faces.clone(),
            crate::presentation::web::DEFAULT_PORT,
            b.flags.plain,
            !b.flags.no_anim,
            startup.clone(),
            b.flags.no_version_control,
            b.flags.sandbox.clone(),
            &b.system,
            crate::entry::cli_handlers::registry(),
        ) {
            crate::presentation::cli::CliExit::Exit => break,
            crate::presentation::cli::CliExit::Web(port) => {
                crate::entry::web::serve_web(
                    b.faces.clone(),
                    port,
                    &b.fence_report,
                    Some(Arc::clone(&b.authority)),
                );
            }
        }
    }
    0
}
