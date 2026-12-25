//! 目的：共享区版本化工作区的**成员侧执行者**——把 work_* 调用接到版本库入站面上（与人的动作面同一份用例与回执）。
//! 管：成员工具调用的参数解析、路径权限收口与回执转交。
//! 不管：版本库写入、冲突与备份判定（在 `service/` 各子模块）；工具声明（`各单元的 cli_commands.yaml`）。
//! 联动：`agentloop` 装配工具面时按 allowed 现取本文件的 `work_handlers`；版本库写入由 `service.rs`
//!   串行化（它持版本库端口）。

use crate::kernel::api::types::ToolOutcome;
use crate::units::business::versions::api as dw;
use crate::units::business::versions::api::CommitRequest;
use crate::units::business::workbench::api::Bench;
use crate::units::pure::exec_model::api::ToolHandler;
use crate::units::pure::permission::api::SharedScope;
use std::sync::Arc;

/// 目的：本席的工作区工具执行者：全部 work_* 由它认领，参数解析与路径权限在这里收口；只读组要读权限，写组要提交权限。
pub struct WorkHandler {
    versions: Arc<dyn dw::Versions + Send + Sync>,
    /// 顶层工作名（共享区与版本库的归属）。
    work: String,
    /// 这一席的 agent 实例名（沙箱按它寻址）。
    agent: String,
    /// 这一席的共享区路径归属：提交的路径在这里收口。
    scope: SharedScope,
}

/// 目的：逐条路径过写权限：任一条越界 → 整次提交拒绝（与冲突拒绝同一风格，不静默放过）。
pub(crate) fn check_writable(
    scope: &SharedScope,
    paths: &[String],
    deletes: &[String],
) -> Result<(), String> {
    if !scope.may_commit() {
        return Err("提交被拒：当前会话没有共享区提交权限".to_string());
    }
    for p in paths.iter().chain(deletes.iter()) {
        if !scope.write_ok(p) {
            return Err(format!(
                "提交被拒（越界）：{} 不在允许提交的路径内（允许：{}）",
                p,
                scope.write_roots_listing()
            ));
        }
    }
    Ok(())
}

impl WorkHandler {
    /// 目的：按一席的沙箱事实造执行者（工作名、agent 实例名与共享区归属都从沙箱来）。
    pub fn new(
        versions: Arc<dyn dw::Versions + Send + Sync>,
        work: &str,
        agent: &str,
        scope: SharedScope,
    ) -> WorkHandler {
        WorkHandler {
            versions,
            work: work.to_string(),
            agent: agent.to_string(),
            scope,
        }
    }

    /// 目的：把工作副本的路径加入暂存区；写权限按提交权限同一道闸。
    fn add(&self, session: &str, args: &serde_json::Value) -> ToolOutcome {
        let paths = match dw::str_list(args, "paths") {
            Ok(p) => p,
            Err(e) => return outcome(false, e),
        };
        if let Err(e) = check_writable(&self.scope, &paths, &[]) {
            return outcome(false, e);
        }
        match self
            .versions
            .work_add(&self.work, &self.agent, session, &paths)
        {
            Ok(r) => outcome(true, dw::render_add(&r)),
            Err(e) => outcome(false, e),
        }
    }

    fn commit(&self, session: &str, line: u64, args: &serde_json::Value) -> ToolOutcome {
        if !self.scope.may_commit() {
            return outcome(false, "提交被拒：当前会话没有共享区提交权限".to_string());
        }
        let message = dw::str_arg(args, "message").unwrap_or_default();
        let req = CommitRequest {
            paths: Vec::new(),
            deletes: Vec::new(),
            message,
            time: crate::kernel::api::procs::unix_seconds(),
            line,
        };
        match self
            .versions
            .work_commit_staged(&self.work, &self.agent, session, &req)
        {
            Ok(r) => outcome(true, dw::render_commit(&r)),
            Err(e) => outcome(false, e),
        }
    }

    /// 目的：把已提交的改动推送进主线。
    /// 约束：推送写共享区，所以只过「共享区提交权限」这一道闸；逐条路径的写范围在 work_commit 已经卡过。
    fn push(&self, session: &str, agent: &str, line: u64, args: &serde_json::Value) -> ToolOutcome {
        if !self.scope.may_commit() {
            return outcome(false, "推送被拒：当前会话没有共享区提交权限".to_string());
        }
        let accept_main_loss = match dw::str_list(args, "accept_main_loss") {
            Ok(v) => v,
            Err(e) => return outcome(false, e),
        };
        let req = dw::PushRequest {
            message: String::new(),
            time: crate::kernel::api::procs::unix_seconds(),
            line,
            accept_main_loss,
        };
        match self
            .versions
            .work_push_branch(&self.work, agent, session, &req)
        {
            Ok(r) => outcome(true, dw::render_push(&r)),
            Err(e) => outcome(false, e),
        }
    }

