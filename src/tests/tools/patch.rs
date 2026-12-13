//! 目的：钉补丁通道、回档后的读账本与内置工具的错误边界。
//! 管：补丁不 JSON 转义、失败块不写、缺 end 拒绝并报行、回档清读账本、内置 read/list/delete/edit 的错误如实与范围。
//! 不管：补丁解析实现（units/business/tools/）。
//! 联动：src/units/business/tools/、session 回档。

use super::super::builders::*;
use super::super::prelude::*;
use crate::units::business::session_model::api::SINGLE;
#[test]
pub(crate) fn patch_channel_writes_files_without_json_escaping() {
    // 自由格式：信封之后原样跟补丁文本（含中文与换行，完全不转义）；一次两块、落在两个文件。
    let old = s(&["default", "trees", "w", "m0", "note.txt"]);
    let new = s(&["default", "trees", "w", "m0", "out.md"]);
    let body = format!(
        "*** Update File: {}\n*** SEARCH\n旧的第一行\n*** REPLACE\n新的第一行\n*** End File\n*** Add File: {}\n第一行\n第二行「带引号也没事」\n*** End File\n先改这两处。",
        old, new
    );
    let raw = format!("{{\"type\":\"tool\",\"name\":\"patch\"}}\n{}", body);
    let io = Arc::new(InMemorySysIo::new());
    io.seed(
        &["default", "trees", "w", "m0", "note.txt"],
        "旧的第一行\n第二行\n",
    );
    let mut member = BTreeMap::new();
    member.insert(
        "m0".to_string(),
        vec![raw, "{\"type\":\"say\",\"text\":\"改好了\"}".to_string()],
    );
    let mut core = core_with_io_gateway(
        vec![module_of("m0")],
        gw(member, vec!["[]".into()]),
        Arc::clone(&io),
    );
    let sid = core.create_work(work("w", SINGLE, &["m0"])).unwrap().sid;
    let events = with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "改一下",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .unwrap();
    let views = tool_views(&events);
    assert!(views[0].ok, "两块都该成功：{}", views[0].output);
    assert!(
        views[0].output.contains("已应用 2 块改动"),
        "{}",
        views[0].output
    );
    // 补丁正文不上屏：它是工具输入，不是 AI 发言（自由格式工具只显示信封之前那段）
    let rows = transcript_rows(&events);
    assert!(
        rows.iter().all(|r| !r.1.contains("*** Update File")
            && !r.1.contains("*** Add File")
            && !r.1.contains("先改这两处")),
        "补丁正文与之后的散话都不该当成发言：{:?}",
        rows
    );
    assert_eq!(
        io.get(&["default", "trees", "w", "m0", "note.txt"])
            .as_deref(),
        Some("新的第一行\n第二行\n"),
        "只改 SEARCH 指定的那几行"
    );
    // 原样落盘：模型写了几行就是几行（末尾没有空行就不补——与 read/write 的"照原文"口径一致）
    assert_eq!(
        io.get(&["default", "trees", "w", "m0", "out.md"])
            .as_deref(),
        Some("第一行\n第二行「带引号也没事」"),
        "新建文件的整份内容原样落盘（补丁之后那句话没有混进去）"
    );
}

/// 目的：信封通道的补丁正文是空白时单独说"正文是空的"——不能和"没认出任何块"混成一句，
///   否则模型只会去改块语法，改多少遍都还是空。
#[test]
pub(crate) fn an_empty_patch_body_says_so_instead_of_no_markers() {
    let io = Arc::new(InMemorySysIo::new());
    let mut member = BTreeMap::new();
    member.insert(
        "m0".to_string(),
        vec![
            "{\"type\":\"tool\",\"name\":\"patch\"}\n   \n".to_string(),
            "{\"type\":\"say\",\"text\":\"好\"}".to_string(),
        ],
    );
    let mut core = core_with_io_gateway(
        vec![module_of("m0")],
        gw(member, vec!["[]".into()]),
        Arc::clone(&io),
    );
    let sid = core.create_work(work("w", SINGLE, &["m0"])).unwrap().sid;
    let events = with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "改一下",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .unwrap();
    let views = tool_views(&events);
    assert_eq!(views.len(), 1, "{:?}", views.len());
    assert!(!views[0].ok, "空正文不能算成功");
    assert!(
        views[0].output.contains("补丁正文是空的"),
        "要直说正文没带：{}",
        views[0].output
    );
    assert!(
        !views[0].output.contains("没认出任何补丁标记"),
        "空正文不该冒充语法错误：{}",
        views[0].output
    );
}

