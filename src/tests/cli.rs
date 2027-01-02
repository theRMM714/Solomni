//! 目的：钉 CLI 前端（传输侧）的输入解析与点名包装契约。
//! 管：会话创建走动作表、逗号与空白分名、空登记处点名引导、等待清单逐行、EOF 停卡。
//! 不管：业务规则：点名归 registry、命名与生成中禁改归 session/runtime、组合语义与动作分发。
//! 联动：`CommandOps::act`、`runtime::create_session`、src/tests/api/ 的对应测试。

use super::doubles::module_of;
use super::ops_with;
use super::prelude::*;
use crate::presentation::cli;
/// 建会话在 CLI 上走**动作表**：同一份声明、同一处授权（未知形态在分发处被拒）。
#[test]
fn cli_session_creation_goes_through_the_action_table() {
    let (_h, faces) = ops_with(vec![module_of("a")], Vec::new());
    faces
        .registry
        .upsert_agent(
            faces.registry.version(),
            "甲",
            &["a".to_string()],
            "",
            "",
            "",
            &[],
        )
        .expect("建 agent");
    let picked = cli::pick_agents(&faces, &["甲".to_string()]).expect("点名");
    let sid = cli::create_session_action(
        &faces,
        cli::SessionAsk {
            name: Some("cli-1"),
            agent: None,
            agents: &picked,
            task: None,
            sandbox: "host".to_string(),
            workspace: None,
            root: None,
            worktree: true,
        },
    )
    .expect("走动作表建会话");
    assert_eq!(sid, "cli-1");
    assert!(
        cli::create_session_action(
            &faces,
            cli::SessionAsk {
                name: None,
                agent: Some("乱来"),
                agents: &[],
                task: None,
                sandbox: "host".to_string(),
                workspace: None,
                root: None,
                worktree: true,
            }
        )
        .is_err(),
        "未知形态在分发处如实拒绝"
    );
}

/// 目的：`--no-version-control` 的选择经动作表落到后端：建出来是共享工作树，配置面如实报出。
#[test]
fn cli_can_create_a_session_without_a_worktree() {
    let (_h, faces) = ops_with(vec![module_of("a")], Vec::new());
    faces
        .registry
        .upsert_agent(
            faces.registry.version(),
            "甲",
            &["a".to_string()],
            "",
            "",
            "",
            &[],
        )
        .expect("建 agent");
    let picked = cli::pick_agents(&faces, &["甲".to_string()]).expect("点名");
    let sid = cli::create_session_action(
        &faces,
        cli::SessionAsk {
            name: Some("cli-plain"),
            agent: None,
            agents: &picked,
            task: None,
            sandbox: "none".to_string(),
            workspace: None,
            root: None,
            worktree: false,
        },
    )
    .expect("无沙箱可以不版本控制");
    let cfg = faces.session_ops.config(&sid).expect("配置面");
    assert!(!cfg.worktree, "配置面记下这是共享工作树会话");
}

