//! 目的：系统工具保留名（纯领域词汇）——十个名字常量与内置 / 执行 / 自由格式判定的唯一家。
//! 管：单元的模块根（api 入站面 + domain 纯定义）；保留名常量与 is_builtin / is_exec / is_freeform / names / refuse 的归属。
//! 不管：参数校验、观察账本、回执拼装、预算上限与补丁声明（在 tools）；预算截断机制（在 kernel）；任何 IO 与状态。
//! 联动：tools::api 从这里重导出迁出的词汇；agentloop 的纯词汇直接经 api 向下取用；纯层判据见 docs/architecture/direction.md。

pub mod api;
pub mod domain;
