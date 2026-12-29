//! 目的：工具说明块素材——模块工具清单与参数段，只与本席沙箱和模块有关，装配期算一次随回合注入。
//! 管：`ToolNotes` 与 `tool_notes`；模块工具的实际渲染在 `module_tools`。
//! 不管：模块清单读取（`catalog::modules`）；提示词册渲染（`prompt`）。
//! 联动：装配机（`assemble`）经 `agentloop::api` 取用；模块工具渲染在 `module_tools`。

/// 目的：工具说明块的素材（装配期算一次，随回合注入）。
#[derive(Debug, Clone, Default)]
pub struct ToolNotes {
    pub module_tools: String,
    /// 目的：模块工具与已就绪服务操作的参数合并成一段；标题只出现一次（服务行由装配方传入）。
    pub module_tool_params: String,
}

pub fn tool_notes(
    prompt: &dyn crate::units::business::prompt::api::Prompt,
    modules: &[crate::units::business::catalog::modules::api::Module],
    service_param_sections: &[String],
) -> ToolNotes {
    ToolNotes {
        module_tools: crate::units::business::agentloop::domain::module_tools::module_tools(
            modules,
        ),
        module_tool_params:
            crate::units::business::agentloop::domain::module_tools::module_tool_params(
                prompt,
                modules,
                service_param_sections,
            ),
    }
}
