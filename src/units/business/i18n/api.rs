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
        fence_blocked_line,
    );
}

/// 目的：围栏落点环节的名字（回执、裁决卡与警告都用它）。
pub fn fence_part_label(part: crate::kernel::contracts::fence::FencePart) -> &'static str {
    use crate::kernel::contracts::fence::FencePart as P;
    match part {
        P::Interpreter => "解释器安装目录",
        P::DataScope => "数据区",
        P::PrivateHome => "私有家目录",
        P::DataBoundary => "数据边界（这次执行要读写的根）",
        P::AuthorizedRead => "用户授权的只读根",
        P::Shared => "共享区",
        P::Parent => "数据边界的父目录",
        P::ContainerIdentity => "容器身份",
        P::Ledger => "授权台账",
        P::IntegrityLabel => "落点的完整性标签",
        P::Relay => "本产品可执行文件（回环中继）",
    }
}

/// 目的：这一环怎么补（一句可操作的话）。
pub fn fence_part_fix(part: crate::kernel::contracts::fence::FencePart) -> &'static str {
    use crate::kernel::contracts::fence::FencePart as P;
    match part {
        P::Interpreter => {
            "把解释器装在你自己拥有的目录里（属主不是你就改不动它的权限项），或请管理员放行那个安装目录"
        }
        P::DataScope => "把数据目录放进你自己拥有的位置",
        P::PrivateHome => "让这次工作的目录落在你自己拥有的位置（默认就在工作区里）",
        P::DataBoundary => "让这次工作的目录落在你自己拥有的位置（默认就在工作区里）",
        P::ContainerIdentity => "确认本机能建 AppContainer profile（受限会话里建不起来）",
        P::Ledger => "确认台账目录 data/state/ 可写（授权台账要落在那里）",
        P::IntegrityLabel => {
            "提权清掉这个目录的强制完整性标签（icacls 只能设级别、删不掉标签），或把落点换到未打标签的目录"
        }
        P::Relay => {
            "确认本产品可执行文件在你拥有的位置、这次调用读得到它（它自己不能被换成别的文件）"
        }
        P::AuthorizedRead | P::Parent | P::Shared => "这一次不影响围栏成立；下次想让它可达再补",
    }
}

/// 目的：一条「哪一环授不上」的人读句子（内核只给事实，句子在这里拼）。
pub fn fence_blocked_line(blocked: &crate::kernel::contracts::fence::FenceBlocked) -> String {
    let where_ = if blocked.path.as_os_str().is_empty() {
        String::new()
    } else {
        format!("（{}）", blocked.path.display())
    };
    format!(
        "{}{} 授不上：{}；怎么补：{}",
        fence_part_label(blocked.part),
        where_,
        blocked.why,
        fence_part_fix(blocked.part)
    )
}
