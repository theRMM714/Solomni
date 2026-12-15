//! 目的：共享区版本化工作区的四个核心自有工具（`work_add` / `work_commit` / `work_push` / `work_ignore`）的纯逻辑——工具名、入参解析与回执拼装。
//! 管：工具名常量与 `is_work_tool`、取参（`str_list` / `str_arg`）、各工具回执的拼装。
//! 不管：真正的拉取 / 提交 / 状态 / 三方视图 / 解决 / 备份恢复（走 `workspace::api::Workspace`）；
//!   冲突、状态与备份判定（在 `workspace`）。
//! 联动：由本单元的 `service/` 调用；工具名与 `systools/tools.yaml` 同一份名单。

use crate::units::business::versions::api::{AddReport, ChangeKind, CommitReport, PushReport};

/// 目的：把工作副本的路径放进会话暂存区（`work_add`，同 git add）。
pub const ADD: &str = "work_add";
/// 目的：把暂存区记进自己的工作线（`work_commit`，同 git commit）。
pub const COMMIT: &str = "work_commit";
/// 目的：把工作线上已提交的改动推送进主线（`work_push`，同 git push）。
pub const PUSH: &str = "work_push";
/// 目的：读写本工作的过滤名单 `.workignore`（`work_ignore`）。
pub const IGNORE: &str = "work_ignore";

/// 目的：共享区版本化工具面的完整名单——形状在契约单元 `workbench`，这里只重导出给本单元的判定用。
/// 目的：判定这个名字是不是共享区版本化的工具面（发布席按 `SHARED_TOOLS` 整组发放）。
pub fn is_work_tool(name: &str) -> bool {
    matches!(name, ADD | COMMIT | PUSH | IGNORE)
}

/// 目的：一次 `work_add` 的回执：新暂存 / 暂存删除的路径与未变条数。
pub fn render_add(r: &AddReport) -> String {
    let mut out = format!("已暂存 {} 条", r.staged.len() + r.deleted.len());
    if !r.staged.is_empty() {
        out.push_str(&format!("\n加入 / 更新：{}", paths(&r.staged)));
    }
    if !r.deleted.is_empty() {
        out.push_str(&format!("\n暂存删除：{}", paths(&r.deleted)));
    }
    if r.unchanged > 0 {
        out.push_str(&format!("\n未变：{} 条", r.unchanged));
    }
    out
}

/// 目的：一次 `.workignore` 读写的回执内容：改后的规则全文按行（注释与空行原样保留）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IgnoreReport {
    /// 目的：规则全文的行（`.workignore` 的原样内容，便于模型直接看清整份名单）。
    pub rules: Vec<String>,
}

/// 回执里最多逐个列出的路径数（超出只说数量，不把整棵共享区灌进上下文）。
const MAX_LISTED: usize = 50;

fn paths(list: &[String]) -> String {
    if list.is_empty() {
        return "无".to_string();
    }
    let mut out = list
        .iter()
        .take(MAX_LISTED)
        .cloned()
        .collect::<Vec<_>>()
        .join("、");
    if list.len() > MAX_LISTED {
        out.push_str(&format!("…（共 {} 条）", list.len()));
    }
    out
}

