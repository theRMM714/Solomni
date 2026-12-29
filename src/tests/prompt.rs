//! 目的：钉提示词册装载、渲染与 @ 改写的契约。
//! 管：渲染占位替换与拒绝缺失、册按环境分发、yaml 装载、单花括号保留、ref 改写前缀/说话人/标点、会话路径方言、@ 根、补丁指南示例、用户 @ 引用。
//! 不管：讨论发言与协作状态（collab）。
//! 联动：src/units/business/prompt/、session 路径方言。

use super::builders::*;
use super::prelude::*;
#[test]
pub(crate) fn prompt_render_replaces_and_rejects_missing() {
    let ok = render("你好 {{name}}！", &[("name", "世界".to_string())]).unwrap();
    assert_eq!(ok, "你好 世界！");
    assert!(render("{{missing}}", &[]).is_err());
}

/// 目的：工作环境册按**事实**分发——平台块覆盖全表，共享区模式单列，内容各不相同。
#[test]
pub(crate) fn prompt_env_book_distributes_by_environment() {
    use crate::units::business::prompt::api::EnvFacts;
    let p = test_prompts();
    let facts = |sandbox: &'static str, os: &'static str, shared: &'static str| EnvFacts {
        sandbox,
        os,
        shared,
        channel: "native",
        tools: &[],
        modules: false,
    };
    for (sandbox, os) in crate::units::business::prompt::api::REQUIRED_ENVS {
        let block = p.core.env_for(&facts(sandbox, os, "versioned"));
        assert!(!block.trim().is_empty(), "{} / {} 要有环境块", sandbox, os);
        assert!(
            block.contains("{{work_root}}"),
            "环境块要带路径变量：{} / {}",
            sandbox,
            os
        );
    }
    let lin = p.core.env_for(&facts("host", "linux", "versioned"));
    let win = p.core.env_for(&facts("host", "windows", "versioned"));
    let mac = p.core.env_for(&facts("host", "macos", "versioned"));
    assert_ne!(lin, win, "不同宿主平台给不同环境块");
    assert_ne!(lin, mac, "不同宿主平台给不同环境块");
    assert!(
        win.contains("Windows"),
        "Windows 宿主的环境块要说清路径写法：{}",
        win
    );
    let guest = p.core.env_for(&facts("vm", "linux", "versioned"));
    assert!(
        guest.contains("Linux guest"),
        "虚拟机档要说清给的是 guest 内路径：{}",
        guest
    );
    for block in [&lin, &mac, &guest] {
        assert!(
            block.contains("bash -c") && block.contains("sh -c"),
            "POSIX 环境块要说清 shell 工具的实际解释器及回退：{}",
            block
        );
    }
    assert!(
        guest.contains("dash") && guest.contains("/usr/bin/bash"),
        "VM Linux 块要说清默认镜像的 bash 与 /bin/sh 的 dash 不是一回事：{}",
        guest
    );
    assert!(
        p.core
            .env_for(&facts("vm", "windows", "versioned"))
            .contains("Windows guest")
    );
    assert!(
        !p.core
            .env_for(&facts("host", "nope", "versioned"))
            .contains("【工作环境】"),
        "没有的平台不瞎拼一份环境块（非法值由装载时校验挡住）"
    );
}

/// 目的：共享区模式的措辞由**事实**决定——版本化说只读主副本，单树直写说可写，两档不能互相冒充。
#[test]
pub(crate) fn prompt_env_shared_mode_follows_the_fact() {
    use crate::units::business::prompt::api::EnvFacts;
    let p = test_prompts();
    let f = |shared: &'static str| EnvFacts {
        sandbox: "host",
        os: "linux",
        shared,
        channel: "native",
        tools: &[],
        modules: false,
    };
    let versioned = p.core.env_for(&f("versioned"));
    let direct = p.core.env_for(&f("direct"));
    assert!(
        versioned.contains("主副本（只读）"),
        "版本化档要说清共享区只读：{}",
        versioned
    );
    assert!(
        !versioned.contains("唯一树"),
        "版本化档不得说成可写：{}",
        versioned
    );
    assert!(
        versioned.contains("被围栏拒绝不是故障") && versioned.contains("检出到沙箱"),
        "版本化档要说清主副本对命令行/文件工具默认不可达，先检出到沙箱：{}",
        versioned
    );
    assert!(
        direct.contains("唯一树（可直接写）"),
        "单树直写档要说清共享区可写：{}",
        direct
    );
    assert!(!direct.contains("只读"), "直写档不得说成只读：{}", direct);
}

