//! 目的：并发准入的契约用例：排队、车道让位、owner 预算、取消、热更新与回环拒绝。
//! 管：只覆盖本模块的公开契约与拒绝文案；闸与线程都在本文件内。
//! 不管：配额从哪来、界面怎么显示（在设置与呈现层）。
//! 联动：与 `src/kernel/detail/io/admit.rs` 同模块，`#[cfg(test)] mod tests;` 指到这里。

use super::*;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Duration;

fn wait_ms(ms: u64) -> Wait<'static> {
    Wait::new(Duration::from_millis(ms))
}

fn refused(result: Result<Permit, LimitError>) -> LimitError {
    match result {
        Ok(_) => panic!("应当被拒绝"),
        Err(error) => error,
    }
}

fn refused_loop(result: Result<LoopGuard, LimitError>) -> LimitError {
    match result {
        Ok(_) => panic!("应当被拒绝"),
        Err(error) => error,
    }
}

#[test]
fn a_third_request_waits_for_a_free_slot() {
    let admission = Arc::new(Admission::new(Limits {
        outbound: 2,
        ..Limits::default()
    }));
    let first = admission
        .acquire_outbound(Lane::Interactive, "llm:a", &wait_ms(1_000))
        .ok()
        .expect("第一个名额");
    let second = admission
        .acquire_outbound(Lane::Interactive, "llm:b", &wait_ms(1_000))
        .ok()
        .expect("第二个名额");

    let (ready_tx, ready_rx) = mpsc::channel();
    let (release_tx, release_rx) = mpsc::channel();
    let worker = Arc::clone(&admission);
    let handle = thread::spawn(move || {
        let permit = worker
            .acquire_outbound(Lane::Interactive, "llm:c", &wait_ms(3_000))
            .ok()
            .expect("第三个名额");
        ready_tx.send(permit.lane()).expect("回报车道");
        release_rx.recv().expect("等待放行");
        drop(permit);
    });

    assert!(
        ready_rx.recv_timeout(Duration::from_millis(100)).is_err(),
        "满额时第三个请求必须排队"
    );
    drop(first);
    assert_eq!(
        ready_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("释放后放行"),
        Lane::Interactive
    );
    drop(second);
    release_tx.send(()).expect("放行");
    handle.join().expect("等待线程退出");
}

#[test]
fn background_yields_to_a_queued_interactive_request() {
    let admission = Arc::new(Admission::new(Limits {
        outbound: 1,
        outbound_background: 1,
        ..Limits::default()
    }));
    let background = admission
        .acquire_outbound(Lane::Background, "provision", &wait_ms(1_000))
        .ok()
        .expect("后台占住唯一名额");

    let (bg_tx, bg_rx) = mpsc::channel();
    let bg_worker = Arc::clone(&admission);
    let bg_handle = thread::spawn(move || {
        let lane = bg_worker
            .acquire_outbound(Lane::Background, "provision", &wait_ms(3_000))
            .ok()
            .expect("后台第二个名额")
            .lane();
        bg_tx.send(lane).expect("回报后台");
    });

    let (fg_tx, fg_rx) = mpsc::channel();
    let (fg_release_tx, fg_release_rx) = mpsc::channel();
    let fg_worker = Arc::clone(&admission);
    let fg_handle = thread::spawn(move || {
        let permit = fg_worker
            .acquire_outbound(Lane::Interactive, "llm", &wait_ms(3_000))
            .ok()
            .expect("交互名额");
        fg_tx.send(permit.lane()).expect("回报交互");
        fg_release_rx.recv().expect("等待放行");
        drop(permit);
    });

    thread::sleep(Duration::from_millis(100));
    drop(background);

    assert_eq!(
        fg_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("交互先拿到"),
        Lane::Interactive
    );
    assert!(
        bg_rx.recv_timeout(Duration::from_millis(100)).is_err(),
        "交互在等时后台不得拿新名额"
    );

    fg_release_tx.send(()).expect("放行交互");
    assert_eq!(
        bg_rx
            .recv_timeout(Duration::from_secs(2))
            .expect("交互释放后后台拿到"),
        Lane::Background
    );
    fg_handle.join().expect("交互线程退出");
    bg_handle.join().expect("后台线程退出");
}

