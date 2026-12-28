//! 目的：产品侧的 filetools 命令单元——`solomni filetools` 的 commands 声明与 CLI 适配。
//! 管：9 条 filetools 命令的声明（`commands.yaml`）、参数到功能库调用的编排、文本 / JSON 回执的转交。
//! 不管：文件读写与 CAS 规则（在 solomni-filetools 功能库）；围栏与权限（执行它的 shell）；命令目录的通用投影（tools / presentation）。
//! 联动：api::commands() 由 presentation/cli/catalog 收进 CommandBook；CLI handler 在 presentation/cli。

pub mod api;
mod service;

#[cfg(test)]
pub(crate) mod local_cli;
