//! 目的：工具单元的出站端口——工具总表与名字表的加载（机制在适配层）。
//! 管：`SystoolsSource` 与它的数据形态（`SystemTools`）。
//! 不管：外部进程执行与围栏授权释放——那是 kernel 共享的 `ProcessRunner` / `FenceHost`。
//! 联动：由 `service.rs` 持有（R12）；kernel 端口见 `crates/kernel/src/kernel/ports.rs`。

use crate::units::business::tools::domain::table::SystemTools;

/// 目的：工具总表与名字表的加载端口：读 `各单元的 cli_commands.yaml` + `systools/names.yaml`（机制在适配层）。
pub trait SystoolsSource {
    /// 目的：读系统工具与保留名；工具声明从组合根注入的命令簿派生，不再另读中央命令文件。
    fn load(&self, commands: &solomni_cli::CommandBook) -> Result<SystemTools, String>;
}
