//! 目的：工具调用的授权端口——「这一刻准不准调」，与「在不在场」（工具面）分开。
//! 管：`Policy` 端口、无额外规则默认实现 `DefaultPolicy`（只看这一席的放行面）与授权结论。
//! 不管：工具面怎么合成（`assemble`）、工具形状（`tools` 总表）、沙箱档位（`permission`）。
//! 联动：装配时注入默认策略；引擎每次调用前问它（`src/units/business/agentloop/engine/tools.rs`）。

use std::sync::Arc;

/// 目的：一次调用的授权请求：调哪个工具、这一席的放行面。
pub struct ToolRequest<'a> {
    /// 目的：要调的工具 id（**声明面**里的一个；不在声明面里的走「没有这个工具」那条回执，到不了这里）。
    pub tool: &'a str,
    /// 目的：这一席的**放行面**：这一刻真能调的那一份 id。
    /// 约束：在不在场由工具面回答，「这一席准不准调」只在本端口判。
    pub allowed: &'a [String],
}

/// 目的：授权结论。
#[derive(Debug)]
pub enum Verdict {
    /// 目的：准。
    Allow,
    /// 目的：不准，理由进工具回执（模型读到原因自己换路）。
    Deny(String),
}

/// 目的：授权端口：这一次调用准不准。
/// 约束：只回答准不准；在场与否由工具面回答（端口不合并两者的判据）。
pub trait Policy: Send + Sync {
    /// 目的：判这一次调用。
    fn decide(&self, req: &ToolRequest<'_>) -> Verdict;
}

/// 目的：默认策略：没有段级限制，只认这一席的放行面。
pub struct DefaultPolicy;

impl Policy for DefaultPolicy {
    fn decide(&self, req: &ToolRequest<'_>) -> Verdict {
        verdict_of(req)
    }
}

/// 目的：默认判定：在放行面里就准，不在就拒绝并列出这一回合真能调的工具。
pub fn verdict_of(req: &ToolRequest<'_>) -> Verdict {
    if req.allowed.iter().any(|t| t == req.tool) {
        return Verdict::Allow;
    }
    Verdict::Deny(format!(
        "这一席不调 {}：它不在这一回合的放行面里。{}",
        req.tool,
        granted_note(req.allowed)
    ))
}

/// 目的：拒绝回执里对**放行面**的说明：只被拒而看不到这一刻能调什么，模型只能反复试同一个名字。
/// 约束：列的是这一回合真能调的那一份（不是声明面）——别席的工具被声明着但调不动，列出来只会误导。
fn granted_note(allowed: &[String]) -> String {
    if allowed.is_empty() {
        "这一回合没有任何可调的工具。".to_string()
    } else {
        format!("这一回合能调：{}。", allowed.join("、"))
    }
}

/// 目的：装配时注入的默认策略（没有额外规则，只看放行面）。
pub fn default_policy() -> Arc<dyn Policy> {
    Arc::new(DefaultPolicy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_policy_only_checks_the_allowed_face() {
        let allowed = vec!["read".to_string(), "write".to_string()];
        let read = ToolRequest {
            tool: "read",
            allowed: &allowed,
        };
        assert!(matches!(DefaultPolicy.decide(&read), Verdict::Allow));
        let shell = ToolRequest {
            tool: "shell",
            allowed: &allowed,
        };
        match DefaultPolicy.decide(&shell) {
            Verdict::Deny(why) => {
                assert!(why.contains("shell") && why.contains("放行面"), "{}", why)
            }
            other => panic!("不在放行面的工具要拒绝：{:?}", other),
        }
    }
}
