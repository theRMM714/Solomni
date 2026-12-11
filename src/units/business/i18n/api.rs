//! 目的：文案单元的对外面——语言选择、按说明渲染、枚举词与回执文本。
//! 管：重导出 `Lang` / `available` / `is_available` / `resolve` / `pick` / `pick_with` / `enum_word` /
//!   `messages` / `render` / `render_notes` / `render_receipt` / `label`，以及 `install_kernel_renderer`。
//! 不管：词表内容（在 domain 的语言表里）。
//! 联动：内核经 `kernel::api::render` 收到的渲染器就是这里装的；呈现层与单元直接调本面。

#[allow(unused_imports)] // 单元契约面：其它单元与呈现层按需取，当前调用点不全
pub use crate::units::business::i18n::domain::{
    Lang, SOURCE_LANG, available, enum_word, is_available, label, messages, pick, pick_with,
    render, render_notes, render_receipt, resolve,
};

/// 目的：把源语言的渲染器装进内核（组合根启动时调一次）。
/// 约束：只装一次；内核在没有渲染器时回退成稳定码 + 参数。
pub fn install_kernel_renderer() {
    crate::kernel::api::render::install(
        |note| render(Lang::source(), note),
        |payload, notes| render_receipt(Lang::source(), payload, notes),
    );
}
