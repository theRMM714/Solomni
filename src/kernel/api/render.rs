//! 目的：说明渲染器的对外面——组合根装一次，内核机制只产生结构化说明。
//! 管：`install`（装渲染器）。
//! 不管：词表与语言选择（在用户态的 i18n 单元）；说明的形状（在 `contracts::note`）。
//! 联动：i18n 单元的 `install_kernel_renderer` 与入口的启动装配。

pub use crate::kernel::domain::render::install;