/// 目的：外部目录启动收成工作区根后，CLI 建会话把 root 经动作表送进后端——create_session
///   声明必须认 root（人用参数），否则「没有参数 root」堵死外部工作区快速开始（启动探测与档位解耦后暴露的缺口）。
/// 联动：各单元的 commands.yaml create_session.params.root、cli/gate.rs 的 args["root"]、build_new_session 解析。
#[test]
fn cli_session_creation_carries_the_external_root_through_the_action_table() {
    // 隔离产品根 + 兄弟外部目录（都在 target/test-scratch 内）：外部根天然在产品根之外，互相包含校验才放行。
    // 不用 ops_with：其产品根是仓库根，而 dev.js 注入的临时目录落在仓库内，会被互相包含校验拒掉。
    let base = super::scratch("cli-ext-root");
    let product = base.join("product");
    let external = base.join("outside");
    std::fs::create_dir_all(&product).expect("建产品根");
    std::fs::create_dir_all(&external).expect("建外部目录");
    let core = super::doubles::core_with_workdirs(
        product.clone(),
        vec![module_of("a")],
        super::doubles::gw(BTreeMap::new(), vec![]),
        super::doubles::real_workdirs(product.join("workspaces")),
    );
    let handle = crate::units::business::runtime::api::Handle::spawn(core).expect("起核心线程");
    let faces = crate::presentation::faces::Faces::from_handle(&handle);
    faces
        .registry
        .upsert_agent(
            faces.registry.version(),
            "甲",
            &["a".to_string()],
            "",
            "",
            "",
            &[],
        )
        .expect("建 agent");
    let picked = cli::pick_agents(&faces, &["甲".to_string()]).expect("点名");
    let sid = cli::create_session_action(
        &faces,
        cli::SessionAsk {
            name: Some("cli-ext"),
            agent: None,
            agents: &picked,
            task: None,
            sandbox: "none".to_string(),
            workspace: None,
            root: Some(&external),
            worktree: false,
        },
    )
    .expect("外部根经动作表建会话：root 必须是已声明的人用参数");
    let _ = sid;
    let views = faces.session_ops.workspaces().expect("工作区清单");
    let bound = views
        .iter()
        .find_map(|w| w.root.as_deref())
        .expect("外部根工作区要报出根");
    // 两边都走 std 规范化再比，避开 Windows native / verbatim 显示形式差异。
    assert_eq!(
        std::fs::canonicalize(bound).expect("规范化报出的根"),
        std::fs::canonicalize(&external).expect("规范化外部根"),
        "工作区共享区落在外部目录"
    );
    let _ = std::fs::remove_dir_all(&base);
}

/// 目的：CLI 不自己编名字——不给名字时由后端派生 `{预设 id}-{本地到分钟}`，CLI 直接用回包的 sid。
#[test]
fn cli_takes_the_backend_derived_session_name() {
    let (_h, faces) = ops_with(vec![module_of("a")], Vec::new());
    faces
        .registry
        .upsert_agent(
            faces.registry.version(),
            "甲",
            &["a".to_string()],
            "",
            "",
            "",
            &[],
        )
        .expect("建 agent");
    let picked = cli::pick_agents(&faces, &["甲".to_string()]).expect("点名");
    let sid = cli::create_session_action(
        &faces,
        cli::SessionAsk {
            name: None,
            agent: None,
            agents: &picked,
            task: None,
            sandbox: "host".to_string(),
            workspace: None,
            root: None,
            worktree: true,
        },
    )
    .expect("建会话");
    let stamp = sid
        .strip_prefix("甲-")
        .unwrap_or_else(|| panic!("缺省名该带 agent 名：{sid}"));
    assert_eq!(stamp.len(), 13, "时间戳到分钟：{sid}");
    assert_eq!(&stamp[8..9], "-", "形如 YYYYMMDD-HHMM：{sid}");
    assert!(
        stamp
            .chars()
            .filter(|c| *c != '-')
            .all(|c| c.is_ascii_digit()),
        "年与时分都是数字：{sid}"
    );
}

#[test]
fn split_names_accepts_commas_and_whitespace() {
    assert_eq!(
        cli::split_names("甲, 乙，丙  丁"),
        vec!["甲", "乙", "丙", "丁"]
    );
    assert!(cli::split_names("   ").is_empty(), "全是空白 = 没有点名");
}

