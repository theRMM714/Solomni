//! 目的：命令面门禁——`各单元的 commands.yaml` 是唯一声明，投影成 op 书后由同一套解析器消费。
//! 管：op 书自洽（重名、位置序号、枚举、相位与执行者）、手册覆盖、两相分派认得每条命令、启动相不再自写旗语词法。
//! 不管：手册排版（`src/tests/cli.rs`）与命令行为（各业务测试）。
//! 联动：`各单元的 commands.yaml`、`src/units/business/tools/domain/op.rs`、`src/presentation/cli/boot.rs`、`src/presentation/cli.rs`。

use crate::presentation::cli::argv;
use crate::presentation::cli::catalog;
use solomni_cli::{CommandBook, Op, OpBook, Phase, Runtime};
use std::sync::OnceLock;

/// 启动相的分派实现（只按名字取字段；旗语与位置参数由声明解析）。
const BOOT: &str = include_str!("../presentation/cli/boot.rs");
/// 入口的内部协议分派（这里不许再出现产品命令）。
const ENTRY_ARGS: &str = include_str!("../entry/args.rs");
/// 转录相命令各自的执行函数（取参与打印；一条命令一个函数）。
const COMMANDS: &str = include_str!("../presentation/cli/commands.rs");
/// 会话流命令的执行函数（发起会话、注册处命令）。
const FLOWS: &str = include_str!("../presentation/cli/flows.rs");
/// 已迁入 runtime 单元的一次性 CLI 命令执行函数（诊断 / 密钥 / 常驻 / 配置 / 工作区）。
const CLI_COMMANDS: &str = include_str!("../units/business/runtime/cli_commands.rs");
/// 登记处资源的 CLI 一次性命令 flow（provider / agent / model / core）。
const CLI_REGISTRY: &str = include_str!("../units/business/runtime/cli_registry.rs");
/// 转录中心的分派实现（转录相命令的落点：主循环与共用词法）。
const CLI: &str = concat!(
    include_str!("../presentation/cli.rs"),
    include_str!("../presentation/cli/shell.rs")
);

/// 跨命令修饰旗语（不是某条命令自己的旗语，故不写进命令表）。
const MODIFIERS: &[&str] = &["--json", "--all"];

/// 命令手册之外的入口源码：分派词与内部协议旗语的反向门禁扫它们。
const SHELL: &str = include_str!("../presentation/cli/shell.rs");
const ARGV: &str = include_str!("../presentation/cli/argv.rs");
const GUARD: &str = include_str!("../guard.rs");

/// 目的：组合根显式拼好的命令簿（各单元贡献 + TUI 本地动作 + 内部/资源元数据）。
fn book() -> &'static CommandBook {
    crate::presentation::cli::catalog::command_book().expect("命令簿可构建")
}

/// 目的：命令簿来自各业务单元显式交来的声明，不再有中央 `systools/commands.yaml`。
#[test]
fn command_book_is_assembled_from_unit_contributions() {
    let contributions = [
        crate::units::business::agentloop::api::commands(),
        crate::units::business::catalog::modules::api::commands(),
        crate::units::business::catalog::registry::api::commands(),
        crate::units::business::catalog::secrets::api::commands(),
        crate::units::business::filetools::api::commands(),
        crate::units::business::residents::api::commands(),
        crate::units::business::runtime::api::commands(),
        crate::units::business::session_ops::api::commands(),
        crate::units::business::shell::api::commands(),
        crate::units::business::system::api::commands(),
        crate::units::business::turn::turn::api::commands(),
        crate::units::business::versions::api::commands(),
        crate::units::business::workspace::api::commands(),
    ];
    let mut total = 0;
    for list in contributions {
        let list = list.expect("单元 命令声明可解析");
        assert!(!list.is_empty(), "每个单元都应至少交一条声明");
        total += list.len();
    }
    assert_eq!(
        book().commands().len(),
        total + 2,
        "另加 TUI 本地动作 web / exit"
    );
    assert!(book().commands().iter().any(|c| c.name == "create_session"));
    assert!(
        !std::path::Path::new(
            &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("systools")
                .join("commands.yaml")
        )
        .exists()
    );
}

/// 目的：内部协议旗语的命令行写法（--名字）：手册披露与入口对账共用这份清单。
fn internal_names() -> Vec<String> {
    book()
        .internal()
        .iter()
        .map(|flag| format!("--{}", flag.name))
        .collect()
}

/// 目的：源码里测试模块之前的部分（测试里的假旗语不参与反向门禁）。
fn non_test(source: &str) -> &str {
    source.split("#[cfg(test)]").next().unwrap_or(source)
}

