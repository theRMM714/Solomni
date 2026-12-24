//! 目的：Solomni 的下载单元——来源选择、镜像派生与下载器接线，产品级下载的唯一入口。
//! 管：候选源（上游 + 可选前缀镜像）、2 MB 测速、后台出站名额、调用 `solomni-download` crate 与逐行回执。
//! 不管：下载状态机（crate）、安装/解包/缓存落点（各盘主与用例）、`env.js` 和 guest 内的 curl。
//! 联动：`api::Download` 由 `service::DownloadService` 实现，真实传输在 `detail::HttpEngine`；组合根只装一次并注入。

pub mod api;
pub mod detail;
pub mod ports;
pub mod service;
