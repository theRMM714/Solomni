//! 目的：常驻服务的入站面——统一管理 API（协议中立：核心不认识 MCP / ACP）。
//! 管：ResidentOps 与它的 DTO（服务视图、操作、状态、回执）；未注入时的空实现 NoResidents。
//! 不管：适配器端口（在 `ports.rs`，不进 api）；具体协议；模块声明的解析（在 workspace）。
//! 联动：实现见 `service.rs`；由 `main.rs` 装配进 `presentation::faces::Faces`，呈现层只经 `ResidentOps` 调用。

/// 目的：一次服务操作的事实回执（ok = 成功；output 由适配器给出）。
#[derive(Debug)]
pub struct Receipt {
    pub ok: bool,
    pub output: String,
}

/// 目的：一个由常驻服务提供的操作（名字 + 说明 + 可选参数契约）。
/// 约束：`parameters` 是服务给的 **JSON Schema 原样**（MCP 的 `inputSchema`）；核心不解释、不校验它——
///   服务是参数的权威，核心只把它声明给模型（原生槽位原样发、信封通道渲染摘要）。
#[derive(Debug, Clone)]
pub struct Operation {
    pub name: String,
    pub description: String,
    pub parameters: Option<serde_json::Value>,
}

/// 目的：一个常驻服务此刻的状态。
#[allow(dead_code)]
// Failed 由启动失败的适配器构造，随真实适配器接入；当前只被契约测试驱动。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServiceState {
    /// 用户关掉了：不启动。
    Disabled,
    /// 已启用但未启动。
    Stopped,
    /// 已拉起、可调用。
    Ready,
    /// 启动 / 握手失败的如实原因。
    Failed(String),
}

impl ServiceState {
    /// 目的：给人看的状态名（失败带原因）。
    pub fn label(&self) -> String {
        match self {
            ServiceState::Disabled => "已禁用".to_string(),
            ServiceState::Stopped => "未启动".to_string(),
            ServiceState::Ready => "运行中".to_string(),
            ServiceState::Failed(why) => format!("失败：{}", why),
        }
    }
}

/// 目的：给呈现层与工具层看的服务视图（不携带任何协议细节）。
#[allow(dead_code)] // 部分字段只被呈现层或工具面读取，逐字段用途随注释。
#[derive(Debug, Clone)]
pub struct ServiceView {
    pub module: String,
    pub name: String,
    pub adapter: String,
    pub state: ServiceState,
    pub operations: Vec<Operation>,
    /// 目的：不可用时的如实原因（未知适配器 / 缺声明等）；可用时为空串。
    pub reason: String,
    /// 目的：运行档——`fenced`（经模块作用域本机围栏）或 `full`（显式宿主权限）。
    pub run: String,
}

/// 目的：常驻服务的**唯一管理 API**——整个项目只从这里调用。
/// 参数：module + name 定位声明；start 的 lease 是本次实例的会话租约（空 = 无会话，进程级）。
/// 返回：start 给出发现到的操作；call 给出事实回执；其余给出成没成。
/// 约束：协议语义全在适配器；本 API 只表达「服务、操作、状态、租约」，不出现任何协议词。
pub trait ResidentOps: Send + Sync {
    fn services(&self) -> Result<Vec<ServiceView>, String>;
    fn start(&self, module: &str, name: &str, lease: &str) -> Result<Vec<Operation>, String>;
    fn stop(&self, module: &str, name: &str) -> Result<(), String>;
    /// 目的：按有效启停把应开的服务都拉起（产品启动时调一次）；返回如实的结果行；默认空实现。
    fn start_enabled(&self) -> Vec<String> {
        Vec::new()
    }
    fn call(
        &self,
        module: &str,
        name: &str,
        op: &str,
        args: &serde_json::Value,
    ) -> Result<Receipt, String>;
    fn reap(&self, lease: &str) -> Result<(), String>;
}

/// 目的：没有配置任何常驻服务时的空实现（组合根总是注入真实实现，它供测试装配与未注入兜底）。
#[allow(dead_code)] // 生产路径总注入真实实现；空实现只被测试装配使用。
pub struct NoResidents;

impl ResidentOps for NoResidents {
    fn services(&self) -> Result<Vec<ServiceView>, String> {
        Ok(Vec::new())
    }
    fn start(&self, module: &str, name: &str, _lease: &str) -> Result<Vec<Operation>, String> {
        Err(format!("没有配置任何常驻服务：{}/{}", module, name))
    }
    fn stop(&self, _module: &str, _name: &str) -> Result<(), String> {
        Ok(())
    }
    fn call(
        &self,
        module: &str,
        name: &str,
        _op: &str,
        _args: &serde_json::Value,
    ) -> Result<Receipt, String> {
        Err(format!("没有配置任何常驻服务：{}/{}", module, name))
    }
    fn reap(&self, _lease: &str) -> Result<(), String> {
        Ok(())
    }
}

/// 目的：本单元拥有的 命令声明（`commands.yaml`）；组合根的 `catalog` 显式收取后拼进 `CommandBook`。
pub fn commands() -> Result<Vec<solomni_cli::Command>, String> {
    let book = solomni_cli::CommandBook::from_yaml(include_str!("commands.yaml"))
        .map_err(|e| format!("residents 的 命令声明非法：{e}"))?;
    Ok(book.commands().to_vec())
}
