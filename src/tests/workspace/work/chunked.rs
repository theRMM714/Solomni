//! 目的：大资产分块清单在真实文件系统上的 work 用例。
//! 管：阈值边界、分块 save/show/restore/push/pull、冲突暂停与 add 解决、超限拒绝与预览窗口。
//! 不管：上传协议（runtime 用例）、普通小文件回归（stage.rs / status.rs）。
//! 联动：docs/versions/README.md 与 crates/work/README.md；夹具在 tests/doubles/assembly.rs。

use crate::tests::workspace::support::*;
use crate::units::business::versions::api::{PullRequest, PushRequest};

fn push_req(time: i64) -> PushRequest {
    PushRequest {
        message: String::new(),
        time,
        line: 0,
        accept_main_loss: Vec::new(),
    }
}

fn pull_req() -> PullRequest {
    PullRequest {
        message: String::new(),
        time: 0,
        line: 0,
    }
}

fn bytes(len: usize, seed: u32) -> Vec<u8> {
    (0..len)
        .map(|i| ((i as u32 * 7 + seed * 13) % 251) as u8)
        .collect()
}

/// 目的：小于阈值仍是单对象（b:），过阈值改写分块清单（m:），对象库里确有清单与多块。
#[test]
pub(crate) fn chunked_asset_threshold_boundary_writes_manifest() {
    let rw = real_work_limited("chunk-boundary", &["a"], 1_000_000, 1024, 256);
    let small = bytes(1024, 1);
    let big = bytes(1025, 2);
    std::fs::write(rw.sandbox("a").join("small.bin"), &small).unwrap();
    std::fs::write(rw.sandbox("a").join("big.bin"), &big).unwrap();
    rw.versions
        .work_add(
            "w",
            "a",
            "s",
            &["small.bin".to_string(), "big.bin".to_string()],
        )
        .unwrap();
    let report = rw
        .versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "边界", 1))
        .unwrap();
    let view = rw.versions.work_commit_view("w", report.id).unwrap();
    let small_hash = view
        .changes
        .iter()
        .find(|c| c.path == "small.bin")
        .unwrap()
        .hash
        .clone();
    let big_hash = view
        .changes
        .iter()
        .find(|c| c.path == "big.bin")
        .unwrap()
        .hash
        .clone();
    assert!(small_hash.starts_with("b:"), "阈值内走单对象：{small_hash}");
    assert!(big_hash.starts_with("m:"), "过阈值走分块清单：{big_hash}");
    let view = rw.versions.work_commit_view("w", report.id).unwrap();
    assert_eq!(
        view.changes
            .iter()
            .find(|c| c.path == "big.bin")
            .unwrap()
            .size,
        1025
    );
    let objects =
        crate::units::business::workspace::api::topology::session_work(&rw.workspace_dir, "w", "a")
            .join("objects");
    let mut manifests = 0usize;
    for e in std::fs::read_dir(&objects).unwrap() {
        let raw = std::fs::read(e.unwrap().path()).unwrap();
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&raw)
            && v.get("format").and_then(|x| x.as_str()) == Some("solomni-chunked-v1")
        {
            manifests += 1;
            assert_eq!(v["size"].as_u64(), Some(1025));
            assert!(
                v["chunks"]
                    .as_array()
                    .map(|a| a.len() == 5)
                    .unwrap_or(false),
                "{v}"
            );
        }
    }
    assert_eq!(manifests, 1, "一份大文件一份清单");
}

