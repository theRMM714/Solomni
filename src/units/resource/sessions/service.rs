//! 目的：会话盘的用例实现——持有会话根并提供 `Sessions` 的唯一入站实现。
//! 管：会话根与 `Sessions` 的逐条实现。
//! 不管：会话目录内部布局（在消费方 detail）。
//! 联动：组合根给会话根；`conversation` / `workspace` 适配器从它取根。

use std::path::PathBuf;

use crate::units::resource::sessions::api::Sessions;

/// 目的：会话盘单元的唯一实现。
pub struct SessionsService {
    root: PathBuf,
}

impl SessionsService {
    /// 目的：按组合根给的会话根装一次。
    pub fn new(root: PathBuf) -> SessionsService {
        SessionsService { root }
    }
}

impl Sessions for SessionsService {
    fn root(&self) -> PathBuf {
        self.root.clone()
    }
}
