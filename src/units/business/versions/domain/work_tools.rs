//! 目的：共享区版本化工作区工具面（work_*）的纯逻辑——工具名、入参解析与回执拼装。
//! 管：工具名常量与 `is_work_tool`、取参（`str_list` / `str_arg`）、各工具回执的拼装（双 face 共用这一份）。
//! 不管：用例实现（在 `service/`）；冲突与合并规则（在 `domain::workstore`）。
//! 联动：由本单元的 `service/` 与动作面调用；工具名与 `各单元的 cli_commands.yaml` 同一份名单。

use crate::units::business::versions::api::{
    AddReport, ChangeKind, CommitDetail, CommitFileView, CommitReport, DiffReport, PullReport,
    PushReport, RestoreReport, SquashPushReport, SyncReport, WorkLog, WorkStatus,
};

/// 目的：把工作副本的路径放进会话暂存区（`work_add`，同 git add）。
pub const ADD: &str = "work_add";
/// 目的：把暂存区记进自己的会话分支（`work_commit`，同 git commit）。
pub const COMMIT: &str = "work_commit";
/// 目的：把会话分支上已提交的改动推送进主线（`work_push`，同 git push）。
pub const PUSH: &str = "work_push";
/// 目的：把会话 work 的净改动合成主线上的一个提交并同步两边（`work_push_squash`）。
pub const PUSH_SQUASH: &str = "work_push_squash";
/// 目的：读写本工作的过滤名单 `.workignore`（`work_ignore`）。
pub const IGNORE: &str = "work_ignore";
/// 目的：会话工作副本的四参照状态（`work_status`，只读）。
pub const STATUS: &str = "work_status";
/// 目的：主线提交历史（`work_log`，只读）。
pub const LOG: &str = "work_log";
/// 目的：提交详情与文件预览（`work_show`，只读）。
pub const SHOW: &str = "work_show";
/// 目的：四个范围的文件级差异（`work_diff`，只读）。
pub const DIFF: &str = "work_diff";
/// 目的：把分支重放到最新主线，不发布（`work_pull`）。
pub const PULL: &str = "work_pull";
/// 目的：采纳外部工作区改动成主线提交（`work_sync`）。
pub const SYNC: &str = "work_sync";
/// 目的：按路径丢弃工作副本未提交改动（`work_restore`）。
pub const RESTORE: &str = "work_restore";

