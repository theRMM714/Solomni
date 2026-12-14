//! 目的：上下文门禁的会话侧判定——只认当前版本的观察；compaction 后失效；新文件不拦。
//! 管：未观察/过期拒绝、全文覆盖并集、压缩后失效。
//! 不管：提交与历史（`work/commit.rs`）、推送与差异（`work/push.rs`）；内容过期判定在 `context` 域。
//! 联动：`docs/session/session-model.md`。

use crate::tests::prelude::*;
use crate::tests::workspace::support::*;
use crate::units::business::workbench::api::BenchLayout;

/// 目的：门禁快照只回答三件事——是否受管、基线版本、当前版本。
#[test]
pub(crate) fn work_gate_info_distinguishes_tracked_base_and_current() {
    use crate::kernel::api::hash::content_hash;
    let (ws, _dirs, store) = work_ws();
    ws.ensure_layout("w", &["a".to_string()], BenchLayout::store())
        .unwrap();
    ws.work_commit_user("w", "base.md", b"base\n", 1, 0)
        .unwrap();
    let base_hash = content_hash(b"base\n");
    let info = |path: &str| {
        ws.work_gate_info("w", "a", &[path.to_string()])
            .unwrap()
            .into_iter()
            .next()
            .unwrap()
    };

    // 主线有、沙箱还没有：受管，当前内容不存在（写之前得先 work_pull）。
    let it = info("base.md");
    assert!(it.tracked);
    assert_eq!(
        it.base.as_ref().map(|f| f.hash.clone()),
        Some(base_hash.clone())
    );
    assert!(it.current.is_none());

    // 拉进沙箱后：当前版本就是主线这一版。
    ws.work_pull("w", "a", &["base.md".to_string()]).unwrap();
    let it = info("base.md");
    assert_eq!(it.current.as_ref().map(|f| f.hash.clone()), Some(base_hash));

    // 沙箱里新建但还没提交：当前存在、不受管。
    let sb = sandbox_of(&ws, "w", "a");
    store.write_under(&sb, "draft.md", b"draft\n").unwrap();
    let it = info("draft.md");
    assert!(!it.tracked);
    assert!(it.current.is_some());
    assert!(it.base.is_none());

    // 自动存档只进 agent 的存档线，不算受管：下次写同一个 scratch 文件不受门禁拦。
    ws.work_commit_auto("w", "a", "s", &commit_req(&["draft.md"], &[], "草稿", 2))
        .unwrap()
        .expect("应当记一次存档");
    let it = info("draft.md");
    assert!(!it.tracked, "存档线不是发布线，不应把 scratch 变成受管");
    assert!(it.base.is_none());

    // 显式提交进工作线后才受管，基线取工作线这一版。
    ws.work_commit("w", "a", "s", &commit_req(&["draft.md"], &[], "草稿", 3))
        .unwrap();
    let it = info("draft.md");
    assert!(it.tracked);
    assert_eq!(
        it.base.as_ref().map(|f| f.hash.clone()),
        Some(content_hash(b"draft\n"))
    );
    assert_eq!(
        it.current.as_ref().map(|f| f.hash.clone()),
        Some(content_hash(b"draft\n"))
    );
}

