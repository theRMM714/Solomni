//! 目的：通用请求/响应队列的对外面——只暴露通道语义，不解释请求内容。
pub use crate::kernel::detail::control::{ControlError, Message, Queue};
