//! 目的：终端转录中心的用例：命令手册、转录提示符、模块清单与启动相命令的逐段断言。
//! 管：上下文档与交互流的路由断言；替身主要来自 `crate::tests`。
//! 不管：生产实现与命令声明（分别在各模块与 `commands.yaml`）。
//! 联动：`cli.rs`、`cli/shell.rs`、`cli/catalog.rs` 与 `docs/presentation/cli/unit-map.md`

use super::*;
use crate::presentation::cli::term;
use std::io::IsTerminal;

/// 目的：手册的三个分支都由目录渲染，不再有另一份手写文案。
#[test]
fn manual_comes_from_the_catalog() {
    assert!(catalog::help_text(false).contains("资源"));
    assert!(catalog::help_text(false).contains("全局选项"));
    assert!(
        catalog::help_text(true).contains("--probe-tools"),
        "--all 展开内部旗语"
    );
    assert!(
        catalog::detail("session create")
            .expect("命令表里有 session create")
            .contains("solomni session create"),
    );
    assert!(catalog::detail("zzzz").is_none(), "没有的命令不给正文");
}

#[test]
fn repl_runs_to_completion_when_stdin_is_closed() {
    if std::io::stdin().is_terminal() {
        return;
    }
    let (handle, faces) = crate::tests::ops_with(vec![], vec![]);
    let system = crate::tests::boot::Fake::default();
    let exit = run(
        faces,
        49181,
        true,
        false,
        Startup::default(),
        false,
        None,
        &system,
        crate::entry::cli_handlers::registry(),
    );
    assert!(matches!(exit, CliExit::Exit));
    drop(handle);
}

/// 目的：转录中心里能跑启动相命令——同一条执行路径、同一个退出码，跑完只留一行提示。
#[test]
fn boot_commands_run_from_the_transcript_centre() {
    let (handle, faces) = crate::tests::ops_with(vec![], vec![]);
    let system = crate::tests::boot::Fake::default();
    let doctor = catalog::boot("--doctor").expect("命令表里有 --doctor");
    assert!(catalog::boot("single").is_none(), "转录相命令不走启动相");

    let (code, _) = term::capture(|| run_boot(&faces, &system, doctor, &[]));
    assert_eq!(code, 0, "自检只读，成功");

    // --json 在终端没有意义：提示一句、照常执行，不塞一份 JSON 进转录区。
    let (code, lines) = term::capture(|| run_boot(&faces, &system, doctor, &["--json"]));
    assert_eq!(code, 0);
    assert!(
        lines.iter().any(|l| l.contains("--json 没有意义")),
        "{lines:?}"
    );

    // --root 只能在启动时给：直接拒绝，退出码 2。
    let (code, lines) = term::capture(|| run_boot(&faces, &system, doctor, &["--root", "work"]));
    assert_eq!(code, 2);
    assert!(
        lines.iter().any(|l| l.contains("--root 只能在启动时给")),
        "{lines:?}"
    );

    // 用法不对时，退出码要配一句解释，而不是只丢一个数字。
    let (code, lines) = term::capture(|| run_boot(&faces, &system, doctor, &["--nope"]));
    assert_eq!(code, 2);
    assert!(lines.iter().any(|l| l.contains("[退出码 2]")), "{lines:?}");

    // 便携维护：状态模式跑得通（回执自己排版），未知模式仍退 2 并给一句解释。
    let setup = catalog::boot("--setup").expect("命令表里有 --setup");
    let (code, _) = term::capture(|| run_boot(&faces, &system, setup, &["status"]));
    assert_eq!(code, 0);
    let (code, lines) = term::capture(|| run_boot(&faces, &system, setup, &["bogus"]));
    assert_eq!(code, 2);
    assert!(lines.iter().any(|l| l.contains("[退出码 2]")), "{lines:?}");

    // 非门槛类的失败也要有解释（退出码 1）：同一句兜底文案。
    let failing = crate::tests::boot::Fake::failing("storage");
    let storage = catalog::boot("--storage").expect("命令表里有 --storage");
    let (code, lines) = term::capture(|| run_boot(&faces, &failing, storage, &[]));
    assert_eq!(code, 1);
    assert!(lines.iter().any(|l| l.contains("[退出码 1]")), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("执行失败")), "{lines:?}");
    drop(handle);
}

