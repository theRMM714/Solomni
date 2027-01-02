//! 目的：隐秘字段的入站面——统一 API `SecretOps`，覆盖模块字段、供应商通道密钥与核心级 MCP 连接密钥。
//! 管：字段视图、状态/解锁、置值/清值、按模块解析注入项、按供应商取 key、按已知值脱敏；未注入时的空实现 `NoSecrets`。
//! 不管：存储与加密机制（在 ports/detail）、模块声明解析（在 modules）、实际注入子进程（消费方按 resolve 取）。
//! 联动：实现见 `service.rs`；由 `main.rs` 装配进 `presentation::faces::Faces`，registry 经 `provider_key` 取通道密钥。

pub use crate::units::business::catalog::secrets::domain::{
    SecretKey, SecretOwner, SecretStatus, VaultEntries, VaultError,
};

/// 目的：一个隐秘字段的视图（给设置面看；**只有标识，没有值**）。
#[derive(Debug, Clone)]
pub struct SecretView {
    /// 目的：归属（模块字段 / 供应商 key）。
    pub owner: SecretOwner,
    /// 目的：字段名（provider 固定为 `api_key`）。
    pub name: String,
    /// 目的：模块字段注入的环境变量名；供应商 key 为 `None`。
    pub env: Option<String>,
    /// 目的：给人看的短标签（配置表单里的一份；缺省退成字段名）。
    pub label: String,
    /// 目的：字段说明。
    pub desc: String,
    /// 目的：用户配置了没有（值本身永不进视图）。
    pub configured: bool,
}

/// 目的：一次同锁读取的 vault 不可变状态视图（状态 / 版本 / 错误 / 已配置连接集合同源，不含任何密钥值）。
#[derive(Debug, Clone)]
pub struct VaultStateView {
    pub status: SecretStatus,
    pub version: u64,
    pub error: Option<String>,
    /// 目的：已配置 api_key 的连接 id（供常驻服务视图复用同一次 vault 同步，不触发额外摘要读盘）。
    pub configured_connections: Vec<String>,
}

impl VaultStateView {
    /// 目的：该连接是否已有 api_key（按本视图快照判定，值永不暴露）。
    pub fn connection_configured(&self, id: &str) -> bool {
        self.configured_connections.iter().any(|x| x == id)
    }
}