/// 目的：原生通道的补丁正文走 `body` 参数（不是正文信封，也不要求模型自己转义）。
///   与信封用例成对：同一套块语法，两种传输方式都必须真的落盘。
#[test]
pub(crate) fn native_patch_body_is_the_patch_text() {
    use crate::units::business::llm::api::ToolCall;
    let path = s(&["demo", "a", "note.txt"]);
    let body = format!("*** Add File: {}\n原生补丁正文\n*** End File\n", path);
    let io = Arc::new(InMemorySysIo::new());
    let mut m = native_member(
        "a",
        Arc::clone(&io),
        vec![
            NativeStep::Calls(vec![ToolCall {
                id: "c1".to_string(),
                name: "patch".to_string(),
                args_json: serde_json::json!({ "body": body }).to_string(),
            }]),
            NativeStep::Text("{\"type\":\"say\",\"text\":\"写好了\"}".to_string()),
        ],
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    let prompts = test_prompts();
    let exec = run_execution(std::slice::from_mut(&mut m), "写个文件", &prompts);
    let trace = exec.traces.get("a").expect("应记一条工具行");
    assert_eq!(trace.len(), 1);
    assert!(trace[0].ok, "原生 patch 应成功：{}", trace[0].output);
    assert_eq!(
        io.get(&["demo", "a", "note.txt"]).as_deref(),
        Some("原生补丁正文"),
        "body 参数里的补丁正文要原样落盘"
    );
}

#[test]
pub(crate) fn a_failing_patch_block_writes_nothing_at_all() {
    // 第 2 块找不到 SEARCH：整体不写盘，回执点名第几块、为什么
    let first = s(&["default", "trees", "w", "m0", "a.txt"]);
    let second = s(&["default", "trees", "w", "m0", "b.txt"]);
    let body = format!(
        "*** Add File: {}\n新文件内容\n*** End File\n*** Update File: {}\n*** SEARCH\n这行不存在\n*** REPLACE\nx\n*** End File\n",
        first, second
    );
    let raw = format!("{{\"type\":\"tool\",\"name\":\"patch\"}}\n{}", body);
    let io = Arc::new(InMemorySysIo::new());
    io.seed(&["default", "trees", "w", "m0", "b.txt"], "只有这一行\n");
    let mut member = BTreeMap::new();
    member.insert(
        "m0".to_string(),
        vec![raw, "{\"type\":\"say\",\"text\":\"知道了\"}".to_string()],
    );
    let mut core = core_with_io_gateway(
        vec![module_of("m0")],
        gw(member, vec!["[]".into()]),
        Arc::clone(&io),
    );
    let sid = core.create_work(work("w", SINGLE, &["m0"])).unwrap().sid;
    let events = with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "改两处",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .unwrap();
    let views = tool_views(&events);
    assert!(!views[0].ok, "{}", views[0].output);
    assert!(views[0].output.contains("第 2 块"), "{}", views[0].output);
    assert!(
        views[0].output.contains("没有任何文件被写入"),
        "{}",
        views[0].output
    );
    assert!(views[0].output.contains("找不到"), "{}", views[0].output);
    assert_eq!(
        io.get(&["default", "trees", "w", "m0", "a.txt"]),
        None,
        "第 1 块也不许写盘（原子）"
    );
    assert_eq!(
        io.get(&["default", "trees", "w", "m0", "b.txt"]).as_deref(),
        Some("只有这一行\n"),
        "没改"
    );
}

#[test]
pub(crate) fn a_patch_whose_second_file_fails_writes_neither() {
    // 事务在第 2 个文件失败：第 1 个也不能留下（不是"前面的已经写入"）。
    let first = s(&["default", "trees", "w", "m0", "a.txt"]);
    let second = s(&["default", "trees", "w", "m0", "b.txt"]);
    let body = format!(
        "*** Add File: {}\n甲\n*** End File\n*** Add File: {}\n乙\n*** End File\n",
        first, second
    );
    let raw = format!("{{\"type\":\"tool\",\"name\":\"patch\"}}\n{}", body);
    let io = Arc::new(InMemorySysIo::new());
    io.fail_on(&["default", "trees", "w", "m0", "b.txt"]);
    let mut member = BTreeMap::new();
    member.insert(
        "m0".to_string(),
        vec![raw, "{\"type\":\"say\",\"text\":\"知道了\"}".to_string()],
    );
    let mut core = core_with_io_gateway(
        vec![module_of("m0")],
        gw(member, vec!["[]".into()]),
        Arc::clone(&io),
    );
    let sid = core.create_work(work("w", SINGLE, &["m0"])).unwrap().sid;
    let events = with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "加两个文件",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .unwrap();
    let views = tool_views(&events);
    assert!(!views[0].ok, "{}", views[0].output);
    assert!(
        views[0].output.contains("没有任何文件被写入"),
        "{}",
        views[0].output
    );
    assert_eq!(
        io.get(&["default", "trees", "w", "m0", "a.txt"]),
        None,
        "第 1 个也不许留"
    );
    assert_eq!(io.get(&["default", "trees", "w", "m0", "b.txt"]), None);
}

#[test]
pub(crate) fn a_patch_without_end_marker_is_refused_with_the_line() {
    // 少了 End File：不能猜哪里是结尾（否则补丁后面那句话会被写进文件）
    let target = s(&["default", "trees", "w", "m0", "out.md"]);
    let raw = format!(
        "{{\"type\":\"tool\",\"name\":\"patch\"}}\n*** Add File: {}\n内容\n我改完了。\n",
        target
    );
    let io = Arc::new(InMemorySysIo::new());
    let mut member = BTreeMap::new();
    member.insert(
        "m0".to_string(),
        vec![raw, "{\"type\":\"say\",\"text\":\"知道了\"}".to_string()],
    );
    let mut core = core_with_io_gateway(
        vec![module_of("m0")],
        gw(member, vec!["[]".into()]),
        Arc::clone(&io),
    );
    let sid = core.create_work(work("w", SINGLE, &["m0"])).unwrap().sid;
    let events = with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "加个文件",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .unwrap();
    let views = tool_views(&events);
    assert!(
        !views[0].ok && views[0].output.contains("*** End File"),
        "{}",
        views[0].output
    );
    assert_eq!(
        io.get(&["default", "trees", "w", "m0", "out.md"]),
        None,
        "绝不落盘"
    );
}

#[test]
pub(crate) fn rewind_leaves_the_file_untracked_so_overwrite_is_allowed() {
    // 回档把转录与工作线一起截掉了：这个路径不再受管，按 tracked-only 不拦；
    // 若它仍受管（主线或工作线头里有），门禁会要求重新观察当前版本。
    let io = Arc::new(InMemorySysIo::new());
    let note = s(&["default", "trees", "w", "a", "note.txt"]);
    let write = format!(
        "{{\"type\":\"tool\",\"name\":\"write\",\"args\":{{\"path\":\"{}\",\"content\":\"v1\"}}}}",
        note
    );
    let mut member = BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec![
            write.clone(),
            "{\"type\":\"say\",\"text\":\"写好了\"}".to_string(),
            write.clone(),
            "{\"type\":\"say\",\"text\":\"又写了一次\"}".to_string(),
        ],
    );
    let mut core = core_with_io(
        vec![module_of("a")],
        gw(member, vec!["[]".into()]),
        Arc::clone(&io),
    );
    let sid = core.create_work(work("w", SINGLE, &["a"])).unwrap().sid;
    // 第一轮：新建，放行
    let e1 = with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "写",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .unwrap();
    let v1 = tool_views(&e1);
    assert!(v1[0].ok, "新建文件不需要先读过：{}", v1[0].output);
    // 回档：证据作废
    crate::tests::lifecycle::rewind(
        &mut core,
        &sid,
        crate::units::business::lifecycle::api::RewindTarget::Delete(0),
    )
    .unwrap();
    // 第二轮：路径已存在但未追踪 → 放行（覆盖的是 scratch 内容，不是受管版本）
    let e2 = with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "再写",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .unwrap();
    let v2 = tool_views(&e2);
    assert!(v2[0].ok, "未追踪路径不设读门禁：{}", v2[0].output);
    assert_eq!(
        io.get(&["default", "trees", "w", "a", "note.txt"])
            .as_deref(),
        Some("v1"),
        "写入照常落盘"
    );
}

