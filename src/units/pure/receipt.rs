//! 目的：`receipt`（产品回执码表）——工具、会话、虚拟机与呈现层共用的稳定码，内核不认识。
//! 管：模块根（api 入站面 + domain 码表）。
//! 不管：码的含义与渲染（i18n）；内核机制自己的诊断码（kernel contracts::note）。
//! 联动：i18n 的目录覆盖检查把本表与 kernel 的码表并起来判。

pub mod api;
pub mod domain;