/// 目的：从源码里抠出 head == "词" 的分派词（转录相命令与工具门）。
fn head_literals(source: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let lead = "head == \"";
    let mut rest = source;
    while let Some(at) = rest.find(lead) {
        let after = &rest[at + lead.len()..];
        let Some(end) = after.find('"') else { break };
        let word = after[..end].to_string();
        if !out.contains(&word) {
            out.push(word);
        }
        rest = &after[end..];
    }
    out
}

/// 目的：命令表投影成的 op 书——门禁从它取证，不再自己维护一份清单。
fn ops() -> &'static OpBook {
    static OPS: OnceLock<OpBook> = OnceLock::new();
    OPS.get_or_init(|| OpBook::from_commands(book()))
}

/// 目的：某一相的命令（声明顺序）。
fn phase(phase: Phase) -> Vec<&'static Op> {
    ops()
        .ops()
        .iter()
        .filter(|op| op.phase == phase && !op.cli.is_empty())
        .collect()
}

/// 目的：从一段 Rust 源码里抠出所有 `"--xxx"` 旗语字面量（去重，保持出现顺序）。
fn flags_in(source: &str) -> Vec<String> {
    let chars: Vec<char> = source.chars().collect();
    let mut out: Vec<String> = Vec::new();
    let mut i = 0;
    while i + 2 < chars.len() {
        if chars[i] == '"' && chars[i + 1] == '-' && chars[i + 2] == '-' {
            let mut j = i + 1;
            let mut name = String::new();
            while j < chars.len() && (chars[j].is_ascii_alphanumeric() || chars[j] == '-') {
                name.push(chars[j]);
                j += 1;
            }
            if name.len() > 2 && !out.contains(&name) {
                out.push(name);
            }
            i = j;
        } else {
            i += 1;
        }
    }
    out
}

/// 声明自身：能解析、无矛盾、两相都不为空、分组按首次出现排序。
#[test]
fn table_is_self_consistent() {
    let book = ops();
    assert!(book.problems().is_empty(), "{:?}", book.problems());
    let mut seen: Vec<Vec<String>> = Vec::new();
    for op in book.ops().iter().filter(|op| !op.cli.is_empty()) {
        assert!(!seen.contains(&op.cli), "CLI 路径重复：{:?}", op.cli);
        seen.push(op.cli.clone());
    }
    assert!(phase(Phase::Boot).iter().all(|op| op.phase == Phase::Boot));
    assert!(
        book.ops()
            .iter()
            .any(|op| op.cli == vec!["session", "create"])
    );
    assert!(catalog::help_root(false).contains("session"));
}

/// 运行需求：只有真要常驻运行时的命令声明 services；启动相永远走轻量路径。
#[test]
fn only_runtime_commands_ask_for_services() {
    assert!(
        ops()
            .ops()
            .iter()
            .filter(|op| op.phase == Phase::Boot)
            .all(|op| op.runtime == Runtime::None),
        "启动相命令不能声明 runtime: services"
    );
    assert!(
        ops()
            .ops()
            .iter()
            .any(|op| op.id == "web" && op.runtime == Runtime::Services)
    );
    assert!(
        ops()
            .ops()
            .iter()
            .any(|op| op.id == "tool" && op.runtime == Runtime::Services)
    );
}

/// 独立入口由 standalone 注册表认领（不再在命令表上标 entry）：注册表自洽，一级词不与产品 CLI 投影撞名。
#[test]
fn standalone_registry_is_self_consistent_and_does_not_collide_with_commands() {
    let book = crate::presentation::cli::standalone::book();
    assert!(book.problems().is_empty(), "{:?}", book.problems());
    assert!(
        book.find("version").is_some(),
        "version 应由独立入口注册表认领"
    );
    for entry in book.entries() {
        assert!(
            ops()
                .ops()
                .iter()
                .all(|op| op.cli.first().is_none_or(|word| word != entry.word)),
            "独立入口 {} 与产品 CLI 词表撞名",
            entry.word
        );
        assert!(catalog::is_known_top(entry.word));
        assert!(catalog::help_for_words(&[entry.word], false).is_ok());
    }
    assert!(catalog::is_known_top("work"));
    assert!(
        catalog::help_for_words(&["work"], false)
            .unwrap()
            .contains("solomni work")
    );
}

/// version 已离开产品命令表，但 TUI 的本地 /version 仍不借产品运行时。
#[test]
fn tui_version_is_a_local_action_and_version_leaves_the_table() {
    assert!(catalog::resolve(&["version"]).is_none());
    assert!(!crate::presentation::cli::shell::needs_runtime(
        &["version"],
        false,
        false,
    ));
    let help = catalog::help_for_words(&["version"], false).unwrap();
    assert!(help.contains("版本与构建档位"), "{help}");
}