#[test]
fn pick_agents_names_the_unknown_with_builtin_options() {
    let (_h, faces) = ops_with(vec![module_of("a")], Vec::new());
    let err = cli::pick_agents(&faces, &["甲".to_string()]).unwrap_err();
    assert!(
        err.contains("无此 agent：甲") && err.contains("standard") && err.contains("proxy"),
        "内置预设也在可选项里：{err}"
    );

    faces
        .registry
        .upsert_agent(
            faces.registry.version(),
            "甲",
            &["a".to_string()],
            "",
            "",
            "",
            &[],
        )
        .expect("建 agent");
    let picked = cli::pick_agents(&faces, &["甲".to_string()]).expect("点名成功");
    assert_eq!(picked.len(), 1);
    assert_eq!(picked[0].name, "甲");
    assert!(!picked[0].transient, "点名已存 agent 不是临时的");
    assert_eq!(picked[0].modules, vec!["a".to_string()]);

    let err = cli::pick_agents(&faces, &["乙".to_string()]).unwrap_err();
    assert!(
        err.contains("无此 agent：乙") && err.contains("甲") && err.contains("standard"),
        "报错要列出可选项：{}",
        err
    );
    assert!(
        cli::pick_agents(&faces, &[])
            .unwrap_err()
            .contains("没有点名")
    );
}

/// 目的：队首之后还在等的那几张要如实列成文本（谁在等、前面还排着几条，一行一张）。
#[test]
fn waiting_list_is_built_line_by_line() {
    // 等待者用**生产那一条派生**造（Pending → 等待者），不手搓结构体。
    let ask = crate::kernel::api::types::Ask {
        role: "tools".to_string(),
        name: "甲".to_string(),
        title: "选哪个？".to_string(),
        body: String::new(),
        detail: String::new(),
        options: vec![
            ("allow".to_string(), "允许".to_string()),
            ("deny".to_string(), "拒绝".to_string()),
        ],
        kind: "policy".to_string(),
        payload: serde_json::json!({}),
        notes: Vec::new(),
    };
    let begin = crate::kernel::api::types::Ask {
        role: "tools".to_string(),
        name: "核心".to_string(),
        title: "要不要开工？".to_string(),
        body: String::new(),
        detail: String::new(),
        options: vec![
            ("allow".to_string(), "允许".to_string()),
            ("deny".to_string(), "拒绝".to_string()),
        ],
        kind: "policy".to_string(),
        payload: serde_json::json!({}),
        notes: Vec::new(),
    };
    assert!(cli::waiting_lines(&[]).is_empty(), "没人等就一行都不占");
    let lines = cli::waiting_lines(&[
        crate::units::business::transcript::api::waiter_of(&ask, "d2"),
        crate::units::business::transcript::api::waiter_of(&begin, "d3"),
    ]);
    assert_eq!(lines.len(), 3, "一条头 + 每位等待者一行：{:?}", lines);
    assert!(
        lines[0].contains("排着 2 张"),
        "要说清前面还排着几条：{:?}",
        lines[0]
    );
    assert!(
        lines[1].contains("甲") && lines[1].contains("在等"),
        "等待者要带名字与它在等什么：{:?}",
        lines[1]
    );
    assert!(lines[2].contains("核心"), "按先来后到：{:?}", lines[2]);
}