#[test]
pub(crate) fn prompt_book_loads_from_yaml() {
    let p = test_prompts();
    // 机制册按**工具面条件**分发：每条非空；带会话工具时多注入编排说明。
    assert!(
        p.core.mechanisms.len() >= 2,
        "机制册至少要覆盖基础与带会话工具两种面"
    );
    for m in &p.core.mechanisms {
        assert!(
            !m.text.trim().is_empty(),
            "机制说明不能为空：{:?}",
            m.when.has_tool
        );
    }
    assert!(p.core.mechanisms_for(&[]).contains("这个系统怎么运转"));
    let with_sessions = p
        .core
        .mechanisms_for(&["create_session".to_string(), "observe_session".to_string()]);
    assert!(with_sessions.contains("带会话工具时怎么运转"));
    assert!(
        !with_sessions.contains("依赖某个会话类型"),
        "机制说明不该再有会话类型分支"
    );
}

/// 目的：身份块写明本会话自己的 id 与父会话 id；环境块里的当前工作仍是树根名。
#[test]
pub(crate) fn identity_names_its_own_session_and_parent() {
    let prompt = test_prompts();
    let mode = crate::units::pure::registry_model::api::ToolMode::Envelope;
    let root = test_params("a");
    let root_identity = root.identity(&prompt, mode);
    assert!(root_identity.contains("当前会话：demo"), "{root_identity}");
    assert!(
        root_identity.contains("父会话：无（顶层）"),
        "{root_identity}"
    );
    let mut sb = test_sandbox("a", &[]);
    sb.work_name = "p".to_string();
    sb.session = "p--a".to_string();
    let child =
        crate::units::business::agentloop::api::SessionParams::from_workspace("a", &sb, &[])
            .with_parent(Some("p".to_string()));
    let identity = child.identity(&prompt, mode);
    assert!(identity.contains("当前会话：p--a"), "{identity}");
    assert!(identity.contains("父会话：p"), "{identity}");
    assert!(
        identity.contains("当前工作：p"),
        "环境块的当前工作仍是树根：{identity}"
    );
}

/// 目的：身份块的环境行要报告实际会用的 shell 与版本（占位符必须被填掉），不再写“可能是 5.1”。
#[test]
pub(crate) fn identity_env_reports_the_detected_shell() {
    let prompt = test_prompts();
    let p = test_params("a");
    let identity = p.identity(
        &prompt,
        crate::units::pure::registry_model::api::ToolMode::Envelope,
    );
    assert!(
        !identity.contains("{{interpreter}}"),
        "shell 占位符没填：{identity}"
    );
    assert!(
        !identity.contains("可能是 Windows PowerShell"),
        "不能再展示静态猜测：{identity}"
    );
    assert!(
        identity.contains("本机命令行：") || identity.contains("命令行：实际使用"),
        "环境块要给实际 shell 行：{identity}"
    );
    let after = identity.split("命令行：").nth(1).unwrap_or("");
    assert!(
        after.contains("PowerShell") || after.contains("bash") || after.contains("sh"),
        "shell 行要带解释器信息：{identity}"
    );
}

