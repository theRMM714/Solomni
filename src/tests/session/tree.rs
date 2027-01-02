//! 目的：会话树与配置：继续提示、通知行、profile 与身份。
//! 管：continue 提示由状态派生、通知行不进模型对话、根收窄与子不能放宽、创建写入 profile。
//! 不管：单会话创建细节。
//! 联动：`tests::builders`；权限档见 docs/permission/。

use super::super::builders::*;
use super::super::prelude::*;

use crate::units::business::transcript::api::Content;

/// 目的：上下文「继续」只在后端判定有断点时出现——单 agent 末条是用户才有，末条是 AI 没有。
#[test]
pub(crate) fn continue_hint_is_derived_from_the_session_state() {
    let hist = Arc::new(InMemoryHistory::new());
    seed_session(
        &hist,
        "w",
        "single",
        vec![agent_meta("a", &["a"], None)],
        Default::default(),
    );
    hist.append(
        "w",
        &Content::of_events(&[serde_json::json!({
            "type": "transcript",
            "lines": [{ "id": 0, "kind": "user", "speaker": "用户", "line": "做一下" }],
        })]),
    )
    .expect("写入用户行");
    let mut core = core_with_pkgs(
        vec![module_of("a")],
        gw(BTreeMap::new(), Vec::new()),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(MemoryFiles::new()),
        Arc::new(InMemoryPackages::empty()),
    );
    // 伪造 meta 的装配：工作区没走过创建，得先补一条记录（策略是会话引用的那条）。
    reopen_workspace(
        &core,
        "w",
        crate::units::business::workbench::api::VERSIONED_POLICY,
    );
    let prepared = core.prepare_activation("w").expect("准备启用");
    let view = core.commit_activation(prepared).expect("提交启用");
    let hint = view.continue_action.expect("末条是用户：要有继续");
    assert_eq!(hint.kind, "turn");
    assert_eq!(
        hint.label, "继续",
        "只有一个名字：继续（不叫「继续上一轮」）"
    );
    assert!(
        hint.reason.contains("重答"),
        "要说清继续是重开一轮：{}",
        hint.reason
    );
}

/// 目的：已停止的会话不给「继续」——停止是历史态，恢复入口只有「启用会话」（解冻整棵子树）。
/// 约束：判据先于「末条是不是用户」：停着的会话即使停在用户发言上，派发也会被闸拒，给按钮就是假入口。
#[test]
pub(crate) fn stopped_session_offers_enable_instead_of_continue() {
    let hist = Arc::new(InMemoryHistory::new());
    seed_session(
        &hist,
        "w",
        "single",
        vec![agent_meta("a", &["a"], None)],
        Default::default(),
    );
    hist.append(
        "w",
        &Content::of_events(&[serde_json::json!({
            "type": "transcript",
            "lines": [
                { "id": 0, "kind": "user", "speaker": "用户", "line": "做一下" },
                { "id": 1, "kind": "msg", "speaker": "a", "line": "做完了，还剩一点" },
                { "id": 2, "kind": "user", "speaker": "用户", "line": "接着做" },
            ],
        })]),
    )
    .expect("写入用户行");
    let mut core = core_with_pkgs(
        vec![module_of("a")],
        gw(BTreeMap::new(), Vec::new()),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(MemoryFiles::new()),
        Arc::new(InMemoryPackages::empty()),
    );
    // 伪造 meta 的装配：工作区没走过创建，得先补一条记录（策略是会话引用的那条）。
    reopen_workspace(
        &core,
        "w",
        crate::units::business::workbench::api::VERSIONED_POLICY,
    );
    let prepared = core.prepare_activation("w").expect("准备启用");
    core.commit_activation(prepared).expect("提交启用");
    core.turn
        .set_subtree_run("w", RunState::Stopped)
        .expect("用户按了「停止会话」");
    let snapshot = core.lifecycle.history_snapshot().expect("快照");
    let view = core
        .session_views(&snapshot, None)
        .into_iter()
        .find(|v| v.sid == "w")
        .expect("会话还在列表里");
    assert_eq!(view.run, "stopped", "停的是会话本身");
    assert!(
        view.continue_action.is_none(),
        "已停止的会话不给继续：恢复入口是只读条上的「启用会话」"
    );
}