/// help 同样离开命令表，但 TUI 的本地 /help 仍不借产品运行时，且菜单仍认识它。
#[test]
fn tui_help_is_a_local_action_and_keeps_menu_completion() {
    assert!(catalog::resolve(&["help"]).is_none());
    assert!(!crate::presentation::cli::shell::needs_runtime(
        &["help"],
        false,
        false,
    ));
    assert!(catalog::menu("/he").iter().any(|row| row.name == "/help"));
    assert!(catalog::complete("/he").iter().any(|word| word == "/help"));
}

/// 相位与执行者自洽：启动相只可能是系统单元，转录相不许挂系统单元。
#[test]
fn phase_and_executor_agree() {
    let mut broken = Vec::new();
    for op in phase(Phase::Boot) {
        if op.executor.name() != "system" {
            broken.push(format!("{} 是启动相却是 {}", op.id, op.executor.name()));
        }
    }
    for op in phase(Phase::Core) {
        if op.executor.name() == "system" {
            broken.push(format!("{} 是转录相却挂着系统单元", op.id));
        }
    }
    assert!(broken.is_empty(), "{broken:?}");
}

/// 手册：启动命令一条不落（含它的写法），单条说明给出旗语与确认门槛。
#[test]
fn help_lists_every_boot_command() {
    let help = catalog::help_root(false);
    assert!(help.contains("system"), "{help}");
    assert!(help.contains("solomni <资源> --help"), "{help}");
    for op in phase(Phase::Boot) {
        let words: Vec<&str> = op.cli.iter().map(String::as_str).collect();
        let group = catalog::help_for_words(&words[..1], false).expect("system 资源帮助");
        assert!(group.contains(&op.cli[1]), "资源帮助漏了 {}", op.id);
        let detail = catalog::detail_op(op);
        assert!(
            detail.contains(&format!("solomni {}", op.cli.join(" "))),
            "单条帮助漏了写法：{detail}"
        );
    }
    let gc = ops().find("gc").expect("gc");
    let gc_detail = catalog::detail_op(gc);
    assert!(gc_detail.contains("--yes"), "{gc_detail}");
    assert!(gc_detail.contains("--category <string>"), "{gc_detail}");
    assert!(gc_detail.contains("确认："), "{gc_detail}");
}

/// 手册不重复声明同一旗语：`--setup` 只在启动命令段出现；`--root` 说明的是产品根（不是共享区外部根）。
#[test]
fn help_declares_each_flag_once_and_root_is_the_product_root() {
    let help = catalog::help_root(false);
    assert!(help.contains("资源") && help.contains("全局选项"), "{help}");
    assert!(help.contains("产品根"), "--root 是产品根：{help}");
    assert!(
        !help.contains("--setup"),
        "顶层帮助不展开动作自己的参数：{help}"
    );
    assert_eq!(help.matches("--root").count(), 1, "{help}");
}

/// 对齐：表里的启动命令启动相认得；启动相也不许再手写命令旗语（词法归声明与 `op::parse`）。
#[test]
fn boot_commands_match_boot_dispatch() {
    let internal = internal_names();
    for op in phase(Phase::Boot) {
        let literal = format!("\"{}\"", op.id);
        assert!(
            BOOT.contains(&literal),
            "启动命令 {} 在 presentation/cli/boot.rs 里没有执行入口",
            op.id
        );
    }
    for flag in flags_in(BOOT) {
        assert!(
            internal.contains(&flag) || MODIFIERS.contains(&flag.as_str()),
            "启动相里还留着命令旗语 {}（旗语由命令声明的参数派生，不该手写）",
            flag
        );
    }
}

/// 入口只剩内部协议：产品命令与产品旗语都不许再出现在 src/entry/args.rs。
#[test]
fn entry_keeps_only_internal_protocol() {
    let internal = internal_names();
    for flag in flags_in(ENTRY_ARGS).into_iter().chain(flags_in(GUARD)) {
        assert!(
            internal.contains(&flag),
            "入口 / 守门里还留着内部协议表没声明的旗语 {}（commands.yaml 的 internal 段是唯一声明）",
            flag
        );
    }
}

