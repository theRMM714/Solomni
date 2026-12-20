//! 目的：multi_node 工具——把一张带依赖的节点图变成子会话、按依赖派发、全部结束后通知主会话。
//! 管：参数校验（id / agent / deps / 环）、建子会话、节点状态推进、完成通知。
//! 不管：工具声明与命令目录（agentloop/cli_commands.yaml）、子会话生成驱动（generation::single）、记录形状（turn_state::multi）。
//! 联动：runtime 的 execute_action 调 multi_node_start；generation::run_prepared 在子会话收尾时调 multi_child_done。

use std::collections::{BTreeMap, BTreeSet};

use crate::kernel::ports::HostProbe;
use crate::units::business::catalog::registry::api::Registry;
use crate::units::business::conversation::session::api::work_root;
use crate::units::business::session_model::api::{RunState, ServiceSpec, SessionMeta};
use crate::units::business::turn::turn::api::TurnHost;
use crate::units::business::turn_state::api::{MultiNode, MultiRun, MultiStatus, Turn};
use crate::units::pure::registry_model::api::AgentMeta;

/// 目的：子会话收尾后返回给生成驱动的一步：还该派哪些节点、是否该通知主会话。
#[derive(Debug, Default)]
pub(crate) struct MultiAdvance {
    /// 这一次收尾是不是 multi_node 的运行（是的话别再走旧的父会话叫醒）。
    pub handled: bool,
    /// 新就绪、可以派发的 (子会话名, 任务) 对。
    pub ready: Vec<(String, String)>,
    /// 全部完成时给主会话的 (会话名, 通知文本)。
    pub notice: Option<(String, String)>,
}

#[derive(Debug)]
struct ParsedNode {
    id: String,
    agent: String,
    task: String,
    deps: Vec<String>,
}

fn text(v: &serde_json::Value, key: &str) -> String {
    v.get(key)
        .and_then(serde_json::Value::as_str)
        .map(str::trim)
        .unwrap_or("")
        .to_string()
}

fn parse_nodes(args: &serde_json::Value) -> Result<Vec<ParsedNode>, String> {
    let raw = args
        .get("nodes")
        .and_then(serde_json::Value::as_array)
        .ok_or_else(|| "multi_node 需要 nodes 数组，每项 {id, agent, task, deps}".to_string())?;
    if raw.is_empty() {
        return Err("multi_node 的 nodes 不能为空".to_string());
    }
    let mut out = Vec::new();
    for (i, item) in raw.iter().enumerate() {
        let obj = item
            .as_object()
            .ok_or_else(|| format!("nodes[{}] 必须是对象", i))?;
        let _ = obj;
        let id = text(item, "id");
        let agent = text(item, "agent");
        let task = text(item, "task");
        if id.is_empty() {
            return Err(format!("nodes[{}] 缺少 id", i));
        }
        if agent.is_empty() {
            return Err(format!("节点 {} 缺少 agent", id));
        }
        if task.is_empty() {
            return Err(format!("节点 {} 缺少 task", id));
        }
        let deps = match item.get("deps") {
            None | Some(serde_json::Value::Null) => Vec::new(),
            Some(serde_json::Value::Array(a)) => {
                let mut ds = Vec::new();
                for d in a {
                    let Some(s) = d.as_str() else {
                        return Err(format!("节点 {} 的 deps 只能含字符串", id));
                    };
                    let s = s.trim();
                    if !s.is_empty() && !ds.iter().any(|x| x == s) {
                        ds.push(s.to_string());
                    }
                }
                ds
            }
            Some(_) => return Err(format!("节点 {} 的 deps 必须是字符串数组", id)),
        };
        out.push(ParsedNode {
            id,
            agent,
            task,
            deps,
        });
    }
    // id 唯一。
    let mut seen = BTreeSet::new();
    for n in &out {
        if !seen.insert(n.id.clone()) {
            return Err(format!("multi_node 的节点 id 重复：{}", n.id));
        }
    }
    // 每个依赖都得在表里（不得指向自己 / 悬空）。
    for n in &out {
        for d in &n.deps {
            if d == &n.id {
                return Err(format!("节点 {} 不能依赖自己", n.id));
            }
            if !seen.contains(d) {
                return Err(format!("节点 {} 的依赖 {} 不在节点表里", n.id, d));
            }
        }
    }
    // Kahn 拓扑：有环就如实拒绝。
    let mut deg: Vec<usize> = vec![0; out.len()];
    for (i, n) in out.iter().enumerate() {
        deg[i] = n.deps.len();
    }
    let mut queue: Vec<usize> = (0..out.len()).filter(|i| deg[*i] == 0).collect();
    let mut done = 0usize;
    while let Some(i) = queue.pop() {
        done += 1;
        for (j, n) in out.iter().enumerate() {
            if n.deps.iter().any(|d| d == &out[i].id) {
                deg[j] -= 1;
                if deg[j] == 0 {
                    queue.push(j);
                }
            }
        }
    }
    if done != out.len() {
        let stuck: Vec<&str> = out
            .iter()
            .zip(deg.iter())
            .filter(|(_, d)| **d > 0)
            .map(|(n, _)| n.id.as_str())
            .collect();
        return Err(format!("multi_node 的依赖成环：{}", stuck.join("、")));
    }
    Ok(out)
}

