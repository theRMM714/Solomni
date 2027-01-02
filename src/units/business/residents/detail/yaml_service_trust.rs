//! 目的：常驻服务操作信任记录的解码与编码（`data/.home/services-trust.yaml`）。
//! 管：一份 `ServiceTrust` 的文件形态与读写；文件不存在 = 空；文件非法 / 摘要损坏 = 如实报错。
//! 不管：文件机制与权限（在 `home` 单元）；信任判定与裁决（在 `domain/trust.rs` / `service.rs`）。
//! 联动：实现 ports::ServiceTrustStore；由组合根装配（与登记处共用一份 `Home`）。

use crate::units::business::residents::domain::trust::{decode, encode};
use crate::units::business::residents::ports::ServiceTrustStore;
use crate::units::resource::home::api::{Doc, Home};
use std::sync::Arc;

/// 目的：信任记录的文件存储（组合根构造）。
pub struct YamlServiceTrust {
    home: Arc<dyn Home>,
}

impl YamlServiceTrust {
    /// 目的：用登记处读写面造一个存储（组合根给 `data/.home`）。
    pub fn new(home: Arc<dyn Home>) -> YamlServiceTrust {
        YamlServiceTrust { home }
    }
}

impl ServiceTrustStore for YamlServiceTrust {
    fn watch_roots(&self) -> Vec<std::path::PathBuf> {
        self.home.watch_root().into_iter().collect()
    }

    fn load(
        &self,
    ) -> Result<crate::units::business::residents::domain::trust::ServiceTrust, String> {
        match self.home.read(Doc::ServicesTrust)? {
            Some(text) => decode(&text),
            None => Ok(Default::default()),
        }
    }

    fn save(
        &self,
        state: &crate::units::business::residents::domain::trust::ServiceTrust,
    ) -> Result<(), String> {
        let text = encode(state)?;
        self.home.write(Doc::ServicesTrust, &text)
    }
}
