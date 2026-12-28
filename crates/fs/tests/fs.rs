//! 目的：文件事务的集成契约——同键互斥、旧版本比对、全落或全不落、越界判定（用真实文件系统）。
//! 管：只覆盖 `solomni_fs::fs` 的公开契约与报错文案；夹具在 `crates/fs/tests/support/fixture.rs`。
//! 不管：准不准写、写什么内容（由调用方决定）。
//! 联动：经 `solomni_fs::fs` 公开面驱动；`cargo test -p solomni-fs` 自动发现。

#[path = "support/fixture.rs"]
mod support;

use solomni_fs::fs::{
    Expect, FS_DUPLICATE_PATH, FS_IO, FS_LOCKED, FS_OUTSIDE, FS_STALE, LockSpace, remove_tree,
    transact_with, within, write,
};
use std::path::Path;
use std::time::Duration;

/// 目的：建一条测试用软链；Unix 上用 std 真建，其它平台如实返回 Unsupported。
#[cfg(unix)]
fn symlink(target: &str, link: &Path) -> std::io::Result<()> {
    std::os::unix::fs::symlink(target, link)
}

/// 目的：建一条测试用软链；Unix 上用 std 真建，其它平台如实返回 Unsupported。
#[cfg(not(unix))]
fn symlink(_target: &str, _link: &Path) -> std::io::Result<()> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "本平台不支持软链",
    ))
}

/// 目的：期望的旧版本对不上就不写盘，磁盘上仍是上一版。
#[test]
fn a_stale_expect_never_lands() {
    let dir = support::scratch("fs-stale");
    let path = dir.join("note.txt");
    let first = write(None, &path, b"a", Expect::Any).expect("首次写");
    let err = write(None, &path, b"b", Expect::Version("deadbeef".to_string()))
        .expect_err("旧版本不符应当不写");
    assert_eq!(err.code, FS_STALE);
    assert!(
        err.message.contains("又被改动过"),
        "报错说清原因：{}",
        err.message
    );
    assert_eq!(std::fs::read_to_string(&path).expect("读回"), "a");
    write(None, &path, b"b", Expect::Version(first)).expect("版本对上才写");
    assert_eq!(std::fs::read_to_string(&path).expect("读回"), "b");
    let _ = remove_tree(&dir);
}

/// 目的：同一路径的第二笔写在等待上限内如实超时；放掉第一笔后能接着写。
#[test]
fn a_second_writer_on_the_same_path_waits_then_gives_up() {
    let dir = support::scratch("fs-mutex");
    let path = dir.join("held.txt");
    let space = LockSpace::new(dir.join("locks")).with_wait(Duration::from_millis(60));
    let (held, waiting) = std::sync::mpsc::channel::<()>();
    let (release, hold) = std::sync::mpsc::channel::<()>();
    let worker = {
        let path = path.clone();
        let space = space.clone();
        std::thread::spawn(move || {
            write(Some(&space), &path, b"first", Expect::Any).expect("持锁方写");
            transact_with(Some(&space), &[path.as_path()], "测试持锁", |_tx| {
                held.send(()).expect("通知持锁");
                hold.recv().expect("等放锁");
                Ok(())
            })
            .expect("持锁段");
        })
    };
    waiting.recv().expect("等持锁");
    let err = write(Some(&space), &path, b"second", Expect::Any).expect_err("被占住应当等不到锁");
    assert_eq!(err.code, FS_LOCKED);
    assert!(
        err.message.contains("占用"),
        "报错说清等不到：{}",
        err.message
    );
    assert_eq!(std::fs::read_to_string(&path).expect("读回"), "first");
    release.send(()).expect("放锁");
    worker.join().expect("持锁线程");
    write(Some(&space), &path, b"second", Expect::Any).expect("放掉后能写");
    assert_eq!(std::fs::read_to_string(&path).expect("读回"), "second");
    let _ = remove_tree(&dir);
}

/// 目的：一笔多路径改动里有一条没做成，已经发布的那些也要回到原样。
#[test]
fn a_batch_that_fails_partway_leaves_every_path_as_it_was() {
    let dir = support::scratch("fs-batch");
    let good = dir.join("aaa.txt");
    let wall = dir.join("bbb");
    std::fs::write(&good, "old").expect("铺旧内容");
    std::fs::create_dir_all(&wall).expect("铺一堵墙");
    let err = transact_with(None, &[good.as_path(), wall.as_path()], "批量写", |tx| {
        tx.stage(&good, Some(b"new"), Expect::Any)?;
        tx.stage(&wall, Some(b"boom"), Expect::Any)?;
        tx.commit()
    })
    .expect_err("写到目录上应当失败");
    assert_eq!(err.code, FS_IO);
    assert_eq!(
        std::fs::read_to_string(&good).expect("读回"),
        "old",
        "已经发布的那条要撤回"
    );
    assert!(wall.is_dir(), "墙没被换掉");
    let _ = remove_tree(&dir);
}

/// 目的：同一笔事务里同一路径出现两次直接拒绝，不猜他要哪一条。
#[test]
fn one_batch_names_a_path_once() {
    let dir = support::scratch("fs-dup");
    let path = dir.join("same.txt");
    let err = transact_with(None, &[path.as_path(), path.as_path()], "重复", |_tx| {
        Ok(())
    })
    .expect_err("同一路径两次应当拒绝");
    assert_eq!(err.code, FS_DUPLICATE_PATH);
    let _ = remove_tree(&dir);
}

/// 目的：悬空软链指向的路径不算在根内（越界判定不跟随到"不存在"）。
#[test]
fn a_dangling_link_is_not_inside_the_root() {
    let dir = support::scratch("fs-dangling");
    let root = dir.join("root");
    std::fs::create_dir_all(&root).expect("铺根");
    let link = root.join("escape");
    if symlink("../../nowhere", &link).is_err() {
        let _ = remove_tree(&dir);
        return;
    }
    let err = within(&root, &link.join("child.txt")).expect_err("悬空软链不算根内");
    assert_eq!(err.code, FS_OUTSIDE);
    within(&root, &root.join("plain.txt")).expect("根内正常路径");
    let _ = remove_tree(&dir);
}

/// 目的：根还没建出来时也要能写进去并且照样判越界（留档备份目录是第一次写才出现的）。
/// 约束：越界仍给 FS_OUTSIDE，不因为根不存在就把一切当成不可达。
#[test]
fn a_root_that_does_not_exist_yet_is_still_a_boundary() {
    let dir = support::scratch("fs-missing-root");
    let root = dir.join("lost").join("agent");
    assert!(!root.exists(), "这根还没建出来");
    let target = root.join("note.txt");
    within(&root, &target).expect("根不存在也算目标在根内");
    write(None, &target, b"hi", Expect::Any).expect("写进去顺带把根建出来");
    assert_eq!(std::fs::read_to_string(&target).expect("读回"), "hi");
    let outside = dir.join("elsewhere.txt");
    let err = within(&root, &outside).expect_err("根外的路径仍要挡");
    assert_eq!(err.code, FS_OUTSIDE);
    let _ = remove_tree(&dir);
}
