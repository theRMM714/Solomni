//! 目的：钉 proxy 六工具的声明、授权、幂等、部分成功与游标契约。
//! 管：六工具声明与授权、无授权不达宿主、授权范围过期与边界、create_session 幂等、send 部分成功、observe 无正文、分页、control 幂等、声明形态、真实 bridge。
//! 不管：HTTP 路由（routes.rs）与讨论发言规则。
//! 联动：`proxy::api` 的 `ProxyHost` / `ProxyTools` / `ProxyHandler`、FakeProxyHost、runtime 的 `service/proxy.rs`（`ProxyBridge`）。

use super::super::prelude::*;
use crate::presentation::faces::Faces;
use crate::tests::builders::decl_of;

use crate::units::business::proxy::api as d;
use crate::units::business::proxy::api::ProxyTools;

fn rig() -> (Arc<FakeProxyHost>, ProxyTools) {
    let host = Arc::new(FakeProxyHost::new());
    let tools = ProxyTools::new(host.clone(), test_systools());
    (host, tools)
}

fn full_grant() -> d::Grant {
    d::Grant {
        tools: vec![
            d::CATALOG.to_string(),
            d::CREATE.to_string(),
            d::SEND.to_string(),
            d::OBSERVE.to_string(),
            d::CONTROL.to_string(),
            d::MESSAGES.to_string(),
        ],
        ..Default::default()
    }
}

fn ctx(grant: Option<d::Grant>) -> d::ProxyCall {
    d::ProxyCall {
        grant,
        parent: Some("main".to_string()),
        now: 1000,
    }
}

