//! 目的：事件流视图助手——把 Core 吐出的事件流还原成「用户看到的那几行」。
//! 管：裁决卡回答、转录行/工具行的视图与文本、某段文字的在场与否。
//! 不管：造会话与名单（`session.rs`）、通道替身（`chat.rs`）。
//! 联动：`src/units/business/runtime/api.rs` 的 `SessionEvent` 与呈现层的 `LineView`。

use super::*;

/// 目的：事件流里的转录行视图：(id, line, 是否是 tool 行)。
pub(crate) fn transcript_rows(events: &[SessionEvent]) -> Vec<(u64, String, bool)> {
    events
        .iter()
        .flat_map(|e| match e {
            SessionEvent::Transcript(ls) => ls
                .iter()
                .map(|l| (l.id, l.render(), l.tool.is_some()))
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        })
        .collect()
}

/// 目的：事件流里的工具调用视图（tool 行携带的那个）。
pub(crate) fn tool_views(
    events: &[SessionEvent],
) -> Vec<crate::units::business::transcript::api::ToolCallView> {
    events
        .iter()
        .flat_map(|e| match e {
            SessionEvent::Transcript(ls) => {
                ls.iter().filter_map(|l| l.tool.clone()).collect::<Vec<_>>()
            }
            _ => Vec::new(),
        })
        .collect()
}

/// 目的：事件流里 tool 行的行文本（给人看的那一行）。
pub(crate) fn tool_line_texts(events: &[SessionEvent]) -> Vec<String> {
    events
        .iter()
        .flat_map(|e| match e {
            SessionEvent::Transcript(ls) => ls
                .iter()
                .filter(|l| l.tool.is_some())
                .map(|l| l.render())
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        })
        .collect()
}
