//! 目的：入口层在真实文件 / 视图盘记录上的边界用例。
//! 管：工作区扫描跳过未版本化树；Windows 视图盘租约 Drop 注销登记。
//! 不管：启动参数与早退（main 内联）；扫描线程生命周期（组合根）。
//! 联动：`entry/work_endpoint.rs`、`entry/assembly.rs`、`main.rs` 的 `ViewDriveLease`；隔离根 `tests::scratch`。

use crate::entry::work_endpoint::discover;
use crate::tests::scratch;

#[test]
fn discover_skips_unversioned_workspaces_and_symlinks() {
    let base = scratch("endpoint-scan");
    let ws = base.join("w");
    let sandbox = ws.join("trees").join("t").join("a");
    std::fs::create_dir_all(&sandbox).unwrap();
    std::fs::create_dir_all(ws.join(".work")).unwrap();
    std::fs::write(ws.join(".work").join("config.yaml"), "version: 1\n").unwrap();
    let plain = base.join("plain");
    std::fs::create_dir_all(plain.join("trees").join("t").join("a")).unwrap();
    let got = discover(&base);
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].1, "t");
    assert_eq!(got[0].2, "a");
    let _ = std::fs::remove_dir_all(&base);
}

/// 目的：租约在 Drop 时就注销登记——panic 展开走的也是这条路，不是只在正常退出路径上靠人工调用。
/// 约束：只判登记文件，不碰真盘符：Windows 上分配盘符会改登录会话的映射，用例不该有环境副作用。
#[cfg(windows)]
#[test]
fn view_drive_lease_releases_on_drop() {
    use crate::entry::assembly::ViewDriveLease;
    use crate::units::pure::layout::api as layout;

    let home = scratch("view-lease");
    let pid = std::process::id();
    let record_dir = layout::state(&home);
    std::fs::create_dir_all(&record_dir).expect("建记录目录");
    let record = record_dir.join("view-drive.json");
    let entry = serde_json::json!({
        "entries": [{
            "letter": "Q:",
            "root": home.to_string_lossy(),
            "users": [{ "pid": pid, "created": crate::kernel::api::procs::created(pid).unwrap_or(0) }],
        }],
    });
    std::fs::write(&record, entry.to_string()).expect("写记录");
    drop(ViewDriveLease {
        root: home.clone(),
        active: true,
    });
    assert!(!record.exists(), "Drop 要注销登记，盘符才不会被留下");
    let _ = std::fs::remove_dir_all(&home);
}
