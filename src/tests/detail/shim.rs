//! 目的：便携 shim 的 unix 适配器边界用例。
//! 管：真实目录 / 文件上的同址判定（含点段写法与父子目录）。
//! 不管：渲染转义字符串（在 `system/detail/setup/shim/unix.rs` 的内联纯函数用例）。
//! 联动：`src/units/business/system/detail/setup/shim/unix.rs`；隔离根 `tests::scratch`。

use crate::tests::scratch;
use crate::units::business::system::detail::setup::shim::same_path;

/// 目的：同址判定两档都准：同一文件（含不同写法）为真，父子目录为假。
#[test]
fn same_path_compares_same_file_not_spelling() {
    let dir = scratch("shim-same-path");
    let file = dir.join("solomni");
    std::fs::create_dir_all(&dir).expect("建目录");
    std::fs::write(&file, "").expect("建文件");
    assert!(same_path(&file, &dir.join("solomni")));
    assert!(same_path(&file, &dir.join(".").join("solomni")));
    assert!(!same_path(&file, &dir.join("other")));
    assert!(!same_path(&dir, &file));
    let _ = std::fs::remove_dir_all(&dir);
}
