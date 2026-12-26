//! 目的：产品无关的文件工具库与 `solomni filetools` CLI 实现入口。
//! 管：`run`（执行一条命令，stdin / stdout 由调用方注入并返回退出码）与 `help`（总览或单条命令帮助）；版本令牌、严格条件写、补丁、删移、搜索、只读 diff 与 dry-run 预览。
//! 不管：产品根、权限 / 沙箱策略、缓存占位符、版本控制与业务文案；这些由调用方决定。
//! 联动：读写经 `solomni-fs` 的锁内事务；`solomni filetools` 独立入口转调本库。

mod cli;
mod diff;
mod error;
mod grep;
mod help;
mod ops;
mod patch;
mod paths;
mod read;
mod text;

#[cfg(test)]
mod tests;

pub use cli::run;
pub use help::help;