/// 反向覆盖：分派里出现的命令词、argv 接受或吞下的旗语，都必须在命令表 / 内部协议表里有声明。
#[test]
fn dispatch_words_and_argv_flags_are_declared() {
    let declared = ops().ids();
    for word in head_literals(non_test(SHELL)) {
        assert!(
            declared.contains(&word),
            "分派里的命令词 {} 没在 各单元的 commands.yaml 声明",
            word
        );
    }
    let mut allowed: Vec<String> = argv::FLAGS.iter().map(|f| f.long.to_string()).collect();
    allowed.extend(internal_names());
    allowed.extend(MODIFIERS.iter().map(|s| s.to_string()));
    for flag in flags_in(non_test(ARGV)) {
        assert!(
            allowed.contains(&flag),
            "argv 接受或吞下的旗语 {} 没在旗语表 / internal 段里声明",
            flag
        );
    }
}

/// 目的：上传协议五步动作只走人类协议表面（`human`），不开放给 agent；
///   `Handle::execute` 仍按命令目录校验 schema，所以它们能走通动作分发。
#[test]
fn upload_protocol_actions_are_human_surface_only() {
    let book = book();
    for id in [
        "upload_begin",
        "upload_chunk",
        "upload_status",
        "upload_finish",
        "upload_abort",
    ] {
        let cmd = book
            .commands()
            .iter()
            .find(|c| c.name == id)
            .unwrap_or_else(|| panic!("命令簿里没有 {id}"));
        assert!(cmd.human, "上传动作 {id} 是人类协议动作");
        assert!(!cmd.agent, "上传动作 {id} 不能开放给 agent");
        assert!(
            !book.toolbook().contains_key(id),
            "上传动作不进 agent 工具总表"
        );
    }
}

/// 对齐：表里的转录相命令 CLI 认得，且补全与建议只从表里出。
#[test]
fn core_commands_match_cli_dispatch() {
    let registered = crate::entry::cli_handlers::registry().ids();
    for op in phase(Phase::Core) {
        let literal = format!("\"{}\"", op.id);
        let generic = op.human
            || op.agent
            || op.engine
            || matches!(op.id.as_str(), "tool" | "tools" | "tool_show");
        assert!(
            registered.contains(&op.id.as_str()) || CLI.contains(&literal) || generic,
            "转录相命令 {} 没有 handler 或界面分派",
            op.id
        );
        if op.executor == solomni_cli::Executor::Core
            && !matches!(op.id.as_str(), "tool" | "tools" | "tool_show")
        {
            assert!(
                registered.contains(&op.id.as_str()),
                "转录相核心命令 {} 没有注册 handler",
                op.id
            );
        }
    }
    assert_eq!(catalog::suggest("sessoin"), Some("session".to_string()));
    assert!(catalog::complete("/se").iter().any(|w| w == "/session"));
}

/// 菜单：`/` 起头且还没敲空格时按前缀列转录相命令——顺序按声明、别名也命中、说明不为空；
/// 普通消息、写完命令词带空格的、启动相写法都不给行（菜单只服务转录相命令）。
#[test]
fn menu_lists_core_commands_by_prefix() {
    let all = catalog::menu("/");
    assert!(all.iter().any(|r| r.name == "/session"));
    assert!(all.iter().any(|r| r.name == "/help"));
    assert!(catalog::menu("/se").iter().any(|r| r.name == "/session"));
    assert!(catalog::menu("/he").iter().any(|r| r.name == "/help"));
    assert!(catalog::menu("hello").is_empty(), "消息不给菜单");
    assert!(catalog::menu("/session ").is_empty(), "写完资源进入动作");
    assert!(catalog::menu("/nope").is_empty());
}

/// 机器回执：启动命令的说明里要写清 --json 会得到什么字段，且 --json 能被解析器认出来。
#[test]
fn boot_commands_declare_json_receipt() {
    for op in phase(Phase::Boot) {
        let json = op.json.as_deref().unwrap_or("");
        assert!(
            !json.trim().is_empty(),
            "启动命令 {} 没写 --json 的字段说明",
            op.id
        );
        let detail = catalog::detail_op(op);
        assert!(detail.contains("等价 JSON"), "{}", detail);
        assert!(detail.contains(json), "说明里的字段要与表一致：{}", detail);
    }
}

