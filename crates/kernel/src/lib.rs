//! 目的：Solomni 的地基库 crate——只提供与业务无关的机制与原语，可被别的项目单独复用。
//! 管：`kernel` 模块（contracts / api / ports / domain / detail）与测试夹具 `testkit`。
//! 不管：任何产品语义（模块、会话、工具、运行包、工作区）；也不依赖外面的单元与呈现层。
//! 联动：主程序 `pub use solomni_kernel::kernel;`，因此 `crate::kernel::…` 的书写不变。

pub mod kernel;

#[cfg(test)]
pub(crate) mod testkit;
