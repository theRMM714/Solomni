//! 目的：solomni-mini 本地 CLI 在主程序测试里的真实边界用例。
//! 管：本地命令书是声明的子集；filetools read 在真实文件上的端到端执行。
//! 不管：bin 入口分发（`src/bin/solomni-mini.rs`）；work 端点转发（`crate::mini` 之外的 bin 分支）。
//! 联动：`src/units/business/filetools/local_cli.rs`、`src/mini/filetools.rs`；隔离根 `tests::scratch`。

use crate::tests::scratch;
use crate::units::business::filetools::local_cli::{local_book, run_filetools};

#[test]
fn local_book_is_the_declared_local_cli_subset() {
    let book = local_book().expect("本地命令书能建");
    assert_eq!(book.commands().len(), 26);
    assert!(
        book.commands()
            .iter()
            .all(|c| c.name.starts_with("filetools_") || c.name.starts_with("work_cli_"))
    );
    assert!(!book.commands().iter().any(|c| c.name == "shell"));
}

#[test]
fn filetools_read_runs_locally_without_core() {
    let dir = scratch("mini-smoke");
    let path = dir.join("a.txt");
    std::fs::write(&path, "hello\n").expect("write");
    let args = vec![
        "filetools".to_string(),
        "read".to_string(),
        path.display().to_string(),
        "--json".to_string(),
    ];
    let book = local_book().expect("本地命令书能建");
    assert_eq!(run_filetools(&args, &book), 0);
    let _ = std::fs::remove_dir_all(&dir);
}
