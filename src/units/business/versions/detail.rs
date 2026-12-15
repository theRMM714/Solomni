//! 目的：版本库单元的产品侧机制实现（由组合根构造并作为端口注入）。
//! 管：锚点索引读写与会话 work 目录清点（`FsWorkAux`）；不碰版本控制语义。
//! 不管：端口定义（在 ports.rs）；版本控制语义（solomni-work）；目录布局（workspace topology）。
//! 联动：组合根构造 `FsWorkAux` 并注入 `VersionService`；端口在 ports.rs。

pub mod anchors;

pub use anchors::FsWorkAux;
