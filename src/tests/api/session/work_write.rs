//! 目的：人的写版本动作的线程与占位回归——核心只做短状态转换，版本 IO 在调用线程。
//! 管：`human_work_write_runs_off_core_and_holds_generation` 与阻塞替身 `BlockingWorkOps`。
//! 不管：版本库内部提交语义（见 `src/tests/workspace/work/`）、文件工具路径（见 `detail/shell_control.rs`）。
//! 联动：`src/units/business/runtime/service/action.rs` 的全部 `work_*` 写分支。

use crate::presentation::faces::Faces;
use crate::tests::doubles::module_of;
use crate::tests::single_work;
use crate::units::business::runtime::api::{Caller, CommandCall};
use crate::units::business::session_ops::api::{WorkOps, WorkWriteTarget};
use crate::units::business::turn::turn::api::Output;
use std::sync::Arc;
use std::time::Duration;
/// 目的：人的写版本动作在调用线程做版本 IO，核心只做占位；阻塞期间核心仍能应答，且生成被拒绝。
#[test]
fn human_work_write_runs_off_core_and_holds_generation() {
    let core = crate::tests::doubles::core_with_gateway_fs(
        vec![module_of("a")],
        crate::tests::doubles::ScriptGateway::new(std::collections::BTreeMap::new(), vec![]),
    );
    let inner = core.work_ops.clone();
    let (entered_tx, entered_rx) = std::sync::mpsc::channel();
    let (release_tx, release_rx) = std::sync::mpsc::channel();
    let blocking = Arc::new(BlockingWorkOps::new(inner, entered_tx, release_rx));
    let core = crate::tests::doubles::core_with_work_ops(core, blocking);
    let handle = crate::units::business::runtime::api::Handle::spawn(core).expect("起核心线程");
    let faces = Faces::from_handle(&handle);
    let sid = faces
        .session_ops
        .create_work(single_work("w-write", &["a"]))
        .expect("建会话")
        .0
        .sid;

    let writer = {
        let faces = faces.clone();
        let sid = sid.clone();
        std::thread::spawn(move || {
            faces.commands.execute(CommandCall {
                id: "work_add".to_string(),
                args: serde_json::json!({ "session_id": sid, "paths": ["a.txt"] }),
                caller: Caller::User,
                out: Output::Final,
            })
        })
    };
    entered_rx
        .recv_timeout(Duration::from_secs(2))
        .expect("work_add 应进入调用线程的版本 IO");

    // 版本 IO 阻塞期间，核心队列仍能响应别的命令。
    assert!(
        faces.session_ops.exists(&sid).expect("核心线程仍可应答"),
        "会话应存在"
    );
    // 核心侧占位生效：这棵树上的生成不能插入正在进行的版本写入。
    let err = faces
        .turn
        .say(&sid, "做一下", Output::Final)
        .expect_err("占位期间应拒绝生成");
    assert!(err.contains("工作台版本写入"), "{err}");

    let _ = release_tx.send(());
    assert!(
        writer.join().expect("写线程不崩").is_err(),
        "替身按预期返回失败"
    );
    // 占位已释放：同一个会话可以重新开始生成。
    faces
        .turn
        .say(&sid, "做一下", Output::Final)
        .expect("释放占位后可继续生成");
}

/// 目的：测试替身——委托真实工作台 IO，只在 `work_add` 进入时阻塞并等测试放行。
struct BlockingWorkOps {
    inner: Arc<dyn WorkOps>,
    entered: std::sync::Mutex<Option<std::sync::mpsc::Sender<()>>>,
    release: std::sync::Mutex<std::sync::mpsc::Receiver<()>>,
}

impl BlockingWorkOps {
    fn new(
        inner: Arc<dyn WorkOps>,
        entered: std::sync::mpsc::Sender<()>,
        release: std::sync::mpsc::Receiver<()>,
    ) -> BlockingWorkOps {
        BlockingWorkOps {
            inner,
            entered: std::sync::Mutex::new(Some(entered)),
            release: std::sync::Mutex::new(release),
        }
    }
}

impl WorkOps for BlockingWorkOps {
    fn work_cli(
        &self,
        work: &str,
        agent: &str,
        scope: &crate::units::pure::permission::api::SharedScope,
        args: &[String],
    ) -> Result<solomni_work::api::CliOutcome, String> {
        self.inner.work_cli(work, agent, scope, args)
    }

