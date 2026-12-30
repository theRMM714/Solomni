//! 目的：会话视图与动作——会话创建、设置、权限档、思考档、工作名与配置快照。
//! 管：动作入参校验、视图字段、会话编辑在生成中的拒绝、档位切换的落盘。
//! 不管：压缩（`compaction.rs`）、动作目录本身（`tools.rs`）。
//! 联动：`src/units/business/runtime/api/action.rs` 与 `src/units/session/api`。

use super::super::builders::decl_of;
use super::super::doubles::{decl, model_draft, module_of, module_with_runtimes};
use super::super::{ops_with, single_work, slow_ops};
use super::support::spawn;
use crate::presentation::faces::Faces;
use crate::units::business::runtime::api::{Caller, CommandCall, CommandResult};
use crate::units::business::session_ops::api::{
    ConfigAgent, SessionEdit, SessionSpec, WorkOps, WorkWriteTarget,
};
use crate::units::business::turn::turn::api::Output;
use crate::units::pure::registry_model::api::AgentMeta;
use std::sync::Arc;
use std::time::{Duration, Instant};

#[test]
fn provider_usage_is_exposed_in_session_view_and_persisted() {
    use crate::units::business::llm::api::TokenUsage;
    let mut member = std::collections::BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec!["{\"type\":\"say\",\"text\":\"完成\"}".to_string()],
    );
    let gateway = super::super::doubles::ScriptGateway::new(member, vec![])
        .with_usage(TokenUsage::new(900, 120, Some(1020)));
    let handle = crate::units::business::runtime::api::Handle::spawn(
        super::super::doubles::core_with_gateway(vec![module_of("a")], gateway),
    )
    .expect("起核心线程");
    let faces = crate::presentation::faces::Faces::from_handle(&handle);
    let sid = faces
        .session_ops
        .create_work(single_work("w", &["a"]))
        .expect("建会话")
        .0
        .sid;
    faces
        .turn
        .say(
            &sid,
            "做一下",
            crate::units::business::turn::turn::api::Output::Final,
        )
        .expect("一轮");

    let views = faces
        .session_ops
        .session_views(&faces.history.list().expect("列表"))
        .expect("视图");
    let view = views.iter().find(|v| v.sid == sid).expect("会话在视图里");
    let ctx = view.context.expect("单 agent 会话有上下文用量");
    assert_eq!(ctx.total_tokens, 1020);
    assert_eq!(ctx.prompt_tokens, 900);
    assert!(ctx.exact, "供应商回的 usage 要标成精确");
    assert!(ctx.window > 0, "窗口来自登记处（缺省 128K）");
    let totals = view.usage_totals;
    assert_eq!(totals.calls, 1, "累计花费要记住调用次数");
    assert_eq!(totals.prompt, 900, "累计要记住输入总量");
    assert_eq!(totals.completion, 120, "累计要记住输出总量");
    assert_eq!(totals.cache_read, 0, "这份 usage 没报缓存读");

    // 落盘：刷新/重建读的是同一条 usage 事件，不靠内存里那份。
    let (_, events) = faces.history.open(&sid).expect("读流水");
    assert!(
        events.iter().any(|e| {
            e.get("type").and_then(|t| t.as_str()) == Some("usage")
                && e.get("total_tokens").and_then(|n| n.as_u64()) == Some(1020)
        }),
        "流水里要有 usage 事件"
    );
    let last = crate::units::business::transcript::api::Content::of_events(&events)
        .last_usage()
        .expect("读回用量");
    assert_eq!(last.total_tokens, 1020);

    // 跨回合累加：第二轮的用量叠在 meta 的同一本账上，不覆盖也不清零。
    faces
        .turn
        .say(
            &sid,
            "再做一件",
            crate::units::business::turn::turn::api::Output::Final,
        )
        .expect("第二轮");
    let views = faces
        .session_ops
        .session_views(&faces.history.list().expect("列表"))
        .expect("视图");
    let totals = views
        .iter()
        .find(|v| v.sid == sid)
        .expect("会话在视图里")
        .usage_totals;
    assert_eq!(totals.calls, 2, "第二轮也要累计调用次数");
    assert_eq!(totals.prompt, 1800, "输入按轮相加");
    assert_eq!(totals.completion, 240, "输出按轮相加");
}

#[test]
fn unique_work_name_falls_back_and_appends_a_suffix() {
    use crate::units::business::agentloop::api::unique_work_name;
    let (_h, faces) = ops_with(vec![module_of("a")], Vec::new());
    let exists = |n: &str| faces.session_ops.exists(n).expect("查占用");
    assert_eq!(unique_work_name("", "single", exists), "single");
    assert_eq!(unique_work_name("  取名  ", "single", exists), "取名");
    faces
        .session_ops
        .create_work(single_work("w", &["a"]))
        .expect("建会话");
    assert_eq!(unique_work_name("w", "x", exists), "w-2");
    faces
        .session_ops
        .create_work(single_work("w-2", &["a"]))
        .expect("建会话");
    assert_eq!(unique_work_name("w", "x", exists), "w-3");
}

#[test]
fn single_mode_merges_multiple_agents_into_one_transient() {
    let (_h, faces) = ops_with(vec![module_of("a"), module_of("b")], Vec::new());
    faces
        .registry
        .upsert_agent("甲", &["a".to_string(), "b".to_string()], "", "", "", &[])
        .expect("建 agent");
    faces
        .registry
        .upsert_agent("乙", &["b".to_string()], "", "", "", &[])
        .expect("建 agent");
    let picked: Vec<AgentMeta> = faces
        .registry
        .agents()
        .expect("读登记处")
        .iter()
        .map(crate::units::pure::registry_model::api::agent_meta)
        .collect();
    let (opened, _) = faces
        .session_ops
        .create_work(SessionSpec {
            context_docs: None,
            worktree: true,
            name: "组合".to_string(),
            agent: None,
            tools: None,
            agents: picked,
            task: None,
            permission: None,
            sandbox: decl_of(crate::units::pure::exec_model::api::Side::Host, None),
            workspace: None,
            root: None,
        })
        .expect("建工作");
    assert_eq!(
        opened.agents,
        vec!["组合".to_string()],
        "多个点名并成一个临时组合"
    );
    let (meta, _) = faces.history.open("组合").expect("读 meta");
    let mut modules = meta.agents[0].modules.clone();
    modules.sort();
    assert_eq!(
        modules,
        vec!["a".to_string(), "b".to_string()],
        "模块去重（顺序随登记处遍历序，不额外断言）"
    );
    assert!(meta.agents[0].transient, "并出来的「组合」是临时 agent");
}

/// 目的：选一个不在登记处的已存 agent 建不出来（没有现拼身份的旁路）。
#[test]
fn an_unknown_agent_cannot_be_created() {
    let (_h, faces) = ops_with(vec![module_of("a"), module_of("b")], Vec::new());
    let mut spec = super::super::single_work("拼的", &["a", "b"]);
    spec.agent = Some("custom".to_string());
    spec.agents.clear();
    let why = match faces.session_ops.create_work(spec) {
        Ok(_) => panic!("不在登记处的 agent 必须拒绝"),
        Err(e) => e,
    };
    assert!(
        why.contains("custom"),
        "错误要说清是哪个 agent 不在登记处：{why}"
    );
}
#[test]
fn editing_is_refused_while_a_session_is_generating() {
    let (_h, faces, _ticks) = slow_ops(vec![module_of("a")]);
    let sid = faces
        .session_ops
        .create_work(single_work("w", &["a"]))
        .expect("建会话")
        .0
        .sid;
    // 编辑体照抄当前配置（空名单会被"至少要有一个 agent"挡掉，那是另一条规则）。
    let cfg = faces.session_ops.config(&sid).expect("读配置");
    let edit = || SessionEdit {
        agents: cfg.agents.clone(),
        sandbox: crate::units::business::sandbox::api::SandboxDecl::host(),
        permission: None,
        shared: None,
    };
    faces
        .session_ops
        .edit(&sid, edit())
        .expect("没在生成时可以改");

    let worker = {
        let turn = Arc::clone(&faces.turn);
        let sid = sid.clone();
        std::thread::spawn(move || turn.say(&sid, "慢慢来", Output::Stream))
    };
    let deadline = Instant::now() + Duration::from_secs(10);
    while !faces.turn.is_running(&sid) {
        assert!(Instant::now() < deadline, "生成没有启动");
        std::thread::sleep(Duration::from_millis(5));
    }
    let err = faces.session_ops.edit(&sid, edit()).unwrap_err();
    assert!(err.contains("正在生成中"), "生成中必须拒绝改配置：{err}");

    assert!(!faces.runtime.stop(&sid).is_empty(), "停掉它");
    let _ = worker.join();
    faces.session_ops.edit(&sid, edit()).expect("收尾后可以改");
    assert!(
        faces.session_ops.edit("没这个会话", edit()).is_err(),
        "无此会话要如实报错"
    );
}

