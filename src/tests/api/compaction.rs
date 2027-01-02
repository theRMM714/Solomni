//! 目的：压缩与恢复——发送视图换成一篇滚动摘要，删掉压缩行即回到全量。
//! 管：自动/手动触发、保留尾巴、预算与百分比、模型解析、重启与回档。
//! 不管：会话编辑（`session.rs`）、历史合并（`events.rs`）。
//! 联动：`src/units/session/domain/session.rs` 与 `src/units/business/runtime/api/handle.rs`。

use super::super::doubles::{model_draft, module_of};
use super::super::single_work;
use crate::presentation::faces::Faces;
use crate::units::business::runtime::api::{Caller, CommandCall};
use crate::units::business::transcript::api::SessionEvent;
use crate::units::business::turn::turn::api::Output;
use std::sync::Arc;

#[test]
fn compacting_replaces_the_send_view_with_one_rolling_summary() {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut member = std::collections::BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec![
            "第一件事".to_string(),
            "{\"type\":\"tool\",\"name\":\"compact\",\"args\":{\"summary\":\"摘要一\"}}"
                .to_string(),
            "{\"type\":\"tool\",\"name\":\"compact\",\"args\":{\"summary\":\"摘要二\"}}"
                .to_string(),
            "收尾".to_string(),
        ],
    );
    let gateway = super::super::RecordingGateway {
        inner: super::super::doubles::ScriptGateway::new(member, vec![]),
        seen: Arc::clone(&seen),
    };
    let handle = crate::units::business::runtime::api::Handle::spawn(
        super::super::doubles::core_with_gateway(vec![module_of("a")], gateway),
    )
    .expect("起核心线程");
    let faces = Faces::from_handle(&handle);
    let mut st = faces.registry.settings().expect("读设置");
    st.compact_keep_percent = 0;
    st.sandbox.machine.windows.write_acl = true;
    faces
        .registry
        .set_settings(faces.registry.version(), st)
        .expect("写设置");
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
            "先做第一件事",
            crate::units::business::turn::turn::api::Output::Final,
        )
        .expect("说一句");

    let first = faces.turn.compact(&sid).expect("第一次压缩");
    let (b1, head1, _o1) = handle.events().snapshot(Some(&sid), 0);
    let s1: Vec<&SessionEvent> = b1.iter().flat_map(|l| l.events.iter()).collect();
    assert!(
        s1.iter()
            .any(|e| matches!(e, SessionEvent::Transcript(lines)
            if lines.iter().any(|l| l.kind == "compacted" && l.line == "摘要一"))),
        "第一次压缩该如实落一条压缩记录行（头部 {}）",
        first.head
    );
    let second = faces.turn.compact(&sid).expect("第二次压缩");
    let (b2, _head2, _o2) = handle.events().snapshot(Some(&sid), head1);
    let s2: Vec<&SessionEvent> = b2.iter().flat_map(|l| l.events.iter()).collect();
    assert!(
        s2.iter()
            .any(|e| matches!(e, SessionEvent::Transcript(lines)
            if lines.iter().any(|l| l.kind == "compacted" && l.line == "摘要二"))),
        "第二次压缩该如实落一条压缩记录行（头部 {}）",
        second.head
    );

    let all = seen.lock().expect("锁").clone();
    let last = all.last().expect("至少问过一次").clone();
    assert!(
        last.iter().any(|c| c.contains("摘要一")),
        "第二次压缩的发送视图该带上上一份摘要（滚动摘要）：{last:?}"
    );
    assert!(
        !last.iter().any(|c| c.contains("第一件事")),
        "原始内容该已移出发送视图：{last:?}"
    );

    // 再走一轮：发送视图里**只剩一份摘要**（第二次那份），上一份已被取代。
    faces
        .turn
        .say(
            &sid,
            "继续",
            crate::units::business::turn::turn::api::Output::Final,
        )
        .expect("压完再走一轮");
    let after = seen.lock().expect("锁").clone();
    let last = after.last().expect("至少问过一次").clone();
    assert!(
        last.iter().any(|c| c.contains("摘要二")),
        "第二次压缩后的发送视图该是第二份摘要：{last:?}"
    );
    assert!(
        !last.iter().any(|c| c.contains("摘要一")),
        "上一份摘要该已被取代（同一时刻只有一份）：{last:?}"
    );
}

