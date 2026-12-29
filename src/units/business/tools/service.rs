//! 目的：工具单元的**声明持有者**——工具总表、名字表与命令簿的只读句柄（执行端口已归 `sandbox` 执行服务）。
//! 管：状态是 `domain` 的 `SystemTools`（工具总表与名字表）；出站端口是 `SystoolsSource`（加载）；`Tools` 的读面。
//! 不管：纯规则（在 `domain/`）；`systools/` 的 yaml 加载在 `detail/yaml_systools.rs`；哪些工具进 Agent 面由开放配置在会话装配机里决定；执行与围栏在 `sandbox`。
//! 联动：对外 `Tools`（见 `api.rs`）；装配在 `main.rs`。

use crate::units::business::tools::api::{ToolBook, Tools};
use crate::units::business::tools::domain::table::SystemTools;
use crate::units::business::tools::ports::SystoolsSource;

/// 目的：工具单元的声明持有者——持总表与命令簿，按用例答话。
pub struct ToolsService {
    catalog: SystemTools,
    commands: std::sync::Arc<solomni_cli::CommandBook>,
}

impl ToolsService {
    /// 目的：组合根专用构造——总表由加载器读进来，命令簿由组合根注入。
    pub fn new(
        source: &dyn SystoolsSource,
        commands: std::sync::Arc<solomni_cli::CommandBook>,
    ) -> Result<ToolsService, String> {
        Ok(ToolsService {
            catalog: source.load(commands.as_ref())?,
            commands,
        })
    }
}

impl Tools for ToolsService {
    fn book(&self) -> ToolBook {
        self.catalog.tools.clone()
    }

    fn command_book(&self) -> std::sync::Arc<solomni_cli::CommandBook> {
        std::sync::Arc::clone(&self.commands)
    }

    fn reserved_agents(&self) -> Vec<String> {
        self.catalog.reserved_agents.clone()
    }

    fn reserved_modules(&self) -> Vec<String> {
        self.catalog.reserved_modules.clone()
    }

    fn problems(&self) -> Vec<String> {
        self.catalog.problems()
    }
}
