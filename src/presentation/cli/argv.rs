//! 目的：命令行旗语的唯一解析器——`--x v` 与 `--x=v` 等价，未知旗语报错并给最近建议。
//! 管：用户可见旗语（根 / Web / 端口 / 纯文本 / 帮助 / 版本）的取值与校验、位置参数收集。
//! 不管：根目录怎么规范化、各模式怎么执行（entry 与 main）、命令怎么分发（cli.rs）。
//! 联动：`src/main.rs` 取根之前解析一次；手册文案取这里的旗语表（`catalog::help_text`）。

use crate::units::business::tools::api::Phase;

/// 目的：一个用户可见旗语的规格：手册与解析共用同一份定义。
pub(crate) struct Flag {
    pub(crate) long: &'static str,
    pub(crate) short: Option<&'static str>,
    pub(crate) value: Option<&'static str>,
    pub(crate) desc: &'static str,
    pub(crate) hidden: bool,
}

/// 目的：用户可见旗语表：解析、`--help` 与手册都只认这一份。
pub(crate) const FLAGS: &[Flag] = &[
    Flag {
        long: "--root",
        short: None,
        value: Some("dir"),
        desc: "产品根（数据、日志与工作区都在它下面），默认当前目录；不是工作区的外部根",
        hidden: false,
    },
    Flag {
        long: "--web",
        short: None,
        value: None,
        desc: "直接进 Web 转录中心（只绑 127.0.0.1）",
        hidden: false,
    },
    Flag {
        long: "--port",
        short: None,
        value: Some("n"),
        desc: "Web 监听端口，默认 3081",
        hidden: false,
    },
    Flag {
        long: "--plain",
        short: None,
        value: None,
        desc: "关闭颜色、边框与动画，纯文本输出（也可用 NO_COLOR）",
        hidden: false,
    },
    Flag {
        long: "--no-anim",
        short: None,
        value: None,
        desc: "生成态只画静态帧，不轮流刷 spinner（录屏、慢终端）",
        hidden: false,
    },
    Flag {
        long: "--verbose",
        short: None,
        value: None,
        desc: "终端也显示 info 与 debug 诊断（默认只显示 warning 与 error；日志文件始终全量）",
        hidden: false,
    },
    Flag {
        long: "--no-workspace",
        short: None,
        value: None,
        desc: "不把启动目录当外部根：这次新建的工作区的共享区用产品内 work/",
        hidden: false,
    },
    Flag {
        long: "--no-version-control",
        short: None,
        value: None,
        desc: "这次启动的会话不建版本控制（工作台 plain）：没有提交、回档与留档",
        hidden: false,
    },
    Flag {
        long: "--sandbox",
        short: None,
        value: Some("id"),
        desc: "这次启动的会话用哪个执行环境（host / none / vm）：创建会话必须显式选，省略会拒绝",
        hidden: false,
    },
    Flag {
        long: "--no-sandbox",
        short: None,
        value: None,
        desc: "这次启动的会话不套沙箱（等价 --sandbox none，会自动确认风险）",
        hidden: false,
    },
    Flag {
        long: "--json",
        short: None,
        value: None,
        desc: "机器可读回执：启动命令的输出改成 JSON（字段见 solomni <命令> --help）",
        hidden: false,
    },
    Flag {
        long: "--schema",
        short: None,
        value: None,
        desc: "只输出这条命令的结构化参数契约（JSON），不执行",
        hidden: false,
    },
    Flag {
        long: "--help",
        short: Some("-h"),
        value: None,
        desc: "打印本手册；`--help --all` 连内部旗语一起列",
        hidden: false,
    },
    Flag {
        long: "--version",
        short: Some("-v"),
        value: None,
        desc: "打印版本与构建档位",
        hidden: false,
    },
];

/// 目的：内部协议旗语——只给测试、探针与守门子进程用，不进取值解析，原样留给入口扫描。
/// 约束：产品命令（`--doctor` / `--gc` 等）不在这里：它们声明在 `各单元的 commands.yaml`，由表识别。
const OPAQUE: &[&str] = &[
    "--proc-watchdog",
    "--fence-run",
    "--https-check",
    "--build-guest-image",
    "--build-guest-tools",
    "--check-guest-tools",
    "--install-guest-tools",
    "--unpack",
    "--print-fence-env",
    "--fence-verify",
    "--fence-prepare",
    "--print-routes",
    "--probe-tools",
    "--probe-shape",
];