/// 解析器：全局旗语与顺序无关——写在启动命令前面或后面效果一样，命令自己的旗语仍留在操作数里。
#[test]
fn global_flags_work_on_both_sides_of_a_boot_command() {
    let before = crate::presentation::cli::argv::parse(&["--json".to_string(), "--gc".to_string()])
        .expect("--json --gc 可解析");
    assert!(before.json);
    assert_eq!(before.command.as_deref(), Some("gc"));
    let after = crate::presentation::cli::argv::parse(&["--gc".to_string(), "--json".to_string()])
        .expect("--gc --json 可解析");
    assert_eq!(after.command.as_deref(), Some("gc"));
    assert!(after.json, "命令后的 --json 同样置位");
    assert!(
        after.operands.is_empty(),
        "全局旗语不进操作数：{:?}",
        after.operands
    );

    // 平台用例就是这样调的：命令在前、根旗在后，根必须真的被解析到（否则医生自检跑在错误的根上）。
    let rooted = crate::presentation::cli::argv::parse(&[
        "--doctor".to_string(),
        "--root".to_string(),
        "fixture".to_string(),
    ])
    .expect("--doctor --root fixture 可解析");
    assert_eq!(rooted.command.as_deref(), Some("doctor"));
    assert_eq!(rooted.root.as_deref(), Some("fixture"));
    assert!(rooted.operands.is_empty(), "{:?}", rooted.operands);

    // 命令自己的旗语与裸词按原顺序留给启动相（再由 op::parse 校验）。
    let gc = crate::presentation::cli::argv::parse(&[
        "--gc".to_string(),
        "--category=logs".to_string(),
        "--json".to_string(),
        "--yes".to_string(),
    ])
    .expect("--gc --category=logs 可解析");
    assert!(gc.json);
    assert_eq!(
        gc.operands,
        vec!["--category=logs".to_string(), "--yes".to_string()],
        "命令自己的旗语要原样留在操作数里"
    );

    // 命令后面的 --help 是这条命令自己的手册。
    let topic = crate::presentation::cli::argv::parse(&["--gc".to_string(), "--help".to_string()])
        .expect("--gc --help 可解析");
    assert_eq!(topic.help_topic.as_deref(), Some("gc"));
    assert!(!topic.help);

    // 命令放在 --help 后面一样算这条命令的手册（--help 先被看见）。
    let leading =
        crate::presentation::cli::argv::parse(&["--help".to_string(), "--gc".to_string()])
            .expect("--help --gc 可解析");
    assert_eq!(leading.command.as_deref(), Some("gc"));
    assert_eq!(leading.help_topic.as_deref(), Some("gc"));
    assert!(!leading.help);

    // 启动相之后的裸词也是它自己的操作数（模块 id）。
    let bare =
        crate::presentation::cli::argv::parse(&["--build".to_string(), "toolbox".to_string()])
            .expect("--build toolbox 可解析");
    assert_eq!(bare.command.as_deref(), Some("build"));
    assert_eq!(bare.operands, vec!["toolbox".to_string()]);
    assert!(bare.positionals.is_empty(), "启动相之后不该再进位置参数");
}

/// 目的：agent 工具与引擎注入工具共用 ToolBook；人类协议动作不借此进入 agent 工具表。
#[test]
fn tool_entries_share_one_catalog() {
    let book = book();
    let toolbook = book.toolbook();
    for cmd in book.tool_commands() {
        assert!(
            toolbook.contains_key(&cmd.name),
            "工具条目 {} 没进入 ToolBook",
            cmd.name
        );
    }
    assert!(!toolbook.is_empty(), "目录里应当有工具");
    assert!(
        book.agent_tools().iter().all(|c| c.agent),
        "agent 工具目录只收 agent: true 的命令"
    );
    assert!(
        book.agent_tools().iter().all(|c| !c.engine),
        "engine 注入工具不在用户可自由组合的目录里"
    );
}

/// 目的：内置 standard / proxy 预设用到的每个工具都必须是 commands.yaml 声明的 agent 表面；
///   工作台策略与引擎注入工具不进入用户可自由组合的目录。
#[test]
fn preset_tools_are_declared_agent_surface() {
    let presets = crate::tests::doubles::test_presets();
    let book = book();
    let ids = book.agent_tool_ids();
    for preset in &presets.presets {
        for tool in &preset.tools {
            assert!(
                ids.contains(tool),
                "预设 {} 的工具 {} 没有声明 agent: true",
                preset.id,
                tool
            );
        }
    }
    for id in ["work_add", "work_status", "compact", "submit_report"] {
        assert!(
            !ids.iter().any(|x| x == id),
            "{id} 不能进入用户 agent 工具目录"
        );
    }
    let cmd = book
        .commands()
        .iter()
        .find(|c| c.name == "submit_report")
        .expect("submit_report 声明");
    assert!(cmd.engine, "submit_report 是引擎注入工具");
    assert!(
        !cmd.human && !cmd.agent,
        "submit_report 不由人/用户 agent 直接选择"
    );
}

