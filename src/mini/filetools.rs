//! 目的：solomni-mini 复用产品 filetools 单元的原实现（api + service），不另复制命令/文案。

#[path = "../units/business/filetools/api.rs"]
pub mod api;
#[path = "../units/business/filetools/service.rs"]
mod service;
