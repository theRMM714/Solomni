//! 目的：补齐管线（provision）的用例入口——端口适配器一支、清单与安装编排一支。
//! 管：子模块声明与两支的边界。
//! 不管：具体用例（分别在子模块里）；被测实现是 `units::business::provision` 的 detail 与 service。
//! 联动：`ports.rs` 钉端口契约（宿主文件系统 / 取数 / 进程账），`service.rs` 钉清单语义与安装编排。

mod ports;
mod service;
