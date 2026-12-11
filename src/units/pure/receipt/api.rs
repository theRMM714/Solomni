//! 目的：产品回执码表的对外面——单元与呈现层只经本面取稳定码。
//! 管：重导出 domain 的全部常量与 `ALL`。
//! 不管：码的含义与渲染（i18n）；内核机制码（kernel 的 note 契约）。
//! 联动：i18n 目录覆盖与各业务单元。

pub use crate::units::pure::receipt::domain::*;