/// 目的：启动目录默认收成外部工作区；`--no-workspace` 连试探都不做。
/// 约束：两种结果都必须是明确的——要么绑上一个根，要么给一句为什么没绑（不许沉默地回退）。
#[test]
fn startup_workspace_binds_the_launch_directory_unless_turned_off() {
    let (handle, faces) = crate::tests::ops_with(vec![], vec![]);
    let off = startup_workspace(&faces, true);
    assert!(off.workspace.is_none(), "--no-workspace 不绑");
    assert!(off.skip.is_none(), "明确不绑，就没有「绑不上」的理由要解释");

    let on = startup_workspace(&faces, false);
    assert!(
        on.workspace.is_some() != on.skip.is_some(),
        "要么绑上启动目录，要么说清为什么没绑：{:?} / {:?}",
        on.workspace,
        on.skip
    );
    drop(handle);
}

/// 目的：提示符里直接敲启动相旗语也走同一条执行路径——跑完回提示符，转录中心不退出。
/// 约束：写操作就地一问；摇头只算预览（退出码归零），点头才真的带上确认。
#[test]
fn repl_runs_boot_commands_from_the_prompt() {
    let (handle, faces) = crate::tests::ops_with(vec![], vec![]);
    let system = crate::tests::boot::Fake::default();
    term::feed(&["/--setup bogus", "/--gc", "n", "/--gc", "y", "/exit"]);
    let (exit, _) = term::capture(|| {
        run(
            faces,
            49181,
            true,
            false,
            Startup::default(),
            false,
            None,
            &system,
            crate::entry::cli_handlers::registry(),
        )
    });
    assert!(matches!(exit, CliExit::Exit), "exit 之后才离开转录中心");

    // 问话没人答（输入到尽头）：按没点头算，不该把维护命令一直吊在确认上。
    let (handle2, ops2) = crate::tests::ops_with(vec![], vec![]);
    term::feed(&["/--gc"]);
    let (exit, _) = term::capture(|| {
        run(
            ops2,
            49181,
            true,
            false,
            Startup::default(),
            false,
            None,
            &system,
            crate::entry::cli_handlers::registry(),
        )
    });
    assert!(matches!(exit, CliExit::Exit));
    drop(handle2);
    drop(handle);
}

/// 目的：一行输入走的是与命令行同一个分派——版本、清单这类纯界面命令跑完回提示符。
#[test]
fn repl_dispatches_lines_through_the_shared_shell() {
    let (handle, faces) = crate::tests::ops_with(vec![], vec![]);
    let system = crate::tests::boot::Fake::default();
    term::feed(&["/version", "/modules", "nope", "/exit"]);
    let (exit, _) = term::capture(|| {
        run(
            faces,
            49181,
            true,
            false,
            Startup::default(),
            false,
            None,
            &system,
            crate::entry::cli_handlers::registry(),
        )
    });
    assert!(
        matches!(exit, CliExit::Exit),
        "未知命令只让那一行退 2，不结束转录中心"
    );
    drop(handle);
}

/// 目的：单破折号的多字符词不是旗语——-help 要说清楚，而不是当成工具名或参数。
#[test]
fn single_dash_words_are_rejected_as_short_flags() {
    let (handle, faces) = crate::tests::ops_with(vec![], vec![]);
    let system = crate::tests::boot::Fake::default();
    let opts = shell::Opts {
        json: false,
        help: false,
        version: false,
        schema: false,
        interactive: true,
        web_port: 49181,
        workspace: None,
        workspace_skip: None,
        no_version_control: false,
        sandbox: None,
    };
    let (code, lines) = term::capture(|| {
        match shell::run_line(
            &faces,
            &system,
            "work -help",
            &opts,
            crate::entry::cli_handlers::registry(),
        ) {
            shell::Outcome::Done(code) => code,
            _ => -1,
        }
    });
    assert_eq!(code, 2, "用法错误退 2");
    // 提示走 stdout（终端里直接看到），这里只钉退出码。
    let _ = lines;
    drop(handle);
}

