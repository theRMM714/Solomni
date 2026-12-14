//! 目的：`view_drive` 的 Windows 后端的测试：盘符分配、记录台账、预留字母与换字母后的环境改名。
//! 管：只覆盖本模块的公开契约与纯逻辑；真实盘符相关的用例在真机 CI 上跑。
//! 不管：路径编解码的上层装配（在 `src/tests/`）、调用时机（组合根）。
//! 联动：与 `src/units/business/viewdrive/detail/view_drive/windows.rs` 同模块，`#[cfg(test)] mod tests;` 指到这里。
use super::*;

fn user(pid: u32, created: u64) -> User {
    User { pid, created }
}

fn entry(letter: &str, root: &str, users: &[User]) -> ViewEntry {
    ViewEntry {
        letter: letter.to_string(),
        root: root.to_string(),
        users: users.to_vec(),
    }
}

#[test]
fn view_paths_round_trip_and_respect_the_root() {
    // 用运行期临时目录构造产品根：源码里不写任何机器绝对路径。
    let root = std::env::temp_dir().join("solomni-view-root");
    let drive = ViewDrive {
        letter: "Z:".to_string(),
        root: root.clone(),
    };
    let host = crate::units::pure::layout::api::session(&root)
        .join("test")
        .join("test");
    let view = drive.view_of(&host).expect("根下路径要能译成视图写法");
    assert_eq!(view, PathBuf::from(r"Z:\data\session\test\test"));
    assert_eq!(drive.host_of(&view), Some(host.clone()));
    assert!(drive.is_view(&view));
    assert!(!drive.is_view(&host));
    // 根外、相对路径都不译。
    assert!(drive.view_of(&root.with_file_name("other")).is_none());
    assert!(drive.view_of(Path::new("session")).is_none());
    // 产品根本身 = 盘符根。
    assert_eq!(drive.view_of(drive.root()), Some(PathBuf::from(r"Z:\")));
    // 别的盘符不是这个视图。
    assert!(drive.host_of(Path::new(r"Y:\x")).is_none());
    // 大小写不敏感。
    let upper = PathBuf::from(root.to_string_lossy().to_uppercase()).join("a");
    assert_eq!(drive.view_of(&upper), Some(PathBuf::from(r"Z:\a")));
}

#[test]
fn sweep_drops_dead_pids_and_stale_targets_but_keeps_live_ones() {
    let entries = vec![
        entry("Z:", r"D:\root", &[user(1, 10), user(2, 20)]),
        entry("Y:", r"D:\dead", &[user(3, 30)]),
        entry("X:", r"D:\stale", &[user(4, 40)]),
        entry("W:", r"D:\gone", &[user(5, 50)]),
    ];
    let query = |letter: &str| match letter {
        "Z:" => Some(PathBuf::from(r"D:\root")),
        "Y:" => Some(PathBuf::from(r"D:\dead")),
        "X:" => Some(PathBuf::from(r"D:\stale-other")),
        _ => None,
    };
    let alive = |user: &User| user.pid == 2;
    let exists = |path: &Path| path != Path::new(r"D:\dead");
    let sweep = sweep_entries(entries, alive, query, exists);
    assert_eq!(sweep.kept.len(), 1);
    assert_eq!(
        sweep.kept[0].users,
        vec![user(2, 20)],
        "死 pid 摘掉、活归属留着"
    );
    // Y 根不存在要撤映射；X 的映射指向别处只丢条目、不撤别人的映射（不在 remove 里）；
    // W 的映射已经不在（进程被强杀后的样子）只丢条目，没有映射可撤。
    assert_eq!(sweep.remove.len(), 1);
    assert!(sweep.remove.iter().any(|e| e.letter == "Y:"));
    assert!(!sweep.remove.iter().any(|e| e.letter == "X:"));
    assert!(!sweep.remove.iter().any(|e| e.letter == "W:"));
    assert!(!sweep.kept.iter().any(|e| e.letter == "W:"));
}

#[test]
fn sweep_keeps_entries_with_no_users_for_a_retry() {
    let entries = vec![entry("Z:", r"D:\root", &[])];
    let sweep = sweep_entries(
        entries,
        |_| true,
        |_| Some(PathBuf::from(r"D:\root")),
        |_| true,
    );
    assert_eq!(sweep.remove.len(), 1, "空归属要交给调用方撤映射");
}

#[test]
fn orphan_mappings_only_reclaim_targets_under_the_product_root() {
    let query = |letter: &str| match letter {
        "Z:" => Some(PathBuf::from(r"D:\root")),
        "Y:" => Some(PathBuf::from(r"D:\root\sub")),
        "X:" => Some(PathBuf::from(r"C:\Temp")),
        "W:" => Some(PathBuf::from(r"D:\root2")),
        _ => None,
    };
    let orphans = orphan_mappings(Path::new(r"D:\root"), &[], query);
    assert_eq!(
        orphans,
        vec![("Z:".to_string(), PathBuf::from(r"D:\root"))],
        "只撤正好指向本产品根的映射：根内子目录 Y:、C:\\Temp、同前缀的 D:\\root2 都不算"
    );
    // 记录里还有活持有者的字母是在用的视图盘，不撤。
    let kept = vec![entry("Z:", r"D:\root", &[user(7, 70)])];
    assert!(orphan_mappings(Path::new(r"D:\root"), &kept, query).is_empty());
}

#[test]
fn free_letter_skips_occupied_and_floppy_letters() {
    let occupied = |letter: &str| letter == "Z:" || letter == "Y:";
    assert_eq!(free_letter(occupied).as_deref(), Some("X:"));
    assert_eq!(free_letter(|_| true), None);
    assert!(free_letter(|_| false).is_some_and(|l| l == "Z:"));
}

#[test]
fn ownership_needs_the_creation_time_not_just_the_pid() {
    let me = imp::self_owner().expect("本进程的归属要能读出来");
    assert!(imp::user_alive(&me), "pid 与创建时刻都对得上 = 活着");
    // pid 复用：同一个 pid、上一世实例的创建时刻 → 判死，不能凭 pid 继续占住盘符。
    assert!(
        !imp::user_alive(&User {
            pid: me.pid,
            created: me.created.wrapping_add(1),
        }),
        "创建时刻对不上就是另一个进程，哪怕 pid 相同"
    );
    // 记录里没有归属证据（旧格式 / 无主条目）→ 判死，交清扫回收。
    assert!(
        !imp::user_alive(&User {
            pid: me.pid,
            created: 0,
        }),
        "没有创建时刻的记录证不出归属，留着就会让死实例永久占住盘符"
    );
    assert!(!imp::user_alive(&User { pid: 0, created: 0 }));
}

#[test]
fn normalize_letter_accepts_one_letter_with_optional_colon() {
    for raw in ["S", "s", "S:", "S:\\", " s: "] {
        assert_eq!(normalize_letter(raw).as_deref(), Ok("S:"), "写法 {:?}", raw);
    }
    for raw in ["A:", "B:", "0:", "", "SS:", "S:x", "%:"] {
        assert!(normalize_letter(raw).is_err(), "不该收：{:?}", raw);
    }
}

#[test]
fn reserve_keeps_the_letter_and_only_changes_it_on_request() {
    let home = temp_home("reserve");
    // 这台机器要是把 Q: 用掉了，测不了「沿用」这条路：不在这里造冲突。
    if imp::query_letter("Q:").is_some() {
        let _ = std::fs::remove_dir_all(&home);
        return;
    }
    save_record(
        &home,
        &Record {
            reserved: Some("Q:".to_string()),
            entries: Vec::new(),
        },
    )
    .expect("写记录");
    // 没给字母：沿用现有的，不算换字母。
    let keep = reserve_view_letter(&home, None).expect("沿用现有字母");
    assert_eq!(keep.letter, "Q:");
    assert_eq!(keep.replaced_from, None);
    assert!(keep.retired.is_empty());
    // 写法不同、字母相同也算没换。
    let same = reserve_view_letter(&home, Some("q:")).expect("同一字母");
    assert_eq!(same.letter, "Q:");
    assert_eq!(same.replaced_from, None);
    // 明确换字母：记下旧字母并落盘。
    let free = free_letter(|candidate| imp::query_letter(candidate).is_some());
    if let Some(free) = free.filter(|candidate| candidate != "Q:") {
        let moved = reserve_view_letter(&home, Some(&free)).expect("换字母");
        assert_eq!(moved.letter, free);
        assert_eq!(moved.replaced_from.as_deref(), Some("Q:"));
        assert_eq!(
            load_record(&home).reserved.as_deref(),
            Some(free.as_str()),
            "新字母要落盘"
        );
        // 非法字母如实报错，记录不动。
        assert!(reserve_view_letter(&home, Some("A:")).is_err());
        assert_eq!(load_record(&home).reserved.as_deref(), Some(free.as_str()));
    }
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn retiring_generated_envs_renames_known_envs_and_keeps_their_content() {
    let home = temp_home("retire");
    let workspaces = crate::units::pure::layout::api::workspaces(&home);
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
    let legacy = crate::units::pure::layout::api::session(&home)
        .join("work")
        .join("agent")
        .join(".venv");
    std::fs::create_dir_all(&legacy).expect("建旧布局环境");
    let untouched = sandbox.join("proj").join("src");
    std::fs::create_dir_all(&untouched).expect("建普通目录");
    let retired = retire_generated_envs(&home, "Q:");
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
    // 再来一次：重名加序号，不覆盖上一次的结果。
    std::fs::create_dir_all(&envs[0]).expect("重建环境");
    let again = retire_generated_envs(&home, "Q:");
    assert!(
        again.iter().any(|path| path.ends_with(".venv.stale-q-2")),
        "重名要加序号：{:?}",
        again
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn records_carry_pid_and_creation_time_and_reject_the_pid_only_shape() {
    let record = Record {
        reserved: Some("Z:".to_string()),
        entries: vec![entry("Z:", r"D:\root", &[user(7, 1234)])],
    };
    let text = serde_json::to_string(&record).expect("序列化记录");
    assert!(
        text.contains(r#""created":1234"#) && text.contains(r#""reserved":"Z:""#),
        "记录要带上创建时刻与预留字母：{}",
        text
    );
    let back: Record = serde_json::from_str(&text).expect("反序列化记录");
    assert_eq!(back, record);
    // 旧格式（整份是数组、users 是裸 pid）不再被认：解析失败 → 按空记录处理，
    // 残留映射交给孤儿映射兜底回收，不会因 pid 复用被当成"还有人用"。
    let old = r#"[{"letter":"Z:","root":"D:\\root","users":[123]}]"#;
    assert!(serde_json::from_str::<Record>(old).is_err());
}

/// 目的：一套干净的临时私有区；盘符一律用 Q:，没映射时就等于"映射已不在"。
fn temp_home(name: &str) -> PathBuf {
    let home = std::env::temp_dir().join(format!(
        "solomni-view-drive-{}-{}",
        name,
        std::process::id()
    ));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(&home).expect("建临时私有区");
    home
}

#[test]
fn saving_no_entries_removes_the_record_file() {
    let home = temp_home("save-empty");
    save_record(
        &home,
        &Record {
            reserved: None,
            entries: vec![entry("Q:", r"D:\root", &[user(1, 10)])],
        },
    )
    .expect("写记录");
    assert!(record_path(&home).exists());
    save_record(&home, &Record::default()).expect("存空记录");
    assert!(!record_path(&home).exists(), "没有条目就不留文件");
    save_record(&home, &Record::default()).expect("再存一次空记录不算错");
    // 预留字母在、条目清空：文件留着，下次启动还要用它。
    save_record(
        &home,
        &Record {
            reserved: Some("Q:".to_string()),
            entries: Vec::new(),
        },
    )
    .expect("存只有预留字母的记录");
    assert!(record_path(&home).exists(), "预留字母要让记录文件留着");
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn sweep_removes_a_record_whose_mapping_is_gone() {
    // 映射已被撤、记录里还挂着死 pid 的样子（另一个实例正常退出撤了映射，记录没落盘）。
    let home = temp_home("sweep-gone");
    let root = home.join("product-root");
    std::fs::create_dir_all(&root).expect("建假产品根");
    save_record(
        &home,
        &Record {
            reserved: None,
            entries: vec![ViewEntry {
                letter: "Q:".to_string(),
                root: root.to_string_lossy().into_owned(),
                users: vec![user(0, 0)],
            }],
        },
    )
    .expect("写记录");
    assert!(record_path(&home).exists());
    sweep_view_drive(&home);
    assert!(
        !record_path(&home).exists(),
        "映射已不在的记录要在启动清扫里删掉"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn release_cleans_the_record_when_the_mapping_is_gone() {
    let home = temp_home("release-gone");
    let root = home.join("product-root");
    std::fs::create_dir_all(&root).expect("建假产品根");
    save_record(
        &home,
        &Record {
            reserved: None,
            entries: vec![ViewEntry {
                letter: "Q:".to_string(),
                root: root.to_string_lossy().into_owned(),
                users: vec![user(std::process::id(), 1)],
            }],
        },
    )
    .expect("写记录");
    release_view_drive(&home);
    assert!(
        !record_path(&home).exists(),
        "最后一个使用者注销后记录文件要一起清掉"
    );
    let _ = std::fs::remove_dir_all(&home);
}

#[test]
fn bounded_release_cleans_up_like_the_regular_one() {
    // 退出清理只肯等很短：锁空着时必须与常规释放同效，记录照样清掉。
    let home = temp_home("release-bounded");
    let root = home.join("product-root");
    std::fs::create_dir_all(&root).expect("建假产品根");
    save_record(
        &home,
        &Record {
            reserved: None,
            entries: vec![ViewEntry {
                letter: "Q:".to_string(),
                root: root.to_string_lossy().into_owned(),
                users: vec![user(std::process::id(), 1)],
            }],
        },
    )
    .expect("写记录");
    release_view_drive_within(&home, std::time::Duration::ZERO);
    assert!(!record_path(&home).exists(), "限时释放同样要清掉记录");
    let _ = std::fs::remove_dir_all(&home);
}