impl Turn {
    /// 目的：multi_node 工具的执行体：校验节点图、为每个节点建单机子会话（注入 submit_report）、派发无依赖节点。
    /// 返回：给模型的回执与应立刻点火的 (子会话名, 任务) 对。
    pub(crate) fn start_multi_node(
        &mut self,
        parent: &str,
        args: &serde_json::Value,
        registry: &dyn Registry,
        probe: &dyn HostProbe,
    ) -> Result<(serde_json::Value, Vec<(String, String)>), String> {
        let parsed = parse_nodes(args)?;
        let (pm, _) = self.history.load(parent)?;
        // agent 先在父会话名单里找；父会话（如代理）名单里没有，再去登记处点一个具体 agent。
        let mut agents: BTreeMap<String, AgentMeta> = BTreeMap::new();
        for n in &parsed {
            if agents.contains_key(&n.agent) {
                continue;
            }
            let a = match pm.agents.iter().find(|a| a.name == n.agent) {
                Some(a) => a.clone(),
                None => {
                    let views = registry.pick_agents(std::slice::from_ref(&n.agent))?;
                    let v = views
                        .into_iter()
                        .next()
                        .ok_or_else(|| format!("agent {} 不在本会话名单，也不在登记处", n.agent))?;
                    crate::units::pure::registry_model::api::agent_meta(&v)
                }
            };
            agents.insert(n.agent.clone(), a);
        }
        let base: ServiceSpec = self
            .decls
            .spec_of("single")
            .ok_or_else(|| "会话类型表里没有 single，不能给 multi_node 建子会话".to_string())?;
        let runno = self.multi.next + 1;
        self.multi.next = runno;
        let mut nodes: Vec<MultiNode> = Vec::new();
        for (i, n) in parsed.iter().enumerate() {
            let a = agents.get(&n.agent).expect("上面已解析").clone();
            let child = format!("{}--mn{}-{}", parent, runno, i + 1);
            if self.history.load(&child).is_ok() {
                return Err(format!("节点子会话已存在：{}", child));
            }
            let mut spec = base.clone();
            spec.injected_tools = vec![crate::units::pure::tool_names::api::REPORT.to_string()];
            let meta = SessionMeta {
                context_docs: Vec::new(),
                usage_totals: Default::default(),
                context_freshness: false,
                freshness_keep_percent: 80,
                name: child.clone(),
                spec,
                delegate: false,
                modules: a.modules.clone(),
                task: Some(n.task.clone()),
                ts: crate::kernel::api::procs::unix_seconds(),
                agents: vec![a],
                sandbox: pm.sandbox.clone(),
                facts: pm.facts.clone(),
                access: pm.access.clone(),
                permission: Default::default(),
                parent: Some(parent.to_string()),
                node: Some(n.id.clone()),
                delegation: None,
                thinking: None,
                run: RunState::Active,
                workspace: pm.workspace.clone(),
                worktree: pm.worktree,
            };
            let work = work_root(self.history.as_ref(), parent)?;
            let only = [meta.agents[0].name.clone()];
            self.workspace
                .ensure_layout(&pm.workspace.id, &work, &only)?;
            self.history.create(&meta)?;
            self.ensure_session(&child, registry, probe)?;
            self.multi
                .by_child
                .insert(child.clone(), (runno, nodes.len()));
            nodes.push(MultiNode {
                id: n.id.clone(),
                agent: n.agent.clone(),
                task: n.task.clone(),
                deps: n.deps.clone(),
                child,
                status: MultiStatus::Pending,
                note: String::new(),
            });
        }
        // 无依赖的节点立即可派；其余等依赖完成后再由 multi_child_done 解锁。
        let mut ready: Vec<(String, String)> = Vec::new();
        for node in &mut nodes {
            if node.deps.is_empty() {
                node.status = MultiStatus::Running;
                ready.push((node.child.clone(), node.task.clone()));
            }
        }
        let total = nodes.len();
        self.multi.runs.insert(
            runno,
            MultiRun {
                parent: parent.to_string(),
                nodes,
                notified: false,
            },
        );
        let out = serde_json::json!({
            "ok": true,
            "output": format!("已启动 multi_node：{} 个节点，{} 个就绪任务已派发；其余节点按依赖解锁，全部完成后会通知主会话。", total, ready.len()),
        });
        Ok((out, ready))
    }

