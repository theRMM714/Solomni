//! 目的：`terminal`（终端）——宿主程序与用户之间的行编辑语义；屏幕模型待托管终端落地后加入。
//! 管：模块根（api 入站面 + domain 实现）。
//! 不管：终端设备事实（内核的 tty 原语：是不是终端、尺寸、是否 dumb）。
//! 联动：呈现层的 CLI 用它的 `Editor`；未来的 web / 桌面终端复用同一套按键与编辑语义。

pub mod api;
pub mod domain;
pub mod emulator;
pub mod service;