/// 目的：解析结果：启动形态、根目录与端口，以及无法归类的剩余参数。
#[derive(Debug, Default)]
pub(crate) struct Flags {
    pub(crate) root: Option<String>,
    pub(crate) web: bool,
    pub(crate) port: Option<u16>,
    pub(crate) plain: bool,
    pub(crate) no_anim: bool,
    /// 目的：终端日志阈值降到 debug（默认只显示 warning 与 error）。
    pub(crate) verbose: bool,
    /// 目的：不把启动目录当外部根（新建工作区的共享区沿用产品内 work/）。
    pub(crate) no_workspace: bool,
    /// 目的：这次启动的会话不建版本控制（工作台策略 plain）。
    pub(crate) no_version_control: bool,
    /// 目的：这次启动的会话用哪个执行环境策略（--sandbox <id> / --no-sandbox）。
    pub(crate) sandbox: Option<String>,
    /// 目的：机器可读回执（启动命令按 JSON 输出）。
    pub(crate) json: bool,
    /// 目的：只看结构化命令契约（--schema），不执行。
    pub(crate) schema: bool,
    pub(crate) help: bool,
    pub(crate) version: bool,
    pub(crate) all: bool,
    /// 目的：转录相命令或模块入口的词表（首个词是命令 / 模块 id，其后原样保留，含它自己的旗语）。
    pub(crate) positionals: Vec<String>,
    /// 目的：命中的启动相命令（`各单元的 commands.yaml` 里的 `phase: boot` 条目）的规范名，如 `gc`。
    pub(crate) command: Option<String>,
    /// 目的：这条启动命令自己的参数（含它自己的旗语），原样不动——类型与校验归命令自己。
    pub(crate) operands: Vec<String>,
    /// 目的：`solomni <启动命令> --help` 要看的那条命令（规范名）。
    pub(crate) help_topic: Option<String>,
}

