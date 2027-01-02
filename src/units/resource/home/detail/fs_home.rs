//! 目的：登记处目录的文件系统适配器（实现 `ports::HomeFiles`）。
//! 管：读一份文本（不存在 = None）与写一份文本（原子发布、私密文件的权限收紧都在内核文件事务里）。
//! 不管：文档名与私密策略（在 domain）、yaml（在 catalog）、目录路径（组合根给）。
//! 联动：只经 `HomeService` 使用；路径来自 `kernel::domain::layout::home`。

use crate::kernel::api::fs::{self, Expect};
use crate::units::resource::home::ports::HomeFiles;
use std::path::PathBuf;

/// 目的：登记处目录的文件面（组合根构造）。
pub struct FsHome {
    dir: PathBuf,
}

impl FsHome {
    /// 目的：用登记处目录造一个文件面（组合根给 `data/.home`）。
    pub fn new(dir: PathBuf) -> FsHome {
        FsHome { dir }
    }
}

impl HomeFiles for FsHome {
    fn read(&self, name: &str) -> Result<Option<String>, String> {
        match std::fs::read_to_string(self.dir.join(name)) {
            Ok(t) => Ok(Some(t)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn watch_root(&self) -> Option<PathBuf> {
        Some(self.dir.clone())
    }

    fn write(&self, name: &str, text: &str, private: bool) -> Result<(), String> {
        fs::ensure_dir(&self.dir)
            .map_err(|fault| format!("建登记处目录失败：{}", fault.message))?;
        let path = self.dir.join(name);
        let written = if private {
            fs::write_private(None, &path, text.as_bytes(), Expect::Any)
        } else {
            fs::write(None, &path, text.as_bytes(), Expect::Any)
        };
        written
            .map(|_| ())
            .map_err(|fault| format!("写登记处失败：{}", fault.message))
    }
}