/// 目的：前缀即类型——裸文本开一条核心代理会话，空行不离开，// 把斜杠还给消息，Ctrl+C 离开会话回顶层。
#[test]
fn bare_text_starts_a_proxy_session_and_double_slash_escapes() {
    let (handle, faces) = crate::tests::ops_with(vec![], vec![]);
    let system = crate::tests::boot::Fake::default();
    term::feed_answers(vec![
        term::Answer::Line("你好".to_string()),
        term::Answer::Line(String::new()),
        term::Answer::Line("//这一句以斜杠开头".to_string()),
        term::Answer::Interrupt,
        term::Answer::Line("/exit".to_string()),
    ]);
    let (exit, lines) = term::capture(|| {
        run(
            faces,
            49181,
            true,
            false,
            Startup::default(),
            false,
            Some("host".to_string()),
            &system,
            crate::entry::cli_handlers::registry(),
        )
    });
    assert!(matches!(exit, CliExit::Exit), "只有 /exit 离开进程");
    assert!(
        lines.iter().any(|l| l.contains("空行不发送任何东西")),
        "空行只是提示，不再结束会话：{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("已离开这条会话")),
        "会话里 Ctrl+C 是离开提示符、不是退出产品：{lines:?}"
    );
    drop(handle);
}

/// 目的：裸文本开代理会话也要先有执行环境：交互终端里就地选，不替用户挑档。
#[test]
fn bare_text_prompts_for_an_execution_environment() {
    let (handle, faces) = crate::tests::ops_with(vec![], vec![]);
    let system = crate::tests::boot::Fake::default();
    term::feed_answers(vec![
        term::Answer::Line("你好".to_string()),
        term::Answer::Line(String::new()),
        term::Answer::Line("host".to_string()),
        term::Answer::Interrupt,
        term::Answer::Line("/exit".to_string()),
    ]);
    let (exit, lines) = term::capture(|| {
        run(
            faces,
            49181,
            true,
            false,
            Startup::default(),
            false,
            None,
            &system,
            crate::entry::cli_handlers::registry(),
        )
    });
    assert!(matches!(exit, CliExit::Exit));
    assert!(
        lines.iter().any(|l| l.contains("新建会话要选执行环境")),
        "没有旗标时要问，而不是替用户挑档：{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("核心代理")),
        "选完执行环境才建会话：{lines:?}"
    );
    drop(handle);
}

/// 目的：就地选执行环境时取消（Ctrl+C），不建会话、不吞掉刚输入的那句话——历史里还能找回。
///   空行现在是接受工作台策略预选，取消执行环境要用 Ctrl+C。
#[test]
fn cancelling_the_execution_environment_keeps_the_typed_line() {
    let (handle, faces) = crate::tests::ops_with(vec![], vec![]);
    let system = crate::tests::boot::Fake::default();
    term::feed_answers(vec![
        term::Answer::Line("你好".to_string()),
        term::Answer::Interrupt,
        term::Answer::Line("/exit".to_string()),
    ]);
    let (exit, lines) = term::capture(|| {
        run(
            faces,
            49181,
            true,
            false,
            Startup::default(),
            false,
            None,
            &system,
            crate::entry::cli_handlers::registry(),
        )
    });
    assert!(matches!(exit, CliExit::Exit));
    assert!(
        lines.iter().any(|l| l.contains("按 ↑ 可找回")),
        "取消建会话要说明那句话还在：{lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.contains("agent：proxy")),
        "取消就不建会话：{lines:?}"
    );
    drop(handle);
}

/// 目的：--no-version-control 旗标把新建工作区策略派生为 plain，不再问工作台策略。
#[test]
fn no_version_control_flag_derives_plain_without_asking() {
    let (handle, faces) = crate::tests::ops_with(vec![], vec![]);
    let system = crate::tests::boot::Fake::default();
    term::feed_answers(vec![
        term::Answer::Line("你好".to_string()),
        term::Answer::Line(String::new()),
        term::Answer::Interrupt,
        term::Answer::Line("/exit".to_string()),
    ]);
    let (exit, lines) = term::capture(|| {
        run(
            faces,
            49181,
            true,
            false,
            Startup::default(),
            true,
            None,
            &system,
            crate::entry::cli_handlers::registry(),
        )
    });
    assert!(matches!(exit, CliExit::Exit));
    assert!(
        !lines.iter().any(|l| l.contains("新建工作区要选工作台策略")),
        "旗标已定策略，不再问工作台：{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("核心代理")),
        "派生 plain 后仍要选执行环境再建会话：{lines:?}"
    );
    drop(handle);
}