/// 目的：归档把整棵子树从主列表收起：派发与唤醒都被拒，界面也不再给「继续」。
/// 约束：归档不是终态——「恢复归档」翻回 active，但**不唤醒**（不产生模型调用）。
#[test]
pub(crate) fn archive_hides_dispatch_and_restore_brings_it_back() {
    use crate::units::business::proxy::api::ControlAction;
    let hist = Arc::new(InMemoryHistory::new());
    seed_session(
        &hist,
        "w",
        "single",
        vec![agent_meta("a", &["a"], None)],
        Default::default(),
    );
    hist.append(
        "w",
        &Content::of_events(&[serde_json::json!({
            "type": "transcript",
            "lines": [{ "id": 0, "kind": "user", "speaker": "用户", "line": "做一下" }],
        })]),
    )
    .expect("写入用户行");
    let mut core = core_with_pkgs(
        vec![module_of("a")],
        gw(BTreeMap::new(), Vec::new()),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(MemoryFiles::new()),
        Arc::new(InMemoryPackages::empty()),
    );
    // 伪造 meta 的装配：工作区没走过创建，得先补一条记录（策略是会话引用的那条）。
    reopen_workspace(
        &core,
        "w",
        crate::units::business::workbench::api::VERSIONED_POLICY,
    );
    let prepared = core.prepare_activation("w").expect("准备启用");
    core.commit_activation(prepared).expect("提交启用");

    let st = core
        .proxy_control("w", ControlAction::Archive)
        .expect("归档");
    assert_eq!(st.state, "archived");
    let meta = hist.meta("w").expect("读回 meta");
    assert_eq!(meta.run, RunState::Archived);
    let refusal = meta.dispatch_refusal().expect("归档后要拒绝派发");
    assert!(refusal.contains("恢复归档"), "要指路：{}", refusal);
    let snapshot = core.lifecycle.history_snapshot().expect("快照");
    let view = core
        .session_views(&snapshot, None)
        .into_iter()
        .find(|v| v.sid == "w")
        .expect("会话还在列表里");
    assert_eq!(view.run, "archived");
    assert!(view.continue_action.is_none(), "归档的会话不给继续");

    let st = core
        .proxy_control("w", ControlAction::Restore)
        .expect("恢复归档");
    assert_eq!(st.state, "active");
    assert_eq!(hist.meta("w").expect("读回 meta").run, RunState::Active);
    assert!(!core.turn.is_running("w"), "恢复归档不唤醒");
}

/// 目的：内容类系统提示（notice）占一行、自己成一条回复，但**不进模型上下文**。
/// 约束：同一段转录加一条 notice，重建出的对话条数与角色序列与不加时完全一致。
#[test]
pub(crate) fn notice_lines_stay_out_of_the_model_dialogue() {
    use crate::units::business::turn::turn::api::replay_dialogue;
    use crate::units::pure::registry_model::api::ToolMode;
    let events = |with_notice: bool| {
        let mut lines =
            vec![serde_json::json!({"id": 0, "kind": "user", "speaker": "用户", "line": "问一"})];
        if with_notice {
            lines.push(serde_json::json!({
                "id": 1,
                "kind": "notice",
                "reply": 1,
                "line": "[建组] a",
            }));
        }
        let reply = if with_notice { 2 } else { 1 };
        lines.push(serde_json::json!({
            "id": reply,
            "kind": "msg",
            "speaker": "a",
            "verb": "say",
            "line": "答一",
            "reply": reply,
        }));
        vec![serde_json::json!({"type": "transcript", "lines": lines})]
    };
    let (plain, plain_marks, plain_reply, _, _, _) =
        replay_dialogue(&events(false), ToolMode::Envelope);
    let (shown, marks, line_reply, _, _, _) = replay_dialogue(&events(true), ToolMode::Envelope);
    assert_eq!(shown.len(), plain.len(), "提示不进对话");
    assert_eq!(
        shown.iter().map(|m| m.role.as_str()).collect::<Vec<_>>(),
        plain.iter().map(|m| m.role.as_str()).collect::<Vec<_>>(),
        "对话的角色序列不变"
    );
    assert_eq!(marks.len(), 3, "三条行各占一份 marks");
    assert_eq!(line_reply, vec![0, 1, 2], "提示行自己成一条回复");
    assert_eq!(plain_marks.len(), 2);
    assert_eq!(plain_reply, vec![0, 1]);
}

