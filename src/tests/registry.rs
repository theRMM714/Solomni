//! 目的：钉供应商、模型、agent、设置与通道解析的不变式。
//! 管：设置解析通道、供应商生命周期与密钥不泄、上下文 0 回落 128K、核心默认守卫、目录解析、端点候选回落、探测只回写结论、保留目录名。
//! 不管：HTTP 入站（routes.rs）。
//! 联动：src/units/registry/。

use super::builders::*;
use super::prelude::*;
#[test]
pub(crate) fn settings_resolves_model_to_channel() {
    let mut s = Settings::default();
    s.providers.insert(
        "p".into(),
        Provider {
            base_url: "http://x".into(),
            api_key: "k".into(),
        },
    );
    s.models.insert(
        "m".into(),
        ModelEntry {
            name: "展示名".into(),
            api_model: "real-model".into(),
            provider: "p".into(),
            note: String::new(),
            tools: crate::units::pure::registry_model::api::ToolMode::Standard,
            context: 32_000,
            thinking: Default::default(),
        },
    );
    s.core = Some("m".into());
    let ch = s.resolve("m").unwrap();
    assert_eq!(
        ch.model, "real-model",
        "发给供应商的是 api_model，不是展示名"
    );
    assert_eq!(ch.base_url, "http://x");
    // 缺省 = native（工具调用默认走原生）；模型视图也如实带出来
    s.models.insert(
        "d".into(),
        ModelEntry {
            name: "缺省".into(),
            api_model: "d".into(),
            provider: "p".into(),
            note: String::new(),
            tools: Default::default(),
            context: 32_000,
            thinking: Default::default(),
        },
    );
    assert!(s.resolve("d").is_ok(), "缺省形态的模型照样能解析出通道");
    assert_eq!(
        s.model_views()
            .iter()
            .find(|v| v.id == "d")
            .map(|v| v.tools),
        Some(crate::units::pure::registry_model::api::ToolMode::Standard),
        "不填 tools 的模型缺省走原生"
    );
    assert_eq!(
        s.model_views()
            .iter()
            .find(|v| v.id == "m")
            .map(|v| v.tools),
        Some(crate::units::pure::registry_model::api::ToolMode::Standard),
        "模型视图要带上形态（前端显示与探测结果都靠它）"
    );
    assert!(s.resolve("ghost").is_err(), "未知模型必须报错");
    assert_eq!(s.core_channel().unwrap().model, "real-model");
}

#[test]
pub(crate) fn provider_lifecycle_and_key_never_leaks_to_view() {
    let mut core = core_with(vec![module_of("a")], gw(BTreeMap::new(), vec!["[]".into()]));
    let version = core.registry().version();
    core.registry_mut()
        .provider_upsert(version, "p1", "http://x", "sk-密钥XYZ")
        .unwrap();
    for v in core.registry().provider_views() {
        // 展示文案由呈现层拼（runtime 不再提供 CLI 行），"密钥永不出现"这条红线两处都要成立。
        let shown = format!("{}  {}", v.id, v.base_url);
        assert!(!shown.contains("sk-密钥XYZ"), "视图出现密钥：{}", shown);
        assert!(!format!("{:?}", v).contains("sk-密钥XYZ"));
    }
    // 仍被模型引用时拒绝删除供应商（不静默级联）
    let version = core.registry().version();
    core.registry_mut()
        .model_upsert(version, model_draft("m1", "M", "api-m", "p1", "快", 0))
        .unwrap();
    let version = core.registry().version();
    assert!(
        core.registry_mut()
            .provider_remove(version, "p1")
            .unwrap_err()
            .contains("仍被模型引用")
    );
    let version = core.registry().version();
    assert!(core.registry_mut().model_remove(version, "m1").unwrap());
    let version = core.registry().version();
    assert!(core.registry_mut().provider_remove(version, "p1").unwrap());
}