/// 目的：list：列目录（名字 / 大小，按名字排序）；read 遇到目录**如实引导**到 list，而不是抛 IO 错。
#[test]
pub(crate) fn builtin_list_shows_a_directory_and_read_guides_to_it() {
    let io = InMemorySysIo::new();
    let sb = test_sandbox("a1", &[]);
    io.seed(&["demo", "work", "b.txt"], "bb");
    io.seed(&["demo", "work", "a.md"], "aaaa");
    let work = s(&["demo", "work"]);

    let ls = run_builtin(&sb, &io, "list", &format!("{{\"path\":\"{}\"}}", work));
    assert!(ls.ok, "{}", ls.output);
    assert!(
        ls.output.contains("a.md") && ls.output.contains("b.txt"),
        "{}",
        ls.output
    );
    assert!(ls.output.contains("2 项"), "{}", ls.output);
    let a = ls.output.find("a.md").expect("a.md");
    let b = ls.output.find("b.txt").expect("b.txt");
    assert!(a < b, "该按名字排序：{}", ls.output);

    // read 一个目录：给引导，不给 IO 错。
    let rd = run_builtin(&sb, &io, "read", &format!("{{\"path\":\"{}\"}}", work));
    assert!(!rd.ok, "read 目录不该成功：{}", rd.output);
    assert!(
        rd.output.contains("用 list"),
        "该引导到 list：{}",
        rd.output
    );
}