    fn work_log(
        &self,
        sid: &str,
        limit: usize,
        before: Option<u64>,
    ) -> Result<crate::units::business::versions::api::WorkLog, String> {
        self.inner.work_log(sid, limit, before)
    }

    fn work_history_targets(
        &self,
        sid: &str,
    ) -> Result<Vec<crate::units::business::versions::api::WorkHistoryTarget>, String> {
        self.inner.work_history_targets(sid)
    }

    fn work_history_page(
        &self,
        sid: &str,
        target: &str,
        page: usize,
        page_size: usize,
        view: Option<&str>,
    ) -> Result<crate::units::business::versions::api::WorkHistoryPage, String> {
        self.inner
            .work_history_page(sid, target, page, page_size, view)
    }

    fn work_commit_view(
        &self,
        sid: &str,
        commit: u64,
    ) -> Result<crate::units::business::versions::api::CommitDetail, String> {
        self.inner.work_commit_view(sid, commit)
    }

    fn work_commit_file(
        &self,
        sid: &str,
        commit: u64,
        path: &str,
    ) -> Result<crate::units::business::versions::api::CommitFileView, String> {
        self.inner.work_commit_file(sid, commit, path)
    }

    fn work_status(
        &self,
        sid: &str,
        agent: Option<&str>,
    ) -> Result<crate::units::business::versions::api::WorkStatus, String> {
        self.inner.work_status(sid, agent)
    }

    fn work_diff(
        &self,
        sid: &str,
        agent: Option<&str>,
        req: &crate::units::business::versions::api::DiffRequest,
    ) -> Result<crate::units::business::versions::api::DiffReport, String> {
        self.inner.work_diff(sid, agent, req)
    }

    fn work_write_target(&self, sid: &str, agent: Option<&str>) -> Result<WorkWriteTarget, String> {
        self.inner.work_write_target(sid, agent)
    }

    fn work_subtree_sids(&self, root: &str) -> Vec<String> {
        self.inner.work_subtree_sids(root)
    }

    fn work_add(
        &self,
        _target: &WorkWriteTarget,
        _paths: &[String],
    ) -> Result<crate::units::business::versions::api::AddReport, String> {
        if let Some(tx) = self
            .entered
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
        {
            let _ = tx.send(());
        }
        let _ = self
            .release
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .recv_timeout(Duration::from_secs(5));
        Err("模拟版本写入结束".to_string())
    }

    fn work_commit_staged(
        &self,
        target: &WorkWriteTarget,
        message: &str,
    ) -> Result<crate::units::business::versions::api::CommitReport, String> {
        self.inner.work_commit_staged(target, message)
    }

    fn work_push_branch(
        &self,
        target: &WorkWriteTarget,
        accept_main_loss: &[String],
    ) -> Result<crate::units::business::versions::api::PushReport, String> {
        self.inner.work_push_branch(target, accept_main_loss)
    }

    fn work_pull(
        &self,
        target: &WorkWriteTarget,
    ) -> Result<crate::units::business::versions::api::PullReport, String> {
        self.inner.work_pull(target)
    }

    fn work_sync(
        &self,
        target: &WorkWriteTarget,
        paths: &[String],
    ) -> Result<crate::units::business::versions::api::SyncReport, String> {
        self.inner.work_sync(target, paths)
    }

    fn work_restore(
        &self,
        target: &WorkWriteTarget,
        paths: &[String],
    ) -> Result<crate::units::business::versions::api::RestoreReport, String> {
        self.inner.work_restore(target, paths)
    }

    fn work_ignore(
        &self,
        target: &WorkWriteTarget,
        op: &str,
        patterns: &[String],
    ) -> Result<crate::units::business::versions::api::IgnoreReport, String> {
        self.inner.work_ignore(target, op, patterns)
    }

    fn work_history_squash(
        &self,
        work: &str,
        req: &crate::units::business::versions::api::HistorySquashRequest,
    ) -> Result<crate::units::business::versions::api::HistorySquashReport, String> {
        self.inner.work_history_squash(work, req)
    }

    fn work_artifact_index(&self, sid: &str) -> Result<Vec<String>, String> {
        self.inner.work_artifact_index(sid)
    }
}