/// 目的：解析 argv（不含程序名）：短旗、长旗、`=值` 与 `--` 分隔都收。
/// 参数：`args` 是程序名之后的参数表。
/// 返回：解析好的旗语；旗语写错时给一句人话（含最近建议）。
/// 约束：全局旗语与顺序无关——`--doctor --root X` 与 `--root X --doctor` 等价；
///   认出启动命令之后，认不出的旗语与裸词都按顺序进 `operands`，由那条命令自己解释。
pub(crate) fn parse(args: &[String]) -> Result<Flags, String> {
    let mut flags = Flags::default();
    let mut i = 0;
    let mut only_positional = false;
    // 已认出的启动相命令：此后只有全局旗语还在这里解析。
    let mut boot: Option<String> = None;
    while i < args.len() {
        let arg = &args[i];
        if only_positional || !arg.starts_with('-') || arg == "-" {
            match boot {
                Some(_) => flags.operands.push(arg.clone()),
                None => flags.positionals.push(arg.clone()),
            }
            i += 1;
            continue;
        }
        if arg == "--" {
            only_positional = true;
            i += 1;
            continue;
        }
        let (name, inline) = match arg.split_once('=') {
            Some((name, value)) => (name, Some(value.to_string())),
            None => (arg.as_str(), None),
        };
        if boot.is_none() {
            if let Some(cmd) = boot_command(name) {
                // 启动相命令：记下名字，剩下的继续按全局旗语解析——命令放在前面不影响 --root 这类旗语；
                // 认不出的旗语留给命令自己（--reset / --category …），类型与校验归启动相。
                boot = Some(cmd.id.clone());
                flags.command = boot.clone();
                // `--help --gc` 也要给这条命令自己的手册。
                if flags.help {
                    flags.help = false;
                    flags.help_topic = boot.clone();
                }
                if let Some(value) = inline {
                    flags.operands.push(value);
                }
                i += 1;
                continue;
            }
            if OPAQUE.contains(&name) {
                // 内部协议模式自己解析整段 argv，这里不再往下列。
                flags.positionals.extend(args[i..].iter().cloned());
                return Ok(flags);
            }
        }
        match name {
            "--root" => flags.root = Some(take(inline, args, &mut i, name)?),
            "--port" => {
                let raw = take(inline, args, &mut i, name)?;
                flags.port =
                    Some(raw.parse::<u16>().map_err(|_| {
                        format!("旗语 --port 要一个 1-65535 的整数，收到「{}」", raw)
                    })?);
            }
            "--web" => {
                no_value(&inline, name)?;
                flags.web = true;
            }
            "--plain" => {
                no_value(&inline, name)?;
                flags.plain = true;
            }
            "--no-anim" => {
                no_value(&inline, name)?;
                flags.no_anim = true;
            }
            "--verbose" => {
                no_value(&inline, name)?;
                flags.verbose = true;
            }
            "--no-workspace" => {
                no_value(&inline, name)?;
                flags.no_workspace = true;
            }
            "--no-version-control" => {
                no_value(&inline, name)?;
                flags.no_version_control = true;
            }
            "--sandbox" => flags.sandbox = Some(take(inline, args, &mut i, name)?),
            "--no-sandbox" => {
                no_value(&inline, name)?;
                flags.sandbox = Some("none".to_string());
            }
            "--json" => {
                no_value(&inline, name)?;
                flags.json = true;
            }
            "--schema" => {
                no_value(&inline, name)?;
                flags.schema = true;
            }
            "--help" | "-h" => {
                no_value(&inline, name)?;
                match &boot {
                    // `solomni --gc --help`：要的是那条命令自己的手册。
                    Some(cmd) => flags.help_topic = Some(cmd.clone()),
                    None => flags.help = true,
                }
            }
            // `--all` 只修饰 `--help`：展开内部协议旗语，单独出现时无副作用。
            // 已经出现命令词时它归那条命令（`help --all` / 启动命令的 `--all`），不再当全局修饰。
            "--all" => {
                no_value(&inline, name)?;
                match (&boot, flags.positionals.is_empty()) {
                    (None, true) => flags.all = true,
                    (Some(_), _) => flags.operands.push(arg.clone()),
                    (None, false) => flags.positionals.push(arg.clone()),
                }
            }
            "--version" | "-v" => {
                no_value(&inline, name)?;
                flags.version = true;
            }
            // 台账维护旗：由 guard 从原始 argv 分派；这里只吃下旗语本身，后面的 `--root` 仍照常解析。
            "--fence-clean"
            | "--fence-clean-local"
            | "--fence-reconcile"
            | "--fence-ledger"
            | "--fence-restore"
            | "--fence-revoke"
            | "--fence-profile-rm" => {}
            // 台账清单的可读版修饰符：由 guard 扫描原始 argv，解析层只吃下。
            "--human" => {}
            // 命令自己的旗语（`--reset` / `--category` / 模块工具的 `--out` …）：原样按顺序交给后面那层，
            // 那里有那条命令的声明，能给出正确的未知旗提示。一个裸词都还没出现时才是真的写错了。
            other => match (&boot, flags.positionals.is_empty()) {
                (Some(_), _) => flags.operands.push(arg.clone()),
                (None, false) => flags.positionals.push(arg.clone()),
                (None, true) => return Err(unknown(other)),
            },
        }
        i += 1;
    }
    Ok(flags)
}

/// 目的：手册里的旗语行：一条旗语一行（占位符与说明来自同一张表）。
/// 参数：`all` 为真时把内部旗语也列出来。
pub(crate) fn flag_rows(all: bool) -> Vec<String> {
    let mut rows = Vec::new();
    for flag in FLAGS.iter().filter(|f| all || !f.hidden) {
        let spec = match (flag.short, flag.value) {
            (Some(short), Some(value)) => format!("{}, {} <{}>", short, flag.long, value),
            (Some(short), None) => format!("{}, {}", short, flag.long),
            (None, Some(value)) => format!("{} <{}>", flag.long, value),
            (None, None) => flag.long.to_string(),
        };
        rows.push(row(&spec, flag.desc));
    }
    if all {
        rows.push(String::new());
        rows.push("  内部协议（测试、探针与守门子进程用；正常使用不要传）".to_string());
        for flag in super::catalog::internal() {
            rows.push(row(&flag.usage, &flag.brief));
        }
    }
    rows
}

/// 目的：手册里的一行旗语：占位符按显示宽度补齐（说明里的中文按两格算）。
fn row(spec: &str, desc: &str) -> String {
    let mut out = format!("  {}", spec);
    let used = super::width::cols(spec);
    if used < 24 {
        out.push_str(&" ".repeat(24 - used));
    } else {
        out.push_str("  ");
    }
    out.push_str(desc);
    out
}

/// 目的：这条长旗是不是一个**启动相命令**（声明在 `各单元的 commands.yaml`）：是就返回它的声明。
fn boot_command(name: &str) -> Option<&'static crate::units::business::tools::api::Op> {
    super::catalog::boot(name)
}