#[test]
pub(crate) fn builtin_read_range_numbers_lines_and_points_at_the_next_offset() {
    let io = InMemorySysIo::new();
    let sb = test_sandbox("a1", &[]);
    io.seed(&["demo", "work", "note.txt"], "l1\nl2\nl3\nl4\nl5\n");
    let note = s(&["demo", "work", "note.txt"]);
    let read = |args: &str| {
        run_builtin(
            &sb,
            &io,
            "read",
            &format!("{{\"path\":\"{}\",{}}}", note, args),
        )
    };
    // 整读：行号从 1 数起，末尾如实说共几行
    let all = read("\"offset\":1");
    assert!(all.ok, "{}", all.output);
    assert!(
        all.output.contains("1: l1") && all.output.contains("5: l5"),
        "{}",
        all.output
    );
    assert!(
        all.output.contains("已到文件末尾，共 5 行"),
        "{}",
        all.output
    );
    // 区间读：只给这一段，并给出接着读的 offset
    let mid = read("\"offset\":2,\"limit\":2");
    assert!(
        mid.output.contains("2: l2") && mid.output.contains("3: l3"),
        "{}",
        mid.output
    );
    assert!(
        !mid.output.contains("1: l1") && !mid.output.contains("4: l4"),
        "不该越出请求的区间：{}",
        mid.output
    );
    assert!(
        mid.output
            .contains("已显示第 2-3 行，共 5 行；继续读用 offset=4"),
        "{}",
        mid.output
    );
    // 末尾区间：到文件末尾
    let last = read("\"offset\":5,\"limit\":2");
    assert!(
        last.output.contains("5: l5") && last.output.contains("已到文件末尾，共 5 行"),
        "{}",
        last.output
    );
    // 越过末行：不是错误，如实说总行数
    let past = read("\"offset\":9");
    assert!(past.ok, "越过末行要如实告知而不是报错：{}", past.output);
    assert!(
        past.output.contains("超出末行：该文件共 5 行"),
        "{}",
        past.output
    );
}

