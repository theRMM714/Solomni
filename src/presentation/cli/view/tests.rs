//! 目的：终端渲染的用例与替身：启动页、花名册、菜单、事件词汇的逐行断言。
//! 管：造核心/模块/登记处替身与事件夹具，并用 `term::capture` 断言行文。
//! 不管：生产渲染实现、交互流程与命令解析。
//! 联动：`cli/view.rs`、`cli/term.rs`、`cli/theme.rs`、`docs/presentation/cli/unit-map.md`

use super::*;
use crate::presentation::faces::Faces;
use crate::units::business::runtime::api::Handle;
use crate::units::business::session_ops::api::{
    FilesView, RuntimeDiagnosis, RuntimeReport, SandboxChoices, SessionConfig, SessionEdit,
    SessionOpened, SessionOps, SessionSpec, SessionView, WorkspaceView,
};

use crate::tests::doubles::{
    InMemorySettings, core_with_settings_modules, module_of, module_with_runtimes,
};
use crate::tests::ops_with;
use crate::units::business::catalog::modules::api::{ModulesOps, Roster};
use crate::units::business::catalog::packages::api::Problem;
use crate::units::business::catalog::registry::api::{AppSettings, RegistryOps};
use crate::units::business::llm::api::{ProbeOutcome, ShapeReport};
use crate::units::business::transcript::api::{ContextUsage, LineView, ToolCallView};
use crate::units::business::transcript::api::{DecisionAnswer, DecisionEnvelope, DecisionMessage};
use crate::units::pure::registry_model::api::Agent;
use crate::units::pure::registry_model::api::ModelDraft;
use crate::units::pure::registry_model::api::{AgentToolView, AgentView};
use std::collections::BTreeMap;
use std::sync::Arc;