    /// 目的：把会话相对同步基线的已提交净改动合成主线一个提交，并让两边完全同步。
    fn push_squash(&self, session: &str, args: &serde_json::Value) -> ToolOutcome {
        if !self.scope.may_commit() {
            return outcome(
                false,
                "squash 推送被拒：当前会话没有共享区提交权限".to_string(),
            );
        }
        let Some(message) = dw::str_arg(args, "message") else {
            return outcome(
                false,
                "work_push_squash 要给 message（新的提交说明）".to_string(),
            );
        };
        if message.trim().is_empty() {
            return outcome(false, "work_push_squash 的 message 不能为空".to_string());
        }
        let req = dw::SquashPushRequest {
            message,
            author: self.agent.clone(),
            time: crate::kernel::api::procs::unix_seconds(),
        };
        match self
            .versions
            .work_push_squash(&self.work, &self.agent, session, &req)
        {
            Ok(r) => outcome(true, dw::render_push_squash(&r)),
            Err(e) => outcome(false, e),
        }
    }

    /// 目的：读 / 改本工作的过滤名单 `.workignore`（内容面与检索面共用的唯一名单）。
    /// 约束：`list` 只要共享区读权限；`add` / `remove` 改的是「哪些文件算工作区内容」，按共享区提交权限收口。
    fn ignore(&self, args: &serde_json::Value) -> ToolOutcome {
        let op = dw::str_arg(args, "op").unwrap_or_else(|| "list".to_string());
        let patterns = match dw::str_list(args, "patterns") {
            Ok(p) => p,
            Err(e) => return outcome(false, e),
        };
        match op.as_str() {
            "list" => {
                if !self.scope.may_read() {
                    return outcome(false, "读取被拒：当前会话没有共享区读取权限".to_string());
                }
            }
            "add" | "remove" => {
                if !self.scope.may_commit() {
                    return outcome(
                        false,
                        "改过滤规则被拒：当前会话没有共享区提交权限".to_string(),
                    );
                }
            }
            other => {
                return outcome(
                    false,
                    format!("op 只认 list / add / remove，收到：{}", other),
                );
            }
        }
        match self.versions.work_ignore(&self.work, &op, &patterns) {
            Ok(r) => outcome(true, dw::render_ignore(&r)),
            Err(e) => outcome(false, e),
        }
    }

    /// 目的：只读三件套 + 差异的权限闸：共享区读权限。
    fn read_gate(&self) -> Option<ToolOutcome> {
        if self.scope.may_read() {
            None
        } else {
            Some(outcome(
                false,
                "读取被拒：当前会话没有共享区读取权限".to_string(),
            ))
        }
    }

    /// 目的：work_status——本席工作副本的四参照状态。
    fn status(&self, session: &str) -> ToolOutcome {
        if let Some(deny) = self.read_gate() {
            return deny;
        }
        match self.versions.work_status(&self.work, &self.agent, session) {
            Ok(r) => outcome(true, dw::render_status(&r)),
            Err(e) => outcome(false, e),
        }
    }

    /// 目的：work_log——主线提交历史（分页）。
    fn log(&self, args: &serde_json::Value) -> ToolOutcome {
        if let Some(deny) = self.read_gate() {
            return deny;
        }
        let limit = args.get("limit").and_then(|v| v.as_u64()).unwrap_or(20) as usize;
        let before = match dw::commit_id_arg(args, "before") {
            Ok(v) => v,
            Err(e) => return outcome(false, e),
        };
        match self.versions.work_log(&self.work, limit, before) {
            Ok(r) => outcome(true, dw::render_log(&r)),
            Err(e) => outcome(false, e),
        }
    }

    /// 目的：work_show——提交详情；带 path 时给该提交里这个文件的内容预览。
    fn show(&self, args: &serde_json::Value) -> ToolOutcome {
        if let Some(deny) = self.read_gate() {
            return deny;
        }
        let commit = match dw::commit_id_arg(args, "commit") {
            Ok(Some(v)) => v,
            Ok(None) => return outcome(false, "work_show 要给 commit（提交号）".to_string()),
            Err(e) => return outcome(false, e),
        };
        match dw::str_arg(args, "path") {
            Some(path) => match self.versions.work_commit_file(&self.work, commit, &path) {
                Ok(r) => outcome(true, dw::render_show_file(&r)),
                Err(e) => outcome(false, e),
            },
            None => match self.versions.work_commit_view(&self.work, commit) {
                Ok(r) => outcome(true, dw::render_show(&r)),
                Err(e) => outcome(false, e),
            },
        }
    }