/// 目的：shell-only 用法段不复制 `tool run` 的 CLI 细节；args_file / PowerShell 引号陷阱由 `commands.yaml` 声明。
#[test]
pub(crate) fn shell_only_usage_leaves_cli_details_to_tool_declaration() {
    let prompt = test_prompts();
    let usage = prompt.text(crate::units::business::prompt::api::Segment::ToolCallingShellOnly);
    assert!(
        !usage.contains("--args-file") && !usage.contains("Windows PowerShell 5.1"),
        "用法段不应复述具体命令的旗标与引号细节：{usage}"
    );
    let book = crate::presentation::cli::catalog::command_book().expect("命令簿可构建");
    let tool = book
        .commands()
        .iter()
        .find(|c| c.name == "tool")
        .expect("命令簿有 tool");
    let desc = tool.desc.as_deref().unwrap_or(tool.brief.as_str());
    assert!(
        desc.contains("args_file")
            && desc.contains("Windows PowerShell 5.1")
            && desc.contains("双引号"),
        "CLI 细节要留在 commands.yaml 的 tool 声明里：{desc}"
    );
}

#[test]
pub(crate) fn prompt_render_keeps_single_braces() {
    let ok = render("输出 {\"a\":1} 和 {{x}}", &[("x", "Y".to_string())]).unwrap();
    assert_eq!(ok, "输出 {\"a\":1} 和 Y");
}