/// 目的：无根快速对话复用产品默认工作区——第二条裸文本不再另建，明示复用同一工作区。
///   用 --no-sandbox 旗标跳过问卷（派生 plain），聚焦复用判定本身。
#[test]
fn bare_text_reuses_the_default_workspace_across_sessions() {
    let (handle, faces) = crate::tests::ops_with(vec![], vec![]);
    let system = crate::tests::boot::Fake::default();
    term::feed_answers(vec![
        term::Answer::Line("第一句".to_string()),
        term::Answer::Interrupt,
        term::Answer::Line("第二句".to_string()),
        term::Answer::Interrupt,
        term::Answer::Line("/exit".to_string()),
    ]);
    let (exit, lines) = term::capture(|| {
        run(
            faces,
            49181,
            true,
            false,
            Startup::default(),
            false,
            Some("none".to_string()),
            &system,
            crate::entry::cli_handlers::registry(),
        )
    });
    assert!(matches!(exit, CliExit::Exit));
    assert!(
        lines.iter().any(|l| l.contains("复用工作区")),
        "第二条裸文本要明示复用而非另建：{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("默认工作区")),
        "复用的是产品默认工作区：{lines:?}"
    );
    drop(handle);
}
/// 目的：转录中心的确认只认明确的 yes——n / 空 / 读不到输入都算没点头。
#[test]
fn terminal_ask_only_takes_an_explicit_yes() {
    for (answer, expect) in [
        ("y", true),
        ("yes", true),
        ("是", true),
        ("n", false),
        ("", false),
    ] {
        term::feed(&[answer]);
        let mut ask = TerminalAsk;
        assert!(boot::Ask::anyone(&ask), "转录中心里有人可问");
        assert_eq!(
            boot::Ask::confirm(&mut ask, "确认？[y/N]"),
            expect,
            "回答 {answer:?}"
        );
    }
    // 输入到尽头（没人答）：同样不算点头。
    term::feed(&[]);
    let mut ask = TerminalAsk;
    assert!(!boot::Ask::confirm(&mut ask, "确认？[y/N]"));
}

/// 目的：快速聊天的信任门——回车默认否决、y/yes/是 才创建、Ctrl+C 取消整份问卷。
#[test]
fn workspace_trust_gate_defaults_to_no_and_stops_when_cancelled() {
    let dir = std::path::Path::new("C:/tmp/not-a-workspace");
    for (answer, expect) in [
        ("y", Some(true)),
        ("yes", Some(true)),
        ("是", Some(true)),
        ("", Some(false)),
        ("n", Some(false)),
    ] {
        term::feed(&[answer]);
        let (got, _) = term::capture(|| flows::trust_workspace(dir));
        assert_eq!(got.expect("可回答"), expect, "回答 {answer:?}");
    }
    term::feed_answers(vec![term::Answer::Interrupt]);
    let (got, _) = term::capture(|| flows::trust_workspace(dir));
    assert_eq!(got.expect("可回答"), None, "Ctrl+C 取消整份问卷");
}

/// 目的：工作区命令是显式的管理入口：list / create / delete 都走动作表，删除有显式确认门槛。
#[test]
fn workspace_command_lists_creates_and_deletes_explicitly() {
    let (handle, faces) = crate::tests::ops_with(vec![], vec![]);
    let system = crate::tests::boot::Fake::default();
    let opts = shell::Opts {
        json: false,
        help: false,
        version: false,
        schema: false,
        interactive: true,
        web_port: 49181,
        workspace: None,
        workspace_skip: None,
        no_version_control: false,
        sandbox: None,
    };
    let run = |words: &[&str]| {
        term::capture(|| {
            match shell::run_words(
                &faces,
                &system,
                words,
                &opts,
                crate::entry::cli_handlers::registry(),
            ) {
                shell::Outcome::Done(code) => code,
                _ => -1,
            }
        })
    };
    let (code, _) = run(&["workspace", "list"]);
    assert_eq!(code, 0);
    assert!(faces.session_ops.workspaces().expect("列工作区").is_empty());

    let (code, lines) = run(&["workspace", "create", "--name", "w-one"]);
    assert_eq!(code, 0, "{lines:?}");
    let ws = faces.session_ops.workspaces().expect("列工作区");
    assert_eq!(ws.len(), 1);
    assert_eq!(ws[0].name, "w-one");

    // 交互删除没确认（读到 EOF = 没点头）：只取消，不删。
    let (code, _) = run(&["workspace", "delete", "w-one"]);
    assert_eq!(code, 0);
    assert_eq!(faces.session_ops.workspaces().expect("列工作区").len(), 1);

    let (code, lines) = run(&["workspace", "delete", "w-one", "--force"]);
    assert_eq!(code, 0, "{lines:?}");
    assert!(faces.session_ops.workspaces().expect("列工作区").is_empty());
    drop(handle);
}