/// 目的：六个工具必须真的在命令与工具总表里，且有完整参数契约。
#[test]
pub(crate) fn the_six_proxy_tools_are_declared_with_schemas() {
    let st = test_systools();
    const SIX: [&str; 6] = [
        d::CATALOG,
        d::CREATE,
        d::SEND,
        d::OBSERVE,
        d::CONTROL,
        d::MESSAGES,
    ];
    for name in SIX {
        let schema = st.get(name).expect("代理工具必须在总表里");
        assert!(!schema.desc.trim().is_empty(), "{} 缺说明", name);
        assert!(schema.params.is_some(), "{} 缺参数契约", name);
    }
    assert!(!st.contains_key("proxy"), "proxy 是会话类型，不是工具");
}
#[test]
pub(crate) fn without_a_grant_nothing_reaches_the_host() {
    let (host, mut tools) = rig();
    let c = ctx(None);
    for (name, args) in [
        (d::CATALOG, r#"{"scope":"all"}"#),
        (
            d::CREATE,
            r#"{"agents":[{"name":"x","modules":["m1"]}],"task":"做事","request_id":"r1"}"#,
        ),
        (
            d::SEND,
            r#"{"targets":["t1"],"message":"好","kind":"task","request_id":"r2"}"#,
        ),
        (d::OBSERVE, r#"{"session_id":"s1","view":"status"}"#),
        (d::MESSAGES, r#"{"session_id":"s1","from":0,"count":5}"#),
        (
            d::CONTROL,
            r#"{"session_id":"s1","action":"stop","reason":"停","request_id":"r3"}"#,
        ),
    ] {
        let out = tools.call(&c, name, args);
        assert!(!out.ok, "{} 没有授权必须拒绝", name);
        assert!(
            out.output.contains("没有代理授权"),
            "{}：{}",
            name,
            out.output
        );
    }
    assert!(
        host.calls().is_empty(),
        "未授权不允许碰宿主：{:?}",
        host.calls()
    );
}

/// 目的：授权边界：工具、有效期、模型与会话四道都算数。
#[test]
pub(crate) fn grant_scope_expiry_and_bounds_are_enforced() {
    let (host, mut tools) = rig();
    let c = ctx(Some(d::Grant {
        tools: vec![d::CATALOG.to_string()],
        ..Default::default()
    }));
    let out = tools.call(
        &c,
        d::CREATE,
        r#"{"agents":[{"name":"x","modules":["m1"]}],"task":"做事","request_id":"r1"}"#,
    );
    assert!(
        !out.ok && out.output.contains("不包含这个工具"),
        "{}",
        out.output
    );
    assert!(host.calls().is_empty(), "越范围不得碰宿主");

    let expired = ctx(Some(d::Grant {
        tools: vec![d::CATALOG.to_string()],
        expires_at: Some(1),
        ..Default::default()
    }));
    let out = tools.call(&expired, d::CATALOG, r#"{"scope":"all"}"#);
    assert!(!out.ok && out.output.contains("已过期"), "{}", out.output);
    assert!(host.calls().is_empty());

    let model_scoped = ctx(Some(d::Grant {
        tools: vec![d::CREATE.to_string()],
        models: vec!["gpt".to_string()],
        ..Default::default()
    }));
    let out = tools.call(
        &model_scoped,
        d::CREATE,
        r#"{"agents":[{"name":"x","modules":["m1"],"model":"other"}],"task":"做事","request_id":"r2"}"#,
    );
    assert!(
        !out.ok && out.output.contains("不覆盖这个模型"),
        "{}",
        out.output
    );
    assert!(host.created().is_empty(), "模型越界不得建会话");

    let sess_scoped = ctx(Some(d::Grant {
        tools: vec![d::OBSERVE.to_string()],
        sessions: vec!["s1".to_string()],
        ..Default::default()
    }));
    let out = tools.call(
        &sess_scoped,
        d::OBSERVE,
        r#"{"session_id":"s9","view":"status"}"#,
    );
    assert!(
        !out.ok && out.output.contains("不覆盖这个会话"),
        "{}",
        out.output
    );
}

/// 目的：create_session：先与登记处事实核对，再建立；失败不留半成品，重放不重复创建。
#[test]
pub(crate) fn create_session_validates_then_creates_once() {
    let (host, mut tools) = rig();
    let c = ctx(Some(full_grant()));
    let args = r#"{"agents":[{"name":"x","modules":["m1"],"model":"gpt"}],"task":"做事","request_id":"r1"}"#;
    let out = tools.call(&c, d::CREATE, args);
    assert!(out.ok, "{}", out.output);
    assert!(out.output.contains("work-r1"), "{}", out.output);
    let made = host.created();
    assert_eq!(made.len(), 1);
    assert_eq!(made[0].task, "做事");
    assert_eq!(made[0].agents[0].name, "x");
    assert!(made[0].agents[0].transient, "新组装的 agent 是临时项");

    let again = tools.call(&c, d::CREATE, args);
    assert_eq!(again, out, "重放回同一结果");
    assert_eq!(host.created().len(), 1, "重放不得重复创建");

    for (bad, why) in [
        (
            r#"{"agents":[{"name":"x","modules":["nope"]}],"task":"做事","request_id":"b1"}"#,
            "无此模块",
        ),
        (
            r#"{"agents":[{"ref":"nope"}],"task":"做事","request_id":"b5"}"#,
            "不接受 ref",
        ),
        (
            r#"{"agents":[{"name":"a/b","modules":["m1"]}],"task":"做事","request_id":"b6"}"#,
            "名字不合法",
        ),
        (
            r#"{"agents":[{"name":"x","modules":["m1"],"extra":1}],"task":"做事","request_id":"b7"}"#,
            "不认识的键",
        ),
        (
            r#"{"agents":[{"name":"x","modules":["m1"]}],"request_id":"b8"}"#,
            "task",
        ),
        (
            r#"{"agents":[{"name":"x","modules":["m1"]}],"task":"做事","request_id":"b10","permission":"full"}"#,
            "没有参数 permission",
        ),
    ] {
        let out = tools.call(&c, d::CREATE, bad);
        assert!(!out.ok, "{} 必须被拒：{}", why, out.output);
        assert!(
            out.output.contains(why),
            "{} 的理由要如实：{}",
            why,
            out.output
        );
    }
    assert_eq!(host.created().len(), 1, "被拒的创建不得留下半成品");

    // 宿主失败不记账：重放同一个 request_id 会再试，而不是把失败当成已完成。
    host.fail_create("磁盘满");
    let out = tools.call(
        &c,
        d::CREATE,
        r#"{"agents":[{"name":"x","modules":["m1"]}],"task":"做事","request_id":"r9"}"#,
    );
    assert!(!out.ok && out.output.contains("磁盘满"), "{}", out.output);
    assert_eq!(host.created().len(), 1);
    host.clear_fail_create();
    let out = tools.call(
        &c,
        d::CREATE,
        r#"{"agents":[{"name":"x","modules":["m1"]}],"task":"做事","request_id":"r9"}"#,
    );
    assert!(out.ok, "失败不记账，重放要再试：{}", out.output);
    assert_eq!(host.created().len(), 2);
}

/// 目的：send_session_message：来源如实标记、多目标部分成功、代答必须带独立引用。
#[test]
pub(crate) fn send_marks_source_and_reports_partial_success() {
    let (host, mut tools) = rig();
    host.fail_send("t2");
    let c = ctx(Some(full_grant()));
    let out = tools.call(
        &c,
        d::SEND,
        r#"{"targets":["t1","t2"],"message":"继续","kind":"task","request_id":"r1"}"#,
    );
    assert!(!out.ok, "有目标失败就不能报成功：{}", out.output);
    assert!(
        out.output.contains("t1") && out.output.contains("t2"),
        "成功与失败要分别可见：{}",
        out.output
    );
    assert_eq!(
        host.relayed().last().map(|m| m.kind),
        Some(d::MessageKind::Task),
        "转达的种类要如实记录"
    );

    let calls = host.calls().len();
    let again = tools.call(
        &c,
        d::SEND,
        r#"{"targets":["t1","t2"],"message":"继续","kind":"task","request_id":"r1"}"#,
    );
    assert_eq!(again, out, "重放回同一结果（含部分失败）");
    assert_eq!(host.calls().len(), calls, "重放不再动宿主");

    // 代答只按 kind 记一条来源记录。
    let out = tools.call(
        &c,
        d::SEND,
        r#"{"targets":["t1"],"message":"好","kind":"user_reply","request_id":"r3"}"#,
    );
    assert!(out.ok, "{}", out.output);
    let last = host.relayed().pop().expect("有转达记录");
    assert_eq!(last.kind, d::MessageKind::UserReply);
    assert_eq!(last.text, "好");
}

/// 目的：observe_session：只读、不回消息正文、不推进；非法 view 不碰宿主。
#[test]
pub(crate) fn observe_reports_no_message_bodies() {
    let (host, mut tools) = rig();
    host.add_event("e1");
    host.add_event("e2");
    let c = ctx(Some(full_grant()));
    let out = tools.call(&c, d::OBSERVE, r#"{"session_id":"s1","view":"status"}"#);
    assert!(out.ok, "{}", out.output);
    let v: serde_json::Value = serde_json::from_str(&out.output).expect("回执是 JSON");
    assert_eq!(v["message_count"], 2, "{}", out.output);
    assert_eq!(v["agent"], "a", "观察回执要带 agent 名：{}", out.output);
    assert_eq!(v["parent"], "main", "观察回执要带父会话：{}", out.output);
    assert!(
        !out.output.contains("e1") && !out.output.contains("e2"),
        "观察不得回消息正文（正文走倒查）：{}",
        out.output
    );
    // `latest` 这一面已取消：正文一律经 read_session_messages 倒查。
    let calls = host.calls().len();
    let bad = tools.call(&c, d::OBSERVE, r#"{"session_id":"s1","view":"latest"}"#);
    assert!(!bad.ok && bad.output.contains("view"), "{}", bad.output);
    let bad = tools.call(&c, d::OBSERVE, r#"{"session_id":"s1","view":"nope"}"#);
    assert!(!bad.ok && bad.output.contains("view"), "{}", bad.output);
    assert_eq!(host.calls().len(), calls, "非法 view 不得碰宿主");
}

/// 目的：read_session_messages：0 = 最新一条，按新→旧，可继续往更早翻。
#[test]
pub(crate) fn read_session_messages_pages_newest_first() {
    let (host, mut tools) = rig();
    host.add_event("e1");
    host.add_event("e2");
    host.add_event("e3");
    let c = ctx(Some(full_grant()));
    let first = tools.call(&c, d::MESSAGES, r#"{"session_id":"s1","from":0,"count":2}"#);
    assert!(first.ok, "{}", first.output);
    let v: serde_json::Value = serde_json::from_str(&first.output).expect("回执是 JSON");
    assert_eq!(
        v["messages"][0]["text"], "e3",
        "最新一条在前：{}",
        first.output
    );
    assert_eq!(v["messages"][1]["text"], "e2", "再往旧：{}", first.output);
    assert_eq!(v["next"], 2, "还有更早的：{}", first.output);

    let second = tools.call(&c, d::MESSAGES, r#"{"session_id":"s1","from":2,"count":2}"#);
    assert!(second.ok, "{}", second.output);
    let w: serde_json::Value = serde_json::from_str(&second.output).expect("回执是 JSON");
    assert_eq!(w["messages"][0]["text"], "e1", "{}", second.output);
    assert!(w["next"].is_null(), "到底了不该有 next：{}", second.output);
}

/// 目的：control_session：回执是实际状态、重放幂等、宿主拒绝照实回报。
#[test]
pub(crate) fn control_is_idempotent_and_reports_the_actual_state() {
    let (host, mut tools) = rig();
    let c = ctx(Some(full_grant()));
    let args = r#"{"session_id":"s1","action":"stop","reason":"用户要求","request_id":"r1"}"#;
    let out = tools.call(&c, d::CONTROL, args);
    assert!(out.ok, "{}", out.output);
    assert!(
        out.output.contains("\"state\":\"stopped\""),
        "{}",
        out.output
    );

    let calls = host.calls().len();
    let again = tools.call(&c, d::CONTROL, args);
    assert_eq!(again, out, "重放回同一结果");
    assert_eq!(host.calls().len(), calls, "重放不再动宿主");

    host.fail_control("archive");
    let bad = tools.call(
        &c,
        d::CONTROL,
        r#"{"session_id":"s1","action":"archive","reason":"收尾","request_id":"r2"}"#,
    );
    assert!(
        !bad.ok && bad.output.contains("不能 archive"),
        "{}",
        bad.output
    );

    let bad = tools.call(
        &c,
        d::CONTROL,
        r#"{"session_id":"s1","action":"explode","reason":"x","request_id":"r3"}"#,
    );
    assert!(!bad.ok && bad.output.contains("action"), "{}", bad.output);
}

/// 目的：声明层先挡形状（没写的键、类型不对），语义层再挡取值；都不是代理工具的直接拒绝。
#[test]
pub(crate) fn declaration_shape_is_enforced_before_semantics() {
    let (host, mut tools) = rig();
    let c = ctx(Some(full_grant()));
    let out = tools.call(&c, d::CATALOG, r#"{"scope":"all","nope":1}"#);
    assert!(!out.ok, "声明里没写的键必须拒收：{}", out.output);
    let out = tools.call(&c, d::CATALOG, r#"{"scope":"everything"}"#);
    assert!(!out.ok && out.output.contains("scope"), "{}", out.output);
    let out = tools.call(&c, "not_a_proxy_tool", r#"{}"#);
    assert!(
        !out.ok && out.output.contains("不是代理工具"),
        "{}",
        out.output
    );
    assert!(
        host.calls().is_empty(),
        "形状/语义不过的调用不得碰宿主：{:?}",
        host.calls()
    );
}
/// 目的：代理会话跑一轮真实生成：模型请求 `catalog_agents` → 经 handler / 队列桥在核心线程执行 →
///   工具行落进它自己的转录。这条钉住“代理会话就是普通成员会话 + 派发去特例”的整条链。
#[test]
pub(crate) fn the_proxy_session_runs_a_turn_through_the_generic_loop() {
    use crate::units::business::turn::turn::api::Output;

    let (handle, faces) = super::super::ops_with(
        vec![],
        vec![
            r#"{"type":"tool","name":"catalog_agents","args":{"scope":"agents"}}"#,
            "好",
        ],
    );
    let sid = handle
        .call(|core| core.create_proxy("w-proxy", 7))
        .expect("建代理会话");
    faces.turn.say(&sid, "开始", Output::Final).expect("跑一轮");

    let (meta, events) = faces.history.open(&sid).expect("打开代理会话");
    assert_eq!(meta.agents[0].name, "proxy");
    assert!(
        meta.spec.tools.iter().any(|t| t == "create_session"),
        "代理 agent 的工具面带会话工具"
    );
    let text = serde_json::to_string(&events).expect("转录");
    assert!(
        text.contains("catalog_agents"),
        "工具行该落进转录：{}",
        text
    );
}
/// 目的：代理席的工具面 = 代理模式固定工具组 + 独立工作树策略带来的整个 work_* 族（不再有 abilities 筛）；
///   write 不在代理模式里（拒绝），work_* 在面内。经 create_proxy → 通用成员循环钉住代理的**真实装配面**。
#[test]
pub(crate) fn proxy_seat_gets_mode_tools_plus_worktree_tools() {
    use crate::units::business::turn::turn::api::Output;

    let (handle, faces) = super::super::ops_with(
        vec![],
        vec![
            r#"{"type":"tool","name":"submit_report","args":{"summary":"x","changes":"y"}}"#,
            r#"{"type":"tool","name":"work_commit","args":{}}"#,
            r#"{"type":"tool","name":"work_clone","args":{}}"#,
            r#"{"type":"tool","name":"shell","args":{}}"#,
            r#"{"type":"tool","name":"tool_search","args":{"query":"x"}}"#,
            "好",
        ],
    );
    let sid = handle
        .call(|core| core.create_proxy("w-proxy-accept", 7))
        .expect("建代理会话");
    faces.turn.say(&sid, "开始", Output::Final).expect("跑一轮");
    let (_meta, events) = faces.history.open(&sid).expect("打开代理会话");
    let text = serde_json::to_string(&events).expect("转录");
    // 面外：submit_report 不在代理模式固定工具里，如实拒绝。
    assert!(
        text.contains("没有工具 submit_report"),
        "submit_report 该被越权拒绝：{}",
        text
    );
    assert!(
        !text.contains("没有工具 work_commit"),
        "work_commit 在独立工作树策略的 work_* 工具组里，不该报没有工具：{}",
        text
    );
    assert!(
        text.contains("未知工具：work_clone"),
        "work_clone 已从标准工具面移除，应被越权拒绝：{}",
        text
    );
}
/// 目的：代理席装了只读版本组的 WorkHandler 后，ProxyHandler 仍要注入——catalog_agents 经成员循环
///   真执行成功，不因 handlers 非空被漏装而退成「未知工具」（回归：inject_proxy_handler 的已装判据）。
#[test]
pub(crate) fn proxy_tools_still_dispatch_with_version_read_handler_present() {
    use crate::units::business::turn::turn::api::Output;
    let (handle, faces) = super::super::ops_with(
        vec![],
        vec![
            r#"{"type":"tool","name":"catalog_agents","args":{"scope":"all"}}"#,
            "好",
        ],
    );
    let sid = handle
        .call(|core| core.create_proxy("w-proxy-dispatch", 7))
        .expect("建代理会话");
    faces.turn.say(&sid, "开始", Output::Final).expect("跑一轮");
    let (_meta, events) = faces.history.open(&sid).expect("打开代理会话");
    let text = serde_json::to_string(&events).expect("转录");
    assert!(
        !text.contains("未知工具：catalog_agents"),
        "catalog_agents 不该退成未知工具（ProxyHandler 漏装）：{}",
        text
    );
    assert!(
        text.contains("\"name\":\"catalog_agents\",\"ok\":true"),
        "catalog_agents 该真的执行成功：{}",
        text
    );
}
/// 目的：子会话停下 → 通知代理（只写一条通知行，**不转发子会话转录**）。
#[test]
pub(crate) fn a_finished_child_notifies_the_proxy_without_dumping_its_transcript() {
    use crate::units::business::catalog::modules::api::ModuleManifest;
    let module = Module {
        manifest: ModuleManifest {
            build: None,
            id: "m1".to_string(),
            version: "0.1.0".to_string(),
            brief: "测试模块".to_string(),
            system: "用法：测试。".to_string(),
            enabled: true,
            runtimes: Vec::new(),
            tools: BTreeMap::new(),
            services: Default::default(),
            config: None,
            permissions: None,
        },
        root: PathBuf::from("modules").join("m1"),
        private: None,
        bundled: true,
    };
    let (handle, faces) = super::super::ops_with(vec![module], vec![]);
    let proxy = handle
        .call(|core| core.create_proxy("w-notify", 1))
        .expect("建代理会话");
    let child = handle
        .call(|core| {
            let spec = d::NewSession {
                context_docs: None,
                agent: None,
                tools: None,
                agents: vec![AgentMeta {
                    name: "c1".to_string(),
                    transient: true,
                    modules: vec!["m1".to_string()],
                    connections: Vec::new(),
                    model: None,
                    chara: String::new(),
                }],
                task: "做事".to_string(),
                request_id: "r1".to_string(),
                name: None,
                sandbox: None,
                parent: Some("w-notify".to_string()),
                permission: None,
                workspace: None,
                root: None,
                worktree: true,
            };
            Ok(core.create_session(&spec)?.0.session)
        })
        .expect("建子工作");
    assert_eq!(
        child, "w-notify--c1",
        "子会话名 = 父名 -- agent 名（不另起时间戳）"
    );
    let notified = handle
        .call({
            let c = child.clone();
            move |core| Ok(core.turn.notify_proxy_of_child(&c))
        })
        .expect("通知");
    assert_eq!(notified.as_deref(), Some(proxy.as_str()));
    let (_, events) = faces.history.open(&proxy).expect("代理转录");
    let text = serde_json::to_string(&events).expect("JSON");
    assert!(text.contains("子会话"), "通知行该落进代理会话：{}", text);
    assert!(!text.contains("做事"), "不得把子会话的转录灌进来：{}", text);
}

/// 目的：代理会话的身份是**代理提示词段**（proxy）+ 环境 + 调用约定，不是普通 agent 身份；
///   反过来，普通 agent 会话也不会沾上代理席的话。
#[test]
pub(crate) fn the_proxy_identity_is_the_role_prompt() {
    use crate::units::business::catalog::modules::api::ModuleManifest;

    let module = Module {
        manifest: ModuleManifest {
            build: None,
            id: "m1".to_string(),
            version: "0.1.0".to_string(),
            brief: "测试模块".to_string(),
            system: "用法：测试。".to_string(),
            enabled: true,
            runtimes: Vec::new(),
            tools: BTreeMap::new(),
            services: Default::default(),
            config: None,
            permissions: None,
        },
        root: PathBuf::from("modules").join("m1"),
        private: None,
        bundled: true,
    };
    let (handle, faces) = super::super::ops_with(vec![module], vec![]);
    let proxy = handle
        .call(|core| core.create_proxy("w-role", 1))
        .expect("建代理会话");
    let identity = handle
        .call({
            let s = proxy.clone();
            move |core| Ok(core.single_identity(&s))
        })
        .expect("问身份")
        .expect("代理会话在表里");
    assert!(
        identity.contains("你是这条工作的核心代理"),
        "代理预设人设没进去：{}",
        identity
    );
    assert!(
        !identity.contains("带会话工具时怎么运转"),
        "机制说明是回合事实，随工具清单一同注入（L1），不该进身份块（L0）：{}",
        identity
    );
    assert!(identity.contains("w-role"), "环境块不能缺席：{}", identity);
    assert!(
        !identity.contains("工具调用约定："),
        "工具使用说明移到稳定前缀的独立块，不再重复进身份块：{}",
        identity
    );

    // 普通 agent 会话：环境与调用约定同一份口径，但不含代理席的话。
    let (work, _) = faces
        .session_ops
        .create_work(super::super::single_work("w-role-plain", &["m1"]))
        .expect("建工作");
    let plain = handle
        .call({
            let s = work.sid.clone();
            move |core| Ok(core.single_identity(&s))
        })
        .expect("问身份")
        .expect("普通会话在表里");
    assert!(plain.contains("w-role-plain"), "{}", plain);
    assert!(!plain.contains("工具调用约定："), "{}", plain);
    assert!(
        !plain.contains("核心代理"),
        "普通会话不该有代理预设人设：{}",
        plain
    );
    // 机制说明进入稳定前缀的「工具使用说明」块，两份身份块里都不该有它；
    // 按会话类别取哪一份由 MemberTools::tool_usage_block 判，另有面级用例覆盖。
    assert!(!plain.contains("这个系统怎么运转"), "{}", plain);
    assert!(!plain.contains("带会话工具时怎么运转"), "{}", plain);
}

/// 目的：用户入口的第三人形态：`create_work("proxy")` 建出**代理会话**——
///   没有名单、带全权委托、运行态正常；名单 / 需求与形态不符时整条拒绝、不留半成品。
#[test]
pub(crate) fn create_work_with_proxy_mode_makes_a_delegated_session() {
    let (handle, faces) = super::super::ops_with(vec![], vec![]);
    let spec = crate::units::business::session_ops::api::SessionSpec {
        context_docs: None,
        worktree: true,
        name: "w-user-proxy".to_string(),
        agent: Some("proxy".to_string()),
        tools: None,
        agents: Vec::new(),
        task: None,
        permission: None,
        sandbox: decl_of(Side::Host, None),
        workspace: None,
        root: None,
    };
    let (opened, _head) = faces
        .session_ops
        .create_work(spec.clone())
        .expect("建代理会话");
    assert_eq!(
        opened.agents,
        vec!["proxy".to_string()],
        "代理就是普通 agent"
    );
    let (meta, _) = faces.history.open(&opened.sid).expect("落盘");
    assert_eq!(meta.agents[0].name, "proxy");
    assert!(
        meta.spec.tools.iter().any(|t| t == "create_session"),
        "选代理预设 = 带会话工具面"
    );
    assert!(meta.parent.is_none());
    assert_eq!(meta.run, RunState::Active);
    // 代理会话在表里、身份是 proxy 面（与 create_proxy 同一条装配）。
    let identity = handle
        .call({
            let s = opened.sid.clone();
            move |core| Ok(core.single_identity(&s))
        })
        .expect("问身份")
        .expect("代理会话在表里");
    assert!(identity.contains("你是这条工作的核心代理"), "{}", identity);
    // 读模型：形态与运行态都如实给出（前端据此渲染代理会话、标出暂停 / 关闭）。
    let views = faces
        .session_ops
        .session_views(faces.history.snapshot().expect("快照"), None)
        .expect("视图");
    let v = views
        .iter()
        .find(|v| v.sid == opened.sid)
        .expect("代理会话在列表里");
    assert_eq!(v.agent, "proxy");
    assert_eq!(v.run, "active");
    assert!(!v.can_update_task, "代理会话没有本次需求");

    // 已存 agent 与内联临时 agent 只能二选一：混给就整条拒绝，不留半成品。
    let mut bad = spec.clone();
    bad.name = "w-user-proxy-2".to_string();
    bad.agents = vec![crate::units::pure::registry_model::api::AgentMeta {
        name: "a".to_string(),
        transient: true,
        modules: vec!["m1".to_string()],
        connections: Vec::new(),
        model: None,
        chara: String::new(),
    }];
    assert!(
        faces
            .session_ops
            .create_work(bad)
            .unwrap_err()
            .contains("只能二选一")
    );
    assert!(
        faces.history.open("w-user-proxy-2").is_err(),
        "拒绝后不留半成品"
    );

    // 档位与其余形态同一把尺子：用户选虚拟机档就按它建（承载不了则如实拒绝、什么都不留）。
    let mut vm = spec;
    vm.name = "w-user-proxy-vm".to_string();
    let guest = crate::tests::test_guest("proxy-vm");
    vm.sandbox = crate::tests::builders::decl_of(Side::Guest, Some(&guest));
    match faces.session_ops.create_work(vm) {
        Ok((o, _)) => {
            let (m, _) = faces.history.open(&o.sid).expect("落盘");
            assert_eq!(
                m.facts.side,
                Side::Guest,
                "用户选的执行环境要落盘（子工作继承它）"
            );
        }
        Err(e) => {
            assert!(!e.trim().is_empty(), "拒绝要把原因说清");
            assert!(
                faces.history.open("w-user-proxy-vm").is_err(),
                "拒绝后不留半成品"
            );
        }
    }
}

/// 目的：虚拟机档代理根按自身名拉起共享 guest，shell 真送进那台 guest 执行——
///   执行租约 = 代理根工作名，不再因装配时硬编空租约被「没有 guest 租约」拒掉（问题2 回归锁）。
/// 约束：core.vm 与客机策略共用同一台 RecordingVm（起 guest 与执行落在同一实例，与生产一致）。
///   macOS 的 guest 后端尚未真机验收（VERIFIED_HOSTS 只含 linux/windows），虚拟机档如实不可用，
///   故与其余客机执行用例一样 cfg 掉 macOS。
#[cfg(not(target_os = "macos"))]
#[test]
pub(crate) fn vm_proxy_root_shell_runs_in_the_shared_guest() {
    use crate::units::business::runtime::api::Handle;
    use crate::units::business::sandbox::api::SandboxPolicies;
    use crate::units::business::sandbox::api::{host_policy, none_policy};
    use crate::units::business::turn::turn::api::Output;
    use crate::units::business::vm::api::{VmTools, vm_policy};
    let shell = r#"{"type":"tool","name":"shell","args":{"command":"echo hi"}}"#;
    let mut member = BTreeMap::new();
    member.insert(
        "proxy".to_string(),
        vec![shell.to_string(), "好".to_string()],
    );
    let gateway: Arc<dyn ChatGateway + Send + Sync> = Arc::new(gw(member, vec![]));
    let llm = test_llm(
        Arc::clone(&gateway),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
    );
    let work = test_workspace(Arc::new(InMemoryWorkspace::new()));
    let vm = Arc::new(RecordingVm::default());
    let toolexec = test_tools_svc_with(
        Arc::new(crate::tests::builders::SilentRunner),
        Arc::new(NoFenceHost),
    );
    let policies = SandboxPolicies::new(vec![
        host_policy(
            toolexec.clone(),
            Arc::new(crate::kernel::api::fence::FenceMode::permissive()),
        ),
        none_policy(toolexec.clone()),
        vm_policy(
            crate::tests::root_dir(),
            vm_capable_host_probe(),
            vm.clone(),
            Arc::new(VmTools::default),
            None,
        ),
    ]);
    let core = Core::new(
        crate::tests::root_dir(),
        registry_service(InMemorySettings::new(), Arc::clone(&llm)),
        test_history(),
        work.layout.clone(),
        work.versions.clone(),
        vm.clone(),
        policies,
        test_bench_policies_with(work.versions.clone()),
        test_context(),
        test_packages(Arc::new(InMemoryPackages::empty())),
        test_provision(),
        test_modules(Arc::new(VecSource(vec![]))),
        Arc::new(crate::units::business::maintenance::builds::api::NoBuilds),
        llm,
        toolexec,
        test_prompt(),
        test_tools_svc(),
        Arc::new(crate::kernel::ports::NoopLog),
        test_host_probe(),
        Arc::new(crate::units::business::residents::api::NoResidents),
        Arc::new(crate::units::business::catalog::secrets::api::NoSecrets),
    );
    let handle = Handle::spawn(core).expect("起核心线程");
    let faces = Faces::from_handle(&handle);
    let guest = crate::tests::test_guest("proxy-vm-shell");
    let spec = SessionSpec {
        context_docs: None,
        worktree: true,
        name: "w-proxy-vm-shell".to_string(),
        agent: Some("proxy".to_string()),
        tools: None,
        agents: Vec::new(),
        task: None,
        permission: None,
        sandbox: decl_of(Side::Guest, Some(&guest)),
        workspace: None,
        root: None,
    };
    let (opened, _head) = faces
        .session_ops
        .create_work(spec)
        .expect("建虚拟机档代理会话");
    let (meta, _) = faces.history.open(&opened.sid).expect("落盘");
    assert_eq!(meta.facts.side, Side::Guest, "代理根落在虚拟机档");
    faces
        .turn
        .say(&opened.sid, "开始", Output::Final)
        .expect("跑一轮");
    assert!(
        vm.leases
            .lock()
            .expect("锁")
            .iter()
            .any(|l| l == "w-proxy-vm-shell"),
        "代理根要按自身名拉起共享 guest：{:?}",
        vm.leases.lock().expect("锁")
    );
    assert!(
        vm.runs
            .lock()
            .expect("锁")
            .iter()
            .any(|c| c.contains("echo hi")),
        "shell 命令要真送进 guest：{:?}",
        vm.runs.lock().expect("锁")
    );
    let (_meta, events) = faces.history.open(&opened.sid).expect("打开代理会话");
    let text = serde_json::to_string(&events).expect("转录");
    assert!(
        !text.contains("没有 guest 租约") && !text.contains("shell 没有执行"),
        "虚拟机档代理 shell 不该因空租约被拒：{}",
        text
    );
}

/// 目的：代理会话是 `Session::Single`，有一条持续对话，所以也要显示上下文用量（窗口取核心默认模型）。
#[test]
pub(crate) fn proxy_session_exposes_context_usage() {
    use crate::units::business::llm::api::TokenUsage;
    let gateway = ScriptGateway::new(
        BTreeMap::new(),
        vec!["{\"type\":\"say\",\"text\":\"代理在\"}".to_string()],
    )
    .with_usage(TokenUsage::new(700, 50, Some(750)));
    let handle =
        crate::units::business::runtime::api::Handle::spawn(core_with_gateway(vec![], gateway))
            .expect("起核心线程");
    let faces = Faces::from_handle(&handle);
    let spec = crate::units::business::session_ops::api::SessionSpec {
        context_docs: None,
        worktree: true,
        name: "w-proxy-ctx".to_string(),
        agent: Some("proxy".to_string()),
        tools: None,
        agents: Vec::new(),
        task: None,
        permission: None,
        sandbox: decl_of(Side::Host, None),
        workspace: None,
        root: None,
    };
    let sid = faces
        .session_ops
        .create_work(spec)
        .expect("建代理会话")
        .0
        .sid;
    faces
        .turn
        .say(
            &sid,
            "开始",
            crate::units::business::turn::turn::api::Output::Final,
        )
        .expect("代理一轮");
    let views = faces
        .session_ops
        .session_views(faces.history.snapshot().expect("快照"), None)
        .expect("视图");
    let view = views
        .iter()
        .find(|v| v.sid == sid)
        .expect("代理会话在视图里");
    let ctx = view.context.expect("代理会话也要有上下文用量");
    assert_eq!(ctx.total_tokens, 750);
    assert!(ctx.exact);
    assert!(ctx.window > 0, "窗口取核心默认模型");
}

/// 目的：核心代理建子会话时不能自选环境：给了 tier / guest 也整段继承主会话。
#[test]
pub(crate) fn ai_created_child_inherits_the_proxy_environment() {
    let (handle, faces) = super::super::ops_with(vec![module_of("m1")], vec![]);
    let proxy = handle
        .call(|core| core.create_proxy("p-env", 1))
        .expect("建代理");
    let child = handle
        .call({
            let proxy = proxy.clone();
            move |core| {
                let spec = d::NewSession {
                    context_docs: None,
                    agent: None,
                    tools: None,
                    agents: vec![AgentMeta {
                        name: "a".to_string(),
                        transient: true,
                        modules: vec!["m1".to_string()],
                        connections: Vec::new(),
                        model: None,
                        chara: String::new(),
                    }],
                    task: "做事".to_string(),
                    request_id: "r-env".to_string(),
                    name: None,
                    sandbox: Some(crate::units::business::sandbox::api::SandboxDecl {
                        policy: "vm".to_string(),
                        params: serde_json::json!({ "guest": "nope" }),
                        pins: Default::default(),
                        acknowledge: false,
                    }),
                    parent: Some(proxy),
                    permission: None,
                    workspace: None,
                    root: None,
                    worktree: true,
                };
                Ok(core.create_session(&spec)?.0.session)
            }
        })
        .expect("建子会话");
    let (meta, _) = faces.history.open(&child).expect("子会话落盘");
    assert_eq!(meta.facts.side, Side::Host, "子会话环境随代理主会话");
    assert_eq!(meta.facts.guest, None, "AI 不能给子会话选虚拟根");
    let identity = handle
        .call({
            let child = child.clone();
            move |core| Ok(core.single_identity(&child))
        })
        .expect("问子会话身份")
        .expect("子会话已装配");
    assert!(
        identity.contains(&format!("当前会话：{child}")),
        "创建路径也要给子会话自己的 id：{identity}"
    );
    assert!(
        identity.contains("父会话：p-env"),
        "创建路径也要给父会话 id：{identity}"
    );
}

/// 目的：子会话沿根继承约定文档名单——不按子 spec 的另一套值走。
#[test]
pub(crate) fn ai_created_child_inherits_root_context_docs() {
    let (handle, faces) = super::super::ops_with(vec![module_of("m1")], vec![]);
    let proxy = handle
        .call(|core| core.create_proxy("p-fresh", 1))
        .expect("建代理");
    handle
        .call({
            let proxy = proxy.clone();
            move |core| core.set_context_docs(&proxy, vec!["AGENTS.md".to_string()])
        })
        .expect("设置根约定文档");
    let root = faces.history.open(&proxy).expect("根 meta").0;
    assert_eq!(root.context_docs, vec!["AGENTS.md".to_string()]);
    let child = handle
        .call({
            let proxy = proxy.clone();
            move |core| {
                let spec = d::NewSession {
                    context_docs: None,
                    agent: None,
                    tools: None,
                    agents: vec![AgentMeta {
                        name: "a".to_string(),
                        transient: true,
                        modules: vec!["m1".to_string()],
                        connections: Vec::new(),
                        model: None,
                        chara: String::new(),
                    }],
                    task: "做事".to_string(),
                    request_id: "r-fresh-root".to_string(),
                    name: None,
                    sandbox: None,
                    parent: Some(proxy),
                    permission: None,
                    workspace: None,
                    root: None,
                    worktree: true,
                };
                Ok(core.create_session(&spec)?.0.session)
            }
        })
        .expect("建子会话");
    let (meta, _) = faces.history.open(&child).expect("子会话落盘");
    assert_eq!(
        meta.context_docs,
        vec!["AGENTS.md".to_string()],
        "约定文档名单沿根继承，不采子 spec 的值"
    );
}

/// 目的：代理也能从状态栏快速切档；不经过 edit_session（代理没有名单）。
#[test]
pub(crate) fn proxy_profile_can_be_quick_switched() {
    use crate::units::pure::permission::api::ProfileId;
    let (handle, faces) = super::super::ops_with(vec![], vec!["好"]);
    let sid = handle
        .call(|core| core.create_proxy("w-switch", 1))
        .expect("建代理");
    let target = sid.clone();
    handle
        .call(move |core| core.set_permission_profile(&target, ProfileId::Offline))
        .expect("代理快速切档");
    let (meta, _) = faces.history.open(&sid).expect("落盘");
    assert_eq!(
        meta.permission.ceiling.as_ref().and_then(|l| l.profile),
        Some(ProfileId::Offline)
    );
    assert_eq!(
        faces.session_ops.config(&sid).unwrap().permission.profile,
        ProfileId::Offline
    );
}

/// 目的：代理不特殊：没显式给档时跟随缺省档位，不写自己的 ceiling。
#[test]
pub(crate) fn proxy_creation_follows_the_global_default_profile() {
    use crate::units::pure::permission::api::ProfileId;
    let (handle, faces) = super::super::ops_with(vec![], vec![]);
    let sid = handle
        .call(|core| core.create_proxy("w-default", 1))
        .expect("建代理");
    let (meta, _) = faces.history.open(&sid).expect("落盘");
    assert!(
        meta.permission.ceiling.is_none(),
        "代理不再硬编码联网档：不写私有 ceiling"
    );
    assert_eq!(
        faces.session_ops.config(&sid).unwrap().permission.profile,
        ProfileId::Offline,
        "跟随缺省档位（测试默认为离线）"
    );
}

/// 目的：代理显式选联网档也要过策略能力；策略没有出站能力时拒绝且不落会话。
#[test]
pub(crate) fn proxy_creation_rejects_explicit_online_when_the_policy_cannot_reach_network() {
    use crate::units::pure::permission::api::ProfileId;
    let (_handle, faces) = super::super::ops_with(vec![], vec![]);
    // 无沙箱 + 不版本控制：策略没有出站能力，但因为选了联网档而要拒绝。
    let spec = crate::units::business::session_ops::api::SessionSpec {
        context_docs: None,
        worktree: false,
        name: "w-online".to_string(),
        agent: Some("proxy".to_string()),
        tools: None,
        agents: Vec::new(),
        task: None,
        permission: Some(ProfileId::Online),
        sandbox: crate::tests::builders::none_decl(),
        workspace: None,
        root: None,
    };
    let err = faces.session_ops.create_work(spec).unwrap_err();
    assert!(err.contains("不支持出站网络"), "{}", err);
    assert!(
        faces.history.open("w-online").is_err(),
        "拒绝后不能留下会话"
    );
}

/// 目的：observe_session 回执带上这条会话的 agent 名与父会话；仍不含消息正文。
#[test]
pub(crate) fn observe_reports_agent_and_parent_without_transcript() {
    let (handle, _faces) = super::super::ops_with(vec![module_of("m1")], vec![]);
    let proxy = handle
        .call(|core| core.create_proxy("p-observe", 1))
        .expect("建代理");
    let child = handle
        .call({
            let proxy = proxy.clone();
            move |core| {
                let spec = d::NewSession {
                    context_docs: None,
                    agent: None,
                    tools: None,
                    agents: vec![AgentMeta {
                        name: "a".to_string(),
                        transient: true,
                        modules: vec!["m1".to_string()],
                        connections: Vec::new(),
                        model: None,
                        chara: String::new(),
                    }],
                    task: "做事".to_string(),
                    request_id: "r-observe".to_string(),
                    name: None,
                    sandbox: None,
                    parent: Some(proxy),
                    permission: None,
                    workspace: None,
                    root: None,
                    worktree: true,
                };
                Ok(core.create_session(&spec)?.0.session)
            }
        })
        .expect("建子会话");
    let child_view = handle
        .call({
            let child = child.clone();
            move |core| core.proxy_observe(&child, d::ObserveView::Status, None)
        })
        .expect("观察子会话");
    assert_eq!(child_view.agent, "a");
    assert_eq!(child_view.parent.as_deref(), Some("p-observe"));
    let root_view = handle
        .call(|core| core.proxy_observe("p-observe", d::ObserveView::Status, None))
        .expect("观察根会话");
    assert_eq!(root_view.agent, "proxy");
    assert_eq!(root_view.parent, None);
    let value = serde_json::to_value(&child_view).expect("回执可序列化");
    assert!(
        value.get("messages").is_none() && value.get("message_count").is_some(),
        "观察只回元信息，不回正文：{value}"
    );
}
