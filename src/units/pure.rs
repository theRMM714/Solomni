//! 目的：纯层——`pure` 种类的单元住在这里：无 IO、无状态、无端口，规则可穷举测试。
//! 管：`pure` 的目录归属；路径就是「纯」这条硬不变量的编码（判据见 docs/architecture/direction.md）。
//! 不管：种类本身——种类由 units.yaml 认定，换种类不搬家；盘主归 src/units/resource/，其余角色平铺。
//! 联动：门禁按 src/units/pure/ 双向对账 `pure`（tests/gates/structure/units.js 的 shapeProblems 与 pureProblems）。

pub mod boot;
pub mod exec_model;
pub mod layout;
pub mod permission;
pub mod receipt;
pub mod registry_model;
pub mod taskchain;
pub mod tool_names;
