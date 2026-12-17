//! 目的：本族测试的装配辅助。
//! 管：工作区夹具、请求构造、路径取用。
//! 不管：任何断言。
//! 联动：`src/tests/builders/`。

use super::super::prelude::*;

/// 目的：测试里的"工作区面"= 布局 + 版本两面的对（见 `TestWork`）：用例一处调两边，装配点各取一面。
pub(crate) type WorkFace = crate::tests::doubles::TestWork;

/// 目的：装配一个只用内存端口的工作区入站面（版本面不碰盘，只给布局用例）。
pub(crate) fn work_ws() -> (WorkFace, Arc<InMemoryWorkspace>) {
    let dirs = Arc::new(InMemoryWorkspace::new());
    let ws = test_workspace(dirs.clone());
    (ws, dirs)
}

pub(crate) fn commit_req(
    paths: &[&str],
    deletes: &[&str],
    message: &str,
    time: i64,
) -> crate::units::business::versions::api::CommitRequest {
    crate::units::business::versions::api::CommitRequest {
        paths: paths.iter().map(|s| s.to_string()).collect(),
        deletes: deletes.iter().map(|s| s.to_string()).collect(),
        message: message.to_string(),
        time,
        line: 0,
    }
}

pub(crate) use crate::tests::doubles::assembly::{RealWork, real_work, real_work_limited};
