//! 目的：构建缓存卷在真实 shell / 文件锁上的边界用例。
//! 管：guest 侧脚本的 POSIX 语法与参数引用、构建锁独占与残锁恢复、脚本对植入值的转义。
//! 不管：脚本拼装细节（`maintenance/builds/detail/cache.rs` 内联语义结构断言）；构建状态机（service）。
//! 联动：`maintenance/builds/detail/cache.rs`、`kernel::api::lock`；隔离根 `tests::scratch`。

use crate::tests::scratch;
use crate::units::business::maintenance::builds::detail::cache::{
    DEVICE, MOUNT, cleanup_script, module_dir, module_script, mount_script_with, sh_quote,
    sync_in_script, sync_out_script, tmp, usage_script,
};
use std::time::Duration;

/// 目的：脚本构造函数把调用方给的值（epoch、模块 id、源/目标路径、入口、保留列表）按 sh 单引号规则嵌入。
/// 约束：只断言植入值被原样转义、不钉脚本实现的固定措辞。
#[test]
fn guest_scripts_quote_planted_values() {
    let epoch = "epoch-'\"$; echo injected";
    let mount = mount_script_with(epoch, 0, &[], &[]);
    assert!(mount.contains(&sh_quote(epoch)), "{} missing epoch", mount);
    assert!(mount.contains(&sh_quote(MOUNT)), "{} missing mount", mount);
    assert!(
        mount.contains(&sh_quote(DEVICE)),
        "{} missing device",
        mount
    );

    let id = "indexer'id";
    let module = module_script(id, epoch);
    assert!(
        module.contains(&sh_quote(&module_dir(id))),
        "{} missing module dir",
        module
    );
    assert!(
        module.contains(&sh_quote(epoch)),
        "{} missing epoch",
        module
    );

    let src = "/solomni-host/d/it's a module";
    let entry = "tools/it's";
    let sync_in = sync_in_script(id, src, Some(entry));
    assert!(sync_in.contains(&sh_quote(src)), "{} missing src", sync_in);
    assert!(
        sync_in.contains(&sh_quote(entry)),
        "{} missing entry",
        sync_in
    );

    let dst = "/solomni-host/d/it's a destination";
    let entries = ["build/it's".to_string()];
    let sync_out = sync_out_script(id, dst, &entries);
    assert!(
        sync_out.contains(&sh_quote(dst)),
        "{} missing dst",
        sync_out
    );
    assert!(
        sync_out.contains(&sh_quote(&entries[0])),
        "{} missing entry",
        sync_out
    );

    let cleanup = cleanup_script(id);
    assert!(cleanup.contains(&sh_quote(&tmp(id))), "{}", cleanup);
    assert!(cleanup.contains(&sh_quote(MOUNT)), "{}", cleanup);
    let usage = usage_script();
    assert!(usage.contains(&sh_quote(MOUNT)), "{}", usage);

    assert_eq!(sh_quote("a'b"), "'a'\\''b'");
}

/// 目的：guest 侧脚本要能被 POSIX sh 解析——语法错误会让整个构建停在挂载那一步。
/// 约束：只在 unix 车道跑（guest 就是 Linux；宿主没有 sh 时如实记环境跳过，不算通过）。
#[cfg(unix)]
#[test]
fn guest_scripts_parse_as_posix_sh() {
    let scripts = [
        (
            "mount",
            mount_script_with("v1", 3600, &["keep".to_string()], &["gone".to_string()]),
        ),
        ("module", module_script("indexer", "e1")),
        (
            "sync_in",
            sync_in_script("indexer", "/solomni-host/d/m", Some("tools/build")),
        ),
        (
            "sync_out",
            sync_out_script(
                "indexer",
                "/solomni-host/d/m",
                &["build/indexer".to_string()],
            ),
        ),
        ("cleanup", cleanup_script("indexer")),
        ("usage", usage_script()),
    ];
    for (name, script) in scripts {
        let out = std::process::Command::new("sh")
            .arg("-n")
            .arg("-c")
            .arg(&script)
            .output();
        let out = match out {
            Ok(o) => o,
            Err(_) => {
                eprintln!("[探针] 本机没有可用的 sh，跳过 guest 脚本语法用例");
                return;
            }
        };
        assert!(
            out.status.success(),
            "{} 脚本不是合法的 sh：{}\n{}",
            name,
            String::from_utf8_lossy(&out.stderr),
            script
        );
    }
}

/// 目的：`sh_quote` 的输出交给真实 sh 解释后逐字节还原原文（含引号、美元、反引号、换行）。
/// 约束：只在 unix 车道跑；宿主没有 sh 时如实记环境跳过。
#[cfg(unix)]
#[test]
fn sh_quote_round_trips_through_sh() {
    let text = "a'b \"$HOME\" \\ `cmd` ; echo injected\nline2";
    let script = format!("printf '%s' {}", sh_quote(text));
    let out = std::process::Command::new("sh")
        .arg("-c")
        .arg(&script)
        .output();
    let out = match out {
        Ok(o) => o,
        Err(_) => {
            eprintln!("[探针] 本机没有可用的 sh，跳过 sh_quote 往返用例");
            return;
        }
    };
    assert!(
        out.status.success(),
        "sh 解析失败：{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout), text);
}

/// 目的：锁是独占的——第二把拿不到、放掉后能再拿；残留的锁文件（崩溃留下的）不阻塞。
#[test]
fn lock_is_exclusive_and_survives_leftover_files() {
    let root = scratch("build-lock");
    let path = root.join("v.lock");
    let held =
        crate::kernel::api::lock::lock_within(&path, Duration::from_millis(50), "构建缓存卷")
            .expect("第一把要拿得到");
    let err = crate::kernel::api::lock::lock_within(&path, Duration::from_millis(50), "构建缓存卷")
        .expect_err("第二把要拿不到");
    assert!(err.contains("构建缓存卷"), "{}", err);
    drop(held);
    // drop 会 close；并行用例 fork 的子进程在 exec 前会短暂继承同一个 open file description
    // （CLOEXEC 只在 exec 时生效），锁可能晚一个调度窗口才消失；超过 2 秒就是泄漏。
    let deadline = std::time::Instant::now() + Duration::from_secs(2);
    while crate::kernel::api::lock::held(&path, "构建缓存卷").expect("要能问") {
        assert!(
            std::time::Instant::now() < deadline,
            "句柄放掉后不该再算被持有"
        );
        std::thread::sleep(Duration::from_millis(10));
    }
    std::fs::write(&path, "pid 999999 at dead").expect("写残锁");
    let again =
        crate::kernel::api::lock::lock_within(&path, Duration::from_millis(50), "构建缓存卷");
    assert!(again.is_ok(), "残留的锁文件不该阻塞");
    drop(again);
    let _ = std::fs::remove_dir_all(&root);
}