/// 目的：共享区版本化工具面的完整名单——形状在契约单元 `workbench`，这里只重导出给本单元的判定用。
/// 目的：判定这个名字是不是共享区版本化的工具面（发布席按 `SHARED_TOOLS` 整组发放）。
pub fn is_work_tool(name: &str) -> bool {
    matches!(
        name,
        ADD | COMMIT
            | PUSH
            | PUSH_SQUASH
            | IGNORE
            | STATUS
            | LOG
            | SHOW
            | DIFF
            | PULL
            | SYNC
            | RESTORE
    )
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
/// 返回：没有新提交 = 说明为什么没有（内容已收敛 / 会话分支与主线一致）；有 = 主线新提交号与改动清单。
pub fn render_push(r: &PushReport) -> String {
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

/// 目的：work_push_squash 的回执：主线新 head、被折叠的本地提交与净改动。
pub fn render_push_squash(r: &SquashPushReport) -> String {
    let Some(id) = r.commit else {
        return "主线此时还没有提交；本次没有需要发布的净改动。".to_string();
    };
    let mut adds = 0usize;
    let mut mods = 0usize;
    let mut dels = 0usize;
    for c in &r.changes {
        match c.kind {
            ChangeKind::Add => adds += 1,
            ChangeKind::Modify => mods += 1,
            ChangeKind::Delete => dels += 1,
        }
    }
    if r.changes.is_empty() {
        format!(
            "squash 推送完成：主线 head {id}；折叠了 {} 条本地提交但没有净改动。会话 work 已与主线同步。",
            r.folded
        )
    } else {
        format!(
            "squash 推送完成：主线新提交 {id}；折叠了 {} 条本地提交（新增 {adds}，修改 {mods}，删除 {dels}）。会话 work 的旧本地历史已丢弃，HEAD 与可见历史和主线一致。",
            r.folded
        )
    }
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
    out.push_str("\n要让它出现在共享区给别的 agent 看，用 work_push 逐条发布，或用 work_push_squash 合成一条主线提交并让两边完全同步。");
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

/// 目的：从 args 里取一个提交号；JSON 边界只认十进制字符串（避免 JS 丢精度）。
/// 返回：缺省 / null = None；非法类型或非数字 = 错误。
pub fn commit_id_arg(args: &serde_json::Value, key: &str) -> Result<Option<u64>, String> {
    match args.get(key) {
        None | Some(serde_json::Value::Null) => Ok(None),
        Some(value) => solomni_work::api::commit_id::parse(value).map(Some),
    }
}

/// 目的：改动清单按种类分组渲染（新增 / 修改 / 删除各一行，路径超上限只计数）。
fn changes_lines(changes: &[crate::units::business::versions::api::Change]) -> String {
    let mut adds = Vec::new();
    let mut mods = Vec::new();
    let mut dels = Vec::new();
    for c in changes {
        match c.kind {
            ChangeKind::Add => adds.push(c.path.clone()),
            ChangeKind::Modify => mods.push(c.path.clone()),
            ChangeKind::Delete => dels.push(c.path.clone()),
        }
    }
    let mut out = String::new();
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

/// 目的：work_status 的回执：分支位置 + 三段改动 + 冲突态与外部脏路径的下一步。
pub fn render_status(r: &WorkStatus) -> String {
    let head = r
        .head
        .map(|id| format!("#{}", id))
        .unwrap_or_else(|| "空".to_string());
    let branch = r
        .branch
        .map(|id| format!("#{}", id))
        .unwrap_or_else(|| "未建".to_string());
    let mut out = format!(
        "会话分支 {} · main head {}（领先 {} / 落后 {}）",
        branch, head, r.ahead, r.behind
    );
    if !r.staged.is_empty() {
        out.push_str(&format!(
            "\n已暂存未提交（{} 条）：{}",
            r.staged.len(),
            changes_lines(&r.staged)
        ));
    }
    if !r.unstaged.is_empty() {
        out.push_str(&format!(
            "\n工作副本未暂存（{} 条）：{}",
            r.unstaged.len(),
            changes_lines(&r.unstaged)
        ));
    }
    if !r.untracked.is_empty() {
        out.push_str(&format!("\n未跟踪：{}", paths(&r.untracked)));
    }
    if r.staged.is_empty() && r.unstaged.is_empty() && r.untracked.is_empty() {
        out.push_str("\n工作副本与分支一致，没有未提交改动。");
    }
    if let Some(rebase) = &r.rebase {
        out.push_str(&format!(
            "\nrebase 冲突态：还剩 {} 条提交要重放；冲突路径：{}。先 work_add 冲突路径 → work_push 续做。",
            rebase.remaining,
            paths(&rebase.conflicts)
        ));
    }
    if !r.external_dirty.is_empty() {
        out.push_str(&format!(
            "\n外部改动未采纳（{} 条）：{}。推送会被拒——先 work_sync 采纳成主线提交，再 work_push。",
            r.external_dirty.len(),
            paths(&r.external_dirty)
        ));
    }
    if r.behind > 0 && r.rebase.is_none() {
        out.push_str("\n主线已前进：work_pull 可把分支重放到最新主线（不发布），冲突早解早主动。");
    }
    out
}

/// 目的：work_log 的回执：head + 提交清单（新→旧）；分页截断如实注明。
pub fn render_log(r: &WorkLog) -> String {
    let mut out = match &r.head {
        Some(h) => format!("main head #{} · 共 {} 条主线提交", h.id, r.total),
        None => "共享区还没有提交".to_string(),
    };
    for c in r.commits.iter().take(MAX_LISTED) {
        out.push_str(&format!(
            "\n{} #{} {}：{}（{} 处改动）",
            if c.on_head { "*" } else { " " },
            c.id,
            c.author,
            c.message.lines().next().unwrap_or(""),
            c.changes
        ));
    }
    if r.commits.len() > MAX_LISTED {
        out.push_str(&format!(
            "\n…（本页 {} 条，只列前 {} 条）",
            r.commits.len(),
            MAX_LISTED
        ));
    }
    if r.truncated {
        out.push_str("\n（还有更早的提交：给 before=最早一条的 id 翻页）");
    }
    out
}

/// 目的：work_show 的回执：一条提交的详情（改动清单有上限）。
pub fn render_show(r: &CommitDetail) -> String {
    let mut out = format!(
        "提交 #{}（父 {}，作者 {}，会话 {}）：{}",
        r.id,
        r.parent
            .map(|p| format!("#{}", p))
            .unwrap_or_else(|| "无".to_string()),
        r.author,
        if r.session.is_empty() {
            "-"
        } else {
            &r.session
        },
        r.message
    );
    for ch in &r.changes {
        let kind = match ch.kind {
            ChangeKind::Add => "新增",
            ChangeKind::Modify => "修改",
            ChangeKind::Delete => "删除",
        };
        out.push_str(&format!("\n{} {}（{} 字节）", kind, ch.path, ch.size));
    }
    if r.changes_truncated {
        out.push_str("\n（改动太多，清单已截断）");
    }
    out
}

/// 目的：work_show 带 path 的回执：提交里一个文件的内容预览（受限）。
pub fn render_show_file(r: &CommitFileView) -> String {
    let mut out = format!("#{} 里的 {}（{} 字节）", r.hash, r.path, r.size);
    if let Some(media) = &r.media_type {
        out.push_str(&format!("，类型 {}", media));
    }
    match &r.text {
        Some(text) => {
            out.push('\n');
            out.push_str(text);
            if r.truncated {
                out.push_str("\n…（预览不完整：用 read 读工作副本全文，或 work_show 看其它版本）");
            }
        }
        None => out.push_str("\n（二进制或已知媒体类型：不给文本预览）"),
    }
    if r.too_large {
        out.push_str("\n（文件超过共享区单文件上限，预览不完整）");
    }
    out
}

/// 目的：work_diff 的回执：逐路径渲染后的差异；二进制 / 过大只给元信息。
pub fn render_diff(r: &DiffReport) -> String {
    let mut out = format!("diff（{}）：{} 处差异", r.scope.as_str(), r.total);
    if r.total == 0 {
        out.push_str("（没有差异）");
        return out;
    }
    for e in &r.entries {
        let kind = match e.kind {
            ChangeKind::Add => "新增",
            ChangeKind::Modify => "修改",
            ChangeKind::Delete => "删除",
        };
        out.push_str(&format!("\n\n{} {}（{} 字节）", kind, e.path, e.size));
        match &e.diff {
            Some(d) => {
                out.push('\n');
                out.push_str(d);
            }
            None if e.too_large => {
                out.push_str("\n（超过文本上限：不做行级比较，用 read 看两侧全文）")
            }
            None => out.push_str("\n（二进制：不给行级差异）"),
        }
    }
    if r.truncated {
        out.push_str(&format!(
            "\n\n…（共 {} 处，只列前 {} 处；用 paths 收窄）",
            r.total,
            r.entries.len()
        ));
    }
    out
}

/// 目的：work_pull 的回执：重放 / 快进 / 已对齐 / 无分支四种如实说明。
pub fn render_pull(r: &PullReport) -> String {
    let Some(branch) = r.branch else {
        return "还没有会话分支：首次 work_add 会自动建分支并检出主线，无需 pull。".to_string();
    };
    if r.aligned {
        return format!("分支已含主线最新内容（head #{}），无需拉取。", branch);
    }
    if r.replayed == 0 {
        return format!(
            "分支已快进到 main head #{}（没有自己的提交要重放）。共享区与主线未动；沙箱没被本地改过的路径已检出主线树。发布用 work_push。",
            branch
        );
    }
    format!(
        "已把 {} 条分支提交重放到主线头：分支现在 #{}。共享区与主线未动；沙箱没被本地改过的路径已快进。发布用 work_push。",
        r.replayed, branch
    )
}

/// 目的：work_sync 的回执：采纳的外部改动清单与下一步。
pub fn render_sync(r: &SyncReport) -> String {
    let Some(id) = r.commit else {
        return "共享区磁盘与主线一致，没有可采纳的外部改动。".to_string();
    };
    let mut out = format!(
        "已采纳外部改动为主线提交 #{}（作者 external）：新增 / 修改 / 删除共 {} 条。{}",
        id,
        r.changes.len(),
        changes_lines(&r.changes)
    );
    if !r.missing.is_empty() {
        out.push_str(&format!("\n请求里不存在的路径：{}", paths(&r.missing)));
    }
    out.push_str("\n之前因外部改动被拒的推送，现在可以 work_push 重试。");
    out
}

/// 目的：work_restore 的回执：恢复的路径与已一致条数。
pub fn render_restore(r: &RestoreReport) -> String {
    if r.restored.is_empty() {
        return format!(
            "没有要恢复的改动：{} 条路径内容已与分支头一致。",
            r.unchanged
        );
    }
    format!(
        "已恢复 {} 条路径到分支头版本：{}（内容已一致 {} 条）。暂存区与分支未动。",
        r.restored.len(),
        paths(&r.restored),
        r.unchanged
    )
}
