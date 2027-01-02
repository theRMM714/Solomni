//! 目的：会话域轻量读取的路由契约用例：since 省略未变历史但重算运行态、sid 作用域与未知会话区分、整份状态单快照。
//! 管：HTTP 层的版本/作用域语义；底层读模型收敛在 `tests::detail::history`，前端投影在冒烟。
//! 不管：路由目录本身（父模块）。
//! 联动：`web::route`、`SessionOps::session_views` 与 `HistoryOps::snapshot`。

use super::*;

/// 目的：会话域轻量端点：since 只省略未变的历史目录，运行态（running 等）每次都重算并可见；带 sid 只组装该条。
#[test]
fn session_state_omits_unchanged_history_but_refreshes_runtime() {
    let bus = crate::units::business::turn::turn::api::event_bus();
    let fake = Arc::new(FakeFaces::new(None));
    let ops = faces_of_fake(Arc::clone(&fake), None, bus);
    let (code, text) = call(&ops, "GET", "/api/session-state", "");
    assert_eq!(code, 200, "{}", text);
    let first: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    let version = first["history_version"].as_u64().expect("history_version");
    assert_eq!(first["history"][0]["name"], json!("w1"), "{}", text);
    assert_eq!(first["history_damaged"][0]["name"], json!("t1"), "{}", text);
    assert_eq!(first["sessions"][0]["sid"], json!("w1"), "{}", text);
    assert_eq!(first["sessions"][0]["running"], json!(false), "{}", text);

    fake.running.store(true, Ordering::SeqCst);
    let url = format!("/api/session-state?since={version}");
    let (code, text) = call(&ops, "GET", &url, "");
    assert_eq!(code, 200, "{}", text);
    let second: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(second["history_version"], json!(version), "{}", text);
    assert!(
        second.get("history").is_none() && second.get("history_damaged").is_none(),
        "目录版本未变时省略历史载荷，不重复组装/传输：{}",
        text
    );
    assert_eq!(
        second["sessions"][0]["running"],
        json!(true),
        "since 相同也必须带出最新运行态：{}",
        text
    );
}

/// 目的：带 sid 只返回/组装该会话；未知 sid 用 found/known 区分「不在当前会话视图」与「历史里也没有」。
#[test]
fn session_state_scoped_reads_and_unknown_sid_are_distinguishable() {
    let ops = fake_ops_on(None, crate::units::business::turn::turn::api::event_bus());
    let (_, text) = call(&ops, "GET", "/api/session-state", "");
    let first: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    let version = first["history_version"].as_u64().expect("history_version");

    let (code, text) = call(
        &ops,
        "GET",
        &format!("/api/session-state?sid=w1&since={version}"),
        "",
    );
    assert_eq!(code, 200, "{}", text);
    let scoped: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(scoped["sid"], json!("w1"), "{}", text);
    assert_eq!(scoped["found"], json!(true), "{}", text);
    assert_eq!(scoped["known"], json!(true), "{}", text);
    assert_eq!(scoped["sessions"].as_array().map(Vec::len), Some(1));
    assert!(scoped.get("history").is_none(), "{}", text);

    let (_, text) = call(&ops, "GET", "/api/session-state?sid=nope", "");
    let unknown: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(unknown["found"], json!(false), "{}", text);
    assert_eq!(unknown["known"], json!(false), "{}", text);
    assert_eq!(unknown["sessions"].as_array().map(Vec::len), Some(0));
    assert!(unknown["history"].is_array(), "{}", text);

    let (_, text) = call(&ops, "GET", "/api/session-state?sid=t1", "");
    let damaged: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(damaged["found"], json!(false), "{}", text);
    assert_eq!(damaged["known"], json!(true), "损坏记录也在历史里");
    assert_eq!(damaged["sessions"].as_array().map(Vec::len), Some(0));

    let (code, text) = call(&ops, "GET", "/api/session-state?since=oops", "");
    assert_eq!(code, 400, "{}", text);
    assert!(text.contains("since"), "{}", text);
}

/// 目的：外部新增/改盘后目录版本变化，会话域端点重新带上 history / damaged；后续同版本再省略。
#[test]
fn session_state_catches_external_history_changes_when_catalog_moves() {
    let bus = crate::units::business::turn::turn::api::event_bus();
    let fake = Arc::new(FakeFaces::new(None));
    let ops = faces_of_fake(Arc::clone(&fake), None, bus);
    let (_, text) = call(&ops, "GET", "/api/session-state?since=1", "");
    let fresh: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(fresh["history_version"], json!(1));
    assert!(fresh.get("history").is_none());
    assert!(fresh.get("history_damaged").is_none());

    fake.added_history.store(true, Ordering::SeqCst);
    let (code, text) = call(&ops, "GET", "/api/session-state?since=1", "");
    assert_eq!(code, 200, "{}", text);
    let changed: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert_eq!(changed["history_version"], json!(2), "{}", text);
    assert!(
        changed["history"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|h| h["name"] == json!("ext"))),
        "外部新增会话要进入会话域目录：{}",
        text
    );
    assert_eq!(changed["history_damaged"][0]["name"], json!("t1"));
    assert!(
        changed["sessions"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|v| v["sid"] == json!("ext"))),
        "会话视图也随同一份快照更新：{}",
        text
    );

    let (_, text) = call(&ops, "GET", "/api/session-state?since=2", "");
    let settled: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert!(settled.get("history").is_none());
    assert!(settled.get("history_damaged").is_none());
    assert!(
        settled["sessions"]
            .as_array()
            .is_some_and(|rows| rows.iter().any(|v| v["sid"] == json!("ext"))),
        "目录未变时仍重算并带出会话视图：{}",
        text
    );
}

/// 目的：整份 /api/state 只取一次 HistorySnapshot，sessions/history/history_damaged 与 history_version 同源。
#[test]
fn state_uses_one_snapshot_for_history_damaged_and_sessions() {
    let hist = Arc::new(crate::tests::doubles::InMemoryHistory::new());
    let (_handle, faces) = crate::tests::ops_with_vm(
        vec![crate::tests::doubles::module_of("a")],
        Arc::clone(&hist),
        crate::tests::doubles::test_vm(),
    );
    let before = hist.snapshot_reads();
    let (code, text) = call(&faces, "GET", "/api/state", "");
    assert_eq!(code, 200, "{}", text);
    assert_eq!(
        hist.snapshot_reads(),
        before + 1,
        "整份状态与其中的会话视图必须共用同一次快照"
    );
    let state: serde_json::Value = serde_json::from_str(&text).expect("JSON");
    assert!(state["history_version"].is_u64(), "{}", text);
    assert!(state["history"].is_array(), "{}", text);
    assert!(state["history_damaged"].is_array(), "{}", text);
    assert!(state["sessions"].is_array(), "{}", text);
}