    /// 目的：一个子会话生成收尾后的推进：记产出 → 解锁依赖已满足的节点 → 全部完成时给出通知。
    /// 约束：只处理 multi_node 建出的子会话；别的子会话返回 handled=false，让旧的父会话叫醒路径照常走。
    pub(crate) fn multi_child_done(&mut self, child: &str) -> MultiAdvance {
        let Some((runno, idx)) = self.multi.by_child.get(child).copied() else {
            return MultiAdvance::default();
        };
        let note = self.node_note(child);
        let Some(run) = self.multi.runs.get_mut(&runno) else {
            return MultiAdvance::default();
        };
        if run.nodes[idx].status == MultiStatus::Done {
            return MultiAdvance {
                handled: true,
                ..Default::default()
            };
        }
        run.nodes[idx].status = MultiStatus::Done;
        run.nodes[idx].note = note;
        let done: BTreeSet<String> = run
            .nodes
            .iter()
            .filter(|n| n.status == MultiStatus::Done)
            .map(|n| n.id.clone())
            .collect();
        let mut ready: Vec<(String, String)> = Vec::new();
        for node in &mut run.nodes {
            if node.status == MultiStatus::Pending && node.deps.iter().all(|d| done.contains(d)) {
                node.status = MultiStatus::Running;
                ready.push((node.child.clone(), node.task.clone()));
            }
        }
        let all_done = run.nodes.iter().all(|n| n.status == MultiStatus::Done);
        let mut notice = None;
        if all_done && !run.notified {
            run.notified = true;
            let mut text = format!("[多节点执行完成] 全部 {} 个节点已交付：", run.nodes.len());
            for node in &run.nodes {
                let short: String = node.note.chars().take(600).collect();
                text.push_str(&format!("\n- {}（{}）：{}", node.id, node.agent, short));
            }
            text.push_str("\n请根据这些回报继续处理。");
            notice = Some((run.parent.clone(), text));
        }
        MultiAdvance {
            handled: true,
            ready,
            notice,
        }
    }
}

/// 目的：runtime 动作入口：启动一个 multi_node 运行，并点火就绪节点对应的生成线程。
pub(crate) fn multi_node_start<H: TurnHost>(
    host: &H,
    parent: &str,
    args: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    let p = parent.to_string();
    let a = args.clone();
    let (out, ready) =
        host.core_env(move |turn, registry, probe| turn.start_multi_node(&p, &a, registry, probe))?;
    for (child, task) in ready {
        super::generation::spawn_detached_node(host, &child, &task, None);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::parse_nodes;

    #[test]
    fn multi_node_accepts_a_dag_with_omitted_deps() {
        let v = serde_json::json!({"nodes":[
            {"id":"a","agent":"x","task":"do a"},
            {"id":"b","agent":"x","task":"do b","deps":["a"]}
        ]});
        let nodes = parse_nodes(&v).expect("合法 DAG");
        assert_eq!(nodes.len(), 2);
        assert!(nodes[0].deps.is_empty());
        assert_eq!(nodes[1].deps, vec!["a".to_string()]);
    }

    #[test]
    fn multi_node_refuses_duplicate_ids_dangling_deps_cycles_and_empty_graphs() {
        let dup = serde_json::json!({"nodes":[
            {"id":"a","agent":"x","task":"t"},
            {"id":"a","agent":"x","task":"t"}
        ]});
        assert!(parse_nodes(&dup).unwrap_err().contains("重复"));
        let dangling = serde_json::json!({"nodes":[
            {"id":"a","agent":"x","task":"t","deps":["ghost"]}
        ]});
        assert!(parse_nodes(&dangling).unwrap_err().contains("不在节点表里"));
        let cyclic = serde_json::json!({"nodes":[
            {"id":"a","agent":"x","task":"t","deps":["b"]},
            {"id":"b","agent":"x","task":"t","deps":["a"]}
        ]});
        assert!(parse_nodes(&cyclic).unwrap_err().contains("成环"));
        assert!(parse_nodes(&serde_json::json!({"nodes":[]})).is_err());
        assert!(parse_nodes(&serde_json::json!({})).is_err());
    }
}