#[test]
fn owner_budget_refuses_and_names_the_owner() {
    let admission = Admission::new(Limits {
        processes: 8,
        processes_per_owner: 1,
        ..Limits::default()
    });
    let _first = admission
        .acquire_process(Lane::Interactive, "fence:lease-7", &wait_ms(100))
        .ok()
        .expect("第一个子进程");
    let error =
        refused(admission.acquire_process(Lane::Interactive, "fence:lease-7", &wait_ms(100)));
    assert_eq!(error.reason, Reason::OwnerBudget);
    assert_eq!(error.limit, 1);
    assert!(error.to_string().contains("fence:lease-7"));
}

#[test]
fn a_cancelled_wait_returns_promptly() {
    let admission = Arc::new(Admission::new(Limits {
        outbound: 1,
        ..Limits::default()
    }));
    let held = admission
        .acquire_outbound(Lane::Interactive, "llm:a", &wait_ms(1_000))
        .ok()
        .expect("占住名额");

    let cancelled = Arc::new(AtomicBool::new(false));
    let flag = Arc::clone(&cancelled);
    let worker = Arc::clone(&admission);
    let handle = thread::spawn(move || {
        let is_cancelled = || flag.load(Ordering::SeqCst);
        let wait = Wait::new(Duration::from_secs(5)).cancel_with(&is_cancelled);
        worker.acquire_outbound(Lane::Interactive, "llm:b", &wait)
    });

    thread::sleep(Duration::from_millis(150));
    cancelled.store(true, Ordering::SeqCst);
    let error = refused(handle.join().expect("等待线程退出"));
    assert_eq!(error.reason, Reason::Cancelled);
    drop(held);
}

#[test]
fn raising_the_limit_wakes_a_waiter() {
    let admission = Arc::new(Admission::new(Limits {
        outbound: 1,
        ..Limits::default()
    }));
    let held = admission
        .acquire_outbound(Lane::Interactive, "llm:a", &wait_ms(1_000))
        .ok()
        .expect("占住名额");

    let (tx, rx) = mpsc::channel();
    let worker = Arc::clone(&admission);
    let handle = thread::spawn(move || {
        let permit = worker
            .acquire_outbound(Lane::Interactive, "llm:b", &wait_ms(3_000))
            .ok()
            .expect("热更新后放行");
        tx.send(permit.lane()).expect("回报");
    });

    assert!(rx.recv_timeout(Duration::from_millis(100)).is_err());
    admission.set_limits(Limits {
        outbound: 2,
        ..Limits::default()
    });
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(2)).expect("热更新唤醒"),
        Lane::Interactive
    );
    drop(held);
    handle.join().expect("等待线程退出");
}

#[test]
fn a_timeout_is_recorded_in_the_recent_events() {
    let admission = Admission::new(Limits {
        outbound: 1,
        ..Limits::default()
    });
    let held = admission
        .acquire_outbound(Lane::Interactive, "llm:a", &wait_ms(1_000))
        .ok()
        .expect("占住名额");
    let error = refused(admission.acquire_outbound(Lane::Interactive, "llm:b", &wait_ms(20)));
    assert_eq!(error.reason, Reason::Timeout);
    let snapshot = admission.snapshot();
    assert_eq!(snapshot.outbound.refused, 1);
    assert!(
        snapshot
            .recent
            .iter()
            .any(|event| event.reason == Reason::Timeout && event.owner == "llm:b")
    );
    drop(held);
}

#[test]
fn loopback_refuses_at_the_limit_and_releases_on_drop() {
    let admission = Admission::new(Limits {
        loopback: 1,
        ..Limits::default()
    });
    let guard = admission.try_loopback("转录中心").ok().expect("第一个请求");
    let error = refused_loop(admission.try_loopback("转录中心"));
    assert_eq!(error.reason, Reason::LoopbackFull);
    assert!(error.to_string().contains("转录中心"));
    drop(guard);
    assert!(admission.try_loopback("转录中心").is_ok());
}

#[test]
fn dropping_a_permit_returns_the_slot() {
    let admission = Admission::new(Limits {
        processes: 1,
        processes_per_owner: 0,
        ..Limits::default()
    });
    let permit = admission
        .acquire_process(Lane::Interactive, "fence:a", &wait_ms(100))
        .ok()
        .expect("第一个子进程");
    drop(permit);
    let again = admission
        .acquire_process(Lane::Interactive, "fence:a", &wait_ms(100))
        .ok()
        .expect("释放后可再取");
    assert_eq!(admission.snapshot().processes.active, 1);
    drop(again);
}
