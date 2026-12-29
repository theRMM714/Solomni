//! 目的：执行与作业模型的纯定义——只放不依赖 IO、状态与端口的事实。
//! 管：`exec_selection`（执行在哪一侧与选型事实）、`job`（长任务进度快照）、`need`（前置要求与补法）、`budget`（送回模型前的回执预算与截断）、`audit`（动作审计措辞）。
//! 不管：这些值从哪读、写到哪（登记处与会话 meta 在 `mechanism`）；执行流程（vm / provision）。
//! 联动：由 src/units/pure/exec_model/api.rs 对外导出；纯单元的硬判据见 rules/architecture/direction.md。

pub mod audit;
pub mod budget;
pub mod exec_selection;
pub mod handler;
pub mod job;
pub mod need;