    /// 目的：work_diff——四个范围的文件级差异。
    fn diff(&self, session: &str, args: &serde_json::Value) -> ToolOutcome {
        if let Some(deny) = self.read_gate() {
            return deny;
        }
        let scope = match dw::DiffScope::parse(
            &dw::str_arg(args, "scope").unwrap_or_else(|| "working".to_string()),
        ) {
            Ok(s) => s,
            Err(e) => return outcome(false, e),
        };
        let paths = match dw::str_list(args, "paths") {
            Ok(p) => p,
            Err(e) => return outcome(false, e),
        };
        let commit = match dw::commit_id_arg(args, "commit") {
            Ok(v) => v,
            Err(e) => return outcome(false, e),
        };
        let req = dw::DiffRequest {
            scope,
            paths,
            commit,
        };
        match self
            .versions
            .work_diff(&self.work, &self.agent, session, &req)
        {
            Ok(r) => outcome(true, dw::render_diff(&r)),
            Err(e) => outcome(false, e),
        }
    }

    /// 目的：work_pull——分支重放到最新主线，不发布；写权限按提交权限同一道闸。
    fn pull(&self, session: &str, line: u64) -> ToolOutcome {
        if !self.scope.may_commit() {
            return outcome(false, "拉取被拒：当前会话没有共享区提交权限".to_string());
        }
        let req = dw::PullRequest {
            message: String::new(),
            time: crate::kernel::api::procs::unix_seconds(),
            line,
        };
        match self
            .versions
            .work_pull_branch(&self.work, &self.agent, session, &req)
        {
            Ok(r) => outcome(true, dw::render_pull(&r)),
            Err(e) => outcome(false, e),
        }
    }

    /// 目的：work_sync——采纳外部改动成主线提交；写权限按提交权限同一道闸。
    fn sync(&self, args: &serde_json::Value) -> ToolOutcome {
        if !self.scope.may_commit() {
            return outcome(false, "采纳被拒：当前会话没有共享区提交权限".to_string());
        }
        let paths = match dw::str_list(args, "paths") {
            Ok(p) => p,
            Err(e) => return outcome(false, e),
        };
        match self.versions.work_sync(
            &self.work,
            &paths,
            crate::kernel::api::procs::unix_seconds(),
        ) {
            Ok(r) => outcome(true, dw::render_sync(&r)),
            Err(e) => outcome(false, e),
        }
    }

    /// 目的：work_restore——按路径丢弃工作副本未提交改动；写权限按提交权限同一道闸。
    fn restore(&self, session: &str, args: &serde_json::Value) -> ToolOutcome {
        if !self.scope.may_commit() {
            return outcome(false, "恢复被拒：当前会话没有共享区提交权限".to_string());
        }
        let paths = match dw::str_list(args, "paths") {
            Ok(p) => p,
            Err(e) => return outcome(false, e),
        };
        match self
            .versions
            .work_restore(&self.work, &self.agent, session, &paths)
        {
            Ok(r) => outcome(true, dw::render_restore(&r)),
            Err(e) => outcome(false, e),
        }
    }
}

fn outcome(ok: bool, output: String) -> ToolOutcome {
    ToolOutcome::new(ok, output)
}

/// 目的：本席要装的工作区工具执行者——本席的面没发任何 `work_*` 就一个都不装。
/// 参数：versions = 版本库用例面；sb = 这一席的沙箱；allowed = 本席的面发放的工具 id。
pub fn work_handlers(
    versions: &Arc<dyn dw::Versions + Send + Sync>,
    sb: &Bench,
    allowed: &[String],
) -> Vec<Arc<dyn ToolHandler>> {
    if !allowed.iter().any(|t| dw::is_work_tool(t)) {
        return Vec::new();
    }
    vec![Arc::new(WorkHandler::new(
        Arc::clone(versions),
        &sb.work_name,
        &sb.agent,
        sb.scope.clone(),
    ))]
}
impl ToolHandler for WorkHandler {
    fn owns(&self, name: &str) -> bool {
        dw::is_work_tool(name)
    }

    fn run(
        &self,
        ctx: &crate::units::pure::exec_model::api::ToolCtx,
        name: &str,
        args_json: &str,
    ) -> ToolOutcome {
        let args: serde_json::Value = match serde_json::from_str(args_json) {
            Ok(v) => v,
            Err(e) => return outcome(false, format!("参数不是合法 JSON：{}", e)),
        };
        match name {
            dw::ADD => self.add(ctx.session, &args),
            dw::COMMIT => self.commit(ctx.session, ctx.line, &args),
            dw::PUSH => self.push(ctx.session, ctx.agent, ctx.line, &args),
            dw::PUSH_SQUASH => self.push_squash(ctx.session, &args),
            dw::IGNORE => self.ignore(&args),
            dw::STATUS => self.status(ctx.session),
            dw::LOG => self.log(&args),
            dw::SHOW => self.show(&args),
            dw::DIFF => self.diff(ctx.session, &args),
            dw::PULL => self.pull(ctx.session, ctx.line),
            dw::SYNC => self.sync(&args),
            dw::RESTORE => self.restore(ctx.session, &args),
            other => outcome(false, format!("未知的工作区工具：{}", other)),
        }
    }
}
