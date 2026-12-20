//! 目的：multi_node 工具的契约——按依赖建子会话、注入报告工具、全部完成后通知主会话。
//! 管：工具动作的端到端一步（调用 → 子会话 → 通知）。
//! 不管：参数校验细节（在 turn::turn::service::multi 的纯测里）与旧协作流程。
//! 联动：src/units/business/turn/turn/service/multi.rs、agentloop/cli_commands.yaml。

use super::super::prelude::*;
use crate::tests::single_work;
use crate::units::business::runtime::api::{Caller, CommandCall, CommandResult};
use crate::units::business::turn::turn::api::Output;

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
                role: "solo".to_string(),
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
    assert_eq!(
        m1.spec.kind, "single",
        "节点会话是普通单机会话，不是新会话类型"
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