/// 目的：会话门禁只认当前版本的观察；新文件不拦，旧版本的观察按过期拒。
#[test]
pub(crate) fn session_gate_rejects_unobserved_and_stale_current_versions() {
    use crate::kernel::api::hash::content_hash;
    use crate::units::business::tools::api::{
        Coverage, LineRange, ObservationFact, ObservationSource,
    };
    use crate::units::business::workbench::api::{GateFault, Need, VersionRef};

    let version = content_hash(b"one\ntwo\n");
    let fact = |version: String, coverage: Coverage| ObservationFact {
        schema: crate::units::business::tools::api::OBSERVATION_FORMAT,
        reply: 1,
        path: "base.md".to_string(),
        worktree: "a".to_string(),
        version,
        coverage,
        total_lines: 2,
        source: ObservationSource::Read,
        read_window: None,
    };
    let current = VersionRef {
        hash: version.clone(),
        size: None,
    };
    let check =
        |facts: &[ObservationFact], path: &str, need: Need, current: Option<&VersionRef>| {
            let gate = test_gate(facts);
            gate.check(path, "a", need, current)
        };

    assert_eq!(
        check(&[], "base.md", Need::Observed, None),
        Ok(()),
        "文件不存在：新建不受门禁限制"
    );
    assert_eq!(
        check(&[], "base.md", Need::Observed, Some(&current)),
        Err(GateFault::NotObserved)
    );
    let full = [fact(version.clone(), Coverage::Full)];
    assert_eq!(check(&full, "base.md", Need::Full, Some(&current)), Ok(()));
    let partial = [fact(
        version.clone(),
        Coverage::Ranges(vec![LineRange::new(1, 1)]),
    )];
    assert_eq!(
        check(&partial, "base.md", Need::Full, Some(&current)),
        Err(GateFault::NotFull { total: 2 })
    );
    assert_eq!(
        check(&partial, "base.md", Need::Observed, Some(&current)),
        Ok(())
    );
    let stale = [fact(content_hash(b"older\n"), Coverage::Full)];
    assert!(matches!(
        check(&stale, "base.md", Need::Observed, Some(&current)),
        Err(GateFault::Stale { .. })
    ));
    let mut legacy = fact(version.clone(), Coverage::Full);
    legacy.schema = 0;
    assert_eq!(
        check(&[legacy], "base.md", Need::Observed, Some(&current)),
        Err(GateFault::NotObserved),
        "格式版本不认的事实要降级为没有观察"
    );
    assert_eq!(
        check(&[], "scratch.md", Need::Full, None),
        Ok(()),
        "新建文件不受门禁限制"
    );

    // 同一版本多次分段读：并集覆盖全文就等价于完整读。
    let split = [
        fact(
            version.clone(),
            Coverage::Ranges(vec![LineRange::new(1, 1)]),
        ),
        fact(
            version.clone(),
            Coverage::Ranges(vec![LineRange::new(2, 2)]),
        ),
    ];
    assert_eq!(check(&split, "base.md", Need::Full, Some(&current)), Ok(()));
    let gap = [
        fact(
            version.clone(),
            Coverage::Ranges(vec![LineRange::new(1, 1)]),
        ),
        fact(
            version.clone(),
            Coverage::Ranges(vec![LineRange::new(1, 1)]),
        ),
    ];
    assert_eq!(
        check(&gap, "base.md", Need::Full, Some(&current)),
        Err(GateFault::NotFull { total: 2 }),
        "重复读同一段补不上缺口"
    );

    // 读完全文后 edit 只改了第 2 行：新版本的观察只有第 2 行，write 仍被拒。
    let edited_version = content_hash(b"one\nTWO\n");
    let after_edit = [
        fact(version.clone(), Coverage::Full),
        fact(
            edited_version.clone(),
            Coverage::Ranges(vec![LineRange::new(2, 2)]),
        ),
    ];
    let edited = VersionRef {
        hash: edited_version,
        size: None,
    };
    let gate = test_gate(&after_edit);
    assert_eq!(
        gate.check("base.md", "a", Need::Full, Some(&edited)),
        Err(GateFault::NotFull { total: 2 }),
        "edit 记的是改动行，不是全文"
    );
    assert_eq!(
        gate.check("base.md", "a", Need::Observed, Some(&edited)),
        Ok(()),
        "后续 edit / patch Update 只需观察过新版本"
    );
}

/// 目的：压缩把读过的工具行移出上下文后，那条观察不再授权后一轮的写。
#[test]
pub(crate) fn compaction_drops_read_authorization() {
    use crate::kernel::api::hash::content_hash;
    use crate::units::business::tools::api::{
        Coverage, ObservationFact, ObservationSource, Observations,
    };
    use crate::units::business::workbench::api::{GateFault, Need, VersionRef};

    let version = content_hash(b"one\ntwo\n");
    let fact = ObservationFact {
        schema: crate::units::business::tools::api::OBSERVATION_FORMAT,
        reply: 10,
        path: "base.md".to_string(),
        worktree: "a".to_string(),
        version: version.clone(),
        coverage: Coverage::Full,
        total_lines: 2,
        source: ObservationSource::Read,
        read_window: None,
    };
    let mut obs = Observations::default();
    obs.set_reply(10);
    obs.note_fact(fact);
    obs.retain_from(11);
    assert!(obs.facts().is_empty(), "压缩点之前的读要一并丢掉");
    let gate = test_gate(obs.facts());
    let current = VersionRef {
        hash: version,
        size: None,
    };
    assert_eq!(
        gate.check("base.md", "a", Need::Full, Some(&current)),
        Err(GateFault::NotObserved),
        "上下文里已经没有那段读了，不能凭历史授权覆盖"
    );
}
