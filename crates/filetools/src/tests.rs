//! 目的：`solomni-filetools` 的行为单测入口——模块划分见各子文件；都通过公开 `run` / `help` 走临时目录里的真实文件与 `solomni-fs` 事务。
//! 管：只声明测试子模块；用例分布在 `tests/` 目录：写类、读列、搜索、CLI 与补丁纯规则。
//! 不管：锁定机制的底层实现（在 `crates/fs` 的测试）；产品集成与 shell 围栏（由调用方测）。
//! 联动：只依赖本 crate 的公开入口、标准库临时目录与 `solomni-fs` 的哈希；不依赖 kernel / testkit。

mod api;
mod cli;
mod diff;
mod mutations;
mod patch_parse;
mod reading;
mod search;
mod support;
