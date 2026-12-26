//! 目的：版本库单元的入站面——其它单元与呈现层要版本化只准用这里（不许碰 `domain` / `ports`）。
//! 管：`Versions` 用例 trait 与它的视图类型（提交 / 推送 / 拉取 / 状态 / 差异 / 外部采纳 / 恢复 / 版本视图 / 消息锚点 / fork），并重导出领域共享类型。
//! 不管：用例实现（在 `service/`）；三方比较与提交记录的纯规则（在 `domain/`）；落盘机制（在 `detail/`）；目录在哪（问 `workspace`）。
//! 联动：实现见 `service.rs`；`tools` / `turn` / `work` 经本面取版本化。

pub use solomni_work::api::{CHUNK_BYTES, MAX_ASSET_BYTES};
#[allow(unused_imports)]
pub use solomni_work::api::{
    HistorySquashRange, HistorySquashReport, HistorySquashRequest, SquashPushRequest,
};

/// 目的：`work_*` 工具的名字、取参与回执拼装——`tools` 与 `turn` 只从这里取，不碰 domain。
#[allow(unused_imports)]
pub use crate::units::business::versions::domain::work_tools::{
    ADD, COMMIT, DIFF, IGNORE, IgnoreReport, LOG, PULL, PUSH, PUSH_SQUASH, RESTORE, SHOW, STATUS,
    SYNC, commit_id_arg, is_work_tool, render_add, render_commit, render_diff, render_ignore,
    render_log, render_pull, render_push, render_push_squash, render_restore, render_show,
    render_show_file, render_status, render_sync, str_arg, str_list,
};

#[allow(unused_imports)]
pub use crate::units::business::versions::domain::types::{
    AddReport, Change, ChangeKind, CommitReport, CommitRequest, CommitSummary, DiffEntry,
    DiffReport, DiffRequest, DiffScope, PullReport, PullRequest, PushReport, PushRequest,
    RebaseView, RestoreReport, SquashPushReport, SyncReport, WorkStatus,
};

/// 目的：`work_*` 工具执行者——`turn` 装配工具面时按席的面发放的工具 id 现取。
#[allow(unused_imports)]
pub use crate::units::business::versions::service::work_tools::{WorkHandler, work_handlers};

/// 目的：独立工作树与共享工作树的策略——组合根接策略表时成对接。
#[allow(unused_imports)]
pub use crate::units::business::versions::service::policies::{shared_policy, versioned_policy};

/// 目的：提交历史的一条（不含整棵树，列表可安全分页）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct WorkLogEntry {
    #[serde(serialize_with = "solomni_work::api::commit_id::serialize")]
    pub id: u64,
    #[serde(serialize_with = "solomni_work::api::commit_id::serialize_opt")]
    pub parent: Option<u64>,
    pub author: String,
    pub session: String,
    pub time: i64,
    pub message: String,
    /// 目的：这次提交改了几条路径。
    pub changes: usize,
    /// 目的：这条提交在**当前 head 的祖先链**上吗？用户回滚离开过的提交仍保留，但会标 false。
    pub on_head: bool,
    /// 目的：这条提交已经在主线里了吗（会话分支提交未推送时 false）。
    pub pushed: bool,
}

/// 目的：某个工作的提交历史视图（分页；当前 head 单独给出）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct WorkLog {
    pub head: Option<CommitSummary>,
    pub commits: Vec<WorkLogEntry>,
    /// 目的：该工作现存提交总数（含已离开当前线的）。
    pub total: usize,
    /// 目的：还有更早的提交没放进这一页。
    pub truncated: bool,
}

/// 目的：提交历史的一页：固定历史视图、总条数、总页数与页内提交。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct WorkHistoryPage {
    pub head: Option<CommitSummary>,
    pub commits: Vec<WorkLogEntry>,
    pub page: usize,
    pub page_size: usize,
    pub total_items: usize,
    pub total_pages: usize,
    /// 目的：这份页集合所属的只读历史视图；之后翻页原样带回。
    pub view: String,
}