/// 目的：read 按 offset/limit 取窗口，行号与总行数按整份文件算——不要求从第 1 行开始读。
#[test]
pub(crate) fn builtin_read_window_uses_absolute_line_numbers_and_reports_the_total() {
    let io = InMemorySysIo::new();
    let sb = test_sandbox("a1", &[]);
    let text: String = (1..=3_000).map(|i| format!("l{i}\n")).collect();
    io.seed(&["demo", "work", "many.txt"], &text);
    let path = s(&["demo", "work", "many.txt"]);
    let out = run_builtin(
        &sb,
        &io,
        "read",
        &format!("{{\"path\":\"{}\",\"offset\":2500,\"limit\":2}}", path),
    );
    assert!(out.ok, "{}", out.output);
    assert!(
        out.output.contains("2500: l2500") && out.output.contains("2501: l2501"),
        "{}",
        out.output
    );
    assert!(
        out.output
            .contains("已显示第 2500-2501 行，共 3000 行；继续读用 offset=2502"),
        "{}",
        out.output
    );
}

/// 目的：delete 默认只删文件；目录必须 recursive；共享区与模块目录整体拒绝；路径先校验再动盘。
#[test]
pub(crate) fn builtin_delete_only_sandbox_files_and_honours_recursive() {
    let io = InMemorySysIo::new();
    let sb = test_sandbox("a1", &[]);
    io.seed(&["demo", "a1", "probe.txt"], "探针");
    let probe = abs(&["demo", "a1", "probe.txt"]);
    let out = run_builtin(
        &sb,
        &io,
        "delete",
        &serde_json::json!({ "paths": [probe] }).to_string(),
    );
    assert!(out.ok, "{}", out.output);
    assert_eq!(io.get(&["demo", "a1", "probe.txt"]), None);

    // 目录：默认拒绝，且一个都不删；recursive=true 才整棵删。
    io.seed(&["demo", "a1", "dir", "a.txt"], "a");
    let dir = abs(&["demo", "a1", "dir"]);
    let out = run_builtin(
        &sb,
        &io,
        "delete",
        &serde_json::json!({ "paths": [dir] }).to_string(),
    );
    assert!(!out.ok, "目录默认必须拒绝：{}", out.output);
    assert!(out.output.contains("recursive=true"), "{}", out.output);
    assert!(io.get(&["demo", "a1", "dir", "a.txt"]).is_some());
    let out = run_builtin(
        &sb,
        &io,
        "delete",
        &serde_json::json!({ "paths": [abs(&["demo", "a1", "dir"])], "recursive": true })
            .to_string(),
    );
    assert!(out.ok, "{}", out.output);
    assert_eq!(io.get(&["demo", "a1", "dir", "a.txt"]), None);

    // 共享区不在 delete 的授权面；模块目录（含 userdata）也不在。
    io.seed(&["demo", "work", "shared.txt"], "x");
    let out = run_builtin(
        &sb,
        &io,
        "delete",
        &serde_json::json!({ "paths": [abs(&["demo", "work", "shared.txt"])] }).to_string(),
    );
    assert!(!out.ok);
    assert!(out.output.contains("work_commit"), "{}", out.output);
    assert!(io.get(&["demo", "work", "shared.txt"]).is_some());

    // plain 工作区：共享区可写，delete 与 read/write 同一授权面。
    let mut plain = test_sandbox("a1", &[]);
    plain.shared_writable = true;
    io.seed(&["demo", "work", "plain.txt"], "x");
    let out = run_builtin(
        &plain,
        &io,
        "delete",
        &serde_json::json!({ "paths": [abs(&["demo", "work", "plain.txt"])] }).to_string(),
    );
    assert!(out.ok, "{}", out.output);
    assert_eq!(io.get(&["demo", "work", "plain.txt"]), None);

    let sb2 = test_sandbox("a1", &["data"]);
    let out = run_builtin(
        &sb2,
        &io,
        "delete",
        &serde_json::json!({ "paths": [abs(&["mods", "data", "userdata", "x.txt"])] }).to_string(),
    );
    assert!(!out.ok);
    assert!(out.output.contains("模块"), "{}", out.output);
}