/// 目的：隐秘字段与供应商密钥的**唯一管理 API**——整个项目只从这里调用。
/// 约束：值永不进提示词、转录、日志、模块工作区与命令行；本 API 不返回给模型看的形状。
pub trait SecretOps: Send + Sync {
    /// 目的：当前 vault 状态；Locked / Stale 时所有涉密操作必须先失败。
    fn status(&self) -> SecretStatus;
    /// 目的：vault 读模型版本（外部修改失效 / 显式重新加载 / 解锁后推进）。
    fn vault_version(&self) -> u64 {
        0
    }
    /// 目的：vault 失效或错误原因（不含任何密钥值）。
    fn vault_error(&self) -> Option<String> {
        None
    }
    /// 目的：一次取得指定模块的隐秘字段声明视图与同一 vault 状态快照（同锁 / 同一次摘要校验）；默认实现兼容测试替身。
    fn module_secrets_view(
        &self,
        module: &str,
    ) -> Result<(VaultStateView, Vec<SecretView>), String> {
        let vault = self.vault_state();
        let secrets = self
            .declared()?
            .into_iter()
            .filter(|s| matches!(&s.owner, SecretOwner::Module(id) if id == module))
            .collect();
        Ok((vault, secrets))
    }
    /// 目的：一次取得同锁的 vault 状态 / 版本 / 错误 / 已配置连接集合；默认实现兼容测试替身。
    fn vault_state(&self) -> VaultStateView {
        VaultStateView {
            status: self.status(),
            version: self.vault_version(),
            error: self.vault_error(),
            configured_connections: Vec::new(),
        }
    }
    /// 目的：显式重新加载磁盘上的现有 vault（不自动创建、不自动在后台调用）；失败保持失效态。
    fn reload(&self) -> Result<(), String> {
        self.unlock("")
    }
    /// 目的：用恢复口令解锁；没有恢复包裹或口令错误时如实报错。
    fn unlock(&self, passphrase: &str) -> Result<(), String>;
    /// 目的：首次用恢复口令创建 vault（没有 keychain 时的显式初始化）；已有 vault = 拒绝。
    fn init_with_passphrase(&self, passphrase: &str) -> Result<(), String>;
    /// 目的：给当前 vault 加一份恢复口令包裹（需要已解锁）。
    fn set_recovery(&self, passphrase: &str) -> Result<(), String>;
    /// 目的：删除恢复口令包裹（keychain 主路径保留）。
    fn clear_recovery(&self) -> Result<(), String>;
    /// 目的：所有模块声明的隐秘字段（含配置了没有），按模块与字段名排序稳定。
    fn declared(&self) -> Result<Vec<SecretView>, String>;
    /// 目的：给一个已声明的字段 / 供应商 `api_key` 置值。
    fn set(&self, owner: &SecretOwner, name: &str, value: &str) -> Result<(), String>;
    /// 目的：清掉一个字段的值（声明还在）。
    fn clear(&self, owner: &SecretOwner, name: &str) -> Result<(), String>;
    /// 目的：某模块已配置字段的注入项（env 名 → 值）；只给起进程的一侧用。
    fn resolve(&self, module: &str) -> Result<Vec<(String, String)>, String>;
    /// 目的：供应商的通道密钥；只给核心出站调用用，永不进模块。
    fn provider_key(&self, provider: &str) -> Result<Option<String>, String>;
    /// 目的：供应商是否已配置 key（给设置面看，不回显值）。
    fn provider_configured(&self, provider: &str) -> bool;
    /// 目的：核心级 MCP 连接的密钥（`api_key`）；只给连接适配器用，永不进视图。
    fn connection_key(&self, _connection: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    /// 目的：连接是否已配置 key（给管理面看，不回显值）。
    fn connection_configured(&self, _connection: &str) -> bool {
        false
    }
    /// 目的：清掉一个连接的密钥（删除连接时调用；vault 锁定时拒绝）。
    fn clear_connection_key(&self, _connection: &str) -> Result<(), String> {
        Ok(())
    }
    /// 目的：把这段文本里该连接的已知密钥替换成掩码（回执与日志出口的脱敏）。
    fn redact_connection(&self, _connection: &str, text: &str) -> Result<String, String> {
        Ok(text.to_string())
    }
    /// 目的：把这段文本里该模块的已知值替换成掩码（回执与日志出口的尽力脱敏）。
    fn redact(&self, module: &str, text: &str) -> Result<String, String>;
}

/// 目的：没有配置隐秘字段存储时的空实现（组合根总是注入真实实现，它供测试装配与未注入兜底）。
#[allow(dead_code)] // 生产路径总注入真实实现；空实现只被测试装配使用。
pub struct NoSecrets;

impl SecretOps for NoSecrets {
    fn status(&self) -> SecretStatus {
        SecretStatus::Unlocked
    }
    fn reload(&self) -> Result<(), String> {
        Ok(())
    }
    fn unlock(&self, _passphrase: &str) -> Result<(), String> {
        Ok(())
    }
    fn init_with_passphrase(&self, _passphrase: &str) -> Result<(), String> {
        Err("没有配置隐秘字段的存储".to_string())
    }
    fn set_recovery(&self, _passphrase: &str) -> Result<(), String> {
        Err("没有配置隐秘字段的存储".to_string())
    }
    fn clear_recovery(&self) -> Result<(), String> {
        Ok(())
    }
    fn declared(&self) -> Result<Vec<SecretView>, String> {
        Ok(Vec::new())
    }
    fn set(&self, _owner: &SecretOwner, _name: &str, _value: &str) -> Result<(), String> {
        Err("没有配置隐秘字段的存储".to_string())
    }
    fn clear(&self, _owner: &SecretOwner, _name: &str) -> Result<(), String> {
        Ok(())
    }
    fn resolve(&self, _module: &str) -> Result<Vec<(String, String)>, String> {
        Ok(Vec::new())
    }
    fn provider_key(&self, _provider: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn provider_configured(&self, _provider: &str) -> bool {
        false
    }
    fn connection_key(&self, _connection: &str) -> Result<Option<String>, String> {
        Ok(None)
    }
    fn connection_configured(&self, _connection: &str) -> bool {
        false
    }
    fn clear_connection_key(&self, _connection: &str) -> Result<(), String> {
        Ok(())
    }
    fn redact_connection(&self, _connection: &str, text: &str) -> Result<String, String> {
        Ok(text.to_string())
    }
    fn redact(&self, _module: &str, text: &str) -> Result<String, String> {
        Ok(text.to_string())
    }
}

/// 目的：本单元拥有的 命令声明（`commands.yaml`）；组合根的 `catalog` 显式收取后拼进 `CommandBook`。
pub fn commands() -> Result<Vec<solomni_cli::Command>, String> {
    let book = solomni_cli::CommandBook::from_yaml(include_str!("commands.yaml"))
        .map_err(|e| format!("catalog/secrets 的 命令声明非法：{e}"))?;
    Ok(book.commands().to_vec())
}