/// 目的：可选择查看提交历史的工作树：主线共享区，或当前会话树下某个 agent 的 work。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct WorkHistoryTarget {
    /// 目的：交给 `work_history_page` 的稳定选择值，不解析、只和列表比对。
    pub id: String,
    /// 目的：界面显示名：主线显示「主线」，会话 work 显示树下的 agent work 名。
    pub label: String,
    pub is_main: bool,
    pub head: Option<CommitSummary>,
}

/// 目的：提交详情里的一条改动（带对象大小与媒体提示）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct ChangeView {
    pub path: String,
    pub kind: ChangeKind,
    pub hash: String,
    /// 目的：删除 = 0；新增/修改 = 该对象字节数。
    pub size: u64,
    pub media_type: Option<String>,
}

/// 目的：一条提交的详情（改动清单有上限，超出如实标注）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CommitDetail {
    #[serde(serialize_with = "solomni_work::api::commit_id::serialize")]
    pub id: u64,
    #[serde(serialize_with = "solomni_work::api::commit_id::serialize_opt")]
    pub parent: Option<u64>,
    pub author: String,
    pub session: String,
    pub time: i64,
    pub message: String,
    pub changes: Vec<ChangeView>,
    pub changes_truncated: bool,
}

/// 目的：一条提交里某个文件的内容预览（文本最多 VERSION_TEXT_LIMIT；二进制只给元信息）。
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct CommitFileView {
    pub path: String,
    pub hash: String,
    pub size: u64,
    pub media_type: Option<String>,
    pub text: Option<String>,
    pub truncated: bool,
    pub too_large: bool,
}

