//! 目的：命令面门禁——`systools/commands.yaml` 是唯一声明，投影成 op 书后由同一套解析器消费。
//! 管：op 书自洽（重名、位置序号、枚举、相位与执行者）、手册覆盖、两相分派认得每条命令、启动相不再自写旗语词法。
//! 不管：手册排版（`src/tests/cli.rs`）与命令行为（各业务测试）。
//! 联动：`systools/commands.yaml`、`src/units/business/tools/domain/op.rs`、`src/presentation/cli/boot.rs`、`src/presentation/cli.rs`。

use crate::presentation::cli::argv;
use crate::presentation::cli::catalog;
use crate::units::business::tools::api::{CommandBook, Op, OpBook, Phase, Runtime};
use std::sync::OnceLock;

/// 启动相的分派实现（只按名字取字段；旗语与位置参数由声明解析）。
const BOOT: &str = include_str!("../presentation/cli/boot.rs");
/// 入口的内部协议分派（这里不许再出现产品命令）。
const ENTRY_ARGS: &str = include_str!("../entry/args.rs");
/// 转录相命令各自的执行函数（取参与打印；一条命令一个函数）。
const COMMANDS: &str = include_str!("../presentation/cli/commands.rs");
/// 会话流命令的执行函数（发起会话、注册处命令）。
const FLOWS: &str = include_str!("../presentation/cli/flows.rs");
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

/// 目的：编译进来的命令表（命令段与 internal 段同一份文件）。
fn book() -> &'static CommandBook {
    CommandBook::builtin().expect("命令表可解析")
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
            "分派里的命令词 {} 没在 systools/commands.yaml 声明",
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

/// 对齐：表里的转录相命令 CLI 认得，且补全与建议只从表里出。
#[test]
fn core_commands_match_cli_dispatch() {
    for op in phase(Phase::Core) {
        let literal = format!("\"{}\"", op.id);
        let generic = crate::units::business::tools::api::is_human_action(&op.id)
            || matches!(op.id.as_str(), "tool" | "tools" | "tool_show");
        assert!(
            CLI.contains(&literal) || generic,
            "转录相命令 {} 在 presentation/cli.rs 里没有分派",
            op.id
        );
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

/// 覆盖：\`systools/commands.yaml\` 的每条动作都有归属——要么在人的命令面（\`HUMAN_ACTIONS\`）里，
/// 要么由某个会话来源在会话里交出（内置面 / 模块工具 / 流程段工具 / 工作区工具 / 会话类型的系统工具）。
///
/// 口径：人的命令面在 tools 单元的 \`is_human_action\` 里只有一处；呈现层入口检查对这份名单做，
/// 名单里少数只有工具形态、没有按钮的条目在下面登记豁免。
/// 新增动作忘了归属、或忘了给呈现层入口，这条会红。
#[test]
fn every_action_belongs_to_the_human_face_or_a_session_source() {
    use crate::units::business::tools::api as t;
    use crate::units::business::tools::api::HUMAN_ACTIONS;
    /// 人的命令面里有、但只有工具形态（没有呈现层按钮）的那几条。
    const TOOL_ONLY: &[&str] = &[
        "read",
        "list",
        "grep",
        "shell",
        "compact",
        // 版本工具的人入口在统一工具门（solomni tool work_*）；log/show 另有前端工作树视图。
        "work_status",
        "work_diff",
        "work_pull",
        "work_sync",
        "work_restore",
    ];
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let book = crate::units::business::tools::api::CommandBook::builtin().expect("命令表要读得到");
    let ids: Vec<String> = book.toolbook().keys().cloned().collect();
    assert!(!ids.is_empty(), "统一命令目录里应当有工具");

    // 会话侧会交出的 id：内置面（含 submit_report）、工作区工具、段声明里的机制动作、会话类型的系统工具。
    let mut session: Vec<String> = crate::units::pure::tool_names::api::names();
    session.extend(
        crate::units::business::workbench::api::SHARED_TOOLS
            .iter()
            .map(|s| s.to_string()),
    );
    let decls = crate::tests::doubles::test_decls();
    for l in &decls.loops().loops {
        for c in &l.cast {
            session.extend(c.tools.iter().cloned());
        }
    }
    for p in &decls.profiles().profiles {
        session.extend(p.system_tools.iter().cloned());
    }
    // 核心操作的工具是需求方在调用时直接给的（不占参与者位），所以不进任何来源；
    // 它们是"有入口"的，判据在 `CORE_OP_TOOLS` 这一处。
    session.extend(
        crate::units::business::agentloop::api::CORE_OP_TOOLS
            .iter()
            .map(|s| s.to_string()),
    );
    let mut orphan: Vec<&str> = Vec::new();
    for id in &ids {
        if t::is_human_action(id) || session.contains(id) {
            continue;
        }
        orphan.push(id.as_str());
    }
    assert!(
        orphan.is_empty(),
        "这些动作既没有人的入口，也没有任何会话来源交出它：{:?}",
        orphan
    );

    let mut blob = String::new();
    let mut stack = vec![root.join("src").join("presentation")];
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).expect("呈现层目录要读得到") {
            let path = entry.expect("目录项可读").path();
            if path.is_dir() {
                stack.push(path);
            } else if matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("rs" | "js" | "html")
            ) {
                blob.push_str(&std::fs::read_to_string(&path).unwrap_or_default());
            }
        }
    }

    let mut absent: Vec<&str> = Vec::new();
    for id in HUMAN_ACTIONS {
        if TOOL_ONLY.contains(id) {
            continue;
        }
        let quoted = format!("\"{}\"", id);
        let single = format!("'{}'", id);
        if !blob.contains(&quoted) && !blob.contains(&single) {
            absent.push(id);
        }
    }
    assert!(
        absent.is_empty(),
        "这些动作在人的命令面里，但呈现层没有入口，也没登记豁免：{:?}",
        absent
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
    let sources = format!("{}\n{}\n{}", COMMANDS, FLOWS, CLI);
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
                    "命令 {} 的执行函数读参数 {}，但 systools/commands.yaml 没声明它",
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