// ---------- 登记处解析链与密钥治理 ----------
#[test]
pub(crate) fn refs_rewrite_covers_prefixes_speakers_and_punctuation() {
    use crate::units::business::prompt::api::{RefRoots, rewrite};
    // 文案由 refs 代码返回：期望值在测试里同样直接构造。
    let foreign = |path: &str, agent: &str| {
        format!(
            "（无权读取：{} 在 agent「{}」的私有沙箱里，不是你自己的。可用的是上面列出的真实路径）",
            path, agent
        )
    };
    let collab = |path: &str, agent: &str| {
        format!(
            "（{} 只有 agent「{}」能读，其它 agent 无权；要共享请让用户把它放进本工作的共享区）",
            path, agent
        )
    };
    // 真实根：共享区 + 本 agent（甲）的私有沙箱
    let roots = RefRoots {
        work: abs(&["w", "work"]),
        private: Some(abs(&["w", "甲"])),
        path_codec: None,
    };
    let collab_roots = RefRoots {
        work: abs(&["w", "work"]),
        private: None,
        path_codec: None,
    };
    // @work：与 speaker 无关，一律给出共享区真实路径
    assert_eq!(
        rewrite("@work:a.txt", Some("甲"), &roots),
        s(&["w", "work", "a.txt"])
    );
    assert_eq!(
        rewrite("@work:sub/a.txt", None, &roots),
        s(&["w", "work", "sub", "a.txt"])
    );
    // @sandbox：命中自己的沙箱 → 私有沙箱真实路径
    assert_eq!(
        rewrite("@sandbox:甲/note.txt", Some("甲"), &roots),
        s(&["w", "甲", "note.txt"])
    );
    // @sandbox：别人的沙箱 → 册子文案（带文件名与 agent 名，不泄漏真实路径）
    assert_eq!(
        rewrite("@sandbox:乙/note", Some("甲"), &roots),
        foreign("note", "乙")
    );
    // @sandbox：协作（没有"自己的沙箱"）→ 册子里的协作文案
    assert_eq!(
        rewrite("@sandbox:乙/note", None, &collab_roots),
        collab("note", "乙")
    );
    // 终止标点留在原文里（只替换前缀+路径），所以句中标点/收尾标点都原样保留
    assert_eq!(
        rewrite("@work:a.txt，", Some("甲"), &roots),
        format!("{}，", s(&["w", "work", "a.txt"]))
    );
    assert_eq!(
        rewrite("看 @sandbox:甲/b.txt。", Some("甲"), &roots),
        format!("看 {}。", s(&["w", "甲", "b.txt"]))
    );
    assert_eq!(
        rewrite("@work:a.txt 请读它", Some("甲"), &roots),
        format!("{} 请读它", s(&["w", "work", "a.txt"]))
    );
    assert_eq!(
        rewrite("@work:a.txt，请读它", Some("甲"), &roots),
        format!("{}，请读它", s(&["w", "work", "a.txt"]))
    );
    // 句点不是终止符：note.txt 是完整路径
    assert_eq!(
        rewrite("@work:note.txt", Some("甲"), &roots),
        s(&["w", "work", "note.txt"])
    );
    assert_eq!(
        rewrite("@sandbox:乙/note.txt", Some("甲"), &roots),
        foreign("note.txt", "乙"),
        "扩展名要算进路径，不能截成 note"
    );
    assert_eq!(
        rewrite("@sandbox:乙/\"note.txt\"", Some("甲"), &roots),
        foreign("note.txt", "乙")
    );
    // 已知取舍：句尾英文句点算进路径（要精确表达就用引号形式）
    assert_eq!(
        rewrite("@work:a.txt.", Some("甲"), &roots),
        s(&["w", "work", "a.txt."])
    );
    assert_eq!(
        rewrite("@work:\"a.txt.\"", Some("甲"), &roots),
        s(&["w", "work", "a.txt."])
    );
    // 引号形式：空白与标点都算路径的一部分
    assert_eq!(
        rewrite("@work:\"项目 说明.md\"", Some("甲"), &roots),
        s(&["w", "work", "项目 说明.md"])
    );
    assert_eq!(
        rewrite("@work:\"a,b(1).md\"", Some("甲"), &roots),
        s(&["w", "work", "a,b(1).md"])
    );
    assert_eq!(
        rewrite("@sandbox:甲/\"a b.md\"", Some("甲"), &roots),
        s(&["w", "甲", "a b.md"])
    );
    assert_eq!(
        rewrite("@work:\"a b.md\" 看一下", Some("甲"), &roots),
        format!("{} 看一下", s(&["w", "work", "a b.md"]))
    );
    // agent 名也支持引号（名字含空白）：引号后必须紧跟 /
    assert_eq!(
        rewrite(
            "@sandbox:\"调研 助手\"/\"a b.md\"",
            Some("调研 助手"),
            &roots
        ),
        s(&["w", "甲", "a b.md"])
    );
    assert_eq!(
        rewrite("@sandbox:\"调研 助手\"/a", Some("甲"), &roots),
        foreign("a", "调研 助手")
    );
    // 根还没就绪（代拟确认前）：原样保留引用，不编路径
    assert_eq!(
        rewrite("@work:a.txt", None, &RefRoots::default()),
        "@work:a.txt"
    );
    // 不完整前缀 / 结构不满足 / 引号未闭合：原样输出（不猜）
    assert_eq!(rewrite("@work:", Some("甲"), &roots), "@work:");
    assert_eq!(rewrite("@work: ", Some("甲"), &roots), "@work: ");
    assert_eq!(
        rewrite("@sandbox:甲", Some("甲"), &roots),
        "@sandbox:甲",
        "缺相对路径"
    );
    assert_eq!(
        rewrite("@sandbox:/a.txt", Some("甲"), &roots),
        "@sandbox:/a.txt",
        "缺 agent 名"
    );
    assert_eq!(
        rewrite("@sandbox:甲/", Some("甲"), &roots),
        "@sandbox:甲/",
        "相对路径为空"
    );
    assert_eq!(
        rewrite("@work:\"a b.md", Some("甲"), &roots),
        "@work:\"a b.md",
        "路径引号未闭合"
    );
    assert_eq!(
        rewrite("@work:\"\"", Some("甲"), &roots),
        "@work:\"\"",
        "空引号路径"
    );
    assert_eq!(
        rewrite("@sandbox:\"调研 助手/a.md", Some("甲"), &roots),
        "@sandbox:\"调研 助手/a.md",
        "agent 名引号未闭合"
    );
    assert_eq!(
        rewrite("@sandbox:\"调研\"x/a.md", Some("甲"), &roots),
        "@sandbox:\"调研\"x/a.md",
        "agent 名引号后缺 /"
    );
    // 普通文本 / 误伤：不含两种前缀一律原样
    assert_eq!(rewrite("", Some("甲"), &roots), "");
    assert_eq!(rewrite("没有引用", Some("甲"), &roots), "没有引用");
    assert_eq!(
        rewrite("email@xxx.com 是我的", Some("甲"), &roots),
        "email@xxx.com 是我的"
    );
    assert_eq!(rewrite("@workx:a.txt", Some("甲"), &roots), "@workx:a.txt");
    // 一句里多个引用；引号形式与无引号旧形式并存
    assert_eq!(
        rewrite("@work:a.txt 和 @sandbox:甲/b.txt", Some("甲"), &roots),
        format!(
            "{} 和 {}",
            s(&["w", "work", "a.txt"]),
            s(&["w", "甲", "b.txt"])
        )
    );
    assert_eq!(
        rewrite("@work:a.txt 与 @work:\"a b.md\"", Some("甲"), &roots),
        format!(
            "{} 与 {}",
            s(&["w", "work", "a.txt"]),
            s(&["w", "work", "a b.md"])
        )
    );
}