/// 目的：CLI 上挂着的裁决答不上（输入到尽头 EOF）时按**停止 = 拒绝**收场——不能一直吊着。
/// 约束：停止不套用任何默认项（没有默认项）；等待方被解开、会话随后不再被派发。
#[test]
fn eof_answers_a_pending_card_by_stopping_instead_of_hanging() {
    use crate::units::business::turn_state::api::SlotWake;

    let (handle, faces) = ops_with(vec![module_of("a")], Vec::new());
    let sid = "cli-eof-1";
    faces
        .session_ops
        .create_work(work(sid, "single", &["a"]))
        .expect("建会话");
    let door = {
        let s = sid.to_string();
        handle
            .call(move |core| Ok(core.turn.desk_of(&s)))
            .expect("取这个会话的裁决队")
    };
    // 造一个"工作线程正等答"的现场：线程在裁决通道上挂卡并阻塞等，主线程等卡进队。
    let waiter = {
        let door = Arc::clone(&door);
        let ask = crate::kernel::api::types::Ask {
            role: "tools".to_string(),
            name: "甲".to_string(),
            title: "要不要开工？".to_string(),
            body: String::new(),
            detail: String::new(),
            options: vec![
                ("allow".to_string(), "允许".to_string()),
                ("deny".to_string(), "拒绝".to_string()),
            ],
            kind: "policy".to_string(),
            payload: serde_json::json!({}),
            notes: Vec::new(),
        };
        std::thread::spawn(move || door.wait(&ask, &mut |_| {}))
    };
    let mut spins = 0;
    while door.is_empty() && spins < 500 {
        std::thread::sleep(std::time::Duration::from_millis(10));
        spins += 1;
    }
    assert!(!door.is_empty(), "卡片要先进队，再按停止");
    // 输入到尽头：按停止收场，等待方被解开（而不是永远挂着）。
    cli::eof_stop(&faces, sid);
    assert_eq!(
        waiter.join().expect("等待线程"),
        SlotWake::Stopped,
        "EOF = 停止（拒绝），不是“没人答”"
    );
    assert!(!faces.turn.is_running(sid), "EOF 收场后这条会话不再在跑");
}
/// 行编辑：插入、左移、再插入与退格都按光标位置生效。
#[test]
fn editor_edits_around_the_cursor() {
    cli::clear_history();
    let mut ed = cli::Editor::new();
    for c in "abc".chars() {
        assert_eq!(ed.key(cli::Key::Char(c)), cli::Step::Edit);
    }
    ed.key(cli::Key::Left);
    ed.key(cli::Key::Char('X'));
    assert_eq!(ed.line(), "abXc", "插入落在光标处");
    ed.key(cli::Key::Backspace);
    assert_eq!(ed.line(), "abc");
    ed.key(cli::Key::Home);
    ed.key(cli::Key::Delete);
    assert_eq!(ed.line(), "bc", "Delete 删光标右边那格");
    assert_eq!(ed.head(), "", "光标在行首");
}

/// 粘贴：换行折成空格，不打断单行输入框。
#[test]
fn editor_folds_pasted_newlines() {
    cli::clear_history();
    let mut ed = cli::Editor::new();
    assert_eq!(
        ed.key(cli::Key::Paste("第一行\r\n第二行".to_string())),
        cli::Step::Edit,
        "粘贴只编辑输入框，不提交"
    );
    assert_eq!(ed.line(), "第一行 第二行");
}

/// 提交：回车提交并记历史，上翻能取回；连续重复不重复入栈。
#[test]
fn editor_submit_remembers_history() {
    cli::clear_history();
    let mut ed = cli::Editor::new();
    for c in "写法".chars() {
        ed.key(cli::Key::Char(c));
    }
    assert_eq!(ed.key(cli::Key::Enter), cli::Step::Submit);
    assert_eq!(ed.commit(), "写法");
    assert_eq!(ed.line(), "", "提交后输入框清空");

    let mut again = cli::Editor::new();
    again.key(cli::Key::Up);
    assert_eq!(again.line(), "写法", "上翻取回上一行");

    let mut dup = cli::Editor::new();
    for c in "写法".chars() {
        dup.key(cli::Key::Char(c));
    }
    dup.key(cli::Key::Enter);
    dup.commit();
    let mut walk = cli::Editor::new();
    walk.key(cli::Key::Up);
    assert_eq!(walk.line(), "写法");
    walk.key(cli::Key::Up);
    assert_eq!(walk.line(), "写法", "同一条不重复入栈");
}