/// 目的：分块大文件能进提交树、推到共享区、被另一个 agent 拉取提交，也能从清单恢复与预览。
#[test]
pub(crate) fn chunked_asset_roundtrips_add_commit_push_pull_restore() {
    let rw = real_work_limited("chunk-roundtrip", &["a", "b"], 1_000_000, 1024, 256);
    let big = bytes(3500, 3);
    std::fs::write(rw.sandbox("a").join("big.bin"), &big).unwrap();
    let added = rw
        .versions
        .work_add("w", "a", "s", &["big.bin".to_string()])
        .unwrap();
    assert_eq!(added.staged, vec!["big.bin"]);
    let report = rw
        .versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "大文件分块", 1))
        .unwrap();
    let view = rw.versions.work_commit_view("w", report.id).unwrap();
    assert_eq!(view.changes.len(), 1);
    assert_eq!(view.changes[0].size, big.len() as u64);
    assert!(
        view.changes[0].hash.starts_with("m:"),
        "{}",
        view.changes[0].hash
    );
    let file = rw
        .versions
        .work_commit_file("w", report.id, "big.bin")
        .unwrap();
    assert_eq!(file.size, big.len() as u64);
    assert!(file.text.is_none(), "含 NUL 的二进制不给文本预览");
    assert!(!file.too_large);
    let pushed = rw
        .versions
        .work_push_branch("w", "a", "s", &push_req(2))
        .unwrap();
    assert!(pushed.commit.is_some());
    assert_eq!(std::fs::read(rw.shared.join("big.bin")).unwrap(), big);
    // 沙箱改坏后 restore 要从分块清单还原整份内容。
    std::fs::write(rw.sandbox("a").join("big.bin"), b"bad").unwrap();
    let restored = rw
        .versions
        .work_restore("w", "a", "s", &["big.bin".to_string()])
        .unwrap();
    assert_eq!(restored.restored, vec!["big.bin"]);
    assert_eq!(std::fs::read(rw.sandbox("a").join("big.bin")).unwrap(), big);
    // 另一个 agent：拉取 → 看到同一份内容 → 再提交并推回。
    let pulled = rw
        .versions
        .work_pull_branch("w", "b", "s2", &pull_req())
        .unwrap();
    assert!(pulled.aligned || pulled.replayed >= 1, "{pulled:?}");
    assert_eq!(std::fs::read(rw.sandbox("b").join("big.bin")).unwrap(), big);
    let other = bytes(2800, 4);
    std::fs::write(rw.sandbox("b").join("big.bin"), &other).unwrap();
    rw.versions
        .work_add("w", "b", "s2", &["big.bin".to_string()])
        .unwrap();
    rw.versions
        .work_commit_staged("w", "b", "s2", &commit_req(&[], &[], "b 的分块版本", 3))
        .unwrap();
    rw.versions
        .work_push_branch("w", "b", "s2", &push_req(4))
        .unwrap();
    assert_eq!(std::fs::read(rw.shared.join("big.bin")).unwrap(), other);
}

/// 目的：分块文本的预览只读窗口（截断如实标注），不整份回传。
#[test]
pub(crate) fn chunked_asset_preview_is_windowed() {
    let rw = real_work_limited("chunk-preview", &["a"], 1_000_000, 1024, 256);
    let text = "x".repeat(20_000);
    rw.write("a", "big.txt", &text);
    rw.versions
        .work_add("w", "a", "s", &["big.txt".to_string()])
        .unwrap();
    let report = rw
        .versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "大文本", 1))
        .unwrap();
    let file = rw
        .versions
        .work_commit_file("w", report.id, "big.txt")
        .unwrap();
    assert_eq!(file.size, 20_000);
    let preview = file.text.unwrap_or_default();
    assert_eq!(preview.len(), 16 * 1024, "文本预览窗口是 16 KiB");
    assert!(file.truncated && file.too_large);
    assert!(preview.bytes().all(|b| b == b'x'));
}