#[test]
pub(crate) fn session_at_roots_go_by_the_session_guest() {
    use crate::units::business::agentloop::api::SessionParams;
    // 会话的 @ 根由参数派生：没有 guest（本机档）就恒等，有 guest 就与同一 guest 造的桥给同一种写法。
    let sb = test_sandbox("甲", &["data"]);
    let host = SessionParams::from_workspace("甲", &sb, &[]);
    let host_roots = host.ref_roots();
    assert!(host_roots.path_codec.is_some(), "会话的 @ 根要带翻译器");
    assert_eq!(
        host_roots.work, sb.shared,
        "@work 的根是共享区真实根（写法由翻译器给）"
    );
    assert_eq!(host_roots.private, Some(sb.private.clone()));
    for g in [
        crate::units::business::vm::api::GuestOs::Linux,
        crate::units::business::vm::api::GuestOs::Macos,
        crate::units::business::vm::api::GuestOs::Windows,
    ] {
        let p = SessionParams::from_workspace("甲", &sb, &[]).with_guest(Some(g));
        let r = p.ref_roots();
        let codec = r.path_codec.as_ref().expect("带 guest 的会话要有翻译器");
        // 三种 guest 各自给的写法必须与各自方言的桥一致（提示词里的写法与转录里的写法同源）。
        let want = crate::units::business::vm::api::PathBridge::for_session(
            std::env::consts::OS,
            Some(g.dialect()),
        );
        assert_eq!(codec.to_view(&sb.private), want.to_guest(&sb.private));
    }
}

#[test]
pub(crate) fn user_at_reference_is_rewritten_in_transcript_and_history() {
    let mut member = BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec!["{\"type\":\"say\",\"text\":\"好的\"}".to_string()],
    );
    let mut core = core_with(vec![module_of("a")], gw(member, vec!["[]".into()]));
    let sid = core.create_work(work("w", "single", &["a"])).unwrap().sid;
    let events = with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "@work:a.txt 看一下",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .unwrap();
    // 转录的用户行已是确切寻址（不是 @ 引用）
    let rows = transcript_rows(&events);
    let want = format!("[用户] {} 看一下", s(&["default", "work", "a.txt"]));
    assert_eq!(rows[0].1, want, "{:?}", rows);
    // 进上下文的是同一份文本（转录即内容）
    let h = core.single_history(&sid).unwrap();
    let want_msg = format!("{} 看一下", s(&["default", "work", "a.txt"]));
    assert!(
        h.iter().any(|m| m.role == "user" && m.content == want_msg),
        "{:?}",
        h
    );
    assert!(
        !h.iter().any(|m| m.content.contains("@work:")),
        "历史里不得残留 @ 引用：{:?}",
        h
    );
}

