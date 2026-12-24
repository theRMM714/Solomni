//! 目的：下载单元的机制入口——只声明真实 HTTP 引擎适配器。
//! 管：把 `detail/http.rs` 的 `HttpEngine` 重导出给组合根。
//! 不管：下载策略、候选源与测速（在 service）、端口定义（在 ports）。
//! 联动：组合根构造 `HttpEngine` 并注入 `service::DownloadService`。

mod http;

pub use http::HttpEngine;