/// 目的：交互 TUI 里命令输出进转录区（而不是被下一帧擦掉的裸 stdout）：/help 真的看得到手册。
#[test]
fn help_renders_into_the_transcript_in_tui_mode() {
    term::test_ui(true, 120, 40, false, true, theme::Level::True);
    let (handle, faces) = crate::tests::ops_with(vec![], vec![]);
    let system = crate::tests::boot::Fake::default();
    let opts = shell::Opts {
        json: false,
        help: false,
        version: false,
        schema: false,
        interactive: true,
        web_port: 49181,
        workspace: None,
        workspace_skip: None,
        no_version_control: false,
        sandbox: None,
    };
    let (code, lines) = term::capture(|| {
        match shell::run_words(
            &faces,
            &system,
            &["help"],
            &opts,
            crate::entry::cli_handlers::registry(),
        ) {
            shell::Outcome::Done(code) => code,
            _ => -1,
        }
    });
    assert_eq!(code, 0);
    assert!(lines.iter().any(|l| l.contains("资源")), "{lines:?}");
    assert!(
        lines.iter().any(|l| l.contains("查看该资源的动作")),
        "{lines:?}"
    );

    let both = shell::Opts {
        json: false,
        help: true,
        version: false,
        schema: true,
        interactive: true,
        web_port: 49181,
        workspace: None,
        workspace_skip: None,
        no_version_control: false,
        sandbox: None,
    };
    let (code, lines) = term::capture(|| {
        match shell::run_words(
            &faces,
            &system,
            &["session", "fork"],
            &both,
            crate::entry::cli_handlers::registry(),
        ) {
            shell::Outcome::Done(code) => code,
            _ => -1,
        }
    });
    assert_eq!(code, 0, "{lines:?}");
    let doc: serde_json::Value =
        serde_json::from_str(&lines.join("\n")).expect("--help --schema 仍只输出一份 JSON");
    assert!(doc["help"].as_str().unwrap().contains("用法"));
    term::reset_ui();
    drop(handle);
}

/// 目的：不能提问（非交互）时不自动把启动目录建成工作区：回退默认工作区并说明原因。
#[test]
fn workspace_trust_gate_never_binds_without_a_prompt() {
    let dir = std::path::Path::new("C:/tmp/not-a-workspace");
    let (got, lines) = term::capture(|| flows::trust_workspace(dir));
    assert_eq!(got.expect("非交互也应有结论"), Some(false));
    assert!(
        lines.iter().any(|l| l.contains("非交互模式不自动")),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l.contains("还不是工作区")),
        "{lines:?}"
    );
}