#[test]
pub(crate) fn builtin_arg_mistakes_are_named_and_the_signature_comes_back() {
    let io = InMemorySysIo::new();
    let sb = test_sandbox("a1", &[]);
    io.seed(&["demo", "work", "note.txt"], "内容\n");
    let note = s(&["demo", "work", "note.txt"]);
    let run = |tool: &str, args: &str| run_builtin(&sb, &io, tool, args);
    // 上界由声明给出（不是代码里的手写判断）
    let big = run("read", &format!("{{\"path\":\"{}\",\"limit\":3000}}", note));
    assert!(
        !big.ok && big.output.contains("参数 limit 不能大于 2000"),
        "{}",
        big.output
    );
    assert!(
        big.output.contains("read\n按行窗口读取文本文件（UTF-8）"),
        "失败要把工具签名发回去：{}",
        big.output
    );
    assert!(
        big.output
            .contains("- limit（integer，缺省 2000，不小于 1，不大于 2000）"),
        "{}",
        big.output
    );
    let small = run("read", &format!("{{\"path\":\"{}\",\"offset\":0}}", note));
    assert!(
        !small.ok && small.output.contains("参数 offset 不能小于 1"),
        "{}",
        small.output
    );
    let wrong = run("read", &format!("{{\"path\":{}}}", 1));
    assert!(
        !wrong.ok && wrong.output.contains("参数 path 需要 string"),
        "{}",
        wrong.output
    );
    let unknown = run(
        "read",
        &format!("{{\"path\":\"{}\",\"encoding\":\"utf8\"}}", note),
    );
    assert!(
        !unknown.ok && unknown.output.contains("没有参数 encoding"),
        "{}",
        unknown.output
    );
    let missing = run("write", &format!("{{\"path\":\"{}\"}}", note));
    assert!(
        !missing.ok && missing.output.contains("缺少必填参数 content"),
        "{}",
        missing.output
    );
    let empty = run(
        "grep",
        &format!("{{\"path\":\"{}\",\"pattern\":\"\"}}", note),
    );
    assert!(
        !empty.ok && empty.output.contains("参数 pattern 不能是空字符串"),
        "{}",
        empty.output
    );
    let not_object = run("read", "\"just a string\"");
    assert!(
        !not_object.ok && not_object.output.contains("args 必须是一个参数对象"),
        "{}",
        not_object.output
    );
    let nope = run("nope", "{}");
    assert!(
        !nope.ok && nope.output.contains("未知的内置工具：nope"),
        "{}",
        nope.output
    );
}

