//! 目的：Windows 视图盘在真实盘符查询与落盘记录上的边界用例。
//! 管：字母预留与换字母、容器环境退役、记录清扫与释放、控制台退出清理。
//! 不管：盘符规范化与清扫筛选纯逻辑（在 `view_drive/windows/tests.rs` 内联用例）。
//! 联动：`viewdrive/api.rs`、`viewdrive/detail/view_drive/windows.rs`、`viewdrive/detail/lifecycle/windows.rs`；隔离根 `tests::scratch`。

use crate::tests::scratch;
use crate::units::business::viewdrive::api::{
    view_drive_release, view_drive_reserve_letter, view_drive_sweep,
};
use crate::units::pure::layout::api as layout;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// 目的：视图盘记录文件落点（与实现同一份布局），测试只经公开布局拼。
fn record_path(home: &Path) -> PathBuf {
    layout::state(home).join("view-drive.json")
}

/// 目的：把一份记录 JSON 落盘（调用方自己造需要的条目形状）。
fn write_record(home: &Path, record: &serde_json::Value) {
    let dir = layout::state(home);
    std::fs::create_dir_all(&dir).expect("建记录目录");
    std::fs::write(record_path(home), record.to_string()).expect("写记录");
}

fn reserved_record(record: &serde_json::Value) -> Option<String> {
    record
        .get("reserved")
        .and_then(|v| v.as_str())
        .map(str::to_string)
}

