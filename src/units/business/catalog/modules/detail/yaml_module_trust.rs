//! 目的：第三方模块信任记录的解码与编码（`data/.home/modules-trust.yaml`）。
//! 管：一份 `ModuleTrust` 的文件形态与读写；文件不存在 = 空；文件非法 = 如实报错。
//! 不管：文件机制与权限（在 `home` 单元）；信任判定（在 `domain/trust.rs`）；清单过滤（在 `service.rs`）。
//! 联动：实现 ports::ModuleTrustStore；由组合根装配（与登记处共用一份 `Home`）。

use crate::units::business::catalog::modules::domain::trust::ModuleTrust;
use crate::units::business::catalog::modules::ports::ModuleTrustStore;
use crate::units::resource::home::api::{Doc, Home};
use std::sync::Arc;

/// 目的：信任记录的文件存储（组合根构造）。
pub struct YamlModuleTrust {
    home: Arc<dyn Home>,
}

impl YamlModuleTrust {
    /// 目的：用登记处读写面造一个存储（组合根给 `data/.home`）。
    pub fn new(home: Arc<dyn Home>) -> YamlModuleTrust {
        YamlModuleTrust { home }
    }
}

impl ModuleTrustStore for YamlModuleTrust {
    fn load(&self) -> Result<ModuleTrust, String> {
        match self.home.read(Doc::ModuleTrust)? {
            Some(t) => crate::units::business::catalog::modules::domain::trust::decode(&t),
            None => Ok(ModuleTrust::default()),
        }
    }

    fn save(&self, state: &ModuleTrust) -> Result<(), String> {
        let text = crate::units::business::catalog::modules::domain::trust::encode(state)?;
        self.home.write(Doc::ModuleTrust, &text)
    }

    fn watch_roots(&self) -> Vec<std::path::PathBuf> {
        self.home.watch_root().into_iter().collect()
    }
}