/// 历史下翻回到空行；Esc 清空输入不提交；Ctrl+U 清行；Ctrl+C 收摊。
#[test]
fn editor_history_down_and_cancel_keys() {
    cli::clear_history();
    let mut ed = cli::Editor::new();
    for c in "alpha".chars() {
        ed.key(cli::Key::Char(c));
    }
    ed.key(cli::Key::Enter);
    ed.commit();
    for c in "beta".chars() {
        ed.key(cli::Key::Char(c));
    }
    ed.key(cli::Key::Enter);
    ed.commit();

    let mut walk = cli::Editor::new();
    walk.key(cli::Key::Up);
    assert_eq!(walk.line(), "beta");
    walk.key(cli::Key::Up);
    assert_eq!(walk.line(), "alpha");
    walk.key(cli::Key::Down);
    assert_eq!(walk.line(), "beta");
    walk.key(cli::Key::Down);
    assert_eq!(walk.line(), "", "越过最新一条回到空行");

    let mut ed = cli::Editor::new();
    ed.key(cli::Key::Char('x'));
    assert_eq!(ed.key(cli::Key::Escape), cli::Step::Cancel);
    ed.clear();
    assert_eq!(ed.line(), "");
    ed.key(cli::Key::Char('y'));
    assert_eq!(ed.key(cli::Key::KillLine), cli::Step::Edit);
    assert_eq!(ed.line(), "");
    assert_eq!(ed.key(cli::Key::Interrupt), cli::Step::Interrupt);
}

/// 列宽：中日韩字符占 2 格，截断不劈开宽字符并留省略号。
#[test]
fn width_counts_cjk_as_two_and_cuts_whole() {
    assert_eq!(cli::cols("abc"), 3);
    assert_eq!(cli::cols("中a"), 3);
    assert_eq!(cli::cols("中文"), 4);
    assert_eq!(cli::cut("中文abc", 5), "中文…");
    assert_eq!(cli::cut("abc", 10), "abc", "没超宽就不加省略号");
}
/// 折行：按列折、不劈开宽字符；空行保留（裁决卡正文与详情共用）。
#[test]
fn width_wraps_without_breaking_wide_chars() {
    assert_eq!(cli::wrap("中文中文abc", 7), vec!["中文中", "文abc"]);
    assert_eq!(cli::wrap("a\n\nb", 4), vec!["a", "", "b"]);
    assert_eq!(cli::wrap("", 10), vec![""]);
}

/// 生成态帧：允许动画时轮转，`--no-anim` 时始终同一帧。
#[test]
fn spinner_rotates_only_when_animation_is_on() {
    assert_eq!(cli::spin_frames(0, true), "⠋");
    assert_eq!(cli::spin_frames(1, true), "⠙");
    assert_eq!(cli::spin_frames(10, true), "⠋", "十帧一轮");
    assert_eq!(cli::spin_frames(0, false), "⠿");
    assert_eq!(cli::spin_frames(7, false), "⠿", "静止帧不随 tick 变");
}

/// 旗语解析：两种写法等价、布尔不带值、`--` 之后全当位置参数、写错给最近建议。
#[test]
fn argv_accepts_both_spellings_and_reports_typos() {
    let parse = |args: &[&str]| {
        let argv: Vec<String> = args.iter().map(|s| s.to_string()).collect();
        cli::argv::parse(&argv)
    };
    let flags = parse(&["--root", "work", "--port=3082", "--web", "--no-anim"]).expect("合法旗语");
    assert_eq!(flags.root.as_deref(), Some("work"));
    assert_eq!(flags.port, Some(3082));
    assert!(flags.web && flags.no_anim && !flags.plain);

    let flags = parse(&["--plain", "--root=elsewhere"]).expect("=值写法");
    assert!(flags.plain);
    assert_eq!(flags.root.as_deref(), Some("elsewhere"));

    let flags = parse(&["--help", "--all"]).expect("--all 修饰 --help");
    assert!(flags.help && flags.all, "--help --all 连内部旗语一起列");

    let flags = parse(&["--schema"]).expect("--schema 是全局旗语");
    assert!(flags.schema && !flags.help && !flags.json);
    let flags = parse(&["--schema", "--json"]).expect("--schema 可与 --json 同给");
    assert!(flags.schema && flags.json);

    let err = parse(&["--por", "1"]).expect_err("拼错要报错");
    assert!(err.contains("你是不是想用 --port"), "给最近建议：{err}");
    let err = parse(&["--web=1"]).expect_err("布尔旗不带值");
    assert!(err.contains("不带值"), "{err}");
    let err = parse(&["--root"]).expect_err("缺值要报错");
    assert!(err.contains("需要一个值"), "{err}");

    let flags = parse(&["--", "--web"]).expect("-- 之后都是位置参数");
    assert!(!flags.web);
    assert_eq!(flags.positionals, vec!["--web"]);
}