#[test]
pub(crate) fn model_guards_core_default_and_discovery_uses_stored_provider() {
    let catalog = Arc::new(FakeCatalog::new(vec!["m-a".to_string(), "m-b".to_string()]));
    let mut core = core_with_catalog(
        vec![module_of("a")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::clone(&catalog),
    );
    let version = core.registry().version();
    core.registry_mut()
        .provider_upsert(version, "p2", "http://x", "k")
        .unwrap();
    assert_eq!(
        core.registry().discover_models("p2").unwrap(),
        vec!["m-a".to_string(), "m-b".to_string()]
    );
    assert_eq!(catalog.seen.lock().expect("锁")[0], "http://x");
    assert!(
        core.registry()
            .discover_models("ghost")
            .unwrap_err()
            .contains("无此供应商")
    );
    // 引用了不存在的供应商 → 拒绝登记
    let version = core.registry().version();
    assert!(
        core.registry_mut()
            .model_upsert(version, model_draft("bad", "B", "b", "ghost", "", 0))
            .unwrap_err()
            .contains("无此供应商")
    );
    // 核心默认模型不可删；换默认后旧的可删
    let version = core.registry().version();
    assert!(
        core.registry_mut()
            .model_remove(version, "m")
            .unwrap_err()
            .contains("核心默认模型")
    );
    let version = core.registry().version();
    core.registry_mut()
        .model_upsert(version, model_draft("m2", "M2", "api-m2", "p2", "", 0))
        .unwrap();
    let version = core.registry().version();
    assert!(core.registry_mut().core_set_model(version, "m2").unwrap());
    let version = core.registry().version();
    assert!(core.registry_mut().model_remove(version, "m").unwrap());
}

#[test]
pub(crate) fn agent_meta_is_the_single_conversion_from_a_registry_view() {
    let mut core = core_with(vec![module_of("a")], gw(BTreeMap::new(), vec!["[]".into()]));
    agent_upsert_chara(&mut core, "调研", &["a"], "m", "说明", " 严谨 ").unwrap();
    let view = core.registry().agent_views().remove(0);
    let meta = crate::units::pure::registry_model::api::agent_meta(&view);
    assert_eq!(meta.name, view.name);
    assert!(!meta.transient, "登记处来的 agent 不是临时 agent");
    assert_eq!(meta.modules, view.modules);
    assert_eq!(meta.model, view.model);
    assert_eq!(meta.chara, view.chara);
}

#[test]
pub(crate) fn agent_crud_and_work_with_agents() {
    let mut core = core_with(
        vec![module_of("a"), module_of("b")],
        gw(BTreeMap::new(), vec!["[]".into()]),
    );
    assert!(
        agent_upsert(&mut core, "", &["a"], "", "")
            .unwrap_err()
            .contains("不能为空")
    );
    // 模块可以为空：零模块 agent 经 shell / CLI 读写文件，照样合法。
    agent_upsert(&mut core, "零模块", &[], "", "").unwrap();
    assert_eq!(
        core.registry()
            .agent_views()
            .iter()
            .find(|v| v.name == "零模块")
            .unwrap()
            .modules
            .len(),
        0
    );
    let version = core.registry().version();
    assert!(core.registry_mut().agent_remove(version, "零模块").unwrap());
    assert!(
        agent_upsert(&mut core, "x", &["ghost"], "", "")
            .unwrap_err()
            .contains("无此模块")
    );
    assert!(
        agent_upsert(&mut core, "x", &["a"], "nope", "")
            .unwrap_err()
            .contains("无此模型")
    );
    agent_upsert_chara(
        &mut core,
        "调研",
        &["a", "b"],
        "m",
        "说明",
        "  严谨的资料整理者  ",
    )
    .unwrap();
    let views = core.registry().agent_views();
    assert!(
        views.iter().any(|v| v.name == "standard" && v.builtin),
        "内置 standard 预设在列表里"
    );
    assert!(
        views.iter().any(|v| v.name == "proxy" && v.builtin),
        "内置 proxy 预设在列表里"
    );
    let user = views.iter().find(|v| v.name == "调研").expect("用户 agent");
    assert_eq!(user.modules.len(), 2);
    assert_eq!(
        user.chara, "严谨的资料整理者",
        "人设随登记处保存，首尾空白去掉"
    );

    // 组合：一个 agent（多模块合并）
    let spec = SessionSpec {
        context_docs: None,
        worktree: true,
        name: "w".to_string(),
        agent: None,
        tools: None,
        agents: vec![AgentMeta {
            name: "调研".to_string(),
            transient: false,
            modules: vec!["a".to_string(), "b".to_string()],
            connections: Vec::new(),
            model: Some("m".to_string()),
            chara: "严谨的资料整理者".to_string(),
        }],
        task: None,
        permission: None,
        sandbox: decl_of(crate::units::pure::exec_model::api::Side::Host, None),
        workspace: None,
        root: None,
    };
    let opened = core.create_work(spec).unwrap();
    assert_eq!(opened.agents, vec!["调研".to_string()]);
    let meta = core.lifecycle.history_open("w").unwrap().0;
    assert_eq!(meta.agents.len(), 1);
    assert_eq!(meta.agents[0].name, "调研");
    assert_eq!(
        meta.agents[0].chara, "严谨的资料整理者",
        "建会话时人设进会话快照"
    );

    let version = core.registry().version();
    assert!(core.registry_mut().agent_remove(version, "调研").unwrap());
    let views = core.registry().agent_views();
    assert!(!views.iter().any(|v| v.name == "调研"));
    assert!(
        views.iter().all(|v| v.builtin),
        "移除用户 agent 后只剩内置预设：{views:?}"
    );
}

#[test]
pub(crate) fn agent_tools_are_exact_saved_and_used_by_session() {
    let mut core = core_with(vec![module_of("a")], gw(BTreeMap::new(), vec!["[]".into()]));
    agent_upsert_with_tools(
        &mut core,
        "工具甲",
        &["a"],
        "",
        "",
        "",
        &["shell", "filetools_read"],
    )
    .unwrap();
    let view = core
        .registry()
        .agent_views()
        .into_iter()
        .find(|v| v.name == "工具甲")
        .expect("用户 agent");
    assert_eq!(
        view.tools,
        vec!["shell".to_string(), "filetools_read".to_string()]
    );
    assert!(
        agent_upsert_with_tools(&mut core, "工具甲", &["a"], "", "", "", &["ghost_tool"])
            .unwrap_err()
            .contains("无此系统工具"),
        "不在 agent 工具目录里的 id 必须拒绝"
    );
    // 零系统工具是合法清单：用户没加就没有。
    agent_upsert(&mut core, "零工具", &["a"], "", "").unwrap();
    let empty = core
        .registry()
        .agent_views()
        .into_iter()
        .find(|v| v.name == "零工具")
        .expect("零工具 agent");
    assert!(empty.tools.is_empty(), "用户 agent 不继承标准基座工具");
    let spec = SessionSpec {
        context_docs: None,
        worktree: true,
        name: "工具会话".to_string(),
        agent: Some("工具甲".to_string()),
        tools: None,
        agents: Vec::new(),
        task: None,
        permission: None,
        sandbox: decl_of(crate::units::pure::exec_model::api::Side::Host, None),
        workspace: None,
        root: None,
    };
    core.create_work(spec).unwrap();
    let meta = core.lifecycle.history_open("工具会话").unwrap().0;
    assert_eq!(
        meta.spec.tools,
        vec!["shell".to_string(), "filetools_read".to_string()],
        "建会话快照取用户 agent 的完整工具清单"
    );
}

// ---------- 模块清单（内存来源） ----------
#[test]
pub(crate) fn a_probe_writes_back_only_conclusive_results() {
    use crate::units::business::llm::api::ProbeOutcome;
    use crate::units::pure::registry_model::api::ToolMode;
    let fresh = |outcome: ProbeOutcome| {
        let mut core = core_with_gateway(
            vec![],
            ProbeGateway {
                outcome: Arc::new(Mutex::new(outcome)),
            },
        );
        let version = core.registry().version();
        core.registry_mut()
            .provider_upsert(version, "p", "http://x", "k")
            .expect("登记供应商");
        let version = core.registry().version();
        core.registry_mut()
            .model_upsert(version, model_draft("m", "M", "api-m", "p", "", 0))
            .expect("登记模型");
        core
    };
    let mode_of = |core: &Core| {
        core.registry()
            .model_views()
            .iter()
            .find(|v| v.id == "m")
            .map(|v| v.tools)
    };

    // 支持 → 写回 native
    let mut core = fresh(ProbeOutcome::Supported {
        detail: "真的调了".to_string(),
    });
    assert_eq!(
        mode_of(&core),
        Some(ToolMode::Envelope),
        "替身登记成信封；探测前保持原值"
    );
    let version = core.registry().version();
    assert!(matches!(
        core.registry_mut().probe_model_tools(version, "m"),
        Ok(ProbeOutcome::Supported { .. })
    ));
    assert_eq!(
        mode_of(&core),
        Some(ToolMode::Standard),
        "支持就把信封升级为标准"
    );

    // 明确不支持 → 保持信封（不偷偷降级用户选择的 standard / shell-only）
    let mut core = fresh(ProbeOutcome::Unsupported {
        detail: "供应商说 tools 不认识".to_string(),
    });
    let version = core.registry().version();
    assert!(matches!(
        core.registry_mut().probe_model_tools(version, "m"),
        Ok(ProbeOutcome::Unsupported { .. })
    ));
    assert_eq!(
        mode_of(&core),
        Some(ToolMode::Envelope),
        "不支持时信封仍是信封"
    );

    // 无法判定 → 不改（不替用户拍板），但事实照样报回去
    let mut core = fresh(ProbeOutcome::Unknown {
        detail: "没发起调用".to_string(),
    });
    let version = core.registry().version();
    assert!(matches!(
        core.registry_mut().probe_model_tools(version, "m"),
        Ok(ProbeOutcome::Unknown { .. })
    ));
    assert_eq!(
        mode_of(&core),
        Some(ToolMode::Envelope),
        "没法定论就不动登记处"
    );

    // 无此模型 → 如实报错
    let version = core.registry().version();
    assert!(
        core.registry_mut()
            .probe_model_tools(version, "ghost")
            .is_err()
    );
}

/// 目的：目录保留名校验（名单从 `systools/names.yaml` 注入）：大小写不敏感，普通名字放行。
#[test]
pub(crate) fn reserved_directory_names_are_rejected_case_insensitively() {
    let reserved = vec!["work".to_string(), "children".to_string()];
    assert!(
        crate::units::pure::registry_model::api::check_reserved("children", &reserved).is_err()
    );
    assert!(
        crate::units::pure::registry_model::api::check_reserved("CHILDREN", &reserved).is_err(),
        "Windows 文件系统不区分大小写"
    );
    assert!(crate::units::pure::registry_model::api::check_reserved("甲", &reserved).is_ok());
}

/// 目的：登记时就拒掉目录外的档、悬空的默认档与被保留键的片段；删掉仍被模型使用的等级也要拒绝。
#[test]
pub(crate) fn thinking_registration_rejects_unknown_levels_defaults_and_reserved_keys() {
    use crate::units::pure::registry_model::api::ThinkingSpec;
    let mut core = core_with(vec![module_of("a")], gw(BTreeMap::new(), vec!["[]".into()]));
    let version = core.registry().version();
    core.registry_mut()
        .provider_upsert(version, "p1", "http://x", "k")
        .unwrap();
    let bad_level = ThinkingSpec {
        default: None,
        levels: BTreeMap::from([("ultra".to_string(), serde_json::json!("ultra"))]),
    };
    let version = core.registry().version();
    let err = core
        .registry_mut()
        .model_upsert(
            version,
            ModelDraft {
                thinking: bad_level,
                ..model_draft("m", "M", "m", "p1", "", 0)
            },
        )
        .unwrap_err();
    assert!(err.contains("不在全局目录里"), "目录外的档要拒：{}", err);
    let bad_default = ThinkingSpec {
        default: Some("max".to_string()),
        levels: BTreeMap::from([("low".to_string(), serde_json::json!("low"))]),
    };
    let version = core.registry().version();
    let err = core
        .registry_mut()
        .model_upsert(
            version,
            ModelDraft {
                thinking: bad_default,
                ..model_draft("m", "M", "m", "p1", "", 0)
            },
        )
        .unwrap_err();
    assert!(err.contains("默认档位"), "默认档必须被支持：{}", err);
    let bad_key = ThinkingSpec {
        default: None,
        levels: BTreeMap::from([("high".to_string(), serde_json::json!({ "messages": [] }))]),
    };
    let version = core.registry().version();
    let err = core
        .registry_mut()
        .model_upsert(
            version,
            ModelDraft {
                thinking: bad_key,
                ..model_draft("m", "M", "m", "p1", "", 0)
            },
        )
        .unwrap_err();
    assert!(err.contains("不能覆盖请求协议字段"), "保留键要拒：{}", err);
    // 登记一个只用 high 的模型，然后把全局目录里的 high 删掉 = 拒绝并点名模型。
    let version = core.registry().version();
    core.registry_mut()
        .model_upsert(
            version,
            ModelDraft {
                thinking: ThinkingSpec {
                    default: None,
                    levels: BTreeMap::from([("high".to_string(), serde_json::json!("high"))]),
                },
                ..model_draft("m", "M", "m", "p1", "", 0)
            },
        )
        .unwrap();
    let mut app = core.registry().app_settings();
    app.thinking.levels.retain(|l| l.id != "high");
    // Windows 上 require 围栏必须授权写 ACL；这条只验思考目录的引用检查。
    app.sandbox.machine.windows.write_acl = true;
    let version = core.registry().version();
    let err = core
        .registry_mut()
        .set_app_settings(version, app)
        .unwrap_err();
    assert!(err.contains("仍被模型 m 使用"), "删档要拒：{}", err);
}

#[test]
pub(crate) fn limit_settings_reject_impossible_budgets_and_map_to_admission() {
    use crate::units::business::catalog::registry::api::AppSettings;

    let mut app = AppSettings::default();
    assert_eq!(app.admission_limits().outbound, 8);
    assert_eq!(app.admission_limits().outbound_background, 2);
    assert_eq!(app.admission_limits().processes, 8);
    assert_eq!(app.admission_limits().processes_per_owner, 4);
    assert_eq!(app.admission_limits().loopback, 16);
    // 0 = 不限制：总量为 0 时后台份额与单 owner 预算各自独立。
    app.limits.outbound = 0;
    app.limits.outbound_background = 2;
    app.limits.processes = 0;
    app.limits.processes_per_owner = 4;
    let mut core = core_with(vec![module_of("a")], gw(BTreeMap::new(), vec!["[]".into()]));
    let version = core.registry().version();
    core.registry_mut()
        .set_app_settings(version, app.clone())
        .unwrap();

    let mut bad = app.clone();
    bad.limits.outbound = 8;
    bad.limits.outbound_background = 9;
    let version = core.registry().version();
    let err = core
        .registry_mut()
        .set_app_settings(version, bad)
        .unwrap_err();
    assert!(
        err.contains("不能大于 limits.outbound"),
        "后台份额要拒：{}",
        err
    );

    let mut bad = app.clone();
    bad.limits.processes = 8;
    bad.limits.processes_per_owner = 9;
    let version = core.registry().version();
    let err = core
        .registry_mut()
        .set_app_settings(version, bad)
        .unwrap_err();
    assert!(
        err.contains("不能大于 limits.processes"),
        "单 owner 预算要拒：{}",
        err
    );

    let mut bad = app.clone();
    bad.limits.outbound = 65;
    let version = core.registry().version();
    let err = core
        .registry_mut()
        .set_app_settings(version, bad)
        .unwrap_err();
    assert!(err.contains("0..=64"), "越界要拒：{}", err);

    let mut bad = app.clone();
    bad.limits.loopback = 257;
    let version = core.registry().version();
    let err = core
        .registry_mut()
        .set_app_settings(version, bad)
        .unwrap_err();
    assert!(err.contains("0..=256"), "回环越界要拒：{}", err);
}

/// 目的：约定文档名单的默认值与条目校验（名单只是新建会话的缺省，写法要落得下、也读得回）。
/// 约束：条目是工作根下的斜杠相对路径——绝对路径 / 盘符 / 反斜杠 / `..` / 首尾空白 / 重复 / 超条数都要拒。
#[test]
pub(crate) fn context_docs_default_to_two_conventions_and_reject_bad_entries() {
    use crate::units::business::catalog::registry::api::AppSettings;

    let app = AppSettings::default();
    assert_eq!(
        app.context_docs,
        vec!["CLAUDE.md".to_string(), "AGENTS.md".to_string()],
        "默认名单要覆盖两家主流命名，且 CLAUDE.md 在前"
    );

    let mut core = core_with(vec![module_of("a")], gw(BTreeMap::new(), vec!["[]".into()]));
    let version = core.registry().version();
    core.registry_mut()
        .set_app_settings(version, app.clone())
        .expect("默认名单要存得下");

    // 自定义条目（含子目录）合法；空名单也合法 = 这个工作区不注入任何约定文档。
    for ok in [
        vec!["AGENTS.md".to_string()],
        vec!["AGENTS.md".to_string(), "rules/conventions.md".to_string()],
        Vec::new(),
    ] {
        let mut good = app.clone();
        good.context_docs = ok.clone();
        let version = core.registry().version();
        core.registry_mut().set_app_settings(version, good).unwrap();
        assert_eq!(
            core.registry().app_settings().context_docs,
            ok,
            "要读得回同一份名单"
        );
    }

    for (docs, why) in [
        (vec!["/etc/passwd".to_string()], "绝对路径"),
        (vec!["C:/repo/AGENTS.md".to_string()], "盘符"),
        (vec!["..\\secrets.md".to_string()], "反斜杠"),
        (vec!["notes/../x".to_string()], "dotdot 组件"),
        (vec![" AGENTS.md".to_string()], "首尾空白"),
        (
            vec!["AGENTS.md".to_string(), "AGENTS.md".to_string()],
            "重复条目",
        ),
        (vec!["".to_string()], "空条目"),
    ] {
        let mut bad = app.clone();
        bad.context_docs = docs;
        let version = core.registry().version();
        let err = core
            .registry_mut()
            .set_app_settings(version, bad)
            .unwrap_err();
        assert!(err.contains("context_docs"), "{why} 要拒并点名键：{}", err);
    }

    // 条数上限 16。
    let mut too_many = app.clone();
    too_many.context_docs = (0..17).map(|i| format!("d{i}.md")).collect();
    let version = core.registry().version();
    let err = core
        .registry_mut()
        .set_app_settings(version, too_many)
        .unwrap_err();
    assert!(err.contains("16 条"), "超条数要拒：{}", err);
}

#[test]
pub(crate) fn agent_connections_are_validated_saved_and_snapshotted() {
    use crate::units::business::catalog::registry::api::{AgentDraft, save_agent};
    let mut core = core_with(vec![module_of("a")], gw(BTreeMap::new(), vec!["[]".into()]));
    let roster = core.modules_handle().roster();
    let reserved = core.reserved_agents();
    let allowed_tools = core.commands_handle().agent_tool_ids();
    let draft = |connections: Vec<&str>| AgentDraft {
        name: "连接甲".to_string(),
        modules: vec!["a".to_string()],
        connections: connections.into_iter().map(str::to_string).collect(),
        model: String::new(),
        note: String::new(),
        chara: String::new(),
        tools: Vec::new(),
    };
    let known = vec!["remote".to_string()];
    let version = core.registry().version();
    let err = core
        .registry_write(|r| {
            save_agent(
                r,
                version,
                &draft(vec!["remote"]),
                &roster,
                &reserved,
                &allowed_tools,
                &[],
            )
        })
        .unwrap_err();
    assert!(err.contains("无此 MCP 连接"), "未登记的连接要拒：{}", err);
    let version = core.registry().version();
    core.registry_write(|r| {
        save_agent(
            r,
            version,
            &draft(vec!["remote", "remote", " "]),
            &roster,
            &reserved,
            &allowed_tools,
            &known,
        )
    })
    .expect("登记的连接可以保存");
    let view = core
        .registry()
        .agent_views()
        .into_iter()
        .find(|v| v.name == "连接甲")
        .expect("agent 在册");
    assert_eq!(
        view.connections,
        vec!["remote".to_string()],
        "去重保存连接成员"
    );
    let meta = crate::units::pure::registry_model::api::agent_meta(&view);
    assert_eq!(
        meta.connections,
        vec!["remote".to_string()],
        "快照保留连接成员"
    );
    assert!(
        core.registry()
            .agent_views()
            .iter()
            .filter(|v| v.builtin)
            .all(|v| v.connections.is_empty()),
        "内置预设不带连接"
    );
}
