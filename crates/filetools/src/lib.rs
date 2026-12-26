//! 目的：产品无关的文件工具功能库：类型化操作 API，以及文本 / JSON 回执。
//! 管：`api` 的类型化操作（read / list / grep / diff / write / edit / patch / delete / move）、版本令牌、严格条件写、补丁、删移、搜索与 dry-run 预览。
//! 不管：产品根、权限 / 沙箱策略、缓存占位符、版本控制与业务文案；这些由调用方决定。
//! 联动：读写经 `solomni-fs` 的锁内事务；产品 `filetools` 单元把统一 commands 参数转成本库调用。

pub mod api;
// 旧的 argv 解析器只在测试里留作行为对照；不在库的公开面。
#[cfg(test)]
mod cli;
mod diff;
mod error;
mod grep;
#[cfg(test)]
mod help;
mod ops;
mod patch;
mod paths;
mod read;
mod text;

#[cfg(test)]
mod tests;

#[cfg(test)]
pub use cli::run;
#[cfg(test)]
pub use help::help;