fn ui(tty: bool) {
    let level = if tty {
        theme::Level::True
    } else {
        theme::Level::None
    };
    term::test_ui(tty, 80, 24, false, true, level);
}
fn said(f: impl FnOnce()) -> Vec<String> {
    term::capture(f).1
}
/// 目的：某一行包含片段即算命中（颜色转义在前，不硬编码整行）。
fn has(lines: &[String], needle: &str) -> bool {
    lines.iter().any(|l| l.contains(needle))
}
fn tool(module: &str, ok: bool, args: &str) -> ToolCallView {
    ToolCallView {
        speaker: "甲".into(),
        module: module.into(),
        name: "ls".into(),
        ok,
        severity: if ok {
            crate::kernel::api::note::Severity::Info
        } else {
            crate::kernel::api::note::Severity::Error
        },
        args: args.into(),
        output: String::new(),
        notes: Vec::new(),
        call_id: "c1".into(),
        reply: 1,
        shell: None,
    }
}
fn usage(exact: bool) -> ContextUsage {
    ContextUsage {
        prompt_tokens: 12_000,
        completion_tokens: 345,
        total_tokens: 12_345,
        window: 128_000,
        exact,
        cache_read: None,
        cache_creation: None,
    }
}
fn map(rows: &[(&str, &[&str])]) -> BTreeMap<String, Vec<String>> {
    rows.iter()
        .map(|(k, vs)| (k.to_string(), vs.iter().map(|v| v.to_string()).collect()))
        .collect()
}
/// 目的：运行报告：各分区都有内容；诊断一条缺包（应被过滤）一条多版本。
fn report() -> RuntimeReport {
    RuntimeReport {
        side: "guest".into(),
        declared: map(&[("a", &["qemu"])]),
        available: map(&[("qemu", &["9.2", "9.1"])]),
        missing: map(&[("b", &["qemu"])]),
        diagnoses: vec![
            RuntimeDiagnosis::Package(Problem::Missing {
                module: "b".into(),
                capability: "qemu".into(),
            }),
            RuntimeDiagnosis::Package(Problem::Ambiguous {
                capability: "qemu".into(),
                versions: vec!["9.2".into(), "9.1".into()],
            }),
        ],
        sandbox_ready: false,
        sandbox_missing: Vec::new(),
        rejected: vec!["坏的清单".into()],
        rejected_packages: vec!["坏的包".into()],
    }
}
fn line(kind: &str, speaker: &str, text: &str) -> LineView {
    LineView {
        kind: kind.into(),
        speaker: speaker.into(),
        line: text.into(),
        ..Default::default()
    }
}
fn tool_line(module: &str, ok: bool, args: &str) -> LineView {
    LineView {
        kind: "tool".into(),
        tool: Some(tool(module, ok, args)),
        ..Default::default()
    }
}
fn transcript() -> Vec<LineView> {
    let mut compacted = line("compacted", "", "旧内容");
    compacted.payload = Some(serde_json::json!({"up_to": 3}));
    // 约定文档注入行：终端只给一行摘要（注入了哪份、多大、截没截），正文不刷进屏。
    let mut doc = LineView::system("系统", "[约定文档 · AGENTS.md]\n规矩一\n规矩二".into());
    doc.payload = Some(serde_json::json!({
        "doc": "AGENTS.md", "bytes": 999u64, "sha256": "ab12", "truncated": true,
    }));
    vec![
        compacted,
        doc,
        tool_line("a", true, "ls  -l"),
        tool_line("", false, ""),
        line("tool", "", ""),
        LineView::user("说", "你好".into()),
        line("", "用户", "自称用户"),
        line("round", "", "第 2 轮"),
        LineView::system("系统", "提醒".into()),
        line("system", "", "多行\n第二行"),
        line("", "", "裸行"),
        LineView::speech("甲", "说", "正文".into()),
    ]
}
fn vocabulary() -> Vec<SessionEvent> {
    vec![
        SessionEvent::Notice("通告".into()),
        SessionEvent::Transcript(transcript()),
        SessionEvent::Ended,
        SessionEvent::DecisionCard {
            card: DecisionCard {
                id: "c1".into(),
                envelope: DecisionEnvelope {
                    role: "gate".into(),
                    name: "甲".into(),
                },
                message: DecisionMessage {
                    title: "选一个".into(),
                    body: String::new(),
                    detail: String::new(),
                },
                options: Vec::new(),
            },
            gate: "g".into(),
            payload: serde_json::Value::Null,
            waiting: Vec::new(),
        },
        SessionEvent::DecisionAnswer(DecisionAnswer {
            card: "c1".into(),
            by: "甲".into(),
            option: "o1".into(),
            note: String::new(),
        }),
        SessionEvent::DecisionVoid {
            cards: vec!["c1".into(), "c2".into()],
            reason: "会话停了".into(),
        },
        SessionEvent::Delta {
            speaker: "甲".into(),
            kind: "text".into(),
            text: "…".into(),
        },
        SessionEvent::Working {
            agent: Some("甲".into()),
        },
        SessionEvent::Working { agent: None },
        SessionEvent::ToolCall(tool("a", true, "ls")),
        SessionEvent::Rewound { events: Vec::new() },
        SessionEvent::Usage {
            usage: usage(true),
            line: 7,
        },
    ]
}
/// 目的：工作面替身：运行报告由用例指定（覆盖报告各分区与报告失败），其余用例一律如实报没装。
struct FakeCore(Result<RuntimeReport, String>);
impl SessionOps for FakeCore {
    fn work_anchor_at(&self, _sid: &str, _line: u64) -> Result<Option<u64>, String> {
        Ok(None)
    }
    fn runtime_report(
        &self,
        _: &crate::units::business::sandbox::api::SandboxDecl,
    ) -> Result<RuntimeReport, String> {
        self.0.clone()
    }
    fn sandbox_choices(
        &self,
        _: Option<&std::path::Path>,
        _: Option<bool>,
    ) -> Result<SandboxChoices, String> {
        Err("没装执行环境选择".into())
    }
    fn fix_plan(
        &self,
        _: &str,
        _: &[String],
    ) -> Result<Vec<crate::units::pure::exec_model::api::FixStep>, String> {
        Err("没装补齐".into())
    }
    fn fix_start(&self, _: &str, _: Vec<String>) -> Result<(), String> {
        Err("没装补齐".into())
    }
    fn workspaces(&self) -> Result<Vec<WorkspaceView>, String> {
        Err("没装工作区清单".into())
    }
    fn workspace_at(&self, _: Option<&std::path::Path>) -> Result<Option<WorkspaceView>, String> {
        Err("没装工作区解析".into())
    }
    fn ambient_workspace(&self, _: &std::path::Path) -> Result<std::path::PathBuf, String> {
        Err("没装启动目录".into())
    }
    fn workspace_shared_root(&self, _: &str) -> Result<std::path::PathBuf, String> {
        Err("没装共享区".into())
    }
    fn create_work(&self, _: SessionSpec) -> Result<(SessionOpened, u64), String> {
        Err("没装建工作".into())
    }
    fn config(&self, _: &str) -> Result<SessionConfig, String> {
        Err("没装配置".into())
    }
    fn edit(&self, _: &str, _: SessionEdit) -> Result<(), String> {
        Err("没装编辑".into())
    }
    fn upload_begin(
        &self,
        _: &str,
        _: &str,
        _: u64,
        _: bool,
    ) -> Result<Option<crate::units::business::session_ops::api::UploadTicket>, String> {
        Err("没装上传".into())
    }
    fn upload_chunk(
        &self,
        _: &str,
        _: u64,
        _: &[u8],
    ) -> Result<crate::units::business::session_ops::api::UploadTicket, String> {
        Err("没装上传".into())
    }
    fn upload_status(
        &self,
        _: &str,
    ) -> Result<crate::units::business::session_ops::api::UploadTicket, String> {
        Err("没装上传".into())
    }
    fn upload_finish(&self, _: &str, _: Option<&str>, _: bool) -> Result<bool, String> {
        Err("没装上传".into())
    }
    fn upload_abort(&self, _: &str) -> Result<(), String> {
        Err("没装上传".into())
    }
    fn files(&self, _: &str) -> Result<FilesView, String> {
        Err("没装文件".into())
    }
    fn exists(&self, _: &str) -> Result<bool, String> {
        Err("没装存在检查".into())
    }
    fn session_views(
        &self,
        _: std::sync::Arc<crate::units::business::session_model::api::HistorySnapshot>,
        _: Option<&str>,
    ) -> Result<Vec<SessionView>, String> {
        Err("没装会话总览".into())
    }
}
/// 目的：模块公地替身：清单读取失败。
struct BrokenModules;
impl ModulesOps for BrokenModules {
    fn roster(&self) -> Result<Roster, String> {
        Err("模块坏了".into())
    }
    fn roster_view(
        &self,
    ) -> Result<crate::units::business::catalog::modules::api::RosterView, String> {
        Err("模块坏了".into())
    }
    fn module_enabled(&self, _: &str) -> Result<bool, String> {
        Ok(false)
    }
    fn config_values(
        &self,
        _: &str,
    ) -> Result<std::collections::BTreeMap<String, serde_json::Value>, String> {
        Err("模块坏了".into())
    }
}
/// 目的：登记处替身：读面全部失败（覆盖设置与 agent 读取的错误出口）。
struct BrokenRegistry;
macro_rules! dead {
    ($($name:ident($($arg:ty),*) => $ret:ty),* $(,)?) => {
        $(fn $name(&self $(, _: $arg)*) -> Result<$ret, String> { Err("登记处坏了".into()) })*
    };
}
impl RegistryOps for BrokenRegistry {
    fn agents(&self) -> Result<Vec<AgentView>, String> {
        Err("登记处坏了".into())
    }
    fn settings(&self) -> Result<AppSettings, String> {
        Err("登记处坏了".into())
    }
    dead! {
        agent_tools() => Vec<AgentToolView>, providers() => Vec<ProviderView>, upsert_provider(u64, &str, &str, &str) => (), remove_provider(u64, &str) => bool,
        models() => Vec<ModelView>, core_model() => Option<String>, upsert_model(u64, ModelDraft) => (),
        remove_model(u64, &str) => bool, set_core_model(u64, &str) => bool, pick_agents(&[String]) => Vec<AgentView>,
        upsert_agent(u64, &str, &[String], &str, &str, &str, &[String]) => (), remove_agent(u64, &str) => bool,
        set_settings(u64, AppSettings) => (), discover_models(&str) => Vec<String>,
        probe_model_tools(u64, &str) => ProbeOutcome, probe_request_shape(&str) => ShapeReport
    }
}
fn agent(modules: &[&str], model: Option<&str>) -> Agent {
    Agent {
        modules: modules.iter().map(|m| m.to_string()).collect(),
        connections: Vec::new(),
        model: model.map(str::to_string),
        note: String::new(),
        chara: String::new(),
        tools: Vec::new(),
    }
}