/// 目的：--schema 只输出这一命令的结构化契约（JSON），不执行真实动作；旗语走与 --help 同一份目录。
#[test]
fn schema_flag_reports_contract_without_running_command() {
    term::test_ui(true, 120, 40, false, true, theme::Level::True);
    let (handle, faces) = crate::tests::ops_with(vec![], vec![]);
    let system = crate::tests::boot::Fake::default();
    let opts = shell::Opts {
        json: false,
        help: false,
        version: false,
        schema: true,
        interactive: true,
        web_port: 49181,
        workspace: None,
        workspace_skip: None,
        no_version_control: false,
        sandbox: None,
    };
    let run = |words: &[&str]| {
        term::capture(|| {
            match shell::run_words(
                &faces,
                &system,
                words,
                &opts,
                crate::entry::cli_handlers::registry(),
            ) {
                shell::Outcome::Done(code) => code,
                _ => -1,
            }
        })
    };
    let (code, lines) = run(&["session", "fork"]);
    assert_eq!(code, 0, "{lines:?}");
    let doc: serde_json::Value =
        serde_json::from_str(&lines.join("\n")).expect("--schema 只输出 JSON");
    assert_eq!(doc["id"], "fork_session");
    assert_eq!(doc["command"], "solomni session fork");
    assert_eq!(doc["params"]["session_id"]["required"], true);
    assert!(doc["json_schema"].is_object());
    assert!(doc["help"].as_str().unwrap().contains("用法"));

    let (code, lines) = run(&["workspace", "create", "--name", "schema-must-not-exist"]);
    assert_eq!(code, 0, "{lines:?}");
    let doc: serde_json::Value =
        serde_json::from_str(&lines.join("\n")).expect("--schema 只输出 JSON");
    assert_eq!(doc["id"], "workspace");
    assert!(doc["usage"].as_str().unwrap().contains("solomni workspace"));
    assert!(
        faces.session_ops.workspaces().expect("列工作区").is_empty(),
        "--schema 绝不执行 create，连空名工作区也不该出现"
    );
    let mut roots = std::collections::BTreeSet::new();
    for op in catalog::ops().ops() {
        if op.visibility != "internal" && op.visibility != "local" && !op.cli.is_empty() {
            roots.insert(op.cli[0].clone());
        }
    }
    let index = catalog::schema_index();
    let indexed: std::collections::BTreeSet<String> = index["resources"]
        .as_array()
        .expect("顶层 --schema 的 resources 是数组")
        .iter()
        .filter_map(|r| r["resource"].as_str().map(str::to_string))
        .collect();
    let missing: Vec<&String> = roots.difference(&indexed).collect();
    assert!(
        missing.is_empty(),
        "顶层 --schema 漏了可见 CLI 根：{missing:?}"
    );
    term::reset_ui();
    drop(handle);
}

/// 目的：`session tree` 打出父子缩进与目标标记，`session list` 只列顶层会话。
#[test]
fn session_tree_and_list_print_the_tree_and_top_level_sessions() {
    term::test_ui(true, 120, 40, false, true, theme::Level::True);
    let (handle, faces) =
        crate::tests::ops_with(vec![crate::tests::doubles::module_of("a")], vec![]);
    let root = faces
        .session_ops
        .create_work(crate::tests::single_work("p", &["a"]))
        .expect("建根")
        .0
        .sid;
    let child = handle
        .call(|core| {
            core.turn
                .spawn_agent_session("p", "a", core.registry.as_ref(), core.probe.as_ref())
        })
        .expect("建子会话");
    faces
        .session_ops
        .create_work(crate::tests::single_work("other", &["a"]))
        .expect("建另一棵树");
    let system = crate::tests::boot::Fake::default();
    let opts = shell::Opts {
        json: false,
        help: false,
        version: false,
        schema: false,
        interactive: true,
        web_port: 49181,
        workspace: None,
        workspace_skip: None,
        no_version_control: false,
        sandbox: None,
    };
    let line = format!("session tree {child}");
    let (code, lines) = term::capture(|| {
        match shell::run_line(
            &faces,
            &system,
            &line,
            &opts,
            crate::entry::cli_handlers::registry(),
        ) {
            shell::Outcome::Done(code) => code,
            _ => -1,
        }
    });
    assert_eq!(code, 0, "{lines:?}");
    assert!(
        lines.iter().any(|l| l.contains("[会话树] p（2 个会话）")),
        "{lines:?}"
    );
    assert!(
        lines.iter().any(|l| l == "p  [a]  空闲"),
        "根行不带缩进：{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l == &format!("  {child}  [a]  空闲  ← 当前")),
        "子行缩进并标目标：{lines:?}"
    );
    let (code, lines) = term::capture(|| {
        match shell::run_line(
            &faces,
            &system,
            "session list",
            &opts,
            crate::entry::cli_handlers::registry(),
        ) {
            shell::Outcome::Done(code) => code,
            _ => -1,
        }
    });
    assert_eq!(code, 0, "{lines:?}");
    assert!(
        lines.iter().any(|l| l.contains("[主会话] 2 个")),
        "{lines:?}"
    );
    assert!(lines.iter().any(|l| l.starts_with("  p  [a]")), "{lines:?}");
    assert!(
        lines.iter().any(|l| l.starts_with("  other  [a]")),
        "{lines:?}"
    );
    assert!(
        !lines.iter().any(|l| l.contains(&child)),
        "主会话清单不含子会话：{lines:?}"
    );
    let _ = root;
    term::reset_ui();
    drop(handle);
}

