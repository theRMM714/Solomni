//! 目的：判断读过的那些行在当前内容里还在不在原样——按行窗口内容指纹对齐，不看行号。
//! 管：行窗口指纹判定与 `ReadVerdict`。
//! 不管：文件怎么取（service + ports）、读事实形状（workbench 契约）。
//! 联动：context service 的过期判定调用这里。

use crate::units::business::context::api::{ReadVerdict, window_digest};

/// 目的：判断 `from..=to` 行窗口在当前文本里是否原样还存在。
pub fn window_present(text: &str, from: u64, to: u64, digest: &str) -> bool {
    if digest.is_empty() || from == 0 || from > to {
        return false;
    }
    let len = (to - from + 1) as usize;
    let lines: Vec<&str> = text.lines().collect();
    if len == 0 || lines.len() < len {
        return false;
    }
    lines
        .windows(len)
        .any(|window| window_digest(window) == digest)
}

/// 目的：给定当前内容与读取时的整份指纹，给出这一条读的判决。
pub fn verdict(
    current_hash: &str,
    current_text: &str,
    read_hash: &str,
    from: u64,
    to: u64,
    digest: &str,
) -> ReadVerdict {
    if current_hash == read_hash {
        ReadVerdict::SameVersion
    } else if window_present(current_text, from, to, digest) {
        ReadVerdict::Shifted
    } else {
        ReadVerdict::Changed
    }
}
