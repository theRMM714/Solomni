//! 目的：版本化受控端点在真实后端上的边界用例。
//! 管：`ScopedBackend` 拒绝未提供的操作，并按共享区权限拒绝读 / 提交 / 写。
//! 不管：路径与大小纯规则（在 `versions/service.rs` 的内联用例）。
//! 联动：`src/units/business/versions/service.rs`；隔离根 `tests::scratch`。

use crate::tests::scratch;
use crate::units::business::versions::service::ScopedBackend;
use crate::units::pure::permission::api::{ScopeMode, SharedScope};
use solomni_work::Backend;
use solomni_work::api as wa;
use std::path::PathBuf;
use std::sync::Arc;

fn scoped(scope: SharedScope) -> ScopedBackend {
    let state = scratch("versions-service-scoped");
    ScopedBackend {
        inner: Arc::new(solomni_work::LocalBackend::with_state_root(state)),
        scope,
    }
}

#[test]
fn scoped_backend_rejects_stubs_and_closed_scope_writes() {
    let p = PathBuf::from("missing-scoped-home");
    let all = scoped(SharedScope::default());
    assert!(
        all.fork_from(&p, &p, &p, 1)
            .unwrap_err()
            .contains("不提供 fork_from")
    );
    assert!(
        all.import_root(&p, 0)
            .unwrap_err()
            .contains("不提供 import_root")
    );
    assert!(all.restore(&p, &[]).is_err());
    assert!(all.ignore(&p, "list", &[]).is_err());
    assert!(all.recover(&p).is_err());
    assert!(
        all.commit_working(&p, &[], &[], &wa::CommitRequest::default())
            .unwrap_err()
            .contains("显式路径")
    );
    let err = all
        .commit_working(&p, &[], &["x".to_string()], &wa::CommitRequest::default())
        .unwrap_err();
    assert!(
        !err.contains("显式路径"),
        "有 deletes 就不该被空路径短路：{err}"
    );

    let no_commit = scoped(SharedScope {
        write: ScopeMode::None,
        ..Default::default()
    });
    assert!(
        no_commit
            .require_commit("提交")
            .unwrap_err()
            .contains("提交被拒")
    );
    let no_read = scoped(SharedScope {
        read: ScopeMode::None,
        ..Default::default()
    });
    assert!(
        no_read
            .ignore(&p, "list", &[])
            .unwrap_err()
            .contains("读取被拒")
    );
}
