//! 目的：核心级 MCP 连接的配置模型与纯校验——id、传输、端点 / 命令、静态 API key 的 header 形态。
//! 管：`ConnectionConfig` / `ConnectionBook` / `ConnectionTransport` / `ConnectionAuth` 与保存 / 加载共用的校验。
//! 不管：协议握手与调用（在 `detail/mcp*.rs` 的适配器）；密钥存储（在 `catalog::secrets` 的 vault）；运行态与信任（在 `service.rs`）。
//! 联动：`api::ConnectionDraft` 经 `service/connection.rs` 转成 `ConnectionConfig`；`detail/yaml_connections.rs` 读写 `data/.home/mcp-connections.yaml`；契约见 docs/residents/README.md。

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// 目的：连接登记处（id → 配置）。
pub type ConnectionBook = BTreeMap<String, ConnectionConfig>;

/// 目的：连接传输。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionTransport {
    /// 目的：本机子进程，按行 JSON-RPC（stdio）。
    Stdio,
    /// 目的：Streamable HTTP 端点。
    Http,
}

impl ConnectionTransport {
    /// 目的：稳定的小写标签。
    pub fn as_str(self) -> &'static str {
        match self {
            ConnectionTransport::Stdio => "stdio",
            ConnectionTransport::Http => "http",
        }
    }
}

/// 目的：静态 API key 的送出方式（v1 不做 OAuth / 交互式登录）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionAuth {
    /// 目的：不带鉴权头。
    #[default]
    None,
    /// 目的：`Authorization: Bearer <key>`。
    Bearer,
    /// 目的：自定义 header 名（`header` 字段给名字），值为 key。
    Header,
}

impl ConnectionAuth {
    /// 目的：稳定的小写标签。
    pub fn as_str(self) -> &'static str {
        match self {
            ConnectionAuth::None => "none",
            ConnectionAuth::Bearer => "bearer",
            ConnectionAuth::Header => "header",
        }
    }
}

fn default_enabled() -> bool {
    true
}

fn default_timeout() -> u64 {
    60
}

/// 目的：一条 MCP 连接的用户配置（密钥不在这里：只落加密 vault）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ConnectionConfig {
    /// 目的：启用开关；启用后由管理面 / 启动步骤拉起。
    #[serde(default = "default_enabled")]
    pub enabled: bool,
    /// 目的：传输类型。
    pub transport: ConnectionTransport,
    /// 目的：HTTP 端点（http / https）；仅 `transport: http` 使用。
    #[serde(default)]
    pub url: String,
    /// 目的：stdio 启动命令（按系统 shell 解释）；仅 `transport: stdio` 使用。
    #[serde(default)]
    pub command: String,
    /// 目的：鉴权方式；仅 HTTP 支持 bearer / header。
    #[serde(default)]
    pub auth: ConnectionAuth,
    /// 目的：自定义 header 名（仅 `auth: header`）。
    #[serde(default)]
    pub header: String,
    /// 目的：单次协议请求的总超时（秒）。
    #[serde(default = "default_timeout")]
    pub timeout_secs: u64,
}

/// 目的：id 的校验：会作为 `<连接>.<工具>` 的命名空间与临时目录名，只允许 ASCII 字母数字、下划线、连字符；不得为空或点。
pub fn validate_id(id: &str) -> Result<(), String> {
    if id.is_empty() {
        return Err("MCP 连接 id 不能为空".to_string());
    }
    if id.trim() != id {
        return Err(format!("MCP 连接 id 不能带首尾空白：{id}"));
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(format!(
            "MCP 连接 id 只能包含 ASCII 字母、数字、下划线与连字符（不能含点或空白）：{id}"
        ));
    }
    Ok(())
}

/// 目的：HTTP header 名的基本合法性（token 字符，非空）。
fn valid_header_name(name: &str) -> bool {
    !name.is_empty()
        && name.bytes().all(|b| {
            b.is_ascii_alphanumeric()
                || matches!(
                    b,
                    b'!' | b'#'
                        | b'$'
                        | b'%'
                        | b'&'
                        | b'\''
                        | b'*'
                        | b'+'
                        | b'-'
                        | b'.'
                        | b'^'
                        | b'_'
                        | b'`'
                        | b'|'
                        | b'~'
                )
        })
}