#[test]
fn reserve_keeps_the_letter_and_only_changes_it_on_request() {
    let home = scratch("viewdrive-reserve");
    let _ = std::fs::create_dir_all(&home);
    match view_drive_reserve_letter(&home, Some("Q:")) {
        Ok(_) => {}
        Err(e) if e.contains("已被占用") => {
            eprintln!("[探针] 本机 Q: 已被占用，跳过视图盘预留用例");
            let _ = std::fs::remove_dir_all(&home);
            return;
        }
        Err(e) => panic!("预留 Q: 失败：{e}"),
    }
    // 没给字母：沿用现有的，不算换字母。
    let keep = view_drive_reserve_letter(&home, None).expect("沿用现有字母");
    assert_eq!(keep.letter, "Q:");
    assert_eq!(keep.replaced_from, None);
    assert!(keep.retired.is_empty());
    // 写法不同、字母相同也算没换。
    let same = view_drive_reserve_letter(&home, Some("q:")).expect("同一字母");
    assert_eq!(same.letter, "Q:");
    assert_eq!(same.replaced_from, None);
    // 明确换字母：记下旧字母并落盘。
    let candidates = [
        "Z:", "Y:", "X:", "W:", "V:", "U:", "T:", "S:", "R:", "P:", "O:", "N:", "M:", "L:", "K:",
        "J:", "I:", "H:", "G:", "F:", "E:", "D:", "C:",
    ];
    let mut changed = None;
    for candidate in candidates {
        match view_drive_reserve_letter(&home, Some(candidate)) {
            Ok(moved) => {
                changed = Some((candidate.to_string(), moved));
                break;
            }
            Err(e) if e.contains("已被占用") => continue,
            Err(e) => panic!("换字母 {candidate} 失败：{e}"),
        }
    }
    let Some((free, moved)) = changed else {
        eprintln!("[探针] 本机没有空闲盘符可换，跳过视图盘换字母断言");
        let _ = std::fs::remove_dir_all(&home);
        return;
    };
    assert_eq!(moved.letter, free);
    assert_eq!(moved.replaced_from.as_deref(), Some("Q:"));
    let text = std::fs::read_to_string(record_path(&home)).expect("读记录");
    let left: serde_json::Value = serde_json::from_str(&text).expect("记录是 JSON");
    assert_eq!(
        reserved_record(&left).as_deref(),
        Some(free.as_str()),
        "新字母要落盘"
    );
    // 非法字母如实报错，记录不动。
    assert!(view_drive_reserve_letter(&home, Some("A:")).is_err());
    let text = std::fs::read_to_string(record_path(&home)).expect("读记录");
    let left: serde_json::Value = serde_json::from_str(&text).expect("记录是 JSON");
    assert_eq!(reserved_record(&left).as_deref(), Some(free.as_str()));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn retiring_generated_envs_renames_known_envs_and_keeps_their_content() {
    let home = scratch("viewdrive-retire");
    let _ = std::fs::create_dir_all(&home);
    match view_drive_reserve_letter(&home, Some("Q:")) {
        Ok(_) => {}
        Err(e) if e.contains("已被占用") => {
            eprintln!("[探针] 本机 Q: 已被占用，跳过视图盘环境退役用例");
            let _ = std::fs::remove_dir_all(&home);
            return;
        }
        Err(e) => panic!("预留 Q: 失败：{e}"),
    }
    let workspaces = layout::workspaces(&home);
    let ws = workspaces.join("demo");
    let sandbox = ws.join("trees").join("main").join("coder");
    let envs = [
        // 深层沙箱：<工作区>/trees/<树>/<agent>/<项目>/.venv。
        sandbox.join("proj").join(".venv"),
        sandbox.join("proj").join("node_modules"),
        // 沙箱直属的环境也算。
        sandbox.join("venv"),
        // 产品内共享区同在视图盘下，坐标同样失效。
        ws.join("work").join("proj").join(".venv"),
    ];
    for dir in &envs {
        std::fs::create_dir_all(dir).expect("建容器内环境");
        std::fs::write(dir.join("keep.txt"), "x").expect("写内容");
    }
    // 版本库是产品元数据：里面就算有同名目录也不碰。
    let store_env = ws.join(".work").join("objects").join(".venv");
    std::fs::create_dir_all(&store_env).expect("建版本库内同名目录");
    // 会话盘已没有沙箱：旧布局下的环境不在扫描范围。
    let legacy = layout::session(&home)
        .join("work")
        .join("agent")
        .join(".venv");
    std::fs::create_dir_all(&legacy).expect("建旧布局环境");
    let untouched = sandbox.join("proj").join("src");
    std::fs::create_dir_all(&untouched).expect("建普通目录");

    let candidates = [
        "Z:", "Y:", "X:", "W:", "V:", "U:", "T:", "S:", "R:", "P:", "O:", "N:", "M:", "L:", "K:",
        "J:", "I:", "H:", "G:", "F:", "E:", "D:", "C:",
    ];
    let mut changed = None;
    for candidate in candidates {
        match view_drive_reserve_letter(&home, Some(candidate)) {
            Ok(moved) => {
                changed = Some((candidate.to_string(), moved));
                break;
            }
            Err(e) if e.contains("已被占用") => continue,
            Err(e) => panic!("换字母 {candidate} 失败：{e}"),
        }
    }
    let Some((free, moved)) = changed else {
        eprintln!("[探针] 本机没有空闲盘符可换，跳过视图盘环境退役用例");
        let _ = std::fs::remove_dir_all(&home);
        return;
    };
    let retired = moved.retired;
    assert_eq!(
        retired.len(),
        envs.len(),
        "工作区里的环境都要标成待重建：{:?}",
        retired
    );
    assert!(envs.iter().all(|dir| !dir.exists()), "原环境要改名");
    let stale = sandbox.join("proj").join(".venv.stale-q");
    assert!(stale.join("keep.txt").exists(), "内容不丢，只是改名");
    // 回执路径相对工作区根。
    let rel = stale
        .strip_prefix(&workspaces)
        .unwrap()
        .display()
        .to_string();
    assert!(retired.contains(&rel), "回执要相对工作区根：{:?}", retired);
    assert!(store_env.exists(), "版本库不碰");
    assert!(legacy.exists(), "会话盘不在扫描范围");
    assert!(untouched.exists(), "普通目录不动");

    // 再来一次：先改回 Q: 再换到同一空闲字母，重名要加序号，不覆盖上一次的结果。
    std::fs::create_dir_all(&envs[0]).expect("重建环境");
    view_drive_reserve_letter(&home, Some("Q:")).expect("预留字母改回 Q:");
    std::fs::create_dir_all(&envs[0]).expect("再重建环境");
    let again = view_drive_reserve_letter(&home, Some(&free)).expect("再次换字母");
    assert_eq!(again.replaced_from.as_deref(), Some("Q:"));
    assert!(
        again
            .retired
            .iter()
            .any(|path| path.ends_with(".venv.stale-q-2")),
        "重名要加序号：{:?}",
        again.retired
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn saving_no_entries_removes_the_record_file() {
    let home = scratch("viewdrive-save-empty");
    let pid = std::process::id();
    write_record(
        &home,
        &serde_json::json!({
            "entries": [{
                "letter": "Q:",
                "root": home.to_string_lossy(),
                "users": [{ "pid": pid, "created": 10 }],
            }],
        }),
    );
    assert!(record_path(&home).exists());
    view_drive_release(&home);
    assert!(!record_path(&home).exists(), "没有条目就不留文件");
    view_drive_release(&home);
    assert!(!record_path(&home).exists(), "再释放一次空记录不算错");
    // 预留字母在、条目清空：文件留着，下次启动还要用它。
    write_record(
        &home,
        &serde_json::json!({
            "reserved": "Q:",
            "entries": [{
                "letter": "Q:",
                "root": home.to_string_lossy(),
                "users": [{ "pid": pid, "created": 10 }],
            }],
        }),
    );
    view_drive_release(&home);
    assert!(record_path(&home).exists(), "预留字母要让记录文件留着");
    let text = std::fs::read_to_string(record_path(&home)).expect("读记录");
    let left: serde_json::Value = serde_json::from_str(&text).expect("记录是 JSON");
    assert_eq!(reserved_record(&left).as_deref(), Some("Q:"));
    assert_eq!(left["entries"].as_array().map(Vec::len), Some(0));
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn sweep_removes_a_record_whose_mapping_is_gone() {
    // 映射已被撤、记录里还挂着死 pid 的样子（另一个实例正常退出撤了映射，记录没落盘）。
    let home = scratch("viewdrive-sweep-gone");
    let root = home.join("product-root");
    std::fs::create_dir_all(&root).expect("建假产品根");
    write_record(
        &home,
        &serde_json::json!({
            "entries": [{
                "letter": "Q:",
                "root": root.to_string_lossy(),
                "users": [{ "pid": 0, "created": 0 }],
            }],
        }),
    );
    assert!(record_path(&home).exists());
    view_drive_sweep(&home);
    assert!(
        !record_path(&home).exists(),
        "映射已不在的记录要在启动清扫里删掉"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn release_cleans_the_record_when_the_mapping_is_gone() {
    let home = scratch("viewdrive-release-gone");
    let root = home.join("product-root");
    std::fs::create_dir_all(&root).expect("建假产品根");
    write_record(
        &home,
        &serde_json::json!({
            "entries": [{
                "letter": "Q:",
                "root": root.to_string_lossy(),
                "users": [{ "pid": std::process::id(), "created": 1 }],
            }],
        }),
    );
    view_drive_release(&home);
    assert!(
        !record_path(&home).exists(),
        "最后一个使用者注销后记录文件要一起清掉"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn bounded_release_cleans_up_like_the_regular_one() {
    // 退出清理只肯等很短：锁空着时必须与常规释放同效，记录照样清掉。
    let home = scratch("viewdrive-release-bounded");
    let root = home.join("product-root");
    std::fs::create_dir_all(&root).expect("建假产品根");
    write_record(
        &home,
        &serde_json::json!({
            "entries": [{
                "letter": "Q:",
                "root": root.to_string_lossy(),
                "users": [{ "pid": std::process::id(), "created": 1 }],
            }],
        }),
    );
    crate::units::business::viewdrive::detail::view_drive::release_view_drive_within(
        &home,
        Duration::ZERO,
    );
    assert!(!record_path(&home).exists(), "限时释放同样要清掉记录");
    let _ = std::fs::remove_dir_all(&home);
}

/// 目的：控制台终止走的就是这条清理——记录里本进程的条目要撤掉，映射不在时记录文件整个删掉。
#[test]
fn exit_cleanup_drops_the_record() {
    let home = scratch("viewdrive-exit");
    let root = home.join("product-root");
    std::fs::create_dir_all(&root).expect("建假产品根");
    let pid = std::process::id();
    write_record(
        &home,
        &serde_json::json!({
            "reserved": "Q:",
            "entries": [{
                "letter": "Q:",
                "root": root.to_string_lossy(),
                "users": [{
                    "pid": pid,
                    "created": crate::kernel::api::procs::created(pid).unwrap_or(0),
                }],
            }],
        }),
    );
    crate::units::business::viewdrive::detail::lifecycle::cleanup(&home);
    // 条目撤掉、预留字母留着：盘符不常驻，字母要留到下次启动。
    let text = std::fs::read_to_string(record_path(&home))
        .expect("退出清理后记录文件留着（还有预留字母）");
    let left: serde_json::Value = serde_json::from_str(&text).expect("解析记录");
    assert_eq!(left["reserved"], "Q:", "预留字母要留着：{}", text);
    assert_eq!(
        left["entries"].as_array().map(Vec::len),
        Some(0),
        "条目要撤干净：{}",
        text
    );
    let _ = std::fs::remove_dir_all(&home);
}