#[test]
fn auto_compaction_kicks_in_when_the_history_exceeds_the_budget() {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let long = "长".repeat(2000);
    let mut member = std::collections::BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec![
            long.clone(),
            "{\"type\":\"tool\",\"name\":\"compact\",\"args\":{\"summary\":\"自动摘要\"}}"
                .to_string(),
            "继续做".to_string(),
        ],
    );
    let gateway = super::super::RecordingGateway {
        inner: super::super::doubles::ScriptGateway::new(member, vec![]),
        seen: Arc::clone(&seen),
    };
    let handle = crate::units::business::runtime::api::Handle::spawn(
        super::super::doubles::core_with_gateway(vec![module_of("a")], gateway),
    )
    .expect("起核心线程");
    let faces = Faces::from_handle(&handle);
    // 阈值调到 1%：预算 = 32000 × 1% × 4 ≈ 1280 字符，上面那条长回复会超。
    let mut st = faces.registry.settings().expect("读设置");
    st.compact_at_percent = 1;
    st.compact_keep_percent = 0;
    // Windows 上 require + write_acl=false 是非法组合；这条只验压缩阈值，先给授权。
    st.sandbox.machine.windows.write_acl = true;
    faces
        .registry
        .set_settings(faces.registry.version(), st)
        .expect("写设置");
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
            "先做第一件事",
            crate::units::business::turn::turn::api::Output::Final,
        )
        .expect("第一轮");
    faces
        .turn
        .say(
            &sid,
            "接着做",
            crate::units::business::turn::turn::api::Output::Final,
        )
        .expect("第二轮（开头该自动压一次）");

    let all = seen.lock().expect("锁").clone();
    assert!(
        all.iter()
            .any(|msgs| msgs.iter().any(|c| c.contains("自动摘要"))),
        "超过预算时该自动压一次（发送视图里出现摘要）：{all:?}"
    );

    let last = all.last().expect("至少问过一次").clone();
    assert!(
        last.iter().any(|c| c.contains("自动摘要")),
        "压缩后的发送视图该带上摘要：{last:?}"
    );
    assert!(
        !last.iter().any(|c| c.contains(&long)),
        "被总结掉的内容该移出发送视图（不是只加摘要）：{last:?}"
    );
}

#[test]
fn compaction_keeps_the_recent_tail_and_the_new_user_line() {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let long = "长".repeat(1500);
    let mut member = std::collections::BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec![
            long.clone(),
            "{\"type\":\"tool\",\"name\":\"compact\",\"args\":{\"summary\":\"保留摘要\"}}"
                .to_string(),
            "第二轮回复".to_string(),
        ],
    );
    let gateway = super::super::RecordingGateway {
        inner: super::super::doubles::ScriptGateway::new(member, vec![]),
        seen: Arc::clone(&seen),
    };
    let handle = crate::units::business::runtime::api::Handle::spawn(
        super::super::doubles::core_with_gateway(vec![module_of("a")], gateway),
    )
    .expect("起核心线程");
    let faces = Faces::from_handle(&handle);
    let mut st = faces.registry.settings().expect("读设置");
    st.compact_at_percent = 1;
    st.compact_keep_percent = 1;
    st.sandbox.machine.windows.write_acl = true;
    faces
        .registry
        .set_settings(faces.registry.version(), st)
        .expect("写设置");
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
            "第一句话",
            crate::units::business::turn::turn::api::Output::Final,
        )
        .expect("第一轮");
    faces
        .turn
        .say(
            &sid,
            "第二句话",
            crate::units::business::turn::turn::api::Output::Final,
        )
        .expect("第二轮（开头该压一次）");

    let all = seen.lock().expect("锁").clone();
    let last = all.last().expect("至少问过一次").clone();
    assert!(
        last.iter().any(|c| c.contains("保留摘要")),
        "压缩后的发送视图该带上摘要：{last:?}"
    );
    assert!(
        last.iter().any(|c| c.contains(&long)),
        "最近的大回复该原样保留：{last:?}"
    );
    assert!(
        last.iter().any(|c| c.contains("第二句话")),
        "本轮新用户消息必须原样保留：{last:?}"
    );
    assert!(
        !last.iter().any(|c| c.contains("第一句话")),
        "更早的内容该进摘要、不再原文发送：{last:?}"
    );
}

