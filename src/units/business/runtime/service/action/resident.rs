//! 目的：常驻服务的动作面入口——控制生命周期、确认 / 保留操作定义（human-only）。
//! 管：control_resident 的 action 分发与结果形状。
//! 不管：常驻服务的状态与批准逻辑（在 residents）；其他动作（在 action.rs 与同目录子模块）。
//! 联动：父模块 action.rs 的 execute_action 调用 control_resident_action；常驻服务入站面在 residents::api。

use super::*;

impl Handle {
    /// 目的：control_resident 动作：start / stop / enable / disable / approve / keep_old。
    /// 错误：动作名不在表内、服务未运行 / 刷新验证失败 / 落盘失败等（来自 residents 的如实原因）。
    pub(super) fn control_resident_action(
        &self,
        args: &serde_json::Value,
    ) -> Result<CommandResult, String> {
        let s = |k: &str| {
            args.get(k)
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string()
        };
        let module = s("module");
        let name = s("name");
        let lease = s("lease");
        match s("action").as_str() {
            "start" => {
                let list = self.residents.start(&module, &name, &lease)?;
                let names: Vec<&str> = list.iter().map(|o| o.name.as_str()).collect();
                Ok(CommandResult::Done(
                    serde_json::json!({ "ok": true, "operations": names }),
                ))
            }
            "stop" => {
                self.residents.stop(&module, &name)?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "enable" => {
                self.modules.set_service_enabled(&module, &name, true)?;
                let list = self.residents.start(&module, &name, &lease)?;
                let names: Vec<&str> = list.iter().map(|o| o.name.as_str()).collect();
                Ok(CommandResult::Done(
                    serde_json::json!({ "ok": true, "operations": names }),
                ))
            }
            "disable" => {
                self.residents.stop(&module, &name)?;
                self.modules.set_service_enabled(&module, &name, false)?;
                Ok(CommandResult::Done(serde_json::json!({ "ok": true })))
            }
            "approve" => {
                let detail = self.residents.approve_operations(&module, &name)?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true,
                    "service": detail.to_json(),
                })))
            }
            "keep_old" => {
                let detail = self.residents.keep_old_operations(&module, &name)?;
                Ok(CommandResult::Done(serde_json::json!({
                    "ok": true,
                    "service": detail.to_json(),
                })))
            }
            other => Err(format!(
                "control_resident 不支持的动作：{}（可用：start / stop / enable / disable / approve / keep_old）",
                other
            )),
        }
    }
}