/// 从记录的有序 parts 里取消息（保持顺序）——前端同样只看 parts，不认 `messages` / `tools` 顶层字段。
fn prompt_record_messages(
    r: &crate::units::business::llm::api::PromptRecord,
) -> Vec<&crate::units::business::llm::api::PromptMessage> {
    use crate::units::business::llm::api::PromptPart;
    r.parts
        .iter()
        .filter_map(|p| match p {
            PromptPart::Message { message } => Some(message),
            PromptPart::Tools { .. } => None,
        })
        .collect()
}

/// 目的：请求记录按后端给出的有序 parts 保存：工具声明块在消息之前、消息按真实顺序，历史区间折成一个占位块。
///   区间外（身份 / 回合块 / 当前轮）原样保留；工具声明是请求的独立字段，不进 messages。
#[test]
pub(crate) fn prompt_history_records_request_shape_and_folds_history() {
    use crate::units::business::llm::api::{Msg, PromptLog, PromptPart, ToolDecl};
    let log = PromptLog::new(2);
    let msgs = vec![
        Msg::system("身份与机制"),
        Msg::user("上一轮"),
        Msg::assistant("上一轮回答"),
        Msg::user("这一轮"),
    ];
    let tools = vec![ToolDecl {
        name: "shell".to_string(),
        description: "跑命令".to_string(),
        parameters: serde_json::json!({ "type": "object" }),
    }];
    let span = 1..3;
    let seq = log.record(
        "member",
        "harvest",
        "test-model",
        &msgs,
        &tools,
        Some(std::slice::from_ref(&span)),
    );
    let r = log.get(seq).expect("刚记录的一条要查得到");
    assert!(
        matches!(&r.parts[0], PromptPart::Tools { .. }),
        "工具声明块必须排在最前：{:?}",
        r.parts
    );
    let recorded = prompt_record_messages(&r);
    assert_eq!(recorded.len(), 3, "两条历史折成一条占位：{:?}", r.parts);
    assert_eq!(recorded[0].content, "身份与机制");
    assert_eq!(recorded[1].role, "history");
    assert_eq!(recorded[1].content, "{{session_history}}");
    assert_eq!(recorded[2].content, "这一轮");
    let PromptPart::Tools { tools } = &r.parts[0] else {
        unreachable!("上一断言已确认首块是工具声明");
    };
    assert_eq!(tools.len(), 1, "工具声明单独保留");
    assert_eq!(tools[0].name, "shell");
    assert!(!r.truncated);
    // JSON 契约：块由 kind 区分、顺序就是数组序；旧的顶层 messages / tools 字段不再输出。
    let json = serde_json::to_value(&r).unwrap();
    assert_eq!(json["parts"][0]["kind"], "tools");
    assert_eq!(json["parts"][1]["kind"], "message");
    assert!(json.get("messages").is_none() && json.get("tools").is_none());
    // 区间越界 / 空区间不折：不猜一个不存在的边界。
    let wide = 0..99;
    let s2 = log.record(
        "core",
        "",
        "m",
        &msgs,
        &[],
        Some(std::slice::from_ref(&wide)),
    );
    assert_eq!(prompt_record_messages(&log.get(s2).unwrap()).len(), 4);
    let empty = 2..2;
    let s3 = log.record(
        "core",
        "",
        "m",
        &msgs,
        &[],
        Some(std::slice::from_ref(&empty)),
    );
    assert_eq!(prompt_record_messages(&log.get(s3).unwrap()).len(), 4);
}