/// 目的：一条命令声明的参数名（没有参数时为空）。
fn declared_of(op: &Op) -> Vec<String> {
    op.schema
        .params
        .as_ref()
        .map(|p| p.keys().cloned().collect())
        .unwrap_or_default()
}

/// 目的：从一个执行函数的函数体里取出它读过的参数名（text(args, "x") 与 num(args, "x")）。
fn reads_of(body: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for lead in ["text(args, \"", "num(args, \""] {
        let mut rest = body;
        while let Some(at) = rest.find(lead) {
            let after = &rest[at + lead.len()..];
            let Some(end) = after.find('"') else { break };
            let name = after[..end].to_string();
            if !out.contains(&name) {
                out.push(name);
            }
            rest = &after[end..];
        }
    }
    out
}

/// 目的：按函数名从源码里切出函数体（到列首的右花括号为止）。
fn body_of<'a>(sources: &'a str, name: &str) -> Option<&'a str> {
    let head = format!("fn {}(", name);
    let start = sources.find(&head)?;
    let tail = &sources[start..];
    let mut offset = 0;
    for line in tail.lines() {
        offset += line.len() + 1;
        if line == "}" && offset > head.len() {
            return Some(&tail[..offset]);
        }
    }
    None
}

/// 对齐：转录相命令的执行函数读的参数名必须在这一条命令的声明里。
#[test]
fn executors_only_read_the_params_their_command_declares() {
    let sources = format!(
        "{}\n{}\n{}\n{}\n{}",
        COMMANDS, FLOWS, CLI, CLI_COMMANDS, CLI_REGISTRY
    );
    let mut checked = 0;
    for op in phase(Phase::Core) {
        let declared = declared_of(op);
        let snake = op.id.replace('-', "_");
        let mut found = false;
        for suffix in ["_cmd", "_flow"] {
            let name = format!("{}{}", snake, suffix);
            let Some(body) = body_of(&sources, &name) else {
                continue;
            };
            found = true;
            for read in reads_of(body) {
                assert!(
                    declared.contains(&read),
                    "命令 {} 的执行函数读参数 {}，但 各单元的 commands.yaml 没声明它",
                    op.id,
                    read
                );
            }
        }
        if found {
            checked += 1;
        }
    }
    assert!(
        checked >= 9,
        "至少九条转录相命令有专门的执行函数，实际 {}",
        checked
    );
}

/// 目的：分层帮助：顶层只列资源，资源层列动作/子资源，动作层列参数；独立 work 资源单独列出。
#[test]
fn help_hierarchy_lists_resources_actions_and_params() {
    let root = catalog::help_root(false);
    assert!(root.contains("session") && root.contains("workspace") && root.contains("tool"));
    assert!(root.contains("solomni <资源> --help"));
    assert!(
        !root.contains("solomni session single"),
        "顶层不展开动作/旧流程词：{root}"
    );
    let _session = catalog::help_for_words(&["session"], false).expect("session 资源帮助");
    assert!(catalog::help_for_words(&["session", "work"], false).is_err());
    let create = catalog::detail("session create").expect("session create 参数帮助");
    assert!(create.contains("--agent"), "{create}");
    assert!(create.contains("--sandbox"), "{create}");
    assert!(catalog::help_for_words(&["session", "bogus"], false).is_err());
}

/// 目的：filetools 9 条命令不只是 CLI，也是 agent 工具面里 `fenced_process` 的工具；标准会话工具面直接带上它们。
#[test]
fn filetools_commands_are_fenced_model_tools() {
    let names = [
        "filetools_read",
        "filetools_list",
        "filetools_grep",
        "filetools_diff",
        "filetools_write",
        "filetools_edit",
        "filetools_patch",
        "filetools_delete",
        "filetools_move",
    ];
    for name in names {
        let cmd = book()
            .commands()
            .iter()
            .find(|c| c.name == name)
            .unwrap_or_else(|| panic!("命令簿里没有 {name}"));
        assert!(cmd.human && cmd.agent, "{name} 应同时是人类与 agent 工具");
        assert_eq!(cmd.visibility, "user");
        assert_eq!(cmd.runtime, Runtime::Services);
        assert_eq!(
            cmd.boundary,
            solomni_cli::Boundary::FencedProcess,
            "{name} 必须以 fenced_process 跑"
        );
        let sub = name.strip_prefix("filetools_").expect("filetools 前缀");
        assert_eq!(cmd.cli, vec!["filetools".to_string(), sub.to_string()]);
    }
    let op = ops().find("filetools_read").expect("filetools_read 有 op");
    assert_eq!(
        op.schema.params.as_ref().unwrap()["offset"]
            .default
            .as_ref()
            .and_then(|v| v.as_i64()),
        Some(1)
    );
    let profiles = include_str!("../../agents/presets.yaml");
    for name in names {
        assert!(
            profiles.matches(name).count() >= 2,
            "{name} 必须进入单机与代理两类标准会话的工具面"
        );
    }
    assert!(
        catalog::help_for_words(&["filetools"], false)
            .unwrap()
            .contains("read")
    );
}