/// 目的：CLI 适配层自动注入当前快照版本（provider add 不需要用户带 expected_version）。
#[test]
fn cli_provider_add_injects_current_registry_version() {
    let (handle, faces) = crate::tests::ops_with(vec![], vec![]);
    let system = crate::tests::boot::Fake::default();
    let opts = shell::Opts {
        json: true,
        help: false,
        version: false,
        schema: false,
        interactive: true,
        web_port: 49181,
        workspace: None,
        workspace_skip: None,
        no_version_control: false,
        sandbox: None,
    };
    let (code, lines) = term::capture(|| {
        match shell::run_line(
            &faces,
            &system,
            "provider add p http://example.test --api_key k --json",
            &opts,
            crate::entry::cli_handlers::registry(),
        ) {
            shell::Outcome::Done(code) => code,
            _ => -1,
        }
    });
    assert_eq!(code, 0, "CLI provider add 应成功：{lines:?}");
    let providers = faces.registry.state().expect("登记处状态").providers;
    assert!(
        providers.iter().any(|p| p.id == "p"),
        "供应商已登记：{providers:?}"
    );
    drop(handle);
}

/// 目的：CLI 模块启停 / 模块配置保存自动注入当前模块快照版本。
#[test]
fn cli_module_commands_inject_current_modules_version() {
    let dir = crate::tests::scratch("cli-module-config");
    let mut m = crate::tests::doubles::module_of("a");
    m.private = Some(dir.clone());
    let mut cfg = crate::tests::doubles::secret_config("provider", "PROVIDER", "");
    {
        let f = &mut cfg.groups[0].fields[0];
        f.secret = false;
        f.env = String::new();
        f.default = Some(serde_json::json!("deepseek"));
    }
    m.manifest.config = Some(cfg);
    let (handle, faces) = crate::tests::ops_with(vec![m], vec![]);
    let system = crate::tests::boot::Fake::default();
    let opts = shell::Opts {
        json: true,
        help: false,
        version: false,
        schema: false,
        interactive: true,
        web_port: 49181,
        workspace: None,
        workspace_skip: None,
        no_version_control: false,
        sandbox: None,
    };
    let run = |line: &str| -> (i32, Vec<String>) {
        term::capture(|| {
            match shell::run_line(
                &faces,
                &system,
                line,
                &opts,
                crate::entry::cli_handlers::registry(),
            ) {
                shell::Outcome::Done(code) => code,
                _ => -1,
            }
        })
    };
    let (code, lines) = run("module enable --no-enabled --module a --json");
    assert_eq!(code, 0, "模块停用应成功：{lines:?}");
    assert!(!faces.modules.module_enabled("a").expect("读取启停"));
    let (code, lines) = run("module config set a provider --value brave --json");
    assert_eq!(code, 0, "模块配置保存应成功：{lines:?}");
    let st = faces.modules.state().expect("模块状态");
    assert_eq!(
        st.configs.get("a").and_then(|c| c.get("provider")).cloned(),
        Some(serde_json::json!("brave")),
        "配置已保存到同一模块快照"
    );
    let _ = std::fs::remove_dir_all(&dir);
    drop(handle);
}