/// 目的：解析失败时的「未知旗语」文案：编辑距离 ≤2 就给最近的那条建议。
fn unknown(name: &str) -> String {
    match nearest(name) {
        Some(near) => format!(
            "未知旗语 {}；你是不是想用 {}？（--help 看全部旗语）",
            name, near
        ),
        None => format!("未知旗语 {}；--help 看全部旗语", name),
    }
}

/// 目的：最近的一条旗语建议；启动命令也按命令行写法（`--名字`）参与比较——它们不在 FLAGS 里，但确实是旗语。
fn nearest(name: &str) -> Option<String> {
    let mut best: Option<(String, usize)> = None;
    for flag in FLAGS {
        for candidate in std::iter::once(flag.long).chain(flag.short) {
            consider(name, candidate, &mut best);
        }
    }
    for op in super::catalog::ops()
        .ops()
        .iter()
        .filter(|op| op.phase == Phase::Boot)
    {
        consider(name, &format!("--{}", op.id), &mut best);
    }
    best.map(|(name, _)| name)
}

/// 目的：比一条候选：编辑距离 ≤2 且比当前最近更近才替换。
fn consider(word: &str, candidate: &str, best: &mut Option<(String, usize)>) {
    let d = super::distance(word, candidate);
    if d <= 2 && best.as_ref().is_none_or(|(_, bd)| d < *bd) {
        *best = Some((candidate.to_string(), d));
    }
}

fn take(
    inline: Option<String>,
    args: &[String],
    i: &mut usize,
    name: &str,
) -> Result<String, String> {
    if let Some(value) = inline {
        return Ok(value);
    }
    match args.get(*i + 1) {
        Some(value) if !value.starts_with('-') => {
            *i += 1;
            Ok(value.clone())
        }
        _ => Err(format!(
            "旗语 {} 需要一个值（写法：{} <值> 或 {}=<值>）",
            name, name, name
        )),
    }
}