/// 目的：分块资产冲突走当前重放流程：先铺 mine，再由工作树 + work_add 声明解决并重试。
#[test]
pub(crate) fn chunked_asset_conflict_pauses_until_add_resolves() {
    let rw = real_work_limited("chunk-conflict", &["a"], 1_000_000, 1024, 256);
    let base = bytes(2000, 1);
    std::fs::write(rw.shared.join("big.bin"), &base).unwrap();
    rw.versions.work_sync("w", &[], 1).unwrap();
    rw.versions.work_status("w", "a", "s").unwrap();
    let mine = bytes(2200, 2);
    std::fs::write(rw.sandbox("a").join("big.bin"), &mine).unwrap();
    rw.versions
        .work_add("w", "a", "s", &["big.bin".to_string()])
        .unwrap();
    rw.versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "mine", 2))
        .unwrap();
    let theirs = bytes(2400, 3);
    std::fs::write(rw.shared.join("big.bin"), &theirs).unwrap();
    rw.versions.work_sync("w", &[], 4).unwrap();
    let err = rw
        .versions
        .work_push_branch("w", "a", "s", &push_req(5))
        .unwrap_err();
    assert!(err.contains("冲突"), "{err}");
    assert_eq!(
        std::fs::read(rw.sandbox("a").join("big.bin")).unwrap(),
        mine,
        "二进制冲突先铺 mine 侧"
    );
    let st = rw.versions.work_status("w", "a", "s").unwrap();
    assert!(st.rebase.is_some(), "状态要显示进行中的冲突");
    // 选 theirs：把上游版写进沙箱并 work_add 声明解决，然后重试同一推送。
    std::fs::write(rw.sandbox("a").join("big.bin"), &theirs).unwrap();
    rw.versions
        .work_add("w", "a", "s", &["big.bin".to_string()])
        .unwrap();
    rw.versions
        .work_push_branch("w", "a", "s", &push_req(6))
        .unwrap();
    assert_eq!(std::fs::read(rw.shared.join("big.bin")).unwrap(), theirs);
    assert!(
        rw.versions
            .work_status("w", "a", "s")
            .unwrap()
            .rebase
            .is_none()
    );
}

/// 目的：分块阈值放开了，但单文件上限仍在：超限整次拒绝。
#[test]
pub(crate) fn chunked_asset_still_enforces_single_file_limit() {
    let rw = real_work_limited("chunk-max", &["a"], 2000, 1024, 256);
    std::fs::write(rw.sandbox("a").join("too.bin"), bytes(2500, 9)).unwrap();
    let err = rw
        .versions
        .work_add("w", "a", "s", &["too.bin".to_string()])
        .unwrap_err();
    assert!(err.contains("过大") && err.contains("上限"), "{err}");
}

/// 目的：分块对象的指纹被改动后，物化 / 恢复如实报错且不覆盖工作副本。
#[test]
pub(crate) fn chunked_asset_rejects_tampered_chunk_object() {
    let rw = real_work_limited("chunk-tamper", &["a"], 1_000_000, 1024, 256);
    let big = bytes(1200, 6);
    std::fs::write(rw.sandbox("a").join("big.bin"), &big).unwrap();
    rw.versions
        .work_add("w", "a", "s", &["big.bin".to_string()])
        .unwrap();
    rw.versions
        .work_commit_staged("w", "a", "s", &commit_req(&[], &[], "待篡改", 1))
        .unwrap();
    let objects =
        crate::units::business::workspace::api::topology::session_work(&rw.workspace_dir, "w", "a")
            .join("objects");
    let mut first_chunk = String::new();
    for e in std::fs::read_dir(&objects).unwrap() {
        let raw = std::fs::read(e.unwrap().path()).unwrap();
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&raw)
            && v.get("format").and_then(|x| x.as_str()) == Some("solomni-chunked-v1")
        {
            first_chunk = v["chunks"][0]["hash"].as_str().unwrap().to_string();
        }
    }
    assert!(!first_chunk.is_empty(), "要有分块清单对象");
    std::fs::write(objects.join(&first_chunk), b"tampered").unwrap();
    std::fs::write(rw.sandbox("a").join("big.bin"), b"changed").unwrap();
    let err = rw
        .versions
        .work_restore("w", "a", "s", &["big.bin".to_string()])
        .unwrap_err();
    assert!(
        err.contains("指纹不符") || err.contains("大小不符"),
        "{err}"
    );
    assert_eq!(
        std::fs::read(rw.sandbox("a").join("big.bin")).unwrap(),
        b"changed",
        "校验失败不改工作副本"
    );
}