/// 目的：版本库的**用例面**（`service.rs` 实现）：一次工作的共享区怎么变，走这里。
/// 约束：出站端口（`WorkStore`）**只由它持有**（R12）；"在哪儿"由 `workspace::api::Workspace` 回答。
pub trait Versions: Send + Sync {
    /// **暂存**：把沙箱里点名的路径放进该会话的暂存区（不存在 = 暂存删除）；不写提交。
    /// 约束：`.workignore` 只限制目录展开；显式点名的单文件仍可暂存（同 git add -f）。
    fn work_add(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        paths: &[String],
    ) -> Result<AddReport, String>;
    /// **暂存提交**：把暂存区相对会话分支头的差异记成该会话分支的一条提交；没有暂存改动就拒绝。
    fn work_commit_staged(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &CommitRequest,
    ) -> Result<CommitReport, String>;
    /// 目的：给一批消息行共用一次工作状态快照；已有锚点的行不覆盖。
    fn work_anchor_lines(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        lines: &[u64],
    ) -> Result<Option<u64>, String>;
    /// 目的：查某行消息的锚点提交号；没有该行锚点 = None。
    #[allow(dead_code)]
    fn work_anchor_at(&self, work: &str, session: &str, line: u64) -> Result<Option<u64>, String>;
    /// **fork 检出**：用源会话某行锚点的快照提交建立新会话分支、铺开新沙箱并复制锚点暂存区。
    /// 约束：只动新会话的分支/检出/暂存；原会话与 main 不动。
    fn work_fork(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        source_session: &str,
        line: u64,
    ) -> Result<u64, String>;
    /// **会话分支推送**：把会话分支 `refs/heads/<session>` 的净改动 rebase 到 main 后快进；冲突时 main 与分支不动。
    /// 约束：冲突路径可由暂存区按 `work_add` 手动解决结果覆盖；非冲突路径有未提交暂存则拒绝。
    fn work_push_branch(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &PushRequest,
    ) -> Result<PushReport, String>;
    /// **状态**：会话工作副本的四参照状态（沙箱 / 暂存 / 分支头 / main 头）+ ahead/behind + 冲突态 + 外部脏路径。
    /// 约束：只读；沙箱清单遵守 .workignore。
    fn work_status(&self, work: &str, agent: &str, session: &str) -> Result<WorkStatus, String>;
    /// **差异**：四个范围的文本差异（working / staged / branch / commit）；二进制与过大只给元信息。
    /// 约束：只读；paths 过滤按文件或文件夹前缀。
    fn work_diff(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &DiffRequest,
    ) -> Result<DiffReport, String>;
    /// **拉取**：把会话分支重放到当前 main 并移动分支 / 暂存 / 沙箱，不动 main 与共享区。
    /// 约束：冲突态与未提交暂存改动拒绝；冲突复用推送的暂停态，续做走 work_add → work_push。
    fn work_pull_branch(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &PullRequest,
    ) -> Result<PullReport, String>;
    /// 目的：把会话相对同步基线的已提交净改动合成当前主线上的一个新提交，并把两边同步到同一状态。
    fn work_push_squash(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &SquashPushRequest,
    ) -> Result<SquashPushReport, String>;
    /// 目的：用户把工作区主 work 的当前历史折叠成一个提交；不供 agent 工具或沙箱端点调用。
    fn work_history_squash(
        &self,
        work: &str,
        req: &HistorySquashRequest,
    ) -> Result<HistorySquashReport, String>;
    /// **外部采纳**：把共享区磁盘与主线 head 的差异记成一条 author=external 的主线提交；paths 空 = 整树。
    /// 约束：外部磁盘是真相；与共享工作树自动提交同一条写入路径，不做冲突拦截。
    fn work_sync(&self, work: &str, paths: &[String], time: i64) -> Result<SyncReport, String>;
    /// **恢复**：把点名路径的沙箱内容恢复成会话分支头那一版；只动沙箱，不动暂存 / 分支 / main。
    /// 约束：冲突态拒绝；不在分支里的路径整次拒绝（未跟踪文件用 delete 工具）。
    fn work_restore(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        paths: &[String],
    ) -> Result<RestoreReport, String>;
    /// **自动提交**：共享工作树会话的改动直接记成主线提交。
    /// 约束：`paths` 与 `deletes` 非空时只提交这些路径；都空时扫描整棵共享树。一次调用一条提交。
    fn work_auto_commit(
        &self,
        work: &str,
        agent: &str,
        session: &str,
        req: &CommitRequest,
    ) -> Result<SyncReport, String>;
    /// 目的：首次绑定外部工作区时把工作区现有文件导入成初始提交（有上限、忽略 VCS / 依赖目录）。
    /// 约束：已有 head 时无操作；单文件超限 / 总上限截断时只导入可导入的部分。
    fn work_import_root(&self, work: &str, time: i64) -> Result<SyncReport, String>;
    /// **过滤名单**：读写本工作的 `.workignore`（`op` = list / add / remove）。
    /// 约束：规则只决定**哪些路径算工作区内容**（首次导入、状态里的未跟踪清单、提交展开与 grep）；
    ///   显式点名的单个文件照样可读写，已跟踪的文件不会因为新规则消失。只动版本库目录，不碰 `.gitignore`。
    fn work_ignore(
        &self,
        work: &str,
        op: &str,
        patterns: &[String],
    ) -> Result<IgnoreReport, String>;
    /// 目的：把该工作未完成的版本库事务重放到一致状态；没有待恢复事务 = 无操作。
    fn work_recover(&self, work: &str) -> Result<(), String>;
    /// **用户投喂**：源文件已在盘上，流式写进共享区并提交（作者 = user，不做冲突拦截；上传完成用）。
    fn work_commit_user_file(
        &self,
        work: &str,
        path: &str,
        source: &std::path::Path,
        time: i64,
        line: u64,
    ) -> Result<u64, String>;
    /// 目的：**主线**提交历史（新→旧，可按 id 分页）+ 当前 head + 每条是否在当前祖先链上。
    /// 约束：只读且只读主 work，不再混入各会话 work 的本地提交；不返回整棵树或文件内容。
    fn work_log(&self, work: &str, limit: usize, before: Option<u64>) -> Result<WorkLog, String>;
    /// 目的：当前会话树可选的提交历史工作树（主线在前，各 agent work 不混入）。
    fn work_history_targets(&self, work: &str) -> Result<Vec<WorkHistoryTarget>, String>;
    /// 目的：某棵选中工作树的提交历史页码分页；不带 view 时建立该 work 的新视图，之后同一视图内按页读取。
    fn work_history_page(
        &self,
        work: &str,
        target: &str,
        page: usize,
        page_size: usize,
        view: Option<&str>,
    ) -> Result<WorkHistoryPage, String>;
    /// 目的：一条提交的详情（改动清单、对象大小与媒体提示）。
    fn work_commit_view(&self, work: &str, commit: u64) -> Result<CommitDetail, String>;
    /// 目的：该提交里某个文件的内容预览；路径必须真在这条提交的树里。
    fn work_commit_file(
        &self,
        work: &str,
        commit: u64,
        path: &str,
    ) -> Result<CommitFileView, String>;
    /// 共享区当前提交点。
    #[allow(dead_code)]
    fn work_head(&self, work: &str) -> Result<Option<u64>, String>;
    /// 目的：受控端点执行一条 work CLI 命令（home 由产品绑定，权限按 `scope` 收口）。
    fn work_cli(
        &self,
        work: &str,
        agent: &str,
        scope: &crate::units::pure::permission::api::SharedScope,
        args: &[String],
    ) -> Result<solomni_work::api::CliOutcome, String>;
}

