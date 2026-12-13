//! 目的：工具拒绝回执与可用清单——四种发现类失败共用同一份措辞，避免各写一套。
//! 管：`available_tools`（按形态列 wire/canonical id）、`refuse`（不附清单）、`deny`（附清单）。
//! 不管：派发与执行（在 `tools.rs`）、声明面（在 `decls.rs`）。
//! 联动：`tools.rs` 的 unknown / ambiguous / 越权分支调用。

use crate::kernel::api::types::ToolOutcome;
use crate::units::business::agentloop::api::ToolFace;

/// 目的：可用的外部工具清单：只列这一回合工具面上真有的东西；原生列线上名，信封列 canonical id。
pub(crate) fn available_tools(face: &ToolFace) -> String {
    let mut list: Vec<String> = Vec::new();
    for (id, mt) in &face.modules {
        for name in mt.commands.keys().chain(mt.services.keys()) {
            let canonical = format!("{}.{}", id, name);
            if face.allowed.contains(&canonical) {
                let label = if face.mode.native_surface() {
                    format!("{}_{}", id, name)
                } else {
                    canonical
                };
                if !list.contains(&label) {
                    list.push(label);
                }
            }
        }
    }
    for id in face.allowed.iter().filter(|id| !id.contains('.')) {
        if !list.contains(id) {
            list.push(id.clone());
        }
    }
    list.join("、")
}

/// 目的：拒绝回执，**不**附工具清单——档位、确认、放行、参数这类拒绝与换个工具无关。
pub(crate) fn refuse(why: String) -> ToolOutcome {
    ToolOutcome::new(false, why)
}

/// 目的：发现类拒绝（没指明模块 / 没有这个模块 / 模块没声明这个工具）：把可选范围说回去。
pub(crate) fn deny(face: &ToolFace, why: String) -> ToolOutcome {
    ToolOutcome::new(
        false,
        format!(
            "{}\n可用：{}",
            why.trim_end_matches('。'),
            available_tools(face)
        ),
    )
}