/// 目的：原生通道里模型漏了 JSON 转义（body 里是真实换行）时，核心按无歧义方式补好并写明，
///   补丁照常落盘——绝不能退化成"工具收到空参数"再让模型盲猜补丁格式。
#[test]
pub(crate) fn native_patch_args_with_a_bare_newline_are_repaired_not_lost() {
    use crate::units::business::llm::api::ToolCall;
    let path = s(&["demo", "a", "raw.txt"]);
    // 手拼而不是 json!：json! 会替模型转义，就造不出"漏转义"的现场。
    let args = format!(
        "{{\"body\": \"*** Add File: {}{}第一行{}*** End File\"}}",
        path, '\n', '\n'
    );
    let io = Arc::new(InMemorySysIo::new());
    let mut m = native_member(
        "a",
        Arc::clone(&io),
        vec![
            NativeStep::Calls(vec![ToolCall {
                id: "c1".to_string(),
                name: "patch".to_string(),
                args_json: args,
            }]),
            NativeStep::Text("{\"type\":\"say\",\"text\":\"写好了\"}".to_string()),
        ],
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    // 工具面替身默认不修；这里要验的就是"真修复器接进来之后"的行为（生产同装配）。
    m.tools.as_mut().expect("工具面").llm = test_llm_with_repair(Arc::new(
        crate::units::business::llm::api::UnambiguousRepair,
    ));
    let prompts = test_prompts();
    let exec = run_execution(std::slice::from_mut(&mut m), "写个文件", &prompts);
    let trace = exec.traces.get("a").expect("应记一条工具行");
    assert_eq!(trace.len(), 1);
    assert!(trace[0].ok, "补好转义后应真的写入：{}", trace[0].output);
    assert!(
        trace[0].output.contains("补过"),
        "补过要如实留痕，别让模型以为自己的写法本来就对：{}",
        trace[0].output
    );
    assert_eq!(
        io.get(&["demo", "a", "raw.txt"]).as_deref(),
        Some("第一行"),
        "正文要一字不差地落盘"
    );
}

/// 目的：原生参数真的解不出来（缺 body / JSON 没写完）时，回执要说清是参数坏了、这次没执行；
///   不能只说"没认出任何补丁标记"，那会让模型一直去改补丁语法。
#[test]
pub(crate) fn native_patch_args_that_are_not_json_say_why() {
    use crate::units::business::llm::api::ToolCall;
    let io = Arc::new(InMemorySysIo::new());
    let mut m = native_member(
        "a",
        Arc::clone(&io),
        vec![
            NativeStep::Calls(vec![ToolCall {
                id: "c1".to_string(),
                name: "patch".to_string(),
                args_json: "{\"text\":\"x\"}".to_string(),
            }]),
            NativeStep::Calls(vec![ToolCall {
                id: "c2".to_string(),
                name: "patch".to_string(),
                args_json: "{\"body\": \"*** Add File: a.txt".to_string(),
            }]),
            NativeStep::Text("{\"type\":\"say\",\"text\":\"好\"}".to_string()),
        ],
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    let prompts = test_prompts();
    let exec = run_execution(std::slice::from_mut(&mut m), "写个文件", &prompts);
    let trace = exec.traces.get("a").expect("应记工具行");
    assert_eq!(trace.len(), 2, "{trace:?}");
    assert!(
        !trace[0].ok && trace[0].output.contains("没有 body"),
        "缺 body 要单独说清：{}",
        trace[0].output
    );
    assert!(
        !trace[1].ok
            && trace[1].output.contains("不是合法 JSON")
            && trace[1].output.contains("核心没有执行"),
        "JSON 没写完要说坏在哪且没执行：{}",
        trace[1].output
    );
    assert!(
        trace
            .iter()
            .all(|v| !v.output.contains("没认出任何补丁标记")),
        "参数层失败不该冒充补丁语法错误：{trace:?}"
    );
}

/// 目的：同一种失败连着来时，第二次就把"先 read、整行照抄"直接写进回执——
///   顺便钉住 SEARCH 找不到时回显原文（否则模型只能凭记忆猜行）。
#[test]
pub(crate) fn a_repeated_patch_failure_echoes_the_search_and_says_read_first() {
    use crate::units::business::llm::api::ToolCall;
    let path = s(&["demo", "a", "note.txt"]);
    let body = format!(
        "*** Update File: {}\n*** SEARCH\n没有这行\n*** REPLACE\nx\n*** End File\n",
        path
    );
    let io = Arc::new(InMemorySysIo::new());
    io.seed(&["demo", "a", "note.txt"], "只有这行\n");
    let call = || ToolCall {
        id: "c1".to_string(),
        name: "patch".to_string(),
        args_json: serde_json::json!({ "body": body }).to_string(),
    };
    let mut m = native_member(
        "a",
        Arc::clone(&io),
        vec![
            NativeStep::Calls(vec![call()]),
            NativeStep::Calls(vec![call()]),
            NativeStep::Text("{\"type\":\"say\",\"text\":\"好\"}".to_string()),
        ],
        Arc::new(Mutex::new(Vec::new())),
        Arc::new(Mutex::new(Vec::new())),
    );
    let prompts = test_prompts();
    let exec = run_execution(std::slice::from_mut(&mut m), "改一行", &prompts);
    let trace = exec.traces.get("a").expect("应记工具行");
    assert_eq!(trace.len(), 2, "{trace:?}");
    assert!(
        !trace[0].ok && trace[0].output.contains("没有这行"),
        "{}",
        trace[0].output
    );
    assert!(
        trace[0].output.contains("先 read"),
        "找不到就要指路：{}",
        trace[0].output
    );
    assert!(
        !trace[1].ok && trace[1].output.contains("已连续失败 2 次"),
        "第二次同因失败要直说：{}",
        trace[1].output
    );
}