#[test]
fn startup_lines_read_facts_off_the_registry() {
    let (_h, faces) = ops_with(vec![module_of("a")], Vec::new());
    ui(false);
    let facts = startup_facts(&faces);
    assert_eq!(facts.len(), 4);
    assert!(facts[0].contains("agent 2"), "{}", facts[0]);
    assert!(facts[1].contains("模块 1") && facts[2].contains("执行环境 创建时选择"));
    assert!(facts[3].contains("模型 m"));
    assert!(
        term::capture(startup_tagline)
            .0
            .contains("终端转录中心 · v")
    );
    assert!(startup_status(&faces).contains("● 就绪 · 模型 m · 执行环境创建时选择"));
    let models = faces.registry.models().expect("模型可读");
    assert_eq!(
        model_line(&models[0], Some("m")),
        "m（核心默认）  M → m  [p]"
    );
    assert!(!model_line(&models[0], Some("别的")).contains("（核心默认）"));
    assert_eq!(model_line(&models[0], None), "m  M → m  [p]");
    let p = ProviderView {
        id: "p".into(),
        base_url: "http://test".into(),
    };
    assert_eq!(provider_line(&p), "p  http://test");
    assert_eq!(model_label(None), "（核心默认）");
}
#[test]
fn startup_facts_fall_back_when_reads_fail() {
    let (_h, mut faces) = ops_with(vec![module_of("a")], Vec::new());
    ui(false);
    faces.modules = Arc::new(BrokenModules);
    faces.registry = Arc::new(BrokenRegistry);
    let facts = startup_facts(&faces);
    assert!(facts[0].contains("agent 0") && facts[1].contains("模块 0"));
    assert!(facts[2].contains("执行环境 创建时选择") && facts[3].contains("（未设定）"));
    assert!(startup_status(&faces).contains("（未设定）"));
}
#[test]
fn print_roster_covers_discovery_and_report_sections() {
    let (_h, faces) = ops_with(
        vec![module_of("a"), module_with_runtimes("b", &["qemu"])],
        Vec::new(),
    );
    ui(false);
    let lines = said(|| print_roster(&faces));
    let first = lines.first().expect("有发现行");
    assert!(first.starts_with("[发现]") && first.contains('a') && first.contains('b'));
    assert!(has(&lines, "a 的能力") && has(&lines, "运行能力 qemu"));
    let (_h, mut faces) = ops_with(vec![module_of("a")], Vec::new());
    ui(false);
    faces.session_ops = Arc::new(FakeCore(Ok(report())));
    let rows = said(|| print_roster(&faces));
    let needles = concat!(
        "[拒收] 坏的清单|",
        "[运行包] 执行环境 guest；包库：qemu 9.2/9.1|",
        "[缺运行包] 模块 b 需要 qemu；把包放进依赖文件夹 runtimes/|",
        "[执行环境诊断] 运行包 qemu 有多个版本，需用户定版：9.2、9.1|",
        "[运行包拒收] 坏的包",
    );
    for needle in needles.split('|') {
        assert!(has(&rows, needle), "缺片段：{needle}");
    }
    assert!(!has(&rows, "包库里没有"), "缺包诊断由缺运行包分区说完");
    let (_h, faces) = ops_with(Vec::new(), Vec::new());
    ui(false);
    assert!(has(&said(|| print_roster(&faces)), "（无模块）"));
}
#[test]
fn print_roster_and_menu_report_read_errors() {
    let (_h, mut faces) = ops_with(vec![module_of("a")], Vec::new());
    ui(false);
    faces.modules = Arc::new(BrokenModules);
    assert!(has(&said(|| print_roster(&faces)), "[错误] 模块坏了"));
    let (_h, mut faces) = ops_with(vec![module_of("a")], Vec::new());
    faces.session_ops = Arc::new(FakeCore(Err("报告坏了".into())));
    assert!(has(&said(|| print_roster(&faces)), "[错误] 报告坏了"));
    let (_h, mut faces) = ops_with(vec![module_of("a")], Vec::new());
    faces.registry = Arc::new(BrokenRegistry);
    assert!(has(&said(|| print_menu(&faces)), "[错误] 登记处坏了"));
}
#[test]
fn print_menu_lists_agents_or_says_there_are_none() {
    let (_h, faces) = ops_with(Vec::new(), Vec::new());
    ui(false);
    let lines = said(|| print_menu(&faces));
    assert!(has(&lines, "可唤起 agent"), "{lines:?}");
    assert!(
        has(&lines, "standard") && has(&lines, "proxy"),
        "内置预设也能被唤起：{lines:?}"
    );
    let store = InMemorySettings::new();
    {
        let mut s = store.s.lock().expect("锁");
        s.agents.insert("甲".into(), agent(&["a"], Some("m")));
        s.agents.insert("乙".into(), agent(&["b"], None));
    }
    ui(false);
    let h =
        Handle::spawn(core_with_settings_modules(store, vec![module_of("a")])).expect("起核心线程");
    let faces = Faces::from_handle(&h);
    let lines = said(|| print_menu(&faces));
    assert!(has(&lines, "a · 模型 m"), "agent 的模块与默认模型");
    assert!(has(&lines, "b · 模型 （核心默认）"), "没设模型用核心默认");
}
#[test]
fn rich_renders_the_event_vocabulary() {
    ui(true);
    let lines = said(|| render_rich(&vocabulary()));
    let needles = concat!(
        "通告|甲 开始干活，稍等|选一个|甲 在等你作答|甲 答了 c1：选了 o1|",
        "作废 2 张没答的卡（c1、c2）：会话停了|",
        "约定文档 AGENTS.md · 全文 999 字节，已截断（正文只进模型，不在这里刷屏）",
    );
    for needle in needles.split('|') {
        assert!(has(&lines, needle), "富渲染缺片段：{needle}");
    }
    assert!(
        lines.iter().all(|l| !l.contains("规矩一")),
        "约定文档的正文不刷进终端：{lines:?}"
    );
    assert_eq!(lines.iter().filter(|l| l.contains("开始干活")).count(), 1);
    assert!(
        lines.iter().all(|l| !l.contains("上下文")),
        "用量写在状态行"
    );
    assert!(term::status_snapshot().contains("● 上下文 12.3k/128.0k（实计）"));
    let _ = term::capture(|| {
        render_rich(&[SessionEvent::Usage {
            usage: usage(false),
            line: 8,
        }])
    });
    assert!(
        term::status_snapshot().contains("（估算）"),
        "未实计时标估算"
    );
}
#[test]
fn plain_renders_flat_text() {
    ui(false);
    let lines = said(|| render_plain(&vocabulary()));
    let needles = concat!(
        "通告|---- 转录 ----|",
        "[压缩] 第 3 行之前已压成摘要；此后原样保留（仍可查看）：\n旧内容|",
        "[系统] 提醒|正文|",
        "[裁决] 有一张卡在等你：选一个（甲）——按提示作答|[裁决] 甲 答了 c1：选了 o1|",
        "[裁决] 作废 2 张没答的卡（c1、c2）：会话停了|",
        "约定文档 AGENTS.md · 全文 999 字节，已截断（正文只进模型，不在这里刷屏）",
    );
    for needle in needles.split('|') {
        assert!(has(&lines, needle), "纯文本缺片段：{needle}");
    }
    assert!(
        lines.iter().all(|l| !l.contains("规矩一")),
        "纯文本同样只给摘要，正文不进终端：{lines:?}"
    );
}
#[test]
fn render_picks_rich_for_tty_and_plain_otherwise() {
    ui(true);
    let lines = said(|| render(&[SessionEvent::Notice("彩色行".into())]));
    assert_ne!(lines[0], "彩色行", "TTY 走富渲染（带颜色转义）");
    assert!(has(&lines, "彩色行"));
    ui(false);
    assert_eq!(
        said(|| render(&[SessionEvent::Notice("素色行".into())])),
        vec!["素色行"]
    );
}
#[test]
fn print_tool_marks_results_and_trims_args() {
    ui(true);
    let ok = said(|| print_tool(&tool("a", true, "cmd  a   b")));
    assert!(has(&ok, "a.ls") && has(&ok, "cmd a b") && has(&ok, "✓"));
    let failed = said(|| print_tool(&tool("", false, &"x".repeat(100))));
    assert!(has(&failed, "ls") && has(&failed, "✗"));
    let mut warned = tool("", true, "ok");
    warned.severity = crate::kernel::api::note::Severity::Warning;
    let warning = said(|| print_tool(&warned));
    assert!(
        has(&warning, "!") && !has(&warning, "✓") && !has(&warning, "✗"),
        "成功但带 warning 用黄叹号：{warning:?}"
    );
    assert!(!has(&failed, &"x".repeat(65)), "长参数预览会被截断");
    assert_eq!(arg_preview(""), "");
    assert_eq!(arg_preview("  a \n b  "), "a b");
    assert!(width::cols(&arg_preview(&"y".repeat(100))) <= 64);
    assert_eq!(tokens(9_999), "9999");
    assert_eq!(tokens(10_000), "10.0k");
    assert_eq!(tokens(12_345), "12.3k");
}