/// 目的：本回合内追加的工具循环与对话段折进同一个占位块；夹在两段之间的 turn 留在原位。
#[test]
fn prompt_history_folds_current_tool_loop_into_same_history() {
    use crate::units::business::llm::api::{Msg, PromptLog, ToolCall};
    let log = PromptLog::new(1);
    let msgs = vec![
        Msg::system("身份"),
        Msg::user("上一轮"),
        Msg::assistant("上一轮回答"),
        Msg::system("本回合提示"),
        Msg::assistant_calls(
            "调用工具",
            vec![ToolCall {
                id: "c1".to_string(),
                name: "shell".to_string(),
                args_json: "{}".to_string(),
            }],
        ),
        Msg::tool("c1", "工具结果"),
    ];
    let seq = log.record("member", "harvest", "m", &msgs, &[], Some(&[1..3, 4..6]));
    let r = log.get(seq).expect("刚记录的一条要查得到");
    let recorded = prompt_record_messages(&r);
    assert_eq!(recorded.len(), 3, "两段折成一个占位：{:?}", r.parts);
    assert_eq!(recorded[0].content, "身份");
    assert_eq!(recorded[1].content, "{{session_history}}");
    assert_eq!(recorded[2].content, "本回合提示", "turn 仍在原位");
}

/// 目的：保留条数热改——0 立即关闭并清空，缩小上限立即裁掉最旧的。
#[test]
pub(crate) fn prompt_history_limit_is_hot_and_zero_disables() {
    use crate::units::business::llm::api::{Msg, PromptLog};
    let log = PromptLog::new(2);
    let msgs = vec![Msg::user("x")];
    log.record("core", "", "m", &msgs, &[], None);
    log.record("core", "", "m", &msgs, &[], None);
    log.record("core", "", "m", &msgs, &[], None);
    let list = log.list();
    assert_eq!(list.len(), 2, "默认上限 2 只留最新的两条");
    assert!(list[0].seq > list[1].seq, "列表新到旧");
    log.set_limit(1);
    assert_eq!(log.list().len(), 1);
    log.set_limit(0);
    assert!(log.list().is_empty(), "0 = 关闭并清空");
    let seq = log.record("core", "", "m", &msgs, &[], None);
    assert!(log.get(seq).is_none(), "关闭后不再留存");
}

/// 目的：单条超过留存上限时按 UTF-8 边界截断正文并如实标记，不把整份请求留在内存里。
#[test]
fn prompt_history_truncates_oversized_request() {
    use crate::units::business::llm::api::{Msg, PromptLog};
    let log = PromptLog::new(1);
    let msgs = vec![Msg::user("x".repeat(8 * 1024 * 1024 + 1024))];
    let seq = log.record("core", "", "m", &msgs, &[], None);
    let r = log.get(seq).expect("超限请求仍要能查到（截断后）");
    assert!(r.truncated, "超过单条上限要标记截断");
    let recorded = prompt_record_messages(&r);
    assert!(
        recorded[0].content.len() <= 8 * 1024 * 1024,
        "截断后不应超过单条上限"
    );
    assert!(
        recorded[0].content.chars().all(|c| c == 'x'),
        "截断不能切坏 UTF-8 边界"
    );
}

/// 目的：一次请求带很多大调用时，调用参数也要有总预算，不能把正文挤成空、把单条撑爆。
#[test]
fn prompt_history_caps_total_call_arguments() {
    use crate::units::business::llm::api::{Msg, PromptLog, ToolCall};
    let log = PromptLog::new(1);
    let calls = (0..200)
        .map(|i| ToolCall {
            id: format!("call-{i}"),
            name: "run".to_string(),
            args_json: "y".repeat(64 * 1024),
        })
        .collect::<Vec<_>>();
    let msgs = vec![Msg::assistant_calls("正文", calls)];
    let seq = log.record("core", "", "m", &msgs, &[], None);
    let r = log.get(seq).expect("仍要能查到");
    assert!(r.truncated, "调用参数超预算要标记截断");
    let args: usize = r
        .parts
        .iter()
        .filter_map(|p| match p {
            crate::units::business::llm::api::PromptPart::Message { message } => Some(message),
            crate::units::business::llm::api::PromptPart::Tools { .. } => None,
        })
        .flat_map(|m| m.calls.iter())
        .map(|c| c.args_json.len())
        .sum();
    assert!(
        args <= 4 * 1024 * 1024,
        "调用参数总长要受一半预算约束，实际 {args}"
    );
}
