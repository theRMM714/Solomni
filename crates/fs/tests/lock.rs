//! 目的：文件锁协议的集成测试：真文件、真句柄、真超时（用真实文件系统）。
//! 管：只覆盖 `solomni_fs::lock` 的公开契约与报错文案；夹具在 `crates/fs/tests/support/fixture.rs`。
//! 不管：调用方怎么用这把锁（在各自的服务里）。
//! 联动：经 `solomni_fs::lock` 公开面驱动；`cargo test -p solomni-fs` 自动发现。

#[path = "support/fixture.rs"]
mod support;

use solomni_fs::lock::{held, lock_within, try_lock};
use std::time::Duration;

/// 目的：拿到锁后第二次获取在等待上限内如实超时；放掉第一把后又能拿到。
#[test]
fn a_held_lock_times_out_and_is_free_after_release() {
    let dir = support::scratch("lock-within");
    let path = dir.join("guard.lock");
    let first = lock_within(&path, Duration::from_millis(200), "台账").expect("首把锁");
    let err = lock_within(&path, Duration::from_millis(120), "台账").expect_err("第二把应当是超时");
    assert!(err.contains("台账"), "报错带主语：{}", err);
    assert!(err.contains("等待超时"), "报错说明等不到：{}", err);
    drop(first);
    let again = lock_within(&path, Duration::from_millis(200), "台账").expect("放掉后可再拿");
    drop(again);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 目的：`try_lock` 不等——别人持着立刻拿 None；`held` 只问不拿，且不为缺席的锁建文件。
#[test]
fn try_lock_answers_at_once_and_held_leaves_no_trace() {
    let dir = support::scratch("lock-try");
    let path = dir.join("guard.lock");
    assert!(
        !held(&path, "构建缓存卷").expect("问缺席的锁"),
        "锁文件不存在不算被持有"
    );
    assert!(!path.exists(), "只问不该建出锁文件");

    let first = try_lock(&path, "构建缓存卷")
        .expect("要能问")
        .expect("首把锁");
    assert!(held(&path, "构建缓存卷").expect("问在场的锁"), "有人持着");
    assert!(
        try_lock(&path, "构建缓存卷").expect("要能问").is_none(),
        "第二把立刻拿不到，不等待"
    );
    drop(first);
    assert!(
        !held(&path, "构建缓存卷").expect("问放掉的锁"),
        "放掉后没人持"
    );
    assert!(path.exists(), "问与拿都不删锁文件");

    std::fs::write(&path, "pid 999999 at dead").expect("写残锁");
    assert!(
        !held(&path, "构建缓存卷").expect("问残锁"),
        "残留的锁文件不算被持有"
    );
    drop(
        try_lock(&path, "构建缓存卷")
            .expect("要能问")
            .expect("残锁不该阻塞"),
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// 目的：锁文件所在的目录还不存在时，**拿**锁要把它建出来——首次使用不能被报成"锁打不开"。
/// 约束：`held` 仍然只问不建（上一条用例钉着这条边界）。
#[test]
fn taking_a_lock_creates_its_missing_directory() {
    let dir = support::scratch("lock-missing-dir");
    let nested = dir.join("build-cache").join("debian-13.lock");
    let first = try_lock(&nested, "构建缓存卷")
        .expect("目录不在也要能拿锁")
        .expect("没人持着");
    assert!(
        nested.parent().expect("锁名之上还有目录").is_dir(),
        "拿锁顺手建出目录"
    );
    drop(first);
    let waited = lock_within(&nested, Duration::from_millis(200), "构建缓存卷")
        .expect("等锁这条路也要建目录");
    drop(waited);
    let _ = std::fs::remove_dir_all(&dir);
}