#[test]
fn manual_compaction_reports_when_there_is_nothing_to_compact() {
    let mut member = std::collections::BTreeMap::new();
    member.insert("a".to_string(), vec!["收到".to_string()]);
    let handle = crate::units::business::runtime::api::Handle::spawn(
        super::super::doubles::core_with_gateway(
            vec![module_of("a")],
            super::super::doubles::ScriptGateway::new(member, vec![]),
        ),
    )
    .expect("起核心线程");
    let faces = Faces::from_handle(&handle);
    let mut st = faces.registry.settings().expect("读设置");
    st.compact_at_percent = 0;
    st.compact_keep_percent = 15;
    st.sandbox.machine.windows.write_acl = true;
    faces
        .registry
        .set_settings(faces.registry.version(), st)
        .expect("写设置");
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
            "你好",
            crate::units::business::turn::turn::api::Output::Final,
        )
        .expect("第一轮");
    faces.turn.compact(&sid).expect("手动压缩");
    let (batches, _, _) = handle.events().snapshot(Some(&sid), 0);
    let events: Vec<&SessionEvent> = batches.iter().flat_map(|b| b.events.iter()).collect();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SessionEvent::Notice(t) if t.contains("没有可压缩的内容"))),
        "没有可压缩内容时该明确提示：{events:?}"
    );
    assert!(
        !events
            .iter()
            .any(|e| matches!(e, SessionEvent::Transcript(lines)
            if lines.iter().any(|l| l.kind == "compacted"))),
        "没有可压缩内容时不该落压缩记录行"
    );
}

#[test]
fn slash_compact_message_runs_the_command_instead_of_the_model() {
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut member = std::collections::BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec![
            "第一件事".to_string(),
            "{\"type\":\"tool\",\"name\":\"compact\",\"args\":{\"summary\":\"摘要\"}}".to_string(),
        ],
    );
    let gateway = super::super::RecordingGateway {
        inner: super::super::doubles::ScriptGateway::new(member, vec![]),
        seen: Arc::clone(&seen),
    };
    let handle = crate::units::business::runtime::api::Handle::spawn(
        super::super::doubles::core_with_gateway(vec![module_of("a")], gateway),
    )
    .expect("起核心线程");
    let faces = Faces::from_handle(&handle);
    let mut st = faces.registry.settings().expect("读设置");
    st.compact_at_percent = 0;
    st.compact_keep_percent = 0;
    st.sandbox.machine.windows.write_acl = true;
    faces
        .registry
        .set_settings(faces.registry.version(), st)
        .expect("写设置");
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
            "先说一句",
            crate::units::business::turn::turn::api::Output::Final,
        )
        .expect("第一轮");
    let acted = faces
        .commands
        .execute(CommandCall {
            id: "send_message".to_string(),
            args: serde_json::json!({ "session_id": sid, "text": "/compact" }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("斜杠命令该走动作");
    assert!(matches!(
        acted,
        crate::units::business::runtime::api::CommandResult::Advanced(_)
    ));

    let (batches, _, _) = handle.events().snapshot(Some(&sid), 0);
    let events: Vec<&SessionEvent> = batches.iter().flat_map(|b| b.events.iter()).collect();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SessionEvent::Transcript(lines)
            if lines.iter().any(|l| l.kind == "compacted"))),
        "斜杠命令该落压缩记录行：{events:?}"
    );
    let all = seen.lock().expect("锁").clone();
    assert!(
        !all.iter()
            .any(|msgs| msgs.iter().any(|c| c.contains("/compact"))),
        "命令本身不该发给模型：{all:?}"
    );
}

#[test]
fn compact_action_takes_only_session_id() {
    let mut member = std::collections::BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec![
            "第一件事".to_string(),
            "{\"type\":\"tool\",\"name\":\"compact\",\"args\":{\"summary\":\"摘要\"}}".to_string(),
        ],
    );
    let handle = crate::units::business::runtime::api::Handle::spawn(
        super::super::doubles::core_with_gateway(
            vec![module_of("a")],
            super::super::doubles::ScriptGateway::new(member, vec![]),
        ),
    )
    .expect("起核心线程");
    let faces = Faces::from_handle(&handle);
    let mut st = faces.registry.settings().expect("读设置");
    st.compact_at_percent = 0;
    st.compact_keep_percent = 0;
    st.sandbox.machine.windows.write_acl = true;
    faces
        .registry
        .set_settings(faces.registry.version(), st)
        .expect("写设置");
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
            "先说一句",
            crate::units::business::turn::turn::api::Output::Final,
        )
        .expect("第一轮");
    faces
        .commands
        .execute(CommandCall {
            id: "compact".to_string(),
            args: serde_json::json!({ "session_id": sid }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("动作 /compact 只该要 session_id");
    let (batches, _, _) = handle.events().snapshot(Some(&sid), 0);
    let events: Vec<&SessionEvent> = batches.iter().flat_map(|b| b.events.iter()).collect();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SessionEvent::Transcript(lines)
            if lines.iter().any(|l| l.kind == "compacted"))),
        "动作 /compact 该落压缩记录行：{events:?}"
    );
}