/// 目的：CLI 通用动作适配层按动作类型注入当前 domain 快照版本（control_resident / control_mcp_connection / MCP 增删）。
#[test]
fn cli_resident_and_mcp_actions_inject_current_residents_version() {
    use crate::units::business::runtime::api::{
        CliActionHost, CommandCall, CommandOps, CommandResult,
    };
    use solomni_cli::{CommandBook, OpBook};
    struct Capture(std::sync::Arc<std::sync::Mutex<Vec<serde_json::Value>>>);
    impl CommandOps for Capture {
        fn list(
            &self,
            _caller: &crate::units::business::runtime::api::Caller,
            _sid: Option<&str>,
        ) -> Result<Vec<crate::units::business::runtime::api::CommandView>, String> {
            Ok(Vec::new())
        }
        fn execute(&self, call: CommandCall) -> Result<CommandResult, String> {
            self.0.lock().expect("锁").push(call.args);
            Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
        }
    }
    struct Host {
        cmds: Capture,
    }
    impl CliActionHost for Host {
        fn action_commands(&self) -> &dyn CommandOps {
            &self.cmds
        }
        fn registry_version(&self) -> Option<u64> {
            Some(11)
        }
        fn modules_version(&self) -> Option<u64> {
            Some(22)
        }
        fn residents_version(&self) -> Option<u64> {
            Some(33)
        }
        fn receipt_lang(&self) -> crate::units::business::i18n::api::Lang {
            crate::units::business::i18n::api::Lang::source()
        }
        fn json_output(&self) -> bool {
            true
        }
        fn emit_line(&self, _line: &str) {}
    }
    let yaml = "commands:
- name: control_resident
  group: resident
  phase: core
  executor: core
  boundary: in_process
  brief: x
  human: true
  agent: false
  visibility: user
  cli: []
  params:
    action:
      type: string
    expected_version:
      type: integer
      min: 0
- name: control_mcp_connection
  group: mcp
  phase: core
  executor: core
  boundary: in_process
  brief: x
  human: true
  agent: false
  visibility: user
  cli: []
  params:
    action:
      type: string
    expected_version:
      type: integer
      min: 0
- name: upsert_mcp_connection
  group: mcp
  phase: core
  executor: core
  boundary: in_process
  brief: x
  human: true
  agent: false
  visibility: user
  cli: []
  params:
    expected_version:
      type: integer
      min: 0
- name: remove_mcp_connection
  group: mcp
  phase: core
  executor: core
  boundary: in_process
  brief: x
  human: true
  agent: false
  visibility: user
  cli: []
  params:
    expected_version:
      type: integer
      min: 0
- name: set_module_enabled
  group: module
  phase: core
  executor: core
  boundary: in_process
  brief: x
  human: true
  agent: false
  visibility: user
  cli: []
  params:
    expected_version:
      type: integer
      min: 0
";
    let book = CommandBook::from_yaml(yaml).expect("夹具命令簿可解析");
    let ops = OpBook::from_commands(&book);
    let calls = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
    let host = Host {
        cmds: Capture(std::sync::Arc::clone(&calls)),
    };
    let call = |id: &str, args: serde_json::Value| {
        let op = ops.find(id).expect("命令存在").clone();
        crate::units::business::runtime::api::cli_action_handler(&host, &op, &args);
    };
    call("control_resident", serde_json::json!({"action": "approve"}));
    call("control_resident", serde_json::json!({"action": "enable"}));
    call(
        "control_mcp_connection",
        serde_json::json!({"action": "disable"}),
    );
    call(
        "control_mcp_connection",
        serde_json::json!({"action": "start"}),
    );
    call("upsert_mcp_connection", serde_json::json!({}));
    call("remove_mcp_connection", serde_json::json!({}));
    call("set_module_enabled", serde_json::json!({}));
    let recorded = calls.lock().expect("锁").clone();
    let versions: Vec<Option<u64>> = recorded
        .iter()
        .map(|a| a.get("expected_version").and_then(|v| v.as_u64()))
        .collect();
    assert_eq!(
        versions,
        vec![
            Some(33),
            Some(22),
            Some(33),
            None,
            Some(33),
            Some(33),
            Some(22)
        ]
    );
}

/// 目的：CLI 错误展示剥离内部版本冲突标记，与 Web complaint 的人读文案一致。
#[test]
fn cli_action_error_strips_internal_version_conflict_marker() {
    use crate::units::business::runtime::api::{
        Caller, CommandCall, CommandOps, CommandResult, action_and_print,
    };
    use crate::units::business::turn::turn::api::Output;
    struct Fail;
    impl CommandOps for Fail {
        fn list(
            &self,
            _caller: &Caller,
            _sid: Option<&str>,
        ) -> Result<Vec<crate::units::business::runtime::api::CommandView>, String> {
            Ok(Vec::new())
        }
        fn execute(&self, _call: CommandCall) -> Result<CommandResult, String> {
            Err("[version_conflict] 模块版本已变化（当前 2，调用方 1）：请刷新后重试".to_string())
        }
    }
    let mut lines = Vec::new();
    let code = action_and_print(
        &Fail,
        crate::units::business::i18n::api::Lang::source(),
        false,
        CommandCall {
            id: "set_module_enabled".to_string(),
            args: serde_json::json!({}),
            caller: Caller::User,
            out: Output::Final,
        },
        &mut |line| lines.push(line.to_string()),
    );
    assert_eq!(code, 1);
    assert_eq!(
        lines,
        vec!["[错误] 模块版本已变化（当前 2，调用方 1）：请刷新后重试".to_string()]
    );
    assert!(!lines[0].contains("[version_conflict]"));
}
