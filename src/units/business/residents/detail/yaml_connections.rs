//! 目的：核心级 MCP 连接登记处的 YAML 持久化适配器（`data/.home/mcp-connections.yaml`）。
//! 管：`ConnectionStore` 的读写；文件不存在 = 空登记处；非法 / 损坏 / 未知字段 = 如实报错。
//! 不管：文件机制与权限（在 home）；值的校验与用例（在 domain/connection.rs 与 service/connection.rs）。
//! 联动：由组合根构造并经 `ResidentsService::with_connections` 注入；密钥不在本文件（加密 vault）。

use crate::units::business::residents::domain::connection::{ConnectionBook, decode, encode};
use crate::units::business::residents::ports::ConnectionStore;
use crate::units::resource::home::api::{Doc, Home};
use std::sync::Arc;

/// 目的：连接登记处的文件存储（组合根构造）。
pub struct YamlConnections {
    home: Arc<dyn Home>,
}

impl YamlConnections {
    /// 目的：用登记处读写面造一个存储（组合根给 `data/.home`）。
    pub fn new(home: Arc<dyn Home>) -> YamlConnections {
        YamlConnections { home }
    }
}

impl ConnectionStore for YamlConnections {
    fn watch_roots(&self) -> Vec<std::path::PathBuf> {
        self.home.watch_root().into_iter().collect()
    }

    fn load(&self) -> Result<ConnectionBook, String> {
        match self.home.read(Doc::McpConnections)? {
            Some(text) => decode(&text),
            None => Ok(ConnectionBook::new()),
        }
    }

    fn save(&self, book: &ConnectionBook) -> Result<(), String> {
        let text = encode(book)?;
        self.home.write(Doc::McpConnections, &text)
    }
}