/// 目的：被中断的半句（`cut` 行）留档但**不进模型上下文**：重建出的对话与「没有这一行」时完全一致。
/// 约束：「继续」是重开一轮，不是把半句当发言续写（见 docs/session/session-model.md）。
#[test]
pub(crate) fn cut_lines_stay_out_of_the_model_dialogue() {
    use crate::units::business::turn::turn::api::replay_dialogue;
    use crate::units::pure::registry_model::api::ToolMode;
    let events = |with_cut: bool| {
        let mut lines =
            vec![serde_json::json!({"id": 0, "kind": "user", "speaker": "用户", "line": "问一"})];
        if with_cut {
            lines.push(serde_json::json!({
                "id": 1,
                "kind": "msg",
                "speaker": "a",
                "line": "半句（已中断）",
                "cut": true,
            }));
        }
        let reply = if with_cut { 2 } else { 1 };
        lines.push(serde_json::json!({
            "id": reply,
            "kind": "msg",
            "speaker": "a",
            "verb": "say",
            "line": "答一",
            "reply": reply,
        }));
        vec![serde_json::json!({"type": "transcript", "lines": lines})]
    };
    let (plain, plain_marks, plain_reply, _, _, _) =
        replay_dialogue(&events(false), ToolMode::Envelope);
    let (shown, marks, line_reply, _, _, _) = replay_dialogue(&events(true), ToolMode::Envelope);
    assert_eq!(shown.len(), plain.len(), "半句不进对话");
    assert_eq!(
        plain_reply.len() + 1,
        line_reply.len(),
        "半句那一行仍然占位"
    );
    assert_eq!(marks.len(), 3, "三条行各占一份 marks");
    assert_eq!(line_reply, vec![0, 1, 2], "半句行自己成一条回复");
    assert_eq!(plain_marks.len(), 2);
    assert_eq!(plain_reply, vec![0, 1]);
}