#[test]
fn set_settings_action_accepts_max_guests() {
    let (_h, faces) = ops_with(vec![module_of("a")], Vec::new());
    // Windows 上 require 围栏必须授权写 ACL，否则设置本身不合法；这条只验动作参数。
    let mut st = faces.registry.settings().expect("读设置");
    st.sandbox.machine.windows.write_acl = true;
    faces
        .registry
        .set_settings(st)
        .expect("准备 Windows 合法的沙箱策略");
    faces
        .commands
        .execute(CommandCall {
            id: "set_settings".to_string(),
            args: serde_json::json!({ "max_guests": 5 }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("set_settings 应接受 max_guests");
    assert_eq!(faces.registry.settings().expect("读设置").max_guests, 5);
}

#[test]
fn set_settings_action_accepts_storage() {
    let (_h, faces) = ops_with(vec![module_of("a")], Vec::new());
    let mut st = faces.registry.settings().expect("读设置");
    st.sandbox.machine.windows.write_acl = true;
    faces
        .registry
        .set_settings(st)
        .expect("准备 Windows 合法的沙箱策略");
    faces
        .commands
        .execute(CommandCall {
            id: "set_settings".to_string(),
            args: serde_json::json!({ "storage": {
                "periodic_gc": false,
                "gc_interval_minutes": 30,
                "cache_cap_gib": 7,
                "cache_keep_days": 11,
                "build_volume_gib": 9,
                "min_free_gib": 3,
                "log_keep_days": 5
            } }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("set_settings 应接受 storage");
    let got = faces.registry.settings().expect("读设置").storage;
    assert!(!got.periodic_gc);
    assert_eq!(got.gc_interval_minutes, 30);
    assert_eq!(got.cache_cap_gib, 7);
    assert_eq!(got.cache_keep_days, 11);
    assert_eq!(got.build_volume_gib, 9);
    assert_eq!(got.min_free_gib, 3);
    assert_eq!(got.log_keep_days, 5);
}

#[test]
fn set_settings_action_accepts_limits() {
    let (_h, faces) = ops_with(vec![module_of("a")], Vec::new());
    let mut st = faces.registry.settings().expect("读设置");
    st.sandbox.machine.windows.write_acl = true;
    faces
        .registry
        .set_settings(st)
        .expect("准备 Windows 合法的沙箱策略");
    faces
        .commands
        .execute(CommandCall {
            id: "set_settings".to_string(),
            args: serde_json::json!({ "limits": {
                "outbound": 12,
                "outbound_background": 3,
                "processes": 10,
                "processes_per_owner": 5,
                "loopback": 24
            } }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("set_settings 应接受 limits");
    let got = faces.registry.settings().expect("读设置").limits;
    assert_eq!(got.outbound, 12);
    assert_eq!(got.outbound_background, 3);
    assert_eq!(got.processes, 10);
    assert_eq!(got.processes_per_owner, 5);
    assert_eq!(got.loopback, 24);

    let err = faces
        .commands
        .execute(CommandCall {
            id: "set_settings".to_string(),
            args: serde_json::json!({ "limits": { "outbound": 2, "outbound_background": 3 } }),
            caller: Caller::User,
            out: Output::Final,
        })
        .unwrap_err();
    assert!(err.contains("outbound_background"), "{err}");
}

#[test]
fn set_settings_action_accepts_compact_options() {
    let (_h, faces) = ops_with(vec![module_of("a")], Vec::new());
    let mut st = faces.registry.settings().expect("读设置");
    st.sandbox.machine.windows.write_acl = true;
    faces
        .registry
        .set_settings(st)
        .expect("准备 Windows 合法的沙箱策略");
    faces
        .commands
        .execute(CommandCall {
            id: "set_settings".to_string(),
            args: serde_json::json!({ "compact_keep_percent": 20, "compact_model": "m" }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("set_settings 应接受压缩选项");
    let got = faces.registry.settings().expect("读设置");
    assert_eq!(got.compact_keep_percent, 20);
    assert_eq!(got.compact_model, "m");

    let err = faces
        .commands
        .execute(CommandCall {
            id: "set_settings".to_string(),
            args: serde_json::json!({ "compact_model": "nope" }),
            caller: Caller::User,
            out: Output::Final,
        })
        .unwrap_err();
    assert!(err.contains("compact_model"), "{err}");
}

#[test]
fn set_settings_action_rejects_prompt_history_overflow() {
    let (_h, faces) = ops_with(vec![module_of("a")], Vec::new());
    let mut st = faces.registry.settings().expect("读设置");
    st.sandbox.machine.windows.write_acl = true;
    faces
        .registry
        .set_settings(st)
        .expect("准备 Windows 合法的沙箱策略");
    let before = faces.registry.settings().expect("读设置").prompt_history;

    // 300 若按 `as u8` 截断会变成 44，绕过校验；必须按超界拒绝。
    let err = faces
        .commands
        .execute(CommandCall {
            id: "set_settings".to_string(),
            args: serde_json::json!({ "prompt_history": 300 }),
            caller: Caller::User,
            out: Output::Final,
        })
        .unwrap_err();
    assert!(err.contains("prompt_history"), "{err}");
    assert_eq!(
        faces.registry.settings().expect("读设置").prompt_history,
        before,
        "超界值不能写进设置"
    );

    faces
        .commands
        .execute(CommandCall {
            id: "set_settings".to_string(),
            args: serde_json::json!({ "prompt_history": 3 }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("set_settings 应接受范围内的请求记录条数");
    assert_eq!(faces.registry.settings().expect("读设置").prompt_history, 3);
}

#[test]
fn set_settings_action_accepts_external_tool_registrations() {
    let (_h, faces) = ops_with(vec![module_of("a")], Vec::new());
    let mut st = faces.registry.settings().expect("读设置");
    st.sandbox.machine.windows.write_acl = true;
    faces
        .registry
        .set_settings(st)
        .expect("准备 Windows 合法的沙箱策略");
    // 设置页保存时三个登记值一起提交；动作声明漏一个就整次保存被拒，界面只看到"没保存"。
    faces
        .commands
        .execute(CommandCall {
            id: "set_settings".to_string(),
            args: serde_json::json!({
                "qemu_path": " C:/tools/qemu.exe ",
                "virtiofsd_path": "C:/tools/virtiofsd.exe",
                "smbd_path": ""
            }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("set_settings 应接受三个外部工具登记值");
    let got = faces.registry.settings().expect("读设置");
    assert_eq!(got.qemu_path, "C:/tools/qemu.exe");
    assert_eq!(got.virtiofsd_path, "C:/tools/virtiofsd.exe");
    assert_eq!(got.smbd_path, "", "空串 = 清空登记");
}

#[test]
fn create_session_and_config_carry_chara_as_a_snapshot() {
    let (_h, faces) = ops_with(vec![module_of("a")], Vec::new());
    let done = faces
        .commands
        .execute(CommandCall {
            id: "session_create".to_string(),
            args: serde_json::json!({
                "name": "w-chara",
                "agents": [{
                    "name": "甲",
                    "transient": true,
                    "modules": ["a"],
                    "chara": "建会话时写的人设"
                }],
                "sandbox": {"policy": "host"}
            }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("建会话");
    let CommandResult::Done(v) = done else {
        panic!("建会话应同步完成");
    };
    let sid = v["sid"].as_str().expect("sid").to_string();
    let (meta, _) = faces.history.open(&sid).expect("读 meta");
    assert_eq!(meta.agents[0].chara, "建会话时写的人设");
    // 会话配置里的人设是 copy：允许临时改，写回同一份快照。
    faces
        .session_ops
        .edit(
            &sid,
            SessionEdit {
                agents: vec![ConfigAgent {
                    name: "甲".to_string(),
                    modules: vec!["a".to_string()],
                    model: String::new(),
                    chara: "会话里临时改的人设".to_string(),
                }],
                sandbox: crate::units::business::sandbox::api::SandboxDecl::host(),
                permission: None,
                shared: None,
            },
        )
        .expect("改配置");
    let (meta, _) = faces.history.open(&sid).expect("读回 meta");
    assert_eq!(meta.agents[0].chara, "会话里临时改的人设");
}

#[test]
fn human_inline_temp_agent_carries_its_own_tool_list() {
    let (_h, faces) = ops_with(vec![module_of("a")], Vec::new());
    let create = |name: &str, tools: Option<Vec<&str>>| {
        let mut agent = serde_json::json!({ "name": "甲", "transient": true, "modules": ["a"] });
        if let Some(tools) = tools {
            agent["tools"] = serde_json::json!(tools);
        }
        faces.commands.execute(CommandCall {
            id: "session_create".to_string(),
            args: serde_json::json!({
                "name": name,
                "agents": [agent],
                "sandbox": {"policy": "host"}
            }),
            caller: Caller::User,
            out: Output::Final,
        })
    };
    let CommandResult::Done(v) =
        create("w-inline-tools", Some(vec!["shell", "filetools_read"])).expect("建会话")
    else {
        panic!("建会话应同步完成");
    };
    let sid = v["sid"].as_str().expect("sid").to_string();
    let (meta, _) = faces.history.open(&sid).expect("读 meta");
    assert_eq!(
        meta.spec.tools,
        vec!["shell".to_string(), "filetools_read".to_string()],
        "人类内联临时 agent 用请求里的完整工具清单"
    );
    // 没给 tools 也不回落 standard：用户没加就是没有。
    let CommandResult::Done(v) = create("w-inline-empty", None).expect("建空工具会话") else {
        panic!("建会话应同步完成");
    };
    let sid = v["sid"].as_str().expect("sid").to_string();
    let (meta, _) = faces.history.open(&sid).expect("读 meta");
    assert!(
        meta.spec.tools.is_empty(),
        "内联临时 agent 不继承标准基座工具"
    );
    let err = create("w-inline-bad", Some(vec!["ghost_tool"])).unwrap_err();
    assert!(err.contains("无此系统工具"), "{err}");
}

/// 目的：工作区先于会话——动作面先落一个工作区，会话只加入它（名字不再自动开工作区）。
/// 为什么：多会话共用一个工作区时，删除一个会话不能回收别人用的授权；回收的单位是工作区。
#[test]
fn create_workspace_action_lands_one_place_and_sessions_join_it() {
    let (_h, faces) = ops_with(vec![module_of("a")], Vec::new());
    let done = faces
        .commands
        .execute(CommandCall {
            id: "create_workspace".to_string(),
            args: serde_json::json!({ "name": "ws-one" }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("建工作区");
    let CommandResult::Done(v) = done else {
        panic!("建工作区应同步完成");
    };
    assert_eq!(v["id"], "ws-one");
    assert_eq!(v["name"], "ws-one");
    assert_eq!(
        v["trees"].as_array().map(|t| t.len()),
        Some(0),
        "新工作区还没有会话树"
    );
    // 会话只加入已有的工作区：给 workspace 就不再按会话名开一个。
    let done = faces
        .commands
        .execute(CommandCall {
            id: "session_create".to_string(),
            args: serde_json::json!({
                "name": "s-one",
                "agents": [{ "name": "甲", "transient": true, "modules": ["a"] }],
                "sandbox": {"policy": "host"},
                "workspace": "ws-one"
            }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("在建好的工作区里开会话");
    let CommandResult::Done(v) = done else {
        panic!("建会话应同步完成");
    };
    let sid = v["sid"].as_str().expect("sid").to_string();
    let (meta, _) = faces.history.open(&sid).expect("读 meta");
    assert_eq!(meta.workspace.id, "ws-one");
    let ws = faces.session_ops.workspaces().expect("列工作区");
    assert_eq!(ws.len(), 1, "会话不能自己再开一个工作区");
    assert_eq!(ws[0].trees, vec!["s-one".to_string()], "会话名就是树名");
    // 没有这个工作区：如实报错，不偷偷新建一个。
    let err = faces
        .commands
        .execute(CommandCall {
            id: "session_create".to_string(),
            args: serde_json::json!({
                "name": "s-two",
                "agents": [{ "name": "乙", "transient": true, "modules": ["a"] }],
                "sandbox": {"policy": "host"},
                "workspace": "no-such"
            }),
            caller: Caller::User,
            out: Output::Final,
        })
        .unwrap_err();
    assert!(err.contains("没有这个工作区"), "{err}");
    assert_eq!(
        faces.session_ops.workspaces().expect("列工作区").len(),
        1,
        "失败不落半成品"
    );
}

/// 目的：快速开始绑外部根——工作区按目录名命名（不是会话名），同根第二个会话加入同一工作区。
/// 为什么：工作区名 = 根目录名是产品约定；会话名只是这次树的名字，不能渗进工作区标识。
#[test]
fn quick_start_with_root_names_workspace_after_directory_and_reuses_it() {
    // 隔离产品根 + 兄弟外部根（真 FsWorkspace 落盘）：仓库根与 dev.js 注入的临时目录都过不了互相包含校验。
    let base = crate::tests::scratch("ws-quickstart-root");
    let product = base.join("product");
    let dir = base.join("proj");
    std::fs::create_dir_all(&product).expect("建产品根");
    std::fs::create_dir_all(&dir).expect("造外部根");
    let core = crate::tests::doubles::core_with_workdirs(
        product.clone(),
        vec![module_of("a")],
        crate::tests::doubles::gw(std::collections::BTreeMap::new(), vec![]),
        crate::tests::doubles::real_workdirs(product.join("workspaces")),
    );
    let _h = crate::units::business::runtime::api::Handle::spawn(core).expect("起核心线程");
    let faces = crate::presentation::faces::Faces::from_handle(&_h);
    let root = dir.to_string_lossy().to_string();
    let mut ids = Vec::new();
    for name in ["会话甲", "会话乙"] {
        let done = faces
            .commands
            .execute(CommandCall {
                id: "session_create".to_string(),
                args: serde_json::json!({
                    "name": name,
                    "agents": [{ "name": "甲", "transient": true, "modules": ["a"] }],
                    "sandbox": {"policy": "none", "acknowledge": true},
                    "root": root,
                    "confirm": true,
                    "worktree": false
                }),
                caller: Caller::User,
                out: Output::Final,
            })
            .expect("快速开始建会话");
        let CommandResult::Done(v) = done else {
            panic!("建会话应同步完成");
        };
        let sid = v["sid"].as_str().expect("sid").to_string();
        let (meta, _) = faces.history.open(&sid).expect("读 meta");
        ids.push(meta.workspace.id);
    }
    assert_eq!(ids[0], "proj", "工作区存储键取目录名，不是会话名");
    assert_eq!(ids[0], ids[1], "同根复用同一个工作区");
    let ws = faces.session_ops.workspaces().expect("列工作区");
    assert_eq!(ws.len(), 1, "一根一工作区");
    assert_eq!(ws[0].name, "proj", "显示名取目录名");
    assert_eq!(ws[0].trees.len(), 2, "两棵会话树挂同一个工作区");
    assert!(
        ws[0].trees.contains(&"会话甲".to_string()) && ws[0].trees.contains(&"会话乙".to_string()),
        "会话名只是树名：{:?}",
        ws[0].trees
    );
    let _ = std::fs::remove_dir_all(&base);
}

/// 目的：改名 / 换根动作——改名只动显示名（会话按 id 的引用不受影响）；同卷移走后换根无缝接回；
///   换到另一个目录须确认；外部根删掉后工作区清单标记失联（记录与会话树仍在），在文件夹显示如实报错。
#[test]
fn rename_and_rebind_workspace_actions_keep_session_bindings() {
    let base = crate::tests::scratch("ws-rename-rebind");
    let product = base.join("product");
    let old = base.join("甲");
    std::fs::create_dir_all(&product).expect("建产品根");
    std::fs::create_dir_all(&old).expect("造外部根");
    let core = crate::tests::doubles::core_with_workdirs(
        product.clone(),
        vec![module_of("a")],
        crate::tests::doubles::gw(std::collections::BTreeMap::new(), vec![]),
        crate::tests::doubles::real_workdirs(product.join("workspaces")),
    );
    let _h = crate::units::business::runtime::api::Handle::spawn(core).expect("起核心线程");
    let faces = crate::presentation::faces::Faces::from_handle(&_h);
    let act = |id: &str, args: serde_json::Value| {
        faces.commands.execute(CommandCall {
            id: id.to_string(),
            args,
            caller: Caller::User,
            out: Output::Final,
        })
    };
    let done = act(
        "session_create",
        serde_json::json!({
            "name": "会话甲",
            "agents": [{ "name": "甲", "transient": true, "modules": ["a"] }],
            "sandbox": {"policy": "none", "acknowledge": true},
            "worktree": false,
            "root": old.to_string_lossy(),
            "confirm": true
        }),
    )
    .expect("快速开始建会话");
    let CommandResult::Done(v) = done else {
        panic!("建会话应同步完成");
    };
    let sid = v["sid"].as_str().expect("sid").to_string();
    let (meta, _) = faces.history.open(&sid).expect("读 meta");
    let wid = meta.workspace.id.clone();
    // 改名：显示名换标签，id 与会话引用不动。
    let renamed = act(
        "rename_workspace",
        serde_json::json!({"workspace": wid, "name": "新名字"}),
    )
    .expect("改名");
    let CommandResult::Done(view) = renamed else {
        panic!("改名应同步完成");
    };
    assert_eq!(view["id"].as_str(), Some(wid.as_str()), "id 不动");
    assert_eq!(view["name"].as_str(), Some("新名字"));
    let (meta2, _) = faces.history.open(&sid).expect("读 meta");
    assert_eq!(meta2.workspace.id, wid, "会话按 id 引用，不受改名影响");
    // 同卷移走 + 换根：无缝接回，不需要确认。
    let new = base.join("乙");
    std::fs::rename(&old, &new).expect("同卷改名");
    let rebound = act(
        "rebind_workspace_root",
        serde_json::json!({"workspace": wid, "root": new.to_string_lossy()}),
    )
    .expect("无缝换根");
    let CommandResult::Done(view) = rebound else {
        panic!("换根应同步完成");
    };
    assert!(
        view["root"].as_str().expect("root").ends_with("乙"),
        "根文本更新到新目录：{view}"
    );
    let ws = faces.session_ops.workspaces().expect("列工作区");
    assert_eq!(ws.len(), 1, "换根不新建工作区");
    assert!(
        ws[0].trees.contains(&"会话甲".to_string()),
        "会话树仍挂同一个工作区"
    );
    assert!(!ws[0].root_missing, "接回后不算失联");
    // 换到另一个目录：未确认拒绝、确认后换绑。
    let other = base.join("丙");
    std::fs::create_dir_all(&other).expect("造另一个目录");
    let err = act(
        "rebind_workspace_root",
        serde_json::json!({"workspace": wid, "root": other.to_string_lossy()}),
    )
    .unwrap_err();
    assert!(err.contains("落点身份不同"), "{err}");
    act(
        "rebind_workspace_root",
        serde_json::json!({"workspace": wid, "root": other.to_string_lossy(), "confirm": true}),
    )
    .expect("确认后换绑");
    // 外部根删掉：清单标记失联，记录与会话树仍在。
    std::fs::remove_dir_all(&other).expect("删外部根");
    let ws = faces.session_ops.workspaces().expect("列工作区");
    assert!(ws[0].root_missing, "外部根删掉 = 失联标记");
    assert_eq!(ws[0].id, wid, "失联不销记录");
    // 在文件夹显示：外部根失联如实报错（不臆造路径、不拉文件管理器）。
    let err = act(
        "reveal_workspace_root",
        serde_json::json!({"workspace": wid}),
    )
    .unwrap_err();
    assert!(err.contains("工作区已不存在"), "{err}");
    let _ = std::fs::remove_dir_all(&base);
}

/// 目的：删工作区连带它下面所有会话树（含归档），工作区自己的目录与台账一起回收。
/// 为什么：回收的单位是工作区——删一个会话不能动别人共用的授权，删工作区才是「这块地不要了」。
#[test]
fn delete_workspace_takes_its_trees_and_sessions_with_it() {
    let (_h, faces) = ops_with(vec![module_of("a")], Vec::new());
    faces
        .commands
        .execute(CommandCall {
            id: "create_workspace".to_string(),
            args: serde_json::json!({ "name": "ws-del" }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("建工作区");
    for name in ["t-one", "t-two"] {
        faces
            .commands
            .execute(CommandCall {
                id: "session_create".to_string(),
                args: serde_json::json!({
                    "name": name,
                    "agents": [{ "name": "甲", "transient": true, "modules": ["a"] }],
                    "sandbox": {"policy": "host"},
                    "workspace": "ws-del"
                }),
                caller: Caller::User,
                out: Output::Final,
            })
            .expect("在工作区里开会话");
    }
    assert_eq!(faces.session_ops.workspaces().expect("列工作区").len(), 1);
    let done = faces
        .commands
        .execute(CommandCall {
            id: "delete_workspace".to_string(),
            args: serde_json::json!({ "workspace": "ws-del" }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("删工作区");
    let CommandResult::Done(v) = done else {
        panic!("删工作区应同步完成");
    };
    assert_eq!(v["workspace"], "ws-del");
    assert_eq!(v["sessions"], 2, "两棵会话树一起删：{v}");
    assert!(
        faces.session_ops.workspaces().expect("列工作区").is_empty(),
        "工作区要回收"
    );
    assert!(
        faces.history.list().expect("历史").is_empty(),
        "会话记录要一起删"
    );
    // 原地再用这个名字开会话：工作区不存在了，如实报错而不是偷偷新建。
    let err = faces
        .commands
        .execute(CommandCall {
            id: "session_create".to_string(),
            args: serde_json::json!({
                "name": "t-three",
                "agents": [{ "name": "乙", "transient": true, "modules": ["a"] }],
                "sandbox": {"policy": "host"},
                "workspace": "ws-del"
            }),
            caller: Caller::User,
            out: Output::Final,
        })
        .unwrap_err();
    assert!(err.contains("没有这个工作区"), "{err}");
}

/// 目的：删掉最后一棵会话树不回收工作区——空工作区留在清单里；删除工作区只走显式动作。
#[test]
fn deleting_the_last_session_keeps_the_workspace() {
    let (_h, faces) = ops_with(vec![module_of("a")], Vec::new());
    faces
        .commands
        .execute(CommandCall {
            id: "create_workspace".to_string(),
            args: serde_json::json!({ "name": "ws-keep" }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("建工作区");
    faces
        .commands
        .execute(CommandCall {
            id: "session_create".to_string(),
            args: serde_json::json!({
                "name": "only-one",
                "agents": [{ "name": "甲", "transient": true, "modules": ["a"] }],
                "sandbox": {"policy": "host"},
                "workspace": "ws-keep"
            }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("在工作区里开会话");

    assert!(faces.history.delete("only-one").expect("删会话"));
    // 删除收尾（停 guest、删目录、撤树）在后台线程上跑：等它落地再断言。
    let mut ws = faces.session_ops.workspaces().expect("列工作区");
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while ws.len() == 1 && !ws[0].trees.is_empty() && std::time::Instant::now() < deadline {
        std::thread::sleep(std::time::Duration::from_millis(10));
        ws = faces.session_ops.workspaces().expect("列工作区");
    }
    assert_eq!(ws.len(), 1, "工作区不随最后一棵树消失");
    assert_eq!(ws[0].id, "ws-keep");
    assert!(ws[0].trees.is_empty(), "树已经删掉");
    assert!(faces.history.list().expect("历史").is_empty());

    // 只有显式删工作区才回收记录与目录。
    faces
        .commands
        .execute(CommandCall {
            id: "delete_workspace".to_string(),
            args: serde_json::json!({ "workspace": "ws-keep" }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("显式删工作区");
    assert!(
        faces.session_ops.workspaces().expect("列工作区").is_empty(),
        "显式删除才回收"
    );
}

/// 目的：绑定外部根必须先拿到用户的显式信任确认（confirm=true）：没有确认一律拒绝，带确认才落工作区。
#[test]
fn binding_an_external_root_needs_a_trust_confirmation() {
    let (_h, faces) = ops_with(vec![module_of("a")], Vec::new());
    // 判据发生在解析根之前：不存在的根也会先被信任门拒绝，这里只验"没确认就不许绑"。
    let root = "unregistered-external-root";

    let err = faces
        .commands
        .execute(CommandCall {
            id: "create_workspace".to_string(),
            args: serde_json::json!({
                "name": "ws-trust",
                "root": root
            }),
            caller: Caller::User,
            out: Output::Final,
        })
        .unwrap_err();
    assert!(err.contains("显式确认"), "{err}");

    let err = faces
        .commands
        .execute(CommandCall {
            id: "session_create".to_string(),
            args: serde_json::json!({
                "name": "s-trust",
                "agents": [{ "name": "甲", "transient": true, "modules": ["a"] }],
                "sandbox": {"policy": "none", "acknowledge": true},
                "root": root
            }),
            caller: Caller::User,
            out: Output::Final,
        })
        .unwrap_err();
    assert!(err.contains("显式确认"), "{err}");

    // 带确认的正面路径由 quick_start_with_root_names_workspace_after_directory_and_reuses_it 覆盖。
}

#[test]
fn host_session_uses_package_bin_path() {
    use std::sync::Arc;
    let dir = crate::tests::scratch("host-session-pkg");
    let bin = dir.join("bin");
    std::fs::create_dir_all(&bin).expect("建 bin");
    let mut p = crate::tests::doubles::pkg("pkgtool", "1");
    p.source_dir = dir.clone();
    let packages = Arc::new(crate::tests::doubles::InMemoryPackages::from(vec![p]));
    let probe = Arc::new(crate::tests::doubles::FixedProbe {
        dirs: vec![bin.clone()],
        ..Default::default()
    });
    let mut m = module_with_runtimes("a", &["pkgtool"]);
    m.manifest.tools.insert("run".to_string(), decl("pkgtool"));
    let mut member = std::collections::BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec![
            "{\"type\":\"tool\",\"name\":\"run\",\"args\":{}}".into(),
            "{\"type\":\"say\",\"text\":\"done\"}".into(),
        ],
    );
    let runner = Arc::new(super::super::builders::EnvRecordingRunner::new());
    let mut core = crate::tests::doubles::core_with_pkgs_probe(
        vec![m],
        crate::tests::doubles::gw(member, vec!["[]".into()]),
        Arc::clone(&runner),
        Arc::new(crate::tests::doubles::FakeCatalog::new(vec![
            "m".to_string(),
        ])),
        Arc::new(crate::tests::doubles::InMemoryHistory::new()),
        Arc::new(crate::tests::doubles::MemoryFiles::new()),
        packages,
        probe,
    );
    let sid = core
        .create_work(crate::tests::doubles::work("w", "single", &["a"]))
        .unwrap()
        .sid;
    crate::tests::doubles::with_turn_io(|io, cancel, emit| {
        core.turn.single_say(
            &sid,
            "干活",
            io,
            cancel,
            emit,
            core.registry.as_ref(),
            core.probe.as_ref(),
        )
    })
    .unwrap();
    let paths = runner.paths.lock().expect("锁");
    assert_eq!(paths.len(), 1, "工具真的跑了一次");
    let path = paths[0].as_ref().expect("本机档要注入包 PATH");
    let first = std::env::split_paths(path).next().expect("PATH 第一段");
    assert_eq!(first, bin, "包的 bin 前置到这一趟 PATH");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn set_permission_profile_action_switches_the_session_profile() {
    use crate::units::pure::permission::api::ProfileId;
    let handle = spawn(vec![module_of("a")], Vec::new());
    let faces = Faces::from_handle(&handle);
    let mut st = faces.registry.settings().expect("读设置");
    // Windows 上 require 围栏必须同时授权写 ACL；这里只验网络开关。
    st.sandbox.machine.windows.write_acl = true;
    faces.registry.set_settings(st).expect("写设置");
    let (opened, _) = faces
        .session_ops
        .create_work(single_work("w-profile", &["a"]))
        .expect("建会话");
    let sid = opened.sid;
    faces
        .commands
        .execute(CommandCall {
            id: "set_permission_profile".to_string(),
            args: serde_json::json!({ "session_id": sid, "profile": "online" }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("快速切档");
    assert_eq!(
        faces.session_ops.config(&sid).unwrap().permission.profile,
        ProfileId::Online
    );
    assert!(
        faces
            .commands
            .execute(CommandCall {
                id: "set_permission_profile".to_string(),
                args: serde_json::json!({ "session_id": sid, "profile": "nope" }),
                caller: Caller::User,
                out: Output::Final,
            })
            .is_err(),
        "未知档位如实拒绝"
    );
}

#[test]
fn set_permission_profile_requires_a_policy_that_can_reach_the_network() {
    use crate::units::pure::permission::api::ProfileId;
    let handle = spawn(vec![module_of("a")], Vec::new());
    let faces = Faces::from_handle(&handle);
    let mut spec = single_work("w-guard", &["a"]);
    spec.worktree = false;
    spec.sandbox = crate::units::business::sandbox::api::SandboxDecl {
        policy: crate::units::business::sandbox::api::NONE_POLICY.to_string(),
        pins: Default::default(),
        params: serde_json::Value::Null,
        acknowledge: true,
    };
    let (opened, _) = faces.session_ops.create_work(spec).expect("建会话");
    let sid = opened.sid;
    let switch = |profile: &str| {
        faces.commands.execute(CommandCall {
            id: "set_permission_profile".to_string(),
            args: serde_json::json!({ "session_id": sid, "profile": profile }),
            caller: Caller::User,
            out: Output::Final,
        })
    };
    let err = switch("online").unwrap_err();
    assert!(err.contains("不支持出站网络"), "{}", err);
    assert_eq!(
        faces.session_ops.config(&sid).unwrap().permission.profile,
        ProfileId::Offline,
        "拒绝后档位不动"
    );
    switch("offline").expect("断网档位本来就成立");
}

/// 目的：会话视图带上所选执行环境声明过的策略能力 id，界面按它决定显示哪些控件（不按策略 id 猜）。
#[test]
fn session_view_carries_the_sandbox_policy_capabilities() {
    let (_handle, faces) = ops_with(vec![module_of("a")], Vec::new());
    let (host, _) = faces
        .session_ops
        .create_work(single_work("w-caps", &["a"]))
        .expect("建本机围栏会话");
    let views = faces
        .session_ops
        .session_views(&faces.history.list().expect("列历史"))
        .expect("会话视图");
    let hv = views.iter().find(|v| v.sid == host.sid).expect("宿主视图");
    assert!(
        hv.sandbox_capabilities.iter().any(|c| c == "net_public"),
        "本机围栏声明了出站网络能力：{:?}",
        hv.sandbox_capabilities
    );

    let mut none = single_work("w-caps-none", &["a"]);
    none.worktree = false;
    none.sandbox = crate::tests::builders::none_decl();
    let (plain, _) = faces.session_ops.create_work(none).expect("建无沙箱会话");
    let views = faces
        .session_ops
        .session_views(&faces.history.list().expect("列历史"))
        .expect("会话视图");
    let nv = views
        .iter()
        .find(|v| v.sid == plain.sid)
        .expect("无沙箱视图");
    assert!(
        nv.sandbox_capabilities.is_empty(),
        "无沙箱不声明任何策略能力：{:?}",
        nv.sandbox_capabilities
    );
}

#[test]
fn set_thinking_action_switches_the_work_level_and_rejects_unmapped_levels() {
    use crate::units::pure::registry_model::api::ThinkingSpec;
    use std::collections::BTreeMap;
    let handle = spawn(vec![module_of("a")], Vec::new());
    let faces = Faces::from_handle(&handle);
    faces
        .registry
        .upsert_model(crate::units::pure::registry_model::api::ModelDraft {
            thinking: ThinkingSpec {
                default: None,
                levels: BTreeMap::from([
                    ("low".to_string(), serde_json::json!("low")),
                    ("high".to_string(), serde_json::json!("high")),
                ]),
            },
            ..model_draft("m", "M", "m", "p", "", 32_000)
        })
        .unwrap();
    let (opened, _) = faces
        .session_ops
        .create_work(single_work("w-thinking", &["a"]))
        .expect("建会话");
    let sid = opened.sid;
    faces
        .commands
        .execute(CommandCall {
            id: "set_thinking".to_string(),
            args: serde_json::json!({ "session_id": sid, "level": "high" }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("切思考档");
    let cfg = faces.session_ops.config(&sid).expect("读配置");
    assert_eq!(cfg.thinking.level.as_deref(), Some("high"));
    assert!(
        cfg.thinking.options.iter().any(|o| o.id == "high"),
        "已登记的档要列出来"
    );
    assert!(
        !cfg.thinking.options.iter().any(|o| o.id == "max"),
        "没登记的档不列出来"
    );
    assert_eq!(
        cfg.thinking.default_level.as_deref(),
        None,
        "没有统一默认档"
    );
    assert_eq!(cfg.thinking.label, "high", "有会话选择时显示标签");
    // 没登记的档：拒绝并列出缺映射的模型（不静默降级）
    let err = faces
        .commands
        .execute(CommandCall {
            id: "set_thinking".to_string(),
            args: serde_json::json!({ "session_id": sid, "level": "max" }),
            caller: Caller::User,
            out: Output::Final,
        })
        .unwrap_err();
    assert!(err.contains("模型 m") || err.contains("m"), "{}", err);
    // 空串 = 随模型默认
    faces
        .commands
        .execute(CommandCall {
            id: "set_thinking".to_string(),
            args: serde_json::json!({ "session_id": sid, "level": "" }),
            caller: Caller::User,
            out: Output::Final,
        })
        .unwrap();
    let after = faces.session_ops.config(&sid).unwrap();
    assert_eq!(after.thinking.level.as_deref(), None, "空串回到跟随默认");
    assert_eq!(
        after.thinking.default_level.as_deref(),
        None,
        "模型没有默认档"
    );
    assert_eq!(after.thinking.label, "未设置", "没有选择也没有默认");
}

/// 目的：plain 会话也允许只读提交历史（work_log/work_show），但版本写动作仍然拒绝。
#[test]
fn plain_session_can_read_history_but_version_writes_stay_closed() {
    // work_log 走真实 work 实例（需要真实落盘路径），不能用只读的内存工作区替身。
    let mut member = std::collections::BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec!["{\"type\":\"say\",\"text\":\"完成\"}".to_string()],
    );
    let gateway = super::super::doubles::ScriptGateway::new(member, vec![]);
    let handle = crate::units::business::runtime::api::Handle::spawn(
        super::super::doubles::core_with_gateway_fs(vec![module_of("a")], gateway),
    )
    .expect("起核心线程");
    let faces = Faces::from_handle(&handle);
    let mut spec = single_work("w-plain-history", &["a"]);
    spec.worktree = false;
    spec.sandbox = crate::tests::builders::none_decl();
    let (opened, _) = faces.session_ops.create_work(spec).expect("建 plain 会话");
    let sid = opened.sid;
    let done = faces
        .commands
        .execute(CommandCall {
            id: "work_log".to_string(),
            args: serde_json::json!({ "session_id": sid, "limit": 20 }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("plain 的共享区自动提交历史必须可只读查看");
    let CommandResult::Done(log) = done else {
        panic!("work_log 应回 Done：{done:?}");
    };
    assert!(
        log["log"]["commits"].is_array(),
        "work_log 回包带提交列表：{log}"
    );
    let err = faces
        .commands
        .execute(CommandCall {
            id: "work_show".to_string(),
            args: serde_json::json!({ "session_id": sid, "commit": "9999" }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect_err("不存在的提交仍应报错");
    assert!(
        err.contains("没有提交点") && !err.contains("没有独立工作树"),
        "work_show 应进入只读历史查询，而不是 plain 门禁：{err}"
    );
    let err = faces
        .commands
        .execute(CommandCall {
            id: "work_ignore".to_string(),
            args: serde_json::json!({ "session_id": sid, "op": "list" }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect_err("plain 的版本写动作仍要拒绝");
    assert!(
        err.contains("没有独立工作树"),
        "版本写动作继续按 plain 拒绝：{err}"
    );
}

#[test]
fn thinking_view_uses_the_common_default_and_hides_unmapped_levels() {
    use crate::units::pure::registry_model::api::ThinkingSpec;
    use std::collections::BTreeMap;
    let handle = spawn(vec![module_of("a")], Vec::new());
    let faces = Faces::from_handle(&handle);
    faces
        .registry
        .upsert_model(crate::units::pure::registry_model::api::ModelDraft {
            thinking: ThinkingSpec {
                default: Some("high".to_string()),
                levels: BTreeMap::from([
                    ("low".to_string(), serde_json::json!("low")),
                    ("high".to_string(), serde_json::json!("high")),
                ]),
            },
            ..model_draft("m", "M", "m", "p", "", 32_000)
        })
        .unwrap();
    let (opened, _) = faces
        .session_ops
        .create_work(single_work("w-default", &["a"]))
        .expect("建会话");
    let cfg = faces.session_ops.config(&opened.sid).expect("读配置");
    assert_eq!(cfg.thinking.level, None, "没选过档");
    assert_eq!(
        cfg.thinking.default_level.as_deref(),
        Some("high"),
        "这组模型共同的默认档"
    );
    assert_eq!(cfg.thinking.label, "high", "默认档直接作为当前标签显示");
    let ids: Vec<&str> = cfg.thinking.options.iter().map(|o| o.id.as_str()).collect();
    assert_eq!(ids, ["low", "high"], "只列已映射的档（按目录顺序）");
    assert!(
        !cfg.thinking.options.iter().any(|o| o.id == "max"),
        "没映射的档不列出来"
    );
}

/// 目的：工具面解释动作按会话 meta 与开放配置重算这一回合的面——开放模式、逐 id 判定与孤儿都在报告里。
#[test]
fn explain_tools_reports_the_face_the_session_would_hand_out() {
    let handle = spawn(vec![module_of("a")], vec!["收到"]);
    let faces = Faces::from_handle(&handle);
    let (opened, _) = faces
        .session_ops
        .create_work(single_work("w-explain", &["a"]))
        .expect("建会话");
    let v = match faces
        .commands
        .execute(CommandCall {
            id: "explain_tools".to_string(),
            args: serde_json::json!({ "session_id": opened.sid }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("解释工具面")
    {
        CommandResult::Done(v) => v,
        other => panic!("解释要给结构化报告，不是 {:?}", other),
    };
    let face: Vec<&str> = v["face"]
        .as_array()
        .expect("报告有面")
        .iter()
        .filter_map(serde_json::Value::as_str)
        .collect();
    assert!(face.contains(&"shell"), "执行面恒发：{:?}", face);
    let mode_tools = v["mode_tools"].as_array().expect("报告有模式固定工具组");
    assert!(
        mode_tools.iter().any(|t| t == "shell"),
        "单机模式固定工具组至少含 shell：{:?}",
        mode_tools
    );
    assert_eq!(v["mode"], "envelope", "默认测试模型用信封形态");
    assert_eq!(
        v["declared"],
        serde_json::json!([]),
        "envelope 没有原生声明面"
    );
    assert!(
        v["tools"]
            .as_array()
            .expect("报告逐 id 有判定")
            .iter()
            .all(|t| t["verdict"].as_str() != Some("deny")),
        "默认策略没有额外授权规则"
    );
    assert_eq!(
        v["orphans"].as_array().map(Vec::len),
        Some(0),
        "没有孤儿 id"
    );
}

/// 目的：约定文档名单在**建会话时**落成一份具体名单——未选取登记处默认，选了用这一份，改登记处不回溯。
/// 约束：写法不合法的名单要拒绝创建且什么都不留（注入是发生过的事实，落盘必须是定稿的那一份）。
#[test]
fn context_docs_resolve_into_root_meta_at_creation() {
    let (_h, faces) = ops_with(vec![module_of("a")], Vec::new());
    // 登记处默认只认 CLAUDE.md：走生产那条设置动作（部分更新）。
    let set = |docs: serde_json::Value| {
        faces
            .commands
            .execute(CommandCall {
                id: "set_settings".to_string(),
                args: serde_json::json!({ "context_docs": docs }),
                caller: Caller::User,
                out: Output::Final,
            })
            .expect("改设置")
    };
    set(serde_json::json!(["CLAUDE.md"]));
    assert_eq!(
        faces.registry.settings().expect("读设置").context_docs,
        vec!["CLAUDE.md".to_string()],
        "设置动作要落进登记处"
    );

    // 创建时没选：名单取登记处默认，落进工作根 meta。
    let (opened, _) = faces
        .session_ops
        .create_work(single_work("w-default", &["a"]))
        .expect("建会话");
    let (meta, _) = faces.history.open(&opened.sid).expect("读 meta");
    assert_eq!(
        meta.context_docs,
        vec!["CLAUDE.md".to_string()],
        "创建时没选就用登记处默认"
    );

    // 创建时选了：落用户这一份具体名单。
    let mut picked = single_work("w-picked", &["a"]);
    picked.context_docs = Some(vec!["AGENTS.md".to_string(), "notes/x.md".to_string()]);
    let (opened, _) = faces.session_ops.create_work(picked).expect("建会话");
    let (meta, _) = faces.history.open(&opened.sid).expect("读 meta");
    assert_eq!(
        meta.context_docs,
        vec!["AGENTS.md".to_string(), "notes/x.md".to_string()],
        "用户选的名单要原样落盘"
    );

    // 之后改登记处不回溯已建会话：落的是定稿的那一份，不是对登记处的引用。
    set(serde_json::json!(["OTHER.md"]));
    let (after, _) = faces.history.open(&opened.sid).expect("读 meta");
    assert_eq!(
        after.context_docs, meta.context_docs,
        "改登记处不影响已建会话（名单是定稿事实）"
    );

    // 写法不合法的名单：创建被拒，且什么都不留。
    let mut bad = single_work("w-bad", &["a"]);
    bad.context_docs = Some(vec!["/etc/passwd".to_string()]);
    let err = faces.session_ops.create_work(bad).unwrap_err();
    assert!(err.contains("context_docs"), "绝对路径要拒绝创建：{}", err);
    assert!(
        !faces.session_ops.exists("w-bad").expect("查占用"),
        "创建失败什么都不留"
    );
}

/// 目的：建好之后改约定文档名单走 `set_context_docs`：**整份替换**、写在工作根，视图与配置页读同一份。
/// 约束：非法条目与缺参数都拒绝且不改落盘事实；空数组是合法名单（一份都不跟踪），不等于"没改"。
#[test]
fn set_context_docs_action_replaces_the_list_wholesale() {
    let handle = spawn(vec![module_of("a")], Vec::new());
    let faces = Faces::from_handle(&handle);
    let (opened, _) = faces
        .session_ops
        .create_work(single_work("w-docs", &["a"]))
        .expect("建会话");
    let sid = opened.sid;
    let act = |docs: serde_json::Value| {
        faces.commands.execute(CommandCall {
            id: "set_context_docs".to_string(),
            args: serde_json::json!({ "session_id": sid, "docs": docs }),
            caller: Caller::User,
            out: Output::Final,
        })
    };
    let stored = || faces.history.open(&sid).expect("读 meta").0.context_docs;
    let listed = || {
        faces
            .session_ops
            .session_views(&faces.history.list().expect("列历史"))
            .expect("会话视图")
            .into_iter()
            .find(|v| v.sid == sid)
            .expect("找到会话")
            .context_docs
    };
    let configured = || faces.session_ops.config(&sid).expect("配置页").context_docs;
    assert_eq!(listed(), stored(), "列表视图与落盘名单同源");
    assert_eq!(configured(), stored(), "配置页读的是同一份工作根名单");

    act(serde_json::json!(["AGENTS.md", "notes/STYLE.md"])).expect("改名单");
    assert_eq!(
        stored(),
        vec!["AGENTS.md".to_string(), "notes/STYLE.md".to_string()],
        "整份替换：新名单原样落盘，顺序即注入顺序"
    );
    // 改名单会把子树会话从内存里丢掉（与思考档、过期替换同一口径），而列表视图只装内存里的会话：
    // 所以先查读 meta 的配置页，再按 `activate` 打开一次查视图。
    assert_eq!(configured(), stored(), "改完配置页读到新名单");
    assert_eq!(
        faces.runtime.activate(&sid).expect("打开会话").context_docs,
        stored(),
        "重新打开后列表视图跟着新名单"
    );

    act(serde_json::json!([])).expect("清空名单");
    assert!(stored().is_empty(), "空数组 = 不跟踪任何约定文档");

    let err = act(serde_json::json!(["../escape"])).expect_err("越出工作根的路径要拒绝");
    assert!(
        err.contains("context_docs"),
        "错误要说清是哪一把尺子：{err}"
    );
    assert!(stored().is_empty(), "拒绝后落盘事实保持现值");

    faces
        .commands
        .execute(CommandCall {
            id: "set_context_docs".to_string(),
            args: serde_json::json!({ "session_id": sid }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect_err("缺 docs 要拒绝，不能当成空名单");
}

/// 目的：一轮单 agent 生成完成后，runtime 自动为顶层独立工作树会话记下消息锚点。
#[test]
fn generation_completion_records_a_message_anchor() {
    let mut member = std::collections::BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec!["{\"type\":\"say\",\"text\":\"完成\"}".to_string()],
    );
    let gateway = super::super::doubles::ScriptGateway::new(member, vec![]);
    let handle = crate::units::business::runtime::api::Handle::spawn(
        super::super::doubles::core_with_gateway_fs(vec![module_of("a")], gateway),
    )
    .expect("起核心线程");
    let faces = Faces::from_handle(&handle);
    let sid = faces
        .session_ops
        .create_work(single_work("w-anchor", &["a"]))
        .expect("建会话")
        .0
        .sid;
    faces.turn.say(&sid, "做一下", Output::Final).expect("一轮");
    let ids: Vec<u64> = {
        let (_, events) = faces.history.open(&sid).expect("源转录");
        crate::units::business::transcript::api::Content::of_events(&events)
            .lines()
            .map(|line| line.id)
            .collect()
    };
    assert!(!ids.is_empty());
    let anchor = ids
        .iter()
        .find_map(|line| {
            faces
                .session_ops
                .work_anchor_at(&sid, *line)
                .expect("查锚点")
        })
        .expect("生成完成后应有消息锚点");
    for line in &ids {
        assert_eq!(
            faces
                .session_ops
                .work_anchor_at(&sid, *line)
                .expect("查锚点"),
            Some(anchor),
            "本轮每条消息行都应有锚点"
        );
    }
    let detail = match faces
        .commands
        .execute(crate::units::business::runtime::api::CommandCall {
            id: "work_show".to_string(),
            args: serde_json::json!({ "session_id": sid, "commit": anchor.to_string() }),
            caller: crate::units::business::runtime::api::Caller::User,
            out: crate::units::business::turn::turn::api::Output::Final,
        })
        .expect("锚点提交")
    {
        crate::units::business::runtime::api::CommandResult::Done(v) => v,
        _ => panic!("work_show 应回 Done"),
    };
    assert_eq!(detail["commit"]["message"].as_str(), Some("消息锚点"));
    assert_eq!(
        detail["commit"]["id"],
        serde_json::Value::String(anchor.to_string()),
        "JSON 里的提交号必须是十进制字符串，避免 JS 精度丢失"
    );
    let numeric = faces
        .commands
        .execute(crate::units::business::runtime::api::CommandCall {
            id: "work_show".to_string(),
            args: serde_json::json!({ "session_id": sid, "commit": anchor }),
            caller: crate::units::business::runtime::api::Caller::User,
            out: crate::units::business::turn::turn::api::Output::Final,
        })
        .expect_err("数字提交号不符合字符串契约");
    assert!(numeric.contains("十进制字符串"), "{numeric}");
    assert_eq!(
        faces
            .session_ops
            .work_anchor_at(&sid, 99)
            .expect("查空锚点"),
        None
    );
}

/// 目的：生成收尾锚点在调用线程执行：锚点替身阻塞时，核心命令队列仍能应答历史读取。
#[test]
fn generation_anchor_runs_off_the_core_queue() {
    struct BlockingAnchors {
        entered: std::sync::mpsc::Sender<()>,
        release: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
    }
    impl crate::units::business::session_ops::api::AnchorOps for BlockingAnchors {
        fn anchor_session(&self, _sid: &str) {
            let _ = self.entered.send(());
            let _ = self
                .release
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .recv();
        }
    }

    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let gateway =
        super::super::doubles::ScriptGateway::new(std::collections::BTreeMap::new(), vec![]);
    let core = super::super::doubles::core_with_gateway_fs(vec![], gateway);
    let core = super::super::doubles::core_with_anchor_ops(
        core,
        Arc::new(BlockingAnchors {
            entered: entered_tx,
            release: std::sync::Mutex::new(release_rx),
        }),
    );
    let handle = crate::units::business::runtime::api::Handle::spawn(core).expect("起核心线程");

    let anchor_handle = handle.clone();
    let anchor_thread = std::thread::spawn(move || {
        use crate::units::business::turn::turn::api::TurnHost;
        anchor_handle.after_generation("anchor-probe");
    });
    entered_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("锚点替身应开始在收尾线程执行");

    let (read_tx, read_rx) = std::sync::mpsc::channel();
    let read_handle = handle.clone();
    let reader = std::thread::spawn(move || {
        let list = crate::units::business::turn_state::api::HistoryOps::list(&read_handle);
        let _ = read_tx.send(list.map(|v| v.len()));
    });
    let result = read_rx.recv_timeout(Duration::from_secs(1));
    let _ = release_tx.send(());
    let _ = anchor_thread.join();
    let _ = reader.join();
    match result {
        Ok(Ok(_)) => {}
        Ok(Err(e)) => panic!("阻塞期间核心读取失败：{e}"),
        Err(_) => panic!("锚点阻塞时核心队列 1 秒内没有应答：锚点仍占着核心线程"),
    }
}

/// 目的：fork_session 从消息锚点复制转录前缀，并为新会话建独立工作树会话。
#[test]
fn fork_session_copies_message_prefix_and_creates_new_session() {
    let mut member = std::collections::BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec!["{\"type\":\"say\",\"text\":\"完成\"}".to_string()],
    );
    let gateway = super::super::doubles::ScriptGateway::new(member, vec![]);
    let handle = crate::units::business::runtime::api::Handle::spawn(
        super::super::doubles::core_with_gateway_fs(vec![module_of("a")], gateway),
    )
    .expect("起核心线程");
    let faces = Faces::from_handle(&handle);
    let sid = faces
        .session_ops
        .create_work(single_work("w-fork-src", &["a"]))
        .expect("建源会话")
        .0
        .sid;
    faces.turn.say(&sid, "做一下", Output::Final).expect("一轮");
    let anchor_line = {
        let (_, events) = faces.history.open(&sid).expect("源转录");
        crate::units::business::transcript::api::Content::of_events(&events)
            .lines()
            .map(|line| line.id)
            .find(|line| {
                faces
                    .session_ops
                    .work_anchor_at(&sid, *line)
                    .expect("查锚点")
                    .is_some()
            })
            .expect("生成完成后应有消息锚点")
    };
    let source_ids: Vec<u64> = {
        let (_, events) = faces.history.open(&sid).expect("源转录");
        crate::units::business::transcript::api::Content::of_events(&events)
            .lines()
            .filter(|line| line.id <= anchor_line)
            .map(|line| line.id)
            .collect()
    };
    let done = faces
        .commands
        .execute(CommandCall {
            id: "fork_session".to_string(),
            args: serde_json::json!({
                "session_id": sid,
                "line": anchor_line,
                "name": "w-fork-dst"
            }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("fork");
    let CommandResult::Done(view) = done else {
        panic!("fork_session 应同步返回新会话");
    };
    let new_sid = view
        .get("sid")
        .and_then(|v| v.as_str())
        .expect("新会话 id")
        .to_string();
    assert_ne!(new_sid, sid);
    let new_ids: Vec<u64> = {
        let (_, events) = faces.history.open(&new_sid).expect("新转录");
        crate::units::business::transcript::api::Content::of_events(&events)
            .lines()
            .map(|line| line.id)
            .collect()
    };
    assert_eq!(new_ids, source_ids, "新会话只复制到锚点行");
    let still_source: Vec<u64> = {
        let (_, events) = faces.history.open(&sid).expect("源转录仍在");
        crate::units::business::transcript::api::Content::of_events(&events)
            .lines()
            .map(|line| line.id)
            .collect()
    };
    assert!(
        still_source.len() >= new_ids.len(),
        "原会话转录不被 fork 改动"
    );
    let views = faces
        .session_ops
        .session_views(&faces.history.list().expect("列表"))
        .expect("视图");
    assert!(
        views.iter().any(|v| v.sid == new_sid && v.worktree),
        "fork 会继承独立工作树开关"
    );
}

/// 目的：没有独立工作树的会话 fork 只复制消息前缀与会话状态，不带文件快照。
#[test]
fn fork_session_without_worktree_copies_only_message_prefix() {
    let mut member = std::collections::BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec!["{\"type\":\"say\",\"text\":\"完成\"}".to_string()],
    );
    let gateway = super::super::doubles::ScriptGateway::new(member, vec![]);
    let handle = crate::units::business::runtime::api::Handle::spawn(
        super::super::doubles::core_with_gateway(vec![module_of("a")], gateway),
    )
    .expect("起核心线程");
    let faces = Faces::from_handle(&handle);
    let mut spec = single_work("w-fork-plain-src", &["a"]);
    spec.worktree = false;
    let sid = faces.session_ops.create_work(spec).expect("建源会话").0.sid;
    faces.turn.say(&sid, "做一下", Output::Final).expect("一轮");
    let source_ids: Vec<u64> = {
        let (_, events) = faces.history.open(&sid).expect("源转录");
        crate::units::business::transcript::api::Content::of_events(&events)
            .lines()
            .map(|line| line.id)
            .collect()
    };
    let line = *source_ids.last().expect("应有转录行");
    let done = faces
        .commands
        .execute(CommandCall {
            id: "fork_session".to_string(),
            args: serde_json::json!({
                "session_id": sid,
                "line": line,
                "name": "w-fork-plain-dst"
            }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("fork");
    let CommandResult::Done(view) = done else {
        panic!("fork_session 应同步返回新会话");
    };
    let new_sid = view
        .get("sid")
        .and_then(|v| v.as_str())
        .expect("新会话 id")
        .to_string();
    let new_ids: Vec<u64> = {
        let (_, events) = faces.history.open(&new_sid).expect("新转录");
        crate::units::business::transcript::api::Content::of_events(&events)
            .lines()
            .map(|line| line.id)
            .collect()
    };
    assert_eq!(new_ids, source_ids);
    let views = faces
        .session_ops
        .session_views(&faces.history.list().expect("列表"))
        .expect("视图");
    assert!(
        views.iter().any(|v| v.sid == new_sid && !v.worktree),
        "无工作树会话 fork 后仍是无工作树"
    );
}

/// 目的：会话树与主会话清单的只读动作：树的父子/agent/运行态、列表只留顶层、list_sessions 只给本树。
#[test]
fn session_tree_list_and_agent_list_are_scoped_read_only_views() {
    let (handle, faces) = ops_with(vec![module_of("a")], vec![]);
    let root = faces
        .session_ops
        .create_work(single_work("root", &["a"]))
        .expect("建根")
        .0
        .sid;
    let child = handle
        .call(|core| {
            core.turn
                .spawn_agent_session("root", "a", core.registry.as_ref(), core.probe.as_ref())
        })
        .expect("建子会话");
    let other = faces
        .session_ops
        .create_work(single_work("other", &["a"]))
        .expect("建另一棵树")
        .0
        .sid;
    let call = |id: &str, args: serde_json::Value, caller: Caller| {
        faces.commands.execute(CommandCall {
            id: id.to_string(),
            args,
            caller,
            out: Output::Final,
        })
    };
    let role = Caller::Role {
        role: "proxy".to_string(),
        work: child.clone(),
        agent: "proxy".to_string(),
    };

    // 人看树：给子会话 id，也能回到工作根看整棵树。
    let CommandResult::Done(tree) = call(
        "session_tree",
        serde_json::json!({ "session": child }),
        Caller::User,
    )
    .expect("session_tree") else {
        panic!("session_tree 要结构化回执");
    };
    assert_eq!(tree["root"].as_str(), Some(root.as_str()));
    assert_eq!(tree["session"].as_str(), Some(child.as_str()));
    let rows = tree["sessions"].as_array().expect("树行");
    assert_eq!(rows.len(), 2, "只有本树的根与子：{tree}");
    assert_eq!(rows[0]["session"].as_str(), Some("root"));
    assert!(rows[0]["parent"].is_null());
    assert_eq!(rows[0]["agent"].as_str(), Some("a"));
    assert_eq!(rows[0]["run"].as_str(), Some("active"));
    assert_eq!(rows[0]["running"].as_bool(), Some(false));
    assert_eq!(rows[1]["session"].as_str(), Some(child.as_str()));
    assert_eq!(rows[1]["parent"].as_str(), Some("root"));

    // 人看主会话清单：只列顶层（root / other），不含子会话。
    let CommandResult::Done(list) =
        call("session_list", serde_json::json!({}), Caller::User).expect("session_list")
    else {
        panic!("session_list 要结构化回执");
    };
    let top: Vec<&str> = list["sessions"]
        .as_array()
        .expect("清单")
        .iter()
        .filter_map(|r| r["session"].as_str())
        .collect();
    assert!(top.contains(&"root") && top.contains(&"other"));
    assert!(
        !top.contains(&child.as_str()),
        "主会话清单不含子会话：{top:?}"
    );
    let row = list["sessions"]
        .as_array()
        .expect("清单")
        .iter()
        .find(|r| r["session"].as_str() == Some("root"))
        .expect("root 行");
    assert_eq!(row["agent"].as_str(), Some("a"));
    assert!(row["workspace"].as_str().is_some_and(|w| !w.is_empty()));
    assert_eq!(row["run"].as_str(), Some("active"));
    assert_eq!(row["running"].as_bool(), Some(false));

    // agent 只看自己所在树：caller = 子会话。
    let CommandResult::Done(mine) =
        call("list_sessions", serde_json::json!({}), role.clone()).expect("list_sessions")
    else {
        panic!("list_sessions 要结构化回执");
    };
    assert_eq!(mine["root"].as_str(), Some("root"));
    assert_eq!(mine["session"].as_str(), Some(child.as_str()));
    let mine_ids: Vec<&str> = mine["sessions"]
        .as_array()
        .expect("树行")
        .iter()
        .filter_map(|r| r["session"].as_str())
        .collect();
    assert_eq!(
        mine_ids,
        vec!["root", child.as_str()],
        "agent 只拿自己那棵树"
    );
    assert!(!mine_ids.contains(&other.as_str()));

    // 另一个顶层会话的 agent 也只看到它自己那棵树。
    let other_role = Caller::Role {
        role: "proxy".to_string(),
        work: other.clone(),
        agent: "proxy".to_string(),
    };
    let CommandResult::Done(other_view) =
        call("list_sessions", serde_json::json!({}), other_role).expect("list_sessions")
    else {
        panic!("list_sessions 要结构化回执");
    };
    assert_eq!(other_view["sessions"].as_array().expect("树行").len(), 1);

    // 人命令不给 agent；agent 工具不给人类；未知会话如实拒绝。
    assert!(
        call("session_list", serde_json::json!({}), role.clone())
            .unwrap_err()
            .contains("只给人用")
    );
    assert!(
        call(
            "session_tree",
            serde_json::json!({ "session": child }),
            role
        )
        .unwrap_err()
        .contains("只给人用")
    );
    assert!(
        call("list_sessions", serde_json::json!({}), Caller::User)
            .unwrap_err()
            .contains("只在会话内给 agent 用")
    );
    let err = call(
        "session_tree",
        serde_json::json!({ "session": "nope" }),
        Caller::User,
    )
    .unwrap_err();
    assert!(err.contains("无此会话"), "{err}");
}

/// 目的：人的写版本动作在调用线程做版本 IO，核心只做占位；阻塞期间核心仍能应答，且生成被拒绝。
#[test]
fn human_work_write_runs_off_core_and_holds_generation() {
    let core = super::super::doubles::core_with_gateway_fs(
        vec![module_of("a")],
        super::super::doubles::ScriptGateway::new(std::collections::BTreeMap::new(), vec![]),
    );
    let inner = core.work_ops.clone();
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let blocking = Arc::new(BlockingWorkOps::new(inner, entered_tx, release_rx));
    let core = super::super::doubles::core_with_work_ops(core, blocking);
    let handle = crate::units::business::runtime::api::Handle::spawn(core).expect("起核心线程");
    let faces = Faces::from_handle(&handle);
    let sid = faces
        .session_ops
        .create_work(single_work("w-write", &["a"]))
        .expect("建会话")
        .0
        .sid;

    let writer = {
        let faces = faces.clone();
        let sid = sid.clone();
        std::thread::spawn(move || {
            faces.commands.execute(CommandCall {
                id: "work_add".to_string(),
                args: serde_json::json!({ "session_id": sid, "paths": ["a.txt"] }),
                caller: Caller::User,
                out: Output::Final,
            })
        })
    };
    entered_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("work_add 应进入调用线程的版本 IO");

    // 版本 IO 阻塞期间，核心队列仍能响应别的命令。
    assert!(
        faces.session_ops.exists(&sid).expect("核心线程仍可应答"),
        "会话应存在"
    );
    // 核心侧占位生效：这棵树上的生成不能插入正在进行的版本写入。
    let err = faces
        .turn
        .say(&sid, "做一下", Output::Final)
        .expect_err("占位期间应拒绝生成");
    assert!(err.contains("工作台版本写入"), "{err}");

    let _ = release_tx.send(());
    assert!(
        writer.join().expect("写线程不崩").is_err(),
        "替身按预期返回失败"
    );
    // 占位已释放：同一个会话可以重新开始生成。
    faces
        .turn
        .say(&sid, "做一下", Output::Final)
        .expect("释放占位后可继续生成");
}

/// 目的：测试替身——委托真实工作台 IO，只在 `work_add` 进入时阻塞并等测试放行。
struct BlockingWorkOps {
    inner: Arc<dyn WorkOps>,
    entered: std::sync::Mutex<Option<std::sync::mpsc::Sender<()>>>,
    release: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
}

impl BlockingWorkOps {
    fn new(
        inner: Arc<dyn WorkOps>,
        entered: std::sync::mpsc::Sender<()>,
        release: std::sync::mpsc::Receiver<()>,
    ) -> BlockingWorkOps {
        BlockingWorkOps {
            inner,
            entered: std::sync::Mutex::new(Some(entered)),
            release: std::sync::Mutex::new(release),
        }
    }
}

impl WorkOps for BlockingWorkOps {
    fn work_cli(
        &self,
        work: &str,
        agent: &str,
        scope: &crate::units::pure::permission::api::SharedScope,
        args: &[String],
    ) -> Result<solomni_work::api::CliOutcome, String> {
        self.inner.work_cli(work, agent, scope, args)
    }

    fn work_log(
        &self,
        sid: &str,
        limit: usize,
        before: Option<u64>,
    ) -> Result<crate::units::business::versions::api::WorkLog, String> {
        self.inner.work_log(sid, limit, before)
    }

    fn work_history_targets(
        &self,
        sid: &str,
    ) -> Result<Vec<crate::units::business::versions::api::WorkHistoryTarget>, String> {
        self.inner.work_history_targets(sid)
    }

    fn work_history_page(
        &self,
        sid: &str,
        target: &str,
        page: usize,
        page_size: usize,
        view: Option<&str>,
    ) -> Result<crate::units::business::versions::api::WorkHistoryPage, String> {
        self.inner
            .work_history_page(sid, target, page, page_size, view)
    }

    fn work_commit_view(
        &self,
        sid: &str,
        commit: u64,
    ) -> Result<crate::units::business::versions::api::CommitDetail, String> {
        self.inner.work_commit_view(sid, commit)
    }

    fn work_commit_file(
        &self,
        sid: &str,
        commit: u64,
        path: &str,
    ) -> Result<crate::units::business::versions::api::CommitFileView, String> {
        self.inner.work_commit_file(sid, commit, path)
    }

    fn work_status(
        &self,
        sid: &str,
        agent: Option<&str>,
    ) -> Result<crate::units::business::versions::api::WorkStatus, String> {
        self.inner.work_status(sid, agent)
    }

    fn work_diff(
        &self,
        sid: &str,
        agent: Option<&str>,
        req: &crate::units::business::versions::api::DiffRequest,
    ) -> Result<crate::units::business::versions::api::DiffReport, String> {
        self.inner.work_diff(sid, agent, req)
    }

    fn work_write_target(&self, sid: &str, agent: Option<&str>) -> Result<WorkWriteTarget, String> {
        self.inner.work_write_target(sid, agent)
    }

    fn work_subtree_sids(&self, root: &str) -> Vec<String> {
        self.inner.work_subtree_sids(root)
    }

    fn work_add(
        &self,
        _target: &WorkWriteTarget,
        _paths: &[String],
    ) -> Result<crate::units::business::versions::api::AddReport, String> {
        if let Some(tx) = self
            .entered
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = tx.send(());
        }
        let _ = self
            .release
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .recv_timeout(Duration::from_secs(5));
        Err("模拟版本写入结束".to_string())
    }

    fn work_commit_staged(
        &self,
        target: &WorkWriteTarget,
        message: &str,
    ) -> Result<crate::units::business::versions::api::CommitReport, String> {
        self.inner.work_commit_staged(target, message)
    }

    fn work_push_branch(
        &self,
        target: &WorkWriteTarget,
        accept_main_loss: &[String],
    ) -> Result<crate::units::business::versions::api::PushReport, String> {
        self.inner.work_push_branch(target, accept_main_loss)
    }

    fn work_pull(
        &self,
        target: &WorkWriteTarget,
    ) -> Result<crate::units::business::versions::api::PullReport, String> {
        self.inner.work_pull(target)
    }

    fn work_sync(
        &self,
        target: &WorkWriteTarget,
        paths: &[String],
    ) -> Result<crate::units::business::versions::api::SyncReport, String> {
        self.inner.work_sync(target, paths)
    }

    fn work_restore(
        &self,
        target: &WorkWriteTarget,
        paths: &[String],
    ) -> Result<crate::units::business::versions::api::RestoreReport, String> {
        self.inner.work_restore(target, paths)
    }

    fn work_ignore(
        &self,
        target: &WorkWriteTarget,
        op: &str,
        patterns: &[String],
    ) -> Result<crate::units::business::versions::api::IgnoreReport, String> {
        self.inner.work_ignore(target, op, patterns)
    }

    fn work_history_squash(
        &self,
        work: &str,
        req: &crate::units::business::versions::api::HistorySquashRequest,
    ) -> Result<crate::units::business::versions::api::HistorySquashReport, String> {
        self.inner.work_history_squash(work, req)
    }

    fn work_artifact_index(&self, sid: &str) -> Result<Vec<String>, String> {
        self.inner.work_artifact_index(sid)
    }
}
