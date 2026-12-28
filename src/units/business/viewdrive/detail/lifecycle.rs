//! 目的：视图盘生命周期的跨平台门面——分配、清扫、释放、字母预留与路径编解码入口。
//! 管：按平台把这些动作交给后端；非 Windows 恒为不可用（字母预留也随之不产生）。
//! 不管：盘符分配与登记细节（在 `view_drive/windows.rs`）；调用时机（组合根）。
//! 联动：`src/units/business/viewdrive/api.rs` 重导出；`src/main.rs` 的启动 / 退出钩子与沙箱路径编解码使用。

use std::path::Path;
use std::sync::Arc;

use crate::kernel::ports::PathCodec;
use crate::units::business::viewdrive::domain::ViewLetterChange;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as backend;
#[cfg(all(windows, test))]
pub(crate) use windows::cleanup;
#[cfg(not(windows))]
mod unix;
#[cfg(not(windows))]
use unix as backend;

/// 目的：分配本实例的视图盘；返回是否真的分配了。
pub fn begin(root: &Path) -> bool {
    backend::begin(root)
}

/// 目的：只清扫视图盘的崩溃残留（不分配盘符）；返回撤掉的盘符个数（没有视图盘恒 0）。
pub fn sweep(root: &Path) -> usize {
    backend::sweep(root)
}

/// 目的：退出时注销本进程的视图盘登记。
pub fn release(root: &Path) {
    backend::release(root)
}

/// 目的：沙箱用的路径编解码器；没有视图盘时给 `None`。
pub fn codec() -> Option<Arc<dyn PathCodec>> {
    backend::codec()
}

/// 目的：视图盘开关现在生效吗——非 Windows 恒 `false`。
pub fn enabled() -> bool {
    backend::enabled_now()
}

/// 目的：定或换预留字母（`want` 给出就用它，没给就沿用现有的）。
/// 返回：定下的字母、换字母时的旧字母与被标成待重建的环境目录。
pub fn reserve_letter(root: &Path, want: Option<&str>) -> Result<ViewLetterChange, String> {
    backend::reserve_letter(root, want)
}
