//! 目的：solomni-mini 共享的本地 CLI 模块——只含可本地执行的产品命令。
//! 管：`filetools` 的名称映射与本地子命令实现——指向产品 filetools 单元的原 api / service / local_cli。
//! 不管：命令声明、参数解析与 work 端点转发（分别在各单元 commands.yaml 与 bin 入口）；核心 / UI / LLM。
//! 联动：`src/bin/solomni-mini.rs` 用 `#[path]` 引入；产品的 filetools 单元是同一份实现。

#[path = "mini/filetools.rs"]
pub mod filetools;