#[test]
fn lowering_keep_percent_applies_to_live_manual_compaction() {
    let mut member = std::collections::BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec![
            "第一件事".to_string(),
            "{\"type\":\"tool\",\"name\":\"compact\",\"args\":{\"summary\":\"摘要\"}}".to_string(),
        ],
    );
    let handle = crate::units::business::runtime::api::Handle::spawn(
        super::super::doubles::core_with_gateway(
            vec![module_of("a")],
            super::super::doubles::ScriptGateway::new(member, vec![]),
        ),
    )
    .expect("起核心线程");
    let faces = Faces::from_handle(&handle);
    let mut st = faces.registry.settings().expect("读设置");
    st.compact_at_percent = 0;
    st.compact_keep_percent = 15;
    st.sandbox.machine.windows.write_acl = true;
    faces
        .registry
        .set_settings(faces.registry.version(), st)
        .expect("写设置");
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
            "先说一句",
            crate::units::business::turn::turn::api::Output::Final,
        )
        .expect("第一轮");
    // 活会话是在 keep=15 时建的；这里设为 0，手动压缩必须按新值重算。
    let mut st = faces.registry.settings().expect("读设置");
    st.compact_keep_percent = 0;
    faces
        .registry
        .set_settings(faces.registry.version(), st)
        .expect("改保留比例");
    faces
        .commands
        .execute(CommandCall {
            id: "compact".to_string(),
            args: serde_json::json!({ "session_id": sid }),
            caller: Caller::User,
            out: Output::Final,
        })
        .expect("手动压缩");
    let (batches, _, _) = handle.events().snapshot(Some(&sid), 0);
    let events: Vec<&SessionEvent> = batches.iter().flat_map(|b| b.events.iter()).collect();
    assert!(
        events
            .iter()
            .any(|e| matches!(e, SessionEvent::Transcript(lines)
            if lines.iter().any(|l| l.kind == "compacted"))),
        "保留比例改成 0 后，活会话的手动压缩不该再说没有可压缩内容：{events:?}"
    );
}

#[test]
fn compaction_model_is_global_and_resolved_at_trigger() {
    let mut core = super::super::doubles::core_with_gateway(
        vec![module_of("a")],
        super::super::doubles::gw(std::collections::BTreeMap::new(), vec![]),
    );
    let sid = core
        .create_work(single_work("w", &["a"]))
        .expect("建会话")
        .sid;
    let version = core.registry().version();
    core.registry_mut()
        .model_upsert(version, model_draft("m2", "M2", "m2", "p", "", 32_000))
        .expect("登记第二个模型");
    let mut st = core.registry().app_settings();
    st.compact_model = "m2".to_string();
    st.sandbox.machine.windows.write_acl = true;
    let version = core.registry().version();
    core.registry_mut()
        .set_app_settings(version, st)
        .expect("写设置");
    core.sync_compact_choice();

    let session = core.turn.take_single(&sid).expect("取会话");
    let spec = session
        .compact_chat()
        .expect("读压缩通道")
        .expect("独立总结模型");
    assert_eq!(spec.model, "m2");
    assert_eq!(spec.window, 32_000);
    core.turn.put_single(&sid, session);

    // 与会话同模型：复用会话通道（None）。
    let mut st = core.registry().app_settings();
    st.compact_model = "m".to_string();
    let version = core.registry().version();
    core.registry_mut()
        .set_app_settings(version, st)
        .expect("写设置");
    core.sync_compact_choice();
    let session = core.turn.take_single(&sid).expect("取会话");
    assert!(
        session.compact_chat().expect("读压缩通道").is_none(),
        "同模型不该另建通道"
    );
    core.turn.put_single(&sid, session);

    // 未登记模型：保存即拒绝。
    let mut st = core.registry().app_settings();
    st.compact_model = "nope".to_string();
    let version = core.registry().version();
    assert!(
        core.registry_mut().set_app_settings(version, st).is_err(),
        "未登记的压缩模型该被拒绝"
    );

    // 仍被压缩设置引用的模型：删除即拒绝。
    let mut st = core.registry().app_settings();
    st.compact_model = "m2".to_string();
    let version = core.registry().version();
    core.registry_mut()
        .set_app_settings(version, st)
        .expect("写设置");
    let version = core.registry().version();
    let err = core.registry_mut().model_remove(version, "m2").unwrap_err();
    assert!(err.contains("压缩用模型"), "{err}");
}