/// 命令表是唯一来源：手册、单条说明、补全与未知命令建议都由它生成。
#[test]
fn catalog_drives_help_completion_and_suggestions() {
    let help = cli::catalog::help_text(false);
    assert!(
        help.contains("资源") && help.contains("全局选项") && help.contains("语法规则"),
        "{help}"
    );
    assert!(help.contains("session"), "一级资源在手册里");
    assert!(!help.contains("--probe-tools"), "内部旗语默认不列");
    assert!(cli::catalog::help_text(true).contains("--probe-tools"));

    let single = cli::catalog::detail("session create").expect("单条说明");
    assert!(
        single.contains("solomni session create"),
        "写法由声明派生：{single}"
    );
    assert!(cli::catalog::detail("help").is_some(), "本地命令也认");
    assert!(cli::catalog::detail("nope").is_none());

    assert!(cli::catalog::complete("/se").contains(&"/session".to_string()));
    assert!(cli::catalog::complete("/").contains(&"/session".to_string()));
    assert!(cli::catalog::complete("se").is_empty(), "消息文本不给候选");
    assert!(cli::catalog::complete("").is_empty());
    assert!(
        cli::catalog::complete("/session cr")
            .iter()
            .any(|w| w == "/session create"),
        "动作补全来自声明"
    );
    assert_eq!(
        cli::catalog::suggest("sessoin"),
        Some("session".to_string())
    );
    assert_eq!(cli::catalog::suggest("zzz"), None);
}

/// Tab 补全：唯一候选补全并留空格，多候选先补公共前缀，无候选不动输入。
#[test]
fn editor_tab_completion_takes_unique_and_common_prefix() {
    let mut ed = cli::Editor::new();
    for c in "he".chars() {
        ed.key(cli::Key::Char(c));
    }
    assert_eq!(ed.complete(&["help".to_string()]), 1);
    assert_eq!(ed.line(), "help ");

    let mut ed = cli::Editor::new();
    for c in "si".chars() {
        ed.key(cli::Key::Char(c));
    }
    ed.complete(&["single".to_string(), "sincere".to_string()]);
    assert_eq!(ed.line(), "sin");

    let before = ed.line();
    ed.complete(&[]);
    assert_eq!(ed.line(), before, "没有候选就不动输入");
}

/// 目的：catalog 的 --schema 文档与 help 同源：id / 用法 / 参数与 JSON Schema 都来自同一份 Op。
#[test]
fn catalog_schema_document_is_the_structured_contract() {
    let op = crate::presentation::cli::catalog::ops()
        .ops()
        .iter()
        .find(|op| op.id == "fork_session")
        .expect("fork_session 命令");
    let doc = crate::presentation::cli::catalog::schema_op(op);
    assert_eq!(doc["id"], "fork_session");
    assert_eq!(doc["command"], "solomni session fork");
    assert_eq!(doc["params"]["session_id"]["required"], true);
    assert!(
        doc["usage"]
            .as_str()
            .unwrap()
            .contains("solomni session fork")
    );
    assert!(doc["description"].as_str().unwrap().contains("fork"));
    assert!(doc["help"].as_str().unwrap().contains("用法"));
    let group =
        crate::presentation::cli::catalog::schema_group(&["session"]).expect("session 分组 schema");
    assert!(group["commands"].as_array().unwrap().iter().any(|c| {
        c["usage"]
            .as_str()
            .is_some_and(|u| u.starts_with("solomni session fork"))
    }));
}