fn no_value(inline: &Option<String>, name: &str) -> Result<(), String> {
    match inline {
        Some(_) => Err(format!("旗语 {} 不带值（布尔开关直接写它本身）", name)),
        None => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(args: &[&str]) -> Result<Flags, String> {
        let argv: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        super::parse(&argv)
    }

    /// 单个 `-` 与 `--` 之后的内容都进位置参数；`--x=` 的空值按空串收下。
    #[test]
    fn positionals_and_empty_values_are_collected() {
        let flags = run(&["-", "--", "--web", "-v"]).expect("合法");
        assert!(!flags.web && !flags.version, "-- 之后不再解析旗语");
        assert_eq!(flags.positionals, vec!["-", "--web", "-v"]);

        let flags = run(&["--root=", "x"]).expect("空值合法");
        assert_eq!(flags.root.as_deref(), Some(""), "空串也是一个值");
        assert_eq!(flags.positionals, vec!["x"]);
    }

    /// 端口只收 1..=65535 的整数：非数字与越界都报错，两种写法等价。
    #[test]
    fn port_must_be_a_u16() {
        assert_eq!(run(&["--port=3081"]).expect("合法端口").port, Some(3081));
        assert_eq!(run(&["--port", "3082"]).expect("空格写法").port, Some(3082));
        let err = run(&["--port=abc"]).expect_err("非数字要报错");
        assert!(err.contains("1-65535") && err.contains("abc"), "{err}");
        let err = run(&["--port=70000"]).expect_err("越界要报错");
        assert!(err.contains("70000"), "{err}");
        let err = run(&["--port="]).expect_err("空值要报错");
        assert!(err.contains("旗语 --port"), "{err}");
    }

    /// 布尔开关不带值：写了 `=值` 就报错；重复写同一个开关没有副作用。
    #[test]
    fn boolean_flags_take_no_value_and_repeat_safely() {
        let flags = run(&["--web", "--web", "--plain", "--plain", "--no-anim"]).expect("合法");
        assert!(flags.web && flags.plain && flags.no_anim);
        assert!(run(&["--verbose"]).expect("终端详述").verbose);
        assert!(
            run(&["--verbose", "--verbose"])
                .expect("重复无副作用")
                .verbose
        );
        assert!(run(&["--verbose=1"]).is_err(), "布尔旗不带值");
        let err = run(&["--plain=1"]).expect_err("布尔旗不带值");
        assert!(err.contains("不带值"), "{err}");
        assert!(run(&["-h"]).expect("短旗").help);
        assert!(run(&["-v"]).expect("短旗").version);
        assert!(run(&["--version"]).expect("长旗").version);
        assert!(run(&["--help", "--all"]).expect("展开内部旗语").all);
        assert!(!run(&["--all"]).expect("单独出现无副作用").help);
    }

    /// `help --all` 在命令行上归 help 命令自己：前面的词不是空时，`--all` 不再是全局修饰。
    #[test]
    fn help_gets_its_own_all_flag_on_the_command_line() {
        let flags = run(&["help", "--all"]).expect("合法");
        assert!(!flags.all, "全局 all 只在它前面还没有词时成立");
        assert_eq!(flags.positionals, vec!["help", "--all"]);
        let flags = run(&["--help", "--all"]).expect("合法");
        assert!(flags.all, "--help --all 仍是全局修饰");
        let flags = run(&["--gc", "--all"]).expect("合法");
        assert!(!flags.all);
        assert_eq!(
            flags.operands,
            vec!["--all"],
            "启动命令后的 --all 归命令自己"
        );
    }

    /// 缺值：后面没有值、或紧跟另一个旗语，都报错，不把旗语当值。
    #[test]
    fn value_flags_report_missing_values() {
        let err = run(&["--root"]).expect_err("缺值");
        assert!(err.contains("需要一个值"), "{err}");
        let err = run(&["--root", "-x"]).expect_err("下一个是旗语，不能当值");
        assert!(err.contains("需要一个值"), "{err}");
        assert_eq!(
            run(&["--root", "work"]).expect("空格写法").root.as_deref(),
            Some("work")
        );
        assert_eq!(
            run(&["--root=work"]).expect("= 写法").root.as_deref(),
            Some("work")
        );
    }

    /// 未知旗语：编辑距离 ≤2 给最近的一条建议（短旗也算），否则只说看手册。
    #[test]
    fn unknown_flags_suggest_or_just_point_at_help() {
        let err = run(&["--por", "1"]).expect_err("拼错");
        assert!(err.contains("你是不是想用 --port"), "{err}");
        let err = run(&["--h"]).expect_err("短旗也算候选");
        assert!(err.contains("你是不是想用 -h"), "{err}");
        let err = run(&["--setu"]).expect_err("启动命令的拼写也在建议里");
        assert!(err.contains("你是不是想用 --setup"), "{err}");
        let err = run(&["--zzzzzz"]).expect_err("差太远");
        assert!(
            err.contains("未知旗语 --zzzzzz") && !err.contains("你是不是想用"),
            "{err}"
        );
    }

    /// 内部协议旗语原样透传：解析器不再往下列，整段 argv 留给入口自己扫。
    #[test]
    fn internal_flags_pass_through_untouched() {
        let flags = run(&["--probe-tools", "--model", "x"]).expect("透传");
        assert_eq!(flags.positionals, vec!["--probe-tools", "--model", "x"]);
        let flags = run(&["--web", "--fence-verify", "--json"]).expect("--fence-* 也透传");
        assert!(flags.web, "前面的旗语照常解析");
        assert_eq!(flags.positionals, vec!["--fence-verify", "--json"]);
    }

    /// 便携维护是命令表里的一条启动命令：写法照命令面走，模式名进它自己的操作数。
    #[test]
    fn setup_is_a_boot_command_with_its_mode_as_an_operand() {
        let flags = run(&["--setup=path"]).expect("等号写法");
        assert_eq!(flags.command.as_deref(), Some("setup"));
        assert_eq!(flags.operands, vec!["path"]);
        let flags = run(&["--setup", "fence"]).expect("空格写法");
        assert_eq!(flags.command.as_deref(), Some("setup"));
        assert_eq!(flags.operands, vec!["fence"]);
        let flags = run(&["--setup", "--root", "work"]).expect("省略值 = 状态");
        assert_eq!(flags.command.as_deref(), Some("setup"));
        assert!(flags.operands.is_empty(), "{:?}", flags.operands);
        assert_eq!(flags.root.as_deref(), Some("work"));
        let flags = run(&["--setup"]).expect("裸写法");
        assert_eq!(flags.command.as_deref(), Some("setup"));
        assert!(flags.operands.is_empty());
    }

    /// 台账维护旗不是 opaque 协议：后面的 `--root` 要照常解析（端到端收尾用 `--fence-clean --root <夹具>`）。
    #[test]
    fn fence_maintenance_flags_keep_parsing_root() {
        let flags = run(&["--fence-clean", "--root", "fixture"]).expect("合法");
        assert_eq!(flags.root.as_deref(), Some("fixture"));
        let flags = run(&["--fence-reconcile", "--root=fixture"]).expect("合法");
        assert_eq!(flags.root.as_deref(), Some("fixture"));
        assert!(
            run(&["--fence-ledger", "--human"]).is_ok(),
            "可读版修饰符要能解析"
        );
    }

    /// 目的：`--no-workspace` 是布尔开关：写一次就关掉「启动目录当共享区的外部根」，带值要报错。
    #[test]
    fn no_workspace_is_a_boolean_switch() {
        assert!(run(&["--no-workspace"]).expect("合法").no_workspace);
        assert!(
            !run(&["--web"]).expect("缺省不关").no_workspace,
            "缺省仍把启动目录当共享区的外部根"
        );
        let err = run(&["--no-workspace=1"]).expect_err("布尔旗不带值");
        assert!(err.contains("不带值"), "{err}");
        assert!(
            flag_rows(false)
                .iter()
                .any(|r| r.starts_with("  --no-workspace ")),
            "手册里要能看见这个开关"
        );
    }

    /// 目的：`--no-version-control` 是布尔开关：写一次就关掉版本控制，带值要报错。
    #[test]
    fn no_version_control_is_a_boolean_switch() {
        assert!(
            run(&["--no-version-control"])
                .expect("合法")
                .no_version_control
        );
        assert!(
            !run(&["--web"]).expect("缺省不关").no_version_control,
            "缺省仍建版本控制"
        );
        let err = run(&["--no-version-control=1"]).expect_err("布尔旗不带值");
        assert!(err.contains("不带值"), "{err}");
        assert!(
            flag_rows(false)
                .iter()
                .any(|r| r.starts_with("  --no-version-control ")),
            "手册里要能看见这个开关"
        );
    }

    /// 目的：`--sandbox` 取一个策略 id，`--no-sandbox` 是它的 none 快捷方式；省略留空（创建时拒绝）。
    #[test]
    fn sandbox_flags_pick_a_policy() {
        assert_eq!(
            run(&["--sandbox", "vm"]).expect("合法").sandbox.as_deref(),
            Some("vm")
        );
        assert_eq!(
            run(&["--no-sandbox"]).expect("合法").sandbox.as_deref(),
            Some("none")
        );
        assert!(
            run(&["--web"]).expect("缺省").sandbox.is_none(),
            "没给旗标就是没选，创建时再拒绝"
        );
        let err = run(&["--sandbox"]).expect_err("缺值");
        assert!(err.contains("需要一个值"), "{err}");
        let err = run(&["--no-sandbox=1"]).expect_err("布尔旗不带值");
        assert!(err.contains("不带值"), "{err}");
        assert!(
            flag_rows(false)
                .iter()
                .any(|r| r.starts_with("  --sandbox <id>")),
            "手册里要能看见这个旗语"
        );
    }

    /// 旗语表：默认只列用户可见的那些，`all` 时连内部协议一起列。
    #[test]
    fn flag_rows_lists_visible_and_internal_flags() {
        let visible = flag_rows(false);
        assert_eq!(visible.len(), FLAGS.iter().filter(|f| !f.hidden).count());
        assert!(visible.iter().any(|r| r.starts_with("  --root <dir>")));
        assert!(visible.iter().any(|r| r.starts_with("  --web ")));
        assert!(visible.iter().any(|r| r.starts_with("  -h, --help ")));
        assert!(!visible.iter().any(|r| r.contains("--probe-tools")));
        let all = flag_rows(true);
        assert!(all.iter().any(|r| r.contains("--probe-tools")));
        assert!(all.iter().any(|r| r.contains("内部协议")));
        assert!(all.len() > visible.len());
    }

    /// 旗语行：占位符不足 24 列按空格补齐，超过就隔两个空格接说明。
    #[test]
    fn row_pads_short_specs_and_separates_long_ones() {
        let short = row("--web", "说明");
        assert!(short.starts_with("  --web "), "{short}");
        assert_eq!(
            crate::presentation::cli::width::cols(&short),
            2 + 24 + 4,
            "短占位符补到 24 列再接说明"
        );
        let long = row("--a-very-long-flag <value>", "说明");
        assert!(
            long.starts_with("  --a-very-long-flag <value>  说明"),
            "{long}"
        );
    }
}
