//! 目的：内核测试的盘面夹具——按产品布局造一个台账目录，供需要真实文件系统的内核用例使用。
//! 管：`state(install)` = `<install>/data/state`（测试夹具，不是产品代码）。
//! 不管：产品盘面的正式定义（在 `units::pure::layout`）；内核生产代码不认识任何产品路径。
//! 联动：只在 `#[cfg(test)]` 下编译；内核测试用它造临时台账目录。

use std::path::{Path, PathBuf};

/// 目的：台账目录（测试夹具）：`<install>/data/state`。
pub(crate) fn state(install: &Path) -> PathBuf {
    install.join("data").join("state")
}