/// 目的：把 work_push 的结果说成人能读的几行。
/// 返回：没有新提交 = 说明为什么没有（内容已收敛 / 工作线与主线一致）；有 = 主线新提交号与改动清单。
pub fn render_push(r: &PushReport) -> String {
    if r.review_pending {
        let mut adds = Vec::new();
        let mut mods = Vec::new();
        let mut dels = Vec::new();
        for c in &r.changes {
            match c.kind {
                ChangeKind::Add => adds.push(c.path.clone()),
                ChangeKind::Modify => mods.push(c.path.clone()),
                ChangeKind::Delete => dels.push(c.path.clone()),
            }
        }
        let mut out =
            String::from("合并结果已生成（待复核）：主线尚未更新，等核心/验收席复核通过后再快进。");
        if !adds.is_empty() {
            out.push_str(&format!("\n新增：{}", paths(&adds)));
        }
        if !mods.is_empty() {
            out.push_str(&format!("\n修改：{}", paths(&mods)));
        }
        if !dels.is_empty() {
            out.push_str(&format!("\n删除：{}", paths(&dels)));
        }
        return out;
    }
    let Some(id) = r.commit else {
        if r.unpushed > 0 {
            return format!(
                "没有需要推送的改动：会话分支内容已与主线一致（领先 {} 条净改动为零的提交）。\n不必再提交。",
                r.unpushed
            );
        }
        return "没有可推送的内容：你的会话分支与主线一致。\n沙箱里的改动要先 work_add 暂存、work_commit 记进会话分支，再 work_push 发布。"
            .to_string();
    };
    let mut adds = Vec::new();
    let mut mods = Vec::new();
    let mut dels = Vec::new();
    for c in &r.changes {
        match c.kind {
            ChangeKind::Add => adds.push(c.path.clone()),
            ChangeKind::Modify => mods.push(c.path.clone()),
            ChangeKind::Delete => dels.push(c.path.clone()),
        }
    }
    let mut out = format!(
        "推送完成：主线提交 {}（新增 {}，修改 {}，删除 {}）。共享区已更新到这个版本，沙箱里没被本地改过的路径也跟着快进了。",
        id,
        adds.len(),
        mods.len(),
        dels.len()
    );
    if !adds.is_empty() {
        out.push_str(&format!("\n新增：{}", paths(&adds)));
    }
    if !mods.is_empty() {
        out.push_str(&format!("\n修改：{}", paths(&mods)));
    }
    if !dels.is_empty() {
        out.push_str(&format!("\n删除：{}", paths(&dels)));
    }
    out
}

/// 目的：把 work_commit 的结果说成人能读的几行。
/// 返回：提交 id 与新增 / 修改 / 删除 各若干行。
pub fn render_commit(r: &CommitReport) -> String {
    let mut adds = Vec::new();
    let mut mods = Vec::new();
    let mut dels = Vec::new();
    for c in &r.changes {
        match c.kind {
            ChangeKind::Add => adds.push(c.path.clone()),
            ChangeKind::Modify => mods.push(c.path.clone()),
            ChangeKind::Delete => dels.push(c.path.clone()),
        }
    }
    let mut out = format!(
        "提交 {} 已记进你的会话分支（共享区还没变）：新增 {}，修改 {}，删除 {}。",
        r.id,
        adds.len(),
        mods.len(),
        dels.len()
    );
    if !adds.is_empty() {
        out.push_str(&format!("\n新增：{}", paths(&adds)));
    }
    if !mods.is_empty() {
        out.push_str(&format!("\n修改：{}", paths(&mods)));
    }
    if !dels.is_empty() {
        out.push_str(&format!("\n删除（推送后才从共享区去掉）：{}", paths(&dels)));
        out.push_str(
            "\n沙箱里的同名文件如果还在，用 delete 工具清理；工作副本的删除不会自动跟着提交。",
        );
    }
    out.push_str("\n要让它出现在共享区给别的 agent 看，用 work_push 推送（主线落一条提交）。");
    out
}

/// 目的：把 work_ignore 的结果说成人能读的几行。
/// 返回：这份名单同时管哪些事、整份规则原文。
pub fn render_ignore(r: &IgnoreReport) -> String {
    let mut out = String::from(
        "工作区过滤规则（.workignore：grep 与「哪些文件算工作区内容」共用这一份；语法同 .gitignore）：",
    );
    if r.rules.iter().all(|l| l.trim().is_empty()) {
        out.push_str("\n（空——不忽略任何文件）");
        return out;
    }
    for line in &r.rules {
        out.push('\n');
        out.push_str(line);
    }
    out
}

/// 目的：从 args 里取一个字符串数组（缺省 = 空）。
/// 错误：不是数组、或数组里有非字符串时如实报错。
pub fn str_list(args: &serde_json::Value, key: &str) -> Result<Vec<String>, String> {
    match args.get(key) {
        None | Some(serde_json::Value::Null) => Ok(Vec::new()),
        Some(serde_json::Value::Array(items)) => {
            let mut out = Vec::new();
            for it in items {
                match it.as_str() {
                    Some(s) => out.push(s.to_string()),
                    None => return Err(format!("{} 的每一项都必须是字符串", key)),
                }
            }
            Ok(out)
        }
        Some(_) => Err(format!("{} 必须是一个字符串数组", key)),
    }
}

/// 目的：从 args 里取一个字符串（缺省 = `None`）。
pub fn str_arg(args: &serde_json::Value, key: &str) -> Option<String> {
    args.get(key)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
}