/// 目的：连接密钥值的形状校验：非空、不含回车 / 换行 / NUL（防 header 注入）。
pub fn validate_api_key(value: &str) -> Result<(), String> {
    if value.trim().is_empty() {
        return Err("MCP 连接的 API key 不能为空".to_string());
    }
    if value.contains(['\r', '\n', '\0']) {
        return Err("MCP 连接的 API key 不能包含回车、换行或 NUL".to_string());
    }
    Ok(())
}

impl ConnectionConfig {
    /// 目的：保存与加载共用的校验；错误指出连接 id 与字段。
    pub fn validate(&self, id: &str) -> Result<(), String> {
        validate_id(id)?;
        if self.timeout_secs == 0 || self.timeout_secs > 600 {
            return Err(format!(
                "MCP 连接 {id} 的 timeout_secs 必须在 1..=600（现在是 {}）",
                self.timeout_secs
            ));
        }
        match self.transport {
            ConnectionTransport::Stdio => {
                if !self.url.trim().is_empty() {
                    return Err(format!("MCP 连接 {id} 是 stdio：不使用 url"));
                }
                let command = self.command.trim();
                if command.is_empty() {
                    return Err(format!("MCP 连接 {id} 是 stdio：command 不能为空"));
                }
                if command.contains(['\r', '\n', '\0']) {
                    return Err(format!("MCP 连接 {id} 的 command 不能包含换行或 NUL"));
                }
                if self.auth != ConnectionAuth::None || !self.header.trim().is_empty() {
                    return Err(format!(
                        "MCP 连接 {id} 是 stdio：鉴权只支持 none（stdin/stdout 本地进程不走 HTTP header）"
                    ));
                }
            }
            ConnectionTransport::Http => {
                if !self.command.trim().is_empty() {
                    return Err(format!("MCP 连接 {id} 是 http：不使用 command"));
                }
                let url = self.url.trim();
                if url.is_empty() {
                    return Err(format!("MCP 连接 {id} 是 http：url 不能为空"));
                }
                if !(url.starts_with("http://") || url.starts_with("https://")) {
                    return Err(format!(
                        "MCP 连接 {id} 的 url 必须是 http:// 或 https:// 开头：{url}"
                    ));
                }
                if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
                    return Err(format!("MCP 连接 {id} 的 url 不能包含空白或控制字符"));
                }
                match self.auth {
                    ConnectionAuth::None | ConnectionAuth::Bearer => {
                        if !self.header.trim().is_empty() {
                            return Err(format!(
                                "MCP 连接 {id} 只有 auth: header 时才使用 header 字段"
                            ));
                        }
                    }
                    ConnectionAuth::Header => {
                        let header = self.header.trim();
                        if !valid_header_name(header) {
                            return Err(format!(
                                "MCP 连接 {id} 的 header 不是合法的 HTTP header 名：{}",
                                self.header
                            ));
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// 目的：整份连接登记处的校验（加载时 fail-closed）。
pub fn validate_book(book: &ConnectionBook) -> Result<(), String> {
    for (id, config) in book {
        config
            .validate(id)
            .map_err(|e| format!("mcp-connections.yaml 配置非法：{e}"))?;
    }
    Ok(())
}

/// 目的：`mcp-connections.yaml` 的文件形态（顶层只认 `connections`）。
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectionsFile {
    #[serde(default)]
    connections: ConnectionBook,
}

/// 目的：从 `mcp-connections.yaml` 文本解出连接登记处；非法 / 未知字段 / 配置不合法 = 如实报错（fail-closed）。
pub fn decode(text: &str) -> Result<ConnectionBook, String> {
    let file: ConnectionsFile =
        yaml_serde::from_str(text).map_err(|e| format!("mcp-connections.yaml 非法：{e}"))?;
    validate_book(&file.connections)?;
    Ok(file.connections)
}

/// 目的：把连接登记处编码成 `mcp-connections.yaml` 的文本（保存前同样校验）。
pub fn encode(book: &ConnectionBook) -> Result<String, String> {
    validate_book(book)?;
    let file = ConnectionsFile {
        connections: book.clone(),
    };
    yaml_serde::to_string(&file).map_err(|e| e.to_string())
}
