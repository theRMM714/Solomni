//! 目的：`cow` 的兜底后端——没有已知的写时复制机制。
//! 管：如实返回「不支持」，由调用方全量拷贝。
//! 不管：预算、回收与文案。
//! 联动：由 `crates/kernel/src/kernel/detail/cow.rs` 在其它平台选中。

use std::path::Path;

/// 目的：未知平台一律不支持写时复制。
pub(crate) fn clone_file(_from: &Path, _to: &Path) -> bool {
    false
}
