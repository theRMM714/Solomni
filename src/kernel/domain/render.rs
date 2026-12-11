//! 目的：内核机制把**结构化说明**交给外面的渲染器——机制只产生 `Note`，不持有任何产品文案。
//! 管：渲染器的安装（`install`）、按说明渲染（`render`）与回执渲染（`render_receipt`）；未安装时回退成稳定码 + 参数。
//! 不管：词表、语言选择与 Fluent 语法（在用户态的 i18n 单元）；说明的语义（在产生它的机制）。
//! 联动：入口在启动时装一次（`units::pure::i18n::install_kernel_renderer`）；内核测试不装，按回退形态断言稳定码。

use crate::kernel::contracts::fence::FenceBlocked;
use crate::kernel::contracts::note::Note;
use std::sync::OnceLock;

/// 目的：把一条结构化说明渲染成人读文本（语言由实现方决定）。
pub type NoteRenderer = fn(&Note) -> String;

/// 目的：把「正文 + 说明」渲染成一份回执（语言由实现方决定）。
pub type ReceiptRenderer = fn(&str, &[Note]) -> String;

/// 目的：把一条「哪一环授不上」的事实渲染成人读句子（语言由实现方决定）。
pub type BlockedRenderer = fn(&FenceBlocked) -> String;

static NOTE_RENDERER: OnceLock<NoteRenderer> = OnceLock::new();
static RECEIPT_RENDERER: OnceLock<ReceiptRenderer> = OnceLock::new();
static BLOCKED_RENDERER: OnceLock<BlockedRenderer> = OnceLock::new();

/// 目的：装一次渲染器（组合根启动时调用；重复安装忽略后者）。
pub fn install(note: NoteRenderer, receipt: ReceiptRenderer, blocked: BlockedRenderer) {
    let _ = NOTE_RENDERER.set(note);
    let _ = RECEIPT_RENDERER.set(receipt);
    let _ = BLOCKED_RENDERER.set(blocked);
}

/// 目的：把一条说明渲染成文本；没有渲染器时回退成「稳定码 + 参数」，测试与探针据此断言契约。
pub fn render(note: &Note) -> String {
    match NOTE_RENDERER.get() {
        Some(f) => f(note),
        None => fallback(note),
    }
}

/// 目的：把正文与说明渲染成回执；没有渲染器时正文原样 + 回退的说明行。
pub fn render_receipt(payload: &str, notes: &[Note]) -> String {
    match RECEIPT_RENDERER.get() {
        Some(f) => f(payload, notes),
        None => {
            let mut out = payload.to_string();
            for note in notes {
                if !out.is_empty() {
                    out.push('\n');
                }
                out.push_str(&fallback(note));
            }
            out
        }
    }
}

/// 目的：把一条落点授不上的事实渲染成人读句子；没有渲染器时回退成「环节 + 路径 + 原因」，测试据此断言事实。
pub fn blocked(b: &FenceBlocked) -> String {
    match BLOCKED_RENDERER.get() {
        Some(f) => f(b),
        None => {
            let where_ = if b.path.as_os_str().is_empty() {
                String::new()
            } else {
                format!("（{}）", b.path.display())
            };
            format!("{:?}{} blocked: {}", b.part, where_, b.why)
        }
    }
}

/// 目的：未安装渲染器时的稳定形态：`code(key=value, …)`，不带任何自然语言。
fn fallback(note: &Note) -> String {
    let mut out = note.code.clone();
    if !note.args.is_empty() {
        out.push('(');
        for (i, (key, value)) in note.args.iter().enumerate() {
            if i > 0 {
                out.push_str(", ");
            }
            out.push_str(key);
            out.push('=');
            out.push_str(value);
        }
        out.push(')');
    }
    out
}