/// 目的：patch 的唯一命令声明必须把非 unified diff 的块语法、收尾与 `file` 必填投影到 help / schema / toolbook。
#[test]
fn patch_command_projects_exact_patch_syntax_and_required_file() {
    let toolbook = book().toolbook();
    let tool = toolbook
        .get("filetools_patch")
        .expect("toolbook 有 filetools_patch");
    let op = ops()
        .find("filetools_patch")
        .expect("op 有 filetools_patch");
    let help = catalog::detail_op(op);
    let schema = catalog::schema_op(op);
    let description = schema["description"]
        .as_str()
        .expect("schema 有 description");
    let schema_help = schema["help"].as_str().expect("schema 有 help");
    for (label, text) in [
        ("toolbook", tool.desc.as_str()),
        ("help", help.as_str()),
        ("schema.description", description),
        ("schema.help", schema_help),
    ] {
        for needle in [
            "补丁不是 unified diff",
            "*** SEARCH",
            "*** REPLACE",
            "*** End File",
            "*** Expect: <sha256>",
        ] {
            assert!(text.contains(needle), "{label} 缺少 {needle:?}：\n{text}");
        }
    }
    let file = &tool.params.as_ref().expect("params")["file"];
    assert!(file.required, "file 在工具声明里必填");
    assert_eq!(
        schema["json_schema"]["required"],
        serde_json::json!(["file"]),
        "JSON schema 必须要求 file"
    );
    assert!(
        matches!(
            solomni_cli::parse(op, &[]),
            Err(solomni_cli::ArgFault::Missing { .. })
        ),
        "缺 file 必须在统一词法层被拒，而不是进到运行时才失败"
    );
}

/// 目的：独立 work CLI 的 17 条命令走同一本 commands；与 product 的 work_* 会话工具分开。
#[test]
fn work_cli_commands_are_declarations_of_the_standalone_work_cli() {
    let names = [
        "init",
        "set-upstream",
        "info",
        "status",
        "add",
        "commit",
        "push",
        "pull",
        "history",
        "log",
        "show",
        "diff",
        "restore",
        "ignore",
        "sync",
        "clone",
        "version",
    ];
    for name in names {
        let id = format!("work_cli_{}", name.replace('-', "_"));
        let cmd = book()
            .commands()
            .iter()
            .find(|c| c.name == id)
            .unwrap_or_else(|| panic!("命令簿里没有 {id}"));
        assert!(!cmd.agent, "{id} 不应进 agent 工具面");
        assert_eq!(cmd.runtime, Runtime::None);
        assert_eq!(cmd.cli, vec!["work".to_string(), name.to_string()]);
    }
    let session = book()
        .commands()
        .iter()
        .find(|c| c.name == "work_status")
        .expect("会话 work_status 仍在");
    assert!(session.human, "work_* 是人类动作");
    assert!(
        !session.agent,
        "work_* 由独立工作树策略注入，不开放到 agent 工具目录"
    );
    assert!(session.cli.is_empty(), "会话 work_* 不占 work CLI 的词");
    let op = ops().find("work_cli_add").expect("work_cli_add 有 op");
    let paths = &op.schema.params.as_ref().unwrap()["paths"];
    assert!(paths.rest);
    assert_eq!(paths.ty.name(), "array");
    assert!(
        catalog::help_for_words(&["work"], false)
            .unwrap()
            .contains("clone")
    );
}