#[test]
fn auto_compaction_uses_provider_usage_when_it_is_available() {
    use crate::units::business::llm::api::TokenUsage;
    let seen = Arc::new(std::sync::Mutex::new(Vec::new()));
    let mut member = std::collections::BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec![
            "先做".to_string(),
            "{\"type\":\"tool\",\"name\":\"compact\",\"args\":{\"summary\":\"用量摘要\"}}"
                .to_string(),
            "继续".to_string(),
        ],
    );
    let gateway = super::super::RecordingGateway {
        inner: super::super::doubles::ScriptGateway::new(member, vec![])
            .with_usage(TokenUsage::new(18_000, 2_000, Some(20_000))),
        seen: Arc::clone(&seen),
    };
    let handle = crate::units::business::runtime::api::Handle::spawn(
        super::super::doubles::core_with_gateway(vec![module_of("a")], gateway),
    )
    .expect("起核心线程");
    let faces = Faces::from_handle(&handle);
    let mut st = faces.registry.settings().expect("读设置");
    st.compact_at_percent = 10; // 128K × 10% = 12.8K < 20K
    st.compact_keep_percent = 0;
    st.sandbox.machine.windows.write_acl = true;
    faces
        .registry
        .set_settings(faces.registry.version(), st)
        .expect("写设置");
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
            "第一句",
            crate::units::business::turn::turn::api::Output::Final,
        )
        .expect("第一轮");
    faces
        .turn
        .say(
            &sid,
            "第二句",
            crate::units::business::turn::turn::api::Output::Final,
        )
        .expect("第二轮该先压一次");

    let all = seen.lock().expect("锁").clone();
    assert!(
        all.iter()
            .any(|msgs| msgs.iter().any(|c| c.contains("用量摘要"))),
        "精确 usage 超阈值时该自动压：{all:?}"
    );
    let last = all.last().expect("至少问过一次").clone();
    assert!(
        last.iter().any(|c| c.contains("用量摘要")),
        "压缩后的发送视图该带摘要：{last:?}"
    );
}

#[test]
fn the_compaction_call_is_counted_in_cumulative_usage() {
    use crate::units::business::llm::api::TokenUsage;
    let mut member = std::collections::BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec![
            "第一件事".to_string(),
            "{\"type\":\"tool\",\"name\":\"compact\",\"args\":{\"summary\":\"摘要一\"}}"
                .to_string(),
        ],
    );
    let gateway = super::super::doubles::ScriptGateway::new(member, vec![])
        .with_usage(TokenUsage::new(900, 120, Some(1020)));
    let handle = crate::units::business::runtime::api::Handle::spawn(
        super::super::doubles::core_with_gateway(vec![module_of("a")], gateway),
    )
    .expect("起核心线程");
    let faces = Faces::from_handle(&handle);
    let mut st = faces.registry.settings().expect("读设置");
    st.compact_keep_percent = 0;
    st.sandbox.machine.windows.write_acl = true;
    faces
        .registry
        .set_settings(faces.registry.version(), st)
        .expect("写设置");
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
            "先做第一件事",
            crate::units::business::turn::turn::api::Output::Final,
        )
        .expect("说一句");
    let totals = faces
        .session_ops
        .session_views(faces.history.snapshot().expect("快照"), None)
        .expect("视图")
        .into_iter()
        .find(|v| v.sid == sid)
        .expect("会话在视图里")
        .usage_totals;
    assert_eq!(totals.calls, 1, "第一轮记一次");

    faces.turn.compact(&sid).expect("手动压缩");
    let totals = faces
        .session_ops
        .session_views(faces.history.snapshot().expect("快照"), None)
        .expect("视图")
        .into_iter()
        .find(|v| v.sid == sid)
        .expect("会话在视图里")
        .usage_totals;
    assert_eq!(totals.calls, 2, "压缩调用也是真实花费，要计入累计");
    assert_eq!(totals.prompt, 1800, "压缩调用的输入也要累加");
    assert_eq!(totals.completion, 240, "压缩调用的输出也要累加");
}
