//! 目的：multi_node 工具的契约——按依赖建子会话、注入报告工具、全部完成后通知主会话。
//! 管：工具动作的端到端一步（调用 → 子会话 → 通知）。
//! 不管：参数校验细节（在 turn::turn::service::multi 的纯测里）与旧协作流程。
//! 联动：src/units/business/turn/turn/service/multi.rs、agentloop/commands.yaml。

use super::super::prelude::*;
use crate::tests::single_work;
use crate::units::business::runtime::api::{Caller, CommandCall, CommandResult};
use crate::units::business::turn::turn::api::{Output, TurnHost};

fn report(agent: &str) -> String {
    serde_json::json!({
        "type": "tool",
        "name": "submit_report",
        "args": {
            "summary": format!("{} 完成", agent),
            "changes": "交回结果",
            "open": ""
        }
    })
    .to_string()
}

#[test]
fn multi_node_tool_runs_nodes_by_dependency_and_notifies_the_parent() {
    let mut member = BTreeMap::new();
    member.insert(
        "a".to_string(),
        vec![
            report("a"),
            "{\"type\":\"say\",\"text\":\"节点收尾\"}".to_string(),
        ],
    );
    let gateway = gw(
        member,
        vec!["{\"type\":\"say\",\"text\":\"收到多节点结果\"}".to_string()],
    );
    let handle = crate::units::business::runtime::api::Handle::spawn(
        crate::tests::doubles::core_with_gateway(vec![module_of("a"), module_of("b")], gateway),
    )
    .expect("起核心线程");
    let faces = crate::presentation::faces::Faces::from_handle(&handle);
    let (opened, _) = faces
        .session_ops
        .create_work(single_work("w-multi-node", &["a"]))
        .expect("建单机会话");
    let sid = opened.sid.clone();
    let args = serde_json::json!({
        "nodes": [
            {"id": "n1", "agent": "a", "task": "做第一步", "deps": []},
            {"id": "n2", "agent": "a", "task": "做第二步", "deps": ["n1"]}
        ]
    });
    let out = faces
        .commands
        .execute(CommandCall {
            id: "multi_node".to_string(),
            args,
            caller: Caller::Role {
                role: "agent".to_string(),
                work: sid.clone(),
                agent: "a".to_string(),
            },
            out: Output::Final,
        })
        .expect("multi_node 工具执行");
    let CommandResult::Done(v) = out else {
        panic!("multi_node 应返回 Done，实际 {:?}", out);
    };
    assert!(
        v["output"]
            .as_str()
            .unwrap_or("")
            .contains("已启动 multi_node"),
        "回执应说已启动：{}",
        v
    );
    let c1 = format!("{}--mn1-1", sid);
    let c2 = format!("{}--mn1-2", sid);
    // 等主会话收到完成通知，且通知已经让主会话跑了一轮（能读到最终文字）。
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(20);
    let text = loop {
        let (_, evs) = faces.history.open(&sid).expect("读主会话转录");
        let text = serde_json::to_string(&evs).expect("序列化转录");
        if text.contains("多节点执行完成") {
            break text;
        }
        if std::time::Instant::now() > deadline {
            panic!("等不到多节点完成通知：{}", text);
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let (m1, _) = faces.history.open(&c1).expect("读节点一 meta");
    let (m2, _) = faces.history.open(&c2).expect("读节点二 meta");
    assert_eq!(m1.parent.as_deref(), Some(sid.as_str()));
    assert_eq!(m2.parent.as_deref(), Some(sid.as_str()));
    assert_eq!(m1.node.as_deref(), Some("n1"));
    assert_eq!(m2.node.as_deref(), Some("n2"));
    assert_eq!(m1.spec.injected_tools, vec!["submit_report".to_string()]);
    assert_eq!(m2.spec.injected_tools, vec!["submit_report".to_string()]);
    assert!(
        !m1.spec.tools.iter().any(|t| t == "create_session"),
        "节点会话用标准基座工具面，不继承会话工具"
    );
    let (_, e1) = faces.history.open(&c1).expect("读节点一转录");
    let (_, e2) = faces.history.open(&c2).expect("读节点二转录");
    let t1 = serde_json::to_string(&e1).expect("序列化节点一");
    let t2 = serde_json::to_string(&e2).expect("序列化节点二");
    for (name, t) in [("n1", t1), ("n2", t2)] {
        assert!(
            t.contains("\"name\":\"submit_report\"") && t.contains("\"ok\":true"),
            "{} 的子会话应能成功调用注入的 submit_report：{}",
            name,
            t
        );
    }
    assert!(
        text.contains("n1（a）") && text.contains("n2（a）"),
        "通知要带节点产出：{}",
        text
    );
}

/// 目的：multi_node 的运行快照在父会话 meta 里；清掉内存态后能恢复并继续解锁依赖。
#[test]
fn multi_node_snapshot_survives_a_restart_and_resumes_the_running_node() {
    let gateway = gw(BTreeMap::new(), Vec::new());
    let handle = crate::units::business::runtime::api::Handle::spawn(
        crate::tests::doubles::core_with_gateway(vec![module_of("a")], gateway),
    )
    .expect("起核心线程");
    let faces = crate::presentation::faces::Faces::from_handle(&handle);
    let (opened, _) = faces
        .session_ops
        .create_work(single_work("w-multi-restart", &["a"]))
        .expect("建单机会话");
    let sid = opened.sid.clone();
    let args = serde_json::json!({
        "nodes": [
            {"id": "n1", "agent": "a", "task": "做第一步"},
            {"id": "n2", "agent": "a", "task": "做第二步", "deps": ["n1"]}
        ]
    });
    let task_args = args.clone();
    let who = sid.clone();
    let (_, ready) = handle
        .core_env(move |turn, registry, probe| {
            turn.start_multi_node(&who, &task_args, registry, probe)
        })
        .expect("直接执行 multi_node 启动");
    assert_eq!(ready.len(), 1, "无依赖的 n1 就绪");
    let c1 = format!("{}--mn1-1", sid);
    let c2 = format!("{}--mn1-2", sid);
    assert_eq!(ready[0].0, c1);

    let (meta, _) = faces.history.open(&sid).expect("读父会话");
    let snapshot = meta
        .multi_nodes
        .clone()
        .expect("父会话已落盘 multi_node 快照");
    let json = serde_json::to_string(&snapshot).expect("序列化快照");
    assert!(
        json.contains("Running") && json.contains("Pending"),
        "{}",
        json
    );
    assert!(json.contains(&c1) && json.contains(&c2));

    let resumed = handle
        .core(move |turn| {
            turn.multi = Default::default();
            Ok(turn.resume_multi_nodes())
        })
        .expect("按盘上快照恢复");
    assert_eq!(resumed.ready.len(), 1, "重启后 n1 重新就绪");
    assert_eq!(resumed.ready[0].0, c1);

    let done1 = handle
        .core({
            let c1 = c1.clone();
            move |turn| Ok(turn.multi_child_done(&c1))
        })
        .expect("n1 收尾");
    assert_eq!(done1.ready.len(), 1, "n1 完成后解锁 n2");
    assert_eq!(done1.ready[0].0, c2);
    let done2 = handle
        .core({
            let c2 = c2.clone();
            move |turn| Ok(turn.multi_child_done(&c2))
        })
        .expect("n2 收尾");
    assert!(done2.notice.is_some(), "全部完成后发通知");
    assert!(done2.notice.unwrap().1.contains("多节点执行完成"));
    let (after, _) = faces.history.open(&sid).expect("读父会话");
    assert!(after.multi_nodes.is_none(), "通知后清理运行快照");
}

/// 目的：节点失败时，失败向下游传播、无关分支照常推进，全部结算后发失败汇总。
#[test]
fn multi_node_failure_is_summarized_and_blocks_dependents() {
    let gateway = gw(BTreeMap::new(), Vec::new());
    let handle = crate::units::business::runtime::api::Handle::spawn(
        crate::tests::doubles::core_with_gateway(vec![module_of("a")], gateway),
    )
    .expect("起核心线程");
    let faces = crate::presentation::faces::Faces::from_handle(&handle);
    let (opened, _) = faces
        .session_ops
        .create_work(single_work("w-multi-fail", &["a"]))
        .expect("建单机会话");
    let sid = opened.sid.clone();
    let args = serde_json::json!({
        "nodes": [
            {"id": "a", "agent": "a", "task": "会失败的节点"},
            {"id": "b", "agent": "a", "task": "依赖失败节点的节点", "deps": ["a"]},
            {"id": "c", "agent": "a", "task": "独立节点"}
        ]
    });
    let who = sid.clone();
    handle
        .core_env(move |turn, registry, probe| turn.start_multi_node(&who, &args, registry, probe))
        .expect("直接执行 multi_node 启动");
    let c1 = format!("{}--mn1-1", sid);
    let c3 = format!("{}--mn1-3", sid);
    let fail = handle
        .core({
            let c1 = c1.clone();
            move |turn| Ok(turn.multi_child_failed(&c1, "模型通道断开"))
        })
        .expect("节点一失败回调");
    assert!(fail.handled);
    assert!(fail.notice.is_none(), "还有独立分支 c 在跑，不能提前通知");
    let done = handle
        .core(move |turn| Ok(turn.multi_child_done(&c3)))
        .expect("独立节点完成");
    let notice = done.notice.expect("全部结算后通知").1;
    assert!(notice.contains("1 成功，2 失败"), "{}", notice);
    assert!(notice.contains("执行失败：模型通道断开"), "{}", notice);
    assert!(notice.contains("依赖 a 失败，未执行"), "{}", notice);
}