/// 目的：真实装配里子会话（重建同口径）拿到自己的会话 id 与父会话；顶层标明无父会话。
#[test]
pub(crate) fn child_identity_names_its_own_session_and_parent() {
    let hist = Arc::new(InMemoryHistory::new());
    let mut core = core_with_all(
        vec![module_of("a")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(MemoryFiles::new()),
    );
    let parent = core
        .create_work(execute_work("p", &["a"], "需求"))
        .unwrap()
        .sid;
    let child = core
        .turn
        .spawn_agent_session(&parent, "a", core.registry.as_ref(), core.probe.as_ref())
        .unwrap();
    let root_identity = core.single_identity(&parent).expect("顶层身份块");
    assert!(root_identity.contains("当前会话：p"), "{root_identity}");
    assert!(
        root_identity.contains("父会话：无（顶层）"),
        "{root_identity}"
    );
    let child_identity = core.single_identity(&child).expect("子会话身份块");
    assert!(
        child_identity.contains(&format!("当前会话：{child}")),
        "{child_identity}"
    );
    assert!(child_identity.contains("父会话：p"), "{child_identity}");
    assert!(
        child_identity.contains("当前工作：p"),
        "环境块的当前工作仍是树根：{child_identity}"
    );
}

/// 目的：根编辑不覆盖子收窄；子只能再收窄，不能换更高档。
#[test]
pub(crate) fn root_edit_keeps_child_narrowing_and_child_cannot_widen() {
    use crate::units::pure::permission::api::{PermissionLayer, ProfileId};
    use crate::units::pure::permission::api::{ScopeMode, SharedEdit};
    let hist = Arc::new(InMemoryHistory::new());
    let mut core = core_with_all_network(
        vec![module_of("a")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(MemoryFiles::new()),
        true,
    );
    let parent = core
        .create_work(execute_work("p", &["a"], "需求"))
        .unwrap()
        .sid;
    let child = core
        .turn
        .spawn_agent_session(&parent, "a", core.registry.as_ref(), core.probe.as_ref())
        .unwrap();
    // 子：档位钉在离线（根的默认也是离线，属于合法收窄）+ 共享区只读 src。
    let mut child_edit = edit_of(vec![("a", &["a"], "")]);
    child_edit.permission = Some(PermissionLayer {
        profile: Some(ProfileId::Offline),
    });
    child_edit.shared = Some(SharedEdit {
        read: Some(ScopeMode::Paths(vec!["src".to_string()])),
        ..Default::default()
    });
    core.edit_session(&child, child_edit).expect("子收窄");
    // 根：放宽到联网 + 写范围收到 docs。放宽只改根自己的 ceiling，不动子的 narrowing。
    let mut root_edit = edit_of(vec![("a", &["a"], "")]);
    root_edit.permission = Some(PermissionLayer {
        profile: Some(ProfileId::Online),
    });
    root_edit.shared = Some(SharedEdit {
        write: Some(ScopeMode::Paths(vec!["docs".to_string()])),
        ..Default::default()
    });
    core.edit_session(&parent, root_edit).expect("根编辑");
    let (cm, _) = core.lifecycle.history_open(&child).unwrap();
    assert_eq!(
        cm.permission.narrowing.as_ref().and_then(|l| l.profile),
        Some(ProfileId::Offline),
        "根编辑不能清掉子收窄"
    );
    assert_eq!(
        crate::units::business::workspace::api::edit_of(&cm.workspace.params)
            .expect("共享区参数应能读回")
            .read,
        Some(ScopeMode::Paths(vec!["src".to_string()])),
        "子自己的读范围原样保留"
    );
    let (pm, _) = core.lifecycle.history_open(&parent).unwrap();
    assert_eq!(
        pm.permission.ceiling.as_ref().and_then(|l| l.profile),
        Some(ProfileId::Online),
        "根 ceiling 换成联网"
    );
    assert_eq!(
        crate::units::business::workspace::api::edit_of(&pm.workspace.params)
            .expect("共享区参数应能读回")
            .write,
        Some(ScopeMode::Paths(vec!["docs".to_string()]))
    );
    assert_eq!(
        core.session_config(&child).unwrap().permission.profile,
        ProfileId::Offline,
        "子的收窄压过根的放宽"
    );
    // 根切回离线后，子不能再往宽里选。
    let mut back = edit_of(vec![("a", &["a"], "")]);
    back.permission = Some(PermissionLayer {
        profile: Some(ProfileId::Offline),
    });
    core.edit_session(&parent, back).expect("根切回离线");
    let mut widen = edit_of(vec![("a", &["a"], "")]);
    widen.permission = Some(PermissionLayer {
        profile: Some(ProfileId::Online),
    });
    let err = core.edit_session(&child, widen).unwrap_err();
    assert!(err.contains("更宽"), "{}", err);
}

/// 目的：创建时选的档位直接落进根 ceiling。
#[test]
pub(crate) fn creation_writes_the_chosen_profile_into_the_root_ceiling() {
    use crate::units::pure::permission::api::ProfileId;
    let hist = Arc::new(InMemoryHistory::new());
    let mut core = core_with_all_network(
        vec![module_of("a")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(MemoryFiles::new()),
        true,
    );
    let mut spec = work("wv", "single", &["a"]);
    spec.permission = Some(ProfileId::Online);
    let sid = core.create_work(spec).unwrap().sid;
    let (meta, _) = core.lifecycle.history_open(&sid).unwrap();
    assert_eq!(
        meta.permission.ceiling.as_ref().and_then(|l| l.profile),
        Some(ProfileId::Online)
    );
    assert_eq!(
        core.session_config(&sid).unwrap().permission.profile,
        ProfileId::Online
    );
}

/// 目的：所选策略没有出站能力时创建联网档会话必须被拒，且失败不留会话。
#[test]
pub(crate) fn creation_rejects_online_profile_when_the_policy_cannot_reach_network() {
    use crate::units::pure::permission::api::ProfileId;
    let hist = Arc::new(InMemoryHistory::new());
    let mut core = core_with_all_network(
        vec![module_of("a")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(MemoryFiles::new()),
        false,
    );
    let mut spec = work("wv-off", "single", &["a"]);
    spec.worktree = false;
    spec.sandbox = crate::units::business::sandbox::api::SandboxDecl {
        policy: crate::units::business::sandbox::api::NONE_POLICY.to_string(),
        pins: Default::default(),
        params: serde_json::Value::Null,
        acknowledge: true,
    };
    spec.permission = Some(ProfileId::Online);
    let err = core.create_work(spec).unwrap_err();
    assert!(err.contains("不支持出站网络"), "{}", err);
    assert!(
        core.lifecycle.history_open("wv-off").is_err(),
        "拒绝后不能留下会话"
    );
}

/// 目的：所选策略没有出站能力时，从“更多权限设置”把会话编辑成联网档也必须被拒，不能绕过快速切档的守卫。
#[test]
pub(crate) fn edit_rejects_online_profile_when_the_policy_cannot_reach_network() {
    use crate::units::pure::permission::api::{PermissionLayer, ProfileId};
    let hist = Arc::new(InMemoryHistory::new());
    let mut core = core_with_all_network(
        vec![module_of("a")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(MemoryFiles::new()),
        false,
    );
    let mut base = work("wv-edit-off", "single", &["a"]);
    base.worktree = false;
    base.sandbox = crate::units::business::sandbox::api::SandboxDecl {
        policy: crate::units::business::sandbox::api::NONE_POLICY.to_string(),
        pins: Default::default(),
        params: serde_json::Value::Null,
        acknowledge: true,
    };
    let decl = base.sandbox.clone();
    let sid = core.create_work(base).unwrap().sid;
    let mut edit = edit_of(vec![("a", &["a"], "")]);
    edit.sandbox = decl;
    edit.permission = Some(PermissionLayer {
        profile: Some(ProfileId::Online),
    });
    let err = core.edit_session(&sid, edit).unwrap_err();
    assert!(err.contains("不支持出站网络"), "{}", err);
    assert_eq!(
        core.session_config(&sid).unwrap().permission.profile,
        ProfileId::Offline,
        "拒绝后仍是离线档"
    );
}

/// 目的：快速切档是根级动作——更新根 ceiling，子会话只能再收窄。
#[test]
pub(crate) fn quick_profile_switch_updates_root_and_children_cannot_widen() {
    use crate::units::pure::permission::api::ProfileId;
    let hist = Arc::new(InMemoryHistory::new());
    let mut core = core_with_all_network(
        vec![module_of("a")],
        gw(BTreeMap::new(), vec!["[]".into()]),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(MemoryFiles::new()),
        true,
    );
    let mut spec = execute_work("p", &["a"], "需求");
    spec.permission = Some(ProfileId::Online);
    let parent = core.create_work(spec).unwrap().sid;
    let child = core
        .turn
        .spawn_agent_session(&parent, "a", core.registry.as_ref(), core.probe.as_ref())
        .unwrap();
    core.set_permission_profile(&parent, ProfileId::Offline)
        .expect("根快速切档");
    let (pm, _) = core.lifecycle.history_open(&parent).unwrap();
    assert_eq!(
        pm.permission.ceiling.as_ref().and_then(|l| l.profile),
        Some(ProfileId::Offline)
    );
    assert_eq!(
        core.session_config(&child).unwrap().permission.profile,
        ProfileId::Offline,
        "子会话继承新的根 ceiling"
    );
    let err = core
        .set_permission_profile(&child, ProfileId::Online)
        .unwrap_err();
    assert!(err.contains("更宽"), "{}", err);
}

/// 目的：guest 租约按档位派生：虚拟机档整棵树（含代理根）共用顶层租约，本机档没有 guest。
#[test]
pub(crate) fn guest_lease_follows_the_tier_and_the_proxy_root() {
    use crate::units::business::conversation::session::api::guest_lease;
    use crate::units::pure::exec_model::api::{Side, TargetSpec};
    let meta = |name: &str, parent: Option<&str>, tier: Side, kind: &str| {
        let spec = TargetSpec {
            side: tier,
            guest: (tier == Side::Guest).then(|| "g".to_string()),
            ..Default::default()
        };
        let (sandbox, facts) = crate::tests::builders::sandbox_of(&spec);
        SessionMeta {
            multi_nodes: None,
            context_docs: Vec::new(),
            usage_totals: Default::default(),
            name: name.to_string(),
            spec: crate::tests::builders::seeded_spec(kind),
            modules: Vec::new(),
            task: None,
            ts: 1,
            agents: Vec::new(),
            sandbox,
            facts,
            permission: Default::default(),
            access: if tier == Side::Guest {
                crate::units::business::sandbox::api::AccessPlan::vm(false)
            } else {
                crate::units::business::sandbox::api::AccessPlan::host(false)
            },
            parent: parent.map(|p| p.to_string()),
            node: None,
            thinking: None,
            run: RunState::Active,
            worktree: true,
            workspace: versioned_workspace(),
        }
    };
    let proxy = meta("proxy-root", None, Side::Guest, "proxy");
    assert_eq!(
        guest_lease(&proxy),
        Some("proxy-root".to_string()),
        "代理根虚拟机档也共用顶层那台（租约 = 自身工作名）"
    );
    let solo = meta("single", None, Side::Guest, "single");
    assert_eq!(guest_lease(&solo), Some("single".to_string()));
    let host = meta("host", None, Side::Host, "single");
    assert_eq!(guest_lease(&host), None, "本机档没有 guest");
}

/// 目的：`session_views` 只消费一次加载的共享快照——`meta()` 不可用时权限、用量、工作区、工作树、父会话与约定文档仍完整。
#[test]
pub(crate) fn session_views_consume_loaded_snapshot_without_rereading_meta() {
    let hist = Arc::new(InMemoryHistory::new());
    seed_session(
        &hist,
        "p",
        "single",
        vec![agent_meta("a", &["a"], None)],
        Default::default(),
    );
    {
        let mut metas = hist.metas.lock().expect("锁");
        let parent = metas.get_mut("p").expect("父会话");
        parent.context_docs = vec!["guide.md".to_string()];
        parent.usage_totals = crate::units::business::session_model::api::UsageTotals {
            calls: 3,
            prompt: 10,
            completion: 5,
            cache_read: 2,
            cache_creation: 1,
        };
        parent.worktree = false;
        let mut child = parent.clone();
        child.name = "p--a".to_string();
        child.parent = Some("p".to_string());
        child.context_docs = Vec::new();
        child.usage_totals = crate::units::business::session_model::api::UsageTotals {
            calls: 1,
            ..Default::default()
        };
        metas.insert("p--a".to_string(), child);
    }
    let mut core = core_with_pkgs(
        vec![module_of("a")],
        gw(BTreeMap::new(), Vec::new()),
        Arc::new(SilentRunner),
        Arc::new(FakeCatalog::new(vec!["m".to_string()])),
        Arc::clone(&hist),
        Arc::new(MemoryFiles::new()),
        Arc::new(InMemoryPackages::empty()),
    );
    reopen_workspace(
        &core,
        "p",
        crate::units::business::workbench::api::VERSIONED_POLICY,
    );
    for sid in ["p", "p--a"] {
        let prepared = core.prepare_activation(sid).expect("准备激活");
        core.commit_activation(prepared).expect("提交激活");
    }
    hist.hide_meta_reads();
    let snapshot = core.lifecycle.history_snapshot().expect("快照");
    assert_eq!(snapshot.list.len(), 2);
    let views = core.session_views(&snapshot, None);
    let parent = views.iter().find(|v| v.sid == "p").expect("父视图");
    assert_eq!(parent.context_docs, vec!["guide.md".to_string()]);
    assert_eq!(parent.usage_totals.calls, 3, "用量来自快照记录");
    assert!(!parent.worktree, "工作树开关来自快照记录");
    assert_eq!(parent.permission_label, "离线");
    let child = views.iter().find(|v| v.sid == "p--a").expect("子视图");
    assert_eq!(
        child.context_docs,
        vec!["guide.md".to_string()],
        "子会话的约定文档名单取工作根快照记录"
    );
    assert_eq!(child.usage_totals.calls, 1);
    assert!(!child.worktree);
    assert_eq!(child.permission_label, "离线");
    assert_eq!(
        child.permission_parent.as_deref(),
        Some("offline"),
        "父会话权限档来自快照，而不是重读 meta"
    );
}

/// 目的：session_views 每请求只取一次工作区共享快照，不随会话数乘工作区数重复检查。
#[test]
pub(crate) fn session_views_uses_one_workspace_snapshot_per_request() {
    let ws = Arc::new(InMemoryWorkspace::new());
    let mut core = core_with_workspace(
        vec![module_of("a")],
        gw(BTreeMap::new(), Vec::new()),
        Arc::clone(&ws),
    );
    for name in ["w1", "w2", "w3"] {
        core.create_work(work(name, "single", &["a"]))
            .expect("建会话");
    }
    let snapshot = core.lifecycle.history_snapshot().expect("历史快照");
    ws.reset_snapshot_calls();
    let views = core.session_views(&snapshot, None);
    assert_eq!(views.len(), 3, "三条会话视图");
    assert_eq!(
        ws.snapshot_calls(),
        1,
        "每请求工作区快照只取一次，不再按会话数逐次查询"
    );
    for sid in ["w1", "w2", "w3"] {
        let view = views
            .iter()
            .find(|v| v.sid == sid)
            .expect("会话视图在列表里");
        assert!(!view.workspace_missing, "工作区存在时不标失联");
    }
    ws.reset_snapshot_calls();
    let one = core
        .session_views(&snapshot, Some("w2"))
        .into_iter()
        .collect::<Vec<_>>();
    assert_eq!(one.len(), 1);
    assert_eq!(ws.snapshot_calls(), 1, "单会话视图同样只取一次");
}
