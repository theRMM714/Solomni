//! 目的：常驻服务的机制实现（只有组合根能构造）。
//! 管：协议适配器实现（模块 MCP stdio 与核心级 MCP 连接）以及操作信任记录 / 连接登记处的 YAML 存储。
//! 不管：端口定义（在 ports）与生命周期 / 租约 / 裁决（在 service）；文件机制（在 home）。
//! 联动：由 service 经 ServiceAdapter / ServiceTrustStore 端口消费。

pub mod mcp;
pub mod mcp_connection;
pub mod mcp_http;
pub mod mcp_protocol;
pub mod yaml_connections;
pub mod yaml_service_trust;

pub use mcp::McpAdapter;
pub use yaml_connections::YamlConnections;
pub use yaml_service_trust::YamlServiceTrust;