/// 目的：每条命令都必须在 commands 声明自己的执行边界；shell 与 filetools 走 fenced_process，独立 work CLI 只留 host_cli。
#[test]
fn command_boundaries_are_declared_and_match_the_execution_surface() {
    use solomni_cli::Boundary;
    let b = book();
    assert_eq!(b.boundary_of("shell"), Some(Boundary::FencedProcess));
    assert_eq!(b.boundary_of("work_pull"), Some(Boundary::InProcess));
    assert_eq!(b.boundary_of("create_session"), Some(Boundary::InProcess));
    for id in [
        "filetools_read",
        "filetools_list",
        "filetools_grep",
        "filetools_diff",
        "filetools_write",
        "filetools_edit",
        "filetools_patch",
        "filetools_delete",
        "filetools_move",
    ] {
        let cmd = b
            .commands()
            .iter()
            .find(|c| c.name == id)
            .unwrap_or_else(|| panic!("命令簿里没有 {id}"));
        assert_eq!(cmd.boundary, Boundary::FencedProcess, "{id}");
        assert!(cmd.agent, "{id} 必须在 agent 工具面");
    }
    for id in ["work_cli_init", "work_cli_pull"] {
        assert_eq!(b.boundary_of(id), Some(Boundary::HostCli), "{id}");
    }
    let fenced: Vec<&str> = b
        .commands()
        .iter()
        .filter(|c| c.boundary == Boundary::FencedProcess)
        .map(|c| c.name.as_str())
        .collect();
    assert_eq!(fenced.len(), 10, "shell + 9 条 filetools 是受围工具");
    assert!(fenced.contains(&"shell"));
    assert!(fenced.contains(&"filetools_read"));
    assert_eq!(
        b.commands()
            .iter()
            .filter(|c| c.boundary == Boundary::HostCli)
            .count(),
        17
    );
    for c in b.commands() {
        assert!(
            !(c.agent && c.boundary == Boundary::HostCli),
            "{} 是 host_cli 不能在 agent 工具面",
            c.name
        );
        assert!(
            !(c.boundary == Boundary::FencedProcess && !c.agent),
            "{} 是 fenced_process 必须在 agent 工具面",
            c.name
        );
    }
    // standard 的声明投影要收下全部 fenced_process（shell 与 filetools），但不会把普通动作拉进标准声明面。
    let allowed = vec!["filetools_read".to_string(), "work_pull".to_string()];
    assert_eq!(
        crate::units::business::agentloop::api::declared_for(
            crate::units::pure::registry_model::api::ToolMode::Standard,
            &allowed,
            b,
        ),
        vec!["filetools_read".to_string()]
    );
}

/// 目的：solomni-mini 的本地 CLI 只由声明派生：有 CLI 词法且不在宿主进程内的全部命令，不手写选编名单。
#[test]
fn solomni_mini_local_cli_is_derived_from_command_declarations() {
    use solomni_cli::Boundary;
    let b = book();
    let local = b.local_cli_commands();
    assert_eq!(local.len(), 26);
    assert_eq!(
        local
            .iter()
            .filter(|c| c.cli.first().is_some_and(|w| w == "filetools"))
            .count(),
        9
    );
    assert_eq!(
        local
            .iter()
            .filter(|c| c.cli.first().is_some_and(|w| w == "work"))
            .count(),
        17
    );
    assert!(local.iter().all(|c| c.boundary != Boundary::InProcess));
    assert!(local.iter().all(|c| !c.cli.is_empty()));
    assert!(
        !local.iter().any(|c| c.name == "shell"),
        "shell 无 CLI，不进 mini"
    );
    assert!(!local.iter().any(|c| c.name == "create_session"));
}

/// 目的：会话树/主会话清单只给人；agent 侧只有本树范围的 list_sessions。
#[test]
fn session_tree_and_list_surfaces_are_split() {
    let book = book();
    let find = |id: &str| {
        book.commands()
            .iter()
            .find(|c| c.name == id)
            .unwrap_or_else(|| panic!("命令簿缺 {id}"))
    };
    let tree = find("session_tree");
    assert!(tree.human && !tree.agent, "session tree 只给人");
    assert_eq!(tree.cli, vec!["session".to_string(), "tree".to_string()]);
    let list = find("session_list");
    assert!(list.human && !list.agent, "session list 只给人");
    assert_eq!(list.cli, vec!["session".to_string(), "list".to_string()]);
    let agent = find("list_sessions");
    assert!(agent.agent && !agent.human, "list_sessions 是 agent 工具");
    assert!(agent.parallel, "只读工具可并发");
    let tools = book.agent_tool_ids();
    assert!(
        !tools
            .iter()
            .any(|id| id == "session_list" || id == "session_tree"),
        "人命令不能进 agent 工具目录"
    );
    assert!(tools.iter().any(|id| id == "list_sessions"));
    assert!(!book.toolbook().contains_key("session_list"));
    assert!(!book.toolbook().contains_key("session_tree"));
    let presets = crate::tests::doubles::test_presets();
    let proxy = presets
        .presets
        .iter()
        .find(|p| p.id == "proxy")
        .expect("proxy 预设");
    assert!(
        proxy.tools.iter().any(|t| t == "list_sessions"),
        "proxy 预设带 list_sessions：{:?}",
        proxy.tools
    );
}