/// 目的：本单元拥有的 命令声明（会话 work_* 在 `commands.yaml`，独立 work CLI 在 `work_cli_commands.yaml`）；组合根的 `catalog` 显式收取后拼进 `CommandBook`。
/// 目的：独立 work CLI 命令按统一 schema 的参数对象执行（根前 CLI 与 CommandOps 共用）。
/// 约束：presentation / runtime 不直接取 work_cli 内部，只经本函数的 api。
pub fn work_cli_execute(
    id: &str,
    args: &serde_json::Value,
    json: bool,
) -> Option<solomni_work::api::CliOutcome> {
    let all = commands().ok()?;
    let command = all.iter().find(|c| c.name == id)?;
    let argv = work_cli_argv(command, args, json);
    Some(super::work_cli::execute(&argv))
}

/// 目的：把一条 work_cli 命令的统一 schema 参数对象转回执行层的 argv（命令行词法）。
fn work_cli_argv(
    command: &solomni_cli::Command,
    args: &serde_json::Value,
    json: bool,
) -> Vec<String> {
    let mut argv: Vec<String> = vec![command.cli.last().cloned().unwrap_or_default()];
    let Some(params) = command.params.as_ref() else {
        if json {
            argv.push("--json".to_string());
        }
        return argv;
    };
    let mut slots: Vec<(u32, &String)> = params
        .iter()
        .filter_map(|(name, p)| p.positional.map(|i| (i, name)))
        .collect();
    slots.sort_by_key(|(i, _)| *i);
    for (_, name) in &slots {
        if let Some(value) = args.get(*name) {
            if let Some(s) = value.as_str() {
                argv.push(s.to_string());
            } else {
                argv.push(value.to_string());
            }
        }
    }
    for (name, p) in params {
        if p.positional.is_some() || p.rest {
            continue;
        }
        let Some(value) = args.get(name) else {
            continue;
        };
        if p.ty.name() == "boolean" {
            if value.as_bool() == Some(true) {
                argv.push(format!("--{}", name));
            }
            continue;
        }
        let values: Vec<String> = match value {
            serde_json::Value::Array(items) => items
                .iter()
                .map(|v| {
                    v.as_str()
                        .map(str::to_string)
                        .unwrap_or_else(|| v.to_string())
                })
                .collect(),
            serde_json::Value::String(s) => vec![s.clone()],
            other => vec![other.to_string()],
        };
        for value in values {
            argv.push(format!("--{}", name));
            argv.push(value);
        }
    }
    if let Some((name, _)) = params.iter().find(|(_, p)| p.rest)
        && let Some(value) = args.get(name)
    {
        match value {
            serde_json::Value::Array(items) => {
                for item in items {
                    argv.push(
                        item.as_str()
                            .map(str::to_string)
                            .unwrap_or_else(|| item.to_string()),
                    );
                }
            }
            serde_json::Value::String(s) => argv.push(s.clone()),
            other => argv.push(other.to_string()),
        }
    }
    if json {
        argv.push("--json".to_string());
    }
    argv
}

pub fn commands() -> Result<Vec<solomni_cli::Command>, String> {
    let book = solomni_cli::CommandBook::from_yaml(include_str!("commands.yaml"))
        .map_err(|e| format!("versions 的 命令声明非法：{e}"))?;
    let cli = solomni_cli::CommandBook::from_yaml(include_str!("work_cli_commands.yaml"))
        .map_err(|e| format!("versions 的 work CLI 命令声明非法：{e}"))?;
    let mut out = book.commands().to_vec();
    out.extend(cli.commands().to_vec());
    Ok(out)
}
