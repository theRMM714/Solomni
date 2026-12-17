//! 目的：CLI 终端共用的薄助手：取参数的 text / num、当前回执语言与一次动作的回执打印适配。
//! 管：`Faces` → runtime `CliActionHost` 的终端侧语言 / 输出适配；**不含任何业务命令实现**。
//! 不管：命令语义与 handler（已在 runtime 单元的 `cli_commands.rs`）、参数校验与输出排版决策。
//! 联动：`flows.rs` / `handlers.rs` 调用这些助手；实际动作分派与回执排版在 runtime。

use crate::presentation::faces::Faces;
use crate::units::business::runtime::api::CommandCall;
use serde_json::Value;

/// 目的：从已校验的参数里取一个字符串（缺省 = None）。
pub(super) fn text(args: &Value, name: &str) -> Option<String> {
    args.get(name)
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}

/// 目的：当前设置的语言（读不到设置时用源语言）；回执文案统一按它渲染。
pub(super) fn receipt_lang(faces: &Faces) -> crate::units::business::i18n::api::Lang {
    match faces.registry.settings() {
        Ok(s) => crate::units::business::i18n::api::pick(&s.lang),
        Err(_) => crate::units::business::i18n::api::Lang::source(),
    }
}

/// 目的：执行一次用户动作并按 CLI 习惯输出（`--json` 时原样给机器读的结果）；返回退出码。
pub(super) fn act_and_print(faces: &Faces, call: CommandCall, json: bool) -> i32 {
    let lang = receipt_lang(faces);
    let mut emit = |line: &str| outln!("{}", line);
    crate::units::business::runtime::api::action_and_print(
        &*faces.commands,
        lang,
        json,
        call,
        &mut emit,
    )
}
