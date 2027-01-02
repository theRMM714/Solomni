//! 目的：常驻服务的出站端口（只有 service.rs 持有，R12）：模块服务与 MCP 连接的协议适配器、信任记录与连接登记处落盘。
//! 管：ServiceAdapter / ConnectionAdapter 与它拉起的 ServiceInstance 的形状；刷新操作清单的三态结果；ServiceTrustStore / ConnectionStore 的读写；连接被引用事实。
//! 不管：生命周期、租约、开关（在 service）；具体协议实现（在 detail 适配器，只由组合根构造）；权限 / 文件机制（在 home）。
//! 联动：端口形状见本文件；由 service.rs 消费；替身矩阵见 rules/testing/doubles.md。

use crate::units::business::residents::api::Operation;
use crate::units::business::residents::domain::connection::ConnectionBook;
use crate::units::business::residents::domain::trust::ServiceTrust;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// 目的：拉起一个服务实例所需的事实（策略在 manager：哪个模块的哪个服务、命令、工作目录、私有配置）。
#[allow(dead_code)] // `options` 只给具体适配器读（MCP 现在不读它）；其余字段生产路径都用。
pub struct LaunchSpec {
    pub module: String,
    pub name: String,
    pub command: String,
    pub cwd: PathBuf,
    pub options: BTreeMap<String, String>,
    /// 目的：该模块已配置的隐秘字段注入项（env 名 → 值）；只走进程环境，不进命令行。
    pub env: Vec<(String, String)>,
    /// 目的：本机档运行包的生效 PATH（由 packages 计划给出；没有包 = None）。
    pub path: Option<std::ffi::OsString>,
    /// 目的：起这个服务进程的围栏（可达范围 + 网络 + 会话租约）；机制由 kernel 的会话端口安装。
    pub fence: crate::kernel::api::fence::FencePlan,
    /// 目的：这一趟围栏的执行方式（哪些要求必须满足、是否降级、是否完全不做 OS 围栏）。
    pub policy: crate::kernel::api::fence::FenceRunPolicy,
}

/// 目的：一次刷新操作清单的结果——把“刷新失败”与“没有变化”如实分开。
/// 约束：`Failed` 不得被当成 `NoChange`；调用方必须冻结该服务的调用直到验证成功。
#[derive(Debug, Clone, PartialEq)]
pub enum OperationsRefresh {
    /// 没有待处理的变化通知；当前操作清单仍有效。
    NoChange,
    /// 重新发现了一份操作清单（调用方负责校验重名并比对基线）。
    Refreshed(Vec<Operation>),
    /// 刷新没有成功（原因）；调用方保持 fail-closed，不能把失败当无变化。
    Failed(String),
}

/// 目的：一个已拉起的服务实例——适配器负责协议，manager 负责生命周期与串行调用。
pub trait ServiceInstance: Send {
    /// 目的：一次操作调用；适配器把结果转成文本。
    fn call(&mut self, op: &str, args: &serde_json::Value) -> Result<String, String>;
    /// 目的：关闭这个实例（连接与进程由适配器收尾）。
    fn stop(&mut self);
    /// 目的：这个实例此刻还可调用吗（服务进程已结束 = false）；默认 true，适配器按连接事实回答。
    fn is_alive(&self) -> bool {
        true
    }
    /// 目的：服务报告操作清单变了时（如 MCP `notifications/tools/list_changed`），在这里交回刷新结果。
    /// 约束：没有变化 = `NoChange`；刷新失败 = `Failed`（并在成功前保持可重试，不得伪装成 `NoChange`）；
    ///   成功 = `Refreshed`。生命周期侧据此比对用户批准基线并决定是否冻结调用。
    fn take_refreshed_operations(&mut self) -> OperationsRefresh {
        OperationsRefresh::NoChange
    }
}

/// 目的：协议适配器——一个适配器认领一种协议；它只由组合根构造并注入。
pub trait ServiceAdapter: Send + Sync {
    /// 这个适配器的 id（与 module.yaml 的 services 声明的 adapter 匹配）。
    fn id(&self) -> &str;
    /// 目的：按声明拉起一个实例并握手，返回它提供的操作。
    fn start(
        &self,
        spec: &LaunchSpec,
    ) -> Result<(Box<dyn ServiceInstance>, Vec<Operation>), String>;
}

/// 目的：拉起一个核心级 MCP 连接实例所需的事实（传输、端点 / 命令、鉴权与超时；密钥只在内存里传）。
#[derive(Clone)]
pub struct ConnectionLaunchSpec {
    /// 目的：连接 id（日志、临时目录与准入 owner 用）。
    pub id: String,
    /// 目的：`stdio` 或 `http`。
    pub transport: String,
    /// 目的：HTTP 端点（仅 http）。
    pub url: String,
    /// 目的：stdio 启动命令（仅 stdio）。
    pub command: String,
    /// 目的：`none` / `bearer` / `header`。
    pub auth: String,
    /// 目的：自定义 header 名（仅 header）。
    pub header: String,
    /// 目的：静态 API key；只在核心内存里传给适配器，不进日志 / 回执 / 登记处。
    pub api_key: Option<String>,
    /// 目的：单次协议请求的总超时（秒）。
    pub timeout_secs: u64,
}

/// 目的：核心级连接适配器——按连接声明拉起一个 MCP 会话并发现工具。
pub trait ConnectionAdapter: Send + Sync {
    /// 目的：按连接配置启动并完成协议协商 / 握手，返回实例与工具清单。
    fn start_connection(
        &self,
        spec: &ConnectionLaunchSpec,
    ) -> Result<(Box<dyn ServiceInstance>, Vec<Operation>), String>;
}

/// 目的：核心级 MCP 连接登记处的落盘端口（`data/.home/mcp-connections.yaml`）。**只有 service 持有它**（R12）。
pub trait ConnectionStore: Send + Sync {
    /// 目的：登记处所在目录（窄 watch 用）；默认空。
    fn watch_roots(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    /// 目的：读一份连接登记处；文件不存在 = 空。
    fn load(&self) -> Result<ConnectionBook, String>;
    /// 目的：整份写回连接登记处（原子）。
    fn save(&self, book: &ConnectionBook) -> Result<(), String>;
}

/// 目的：连接被 agent 引用的事实端口：删除连接前由核心检查 agents.yaml（被引用拒绝删除）。
pub trait ConnectionRefs: Send + Sync {
    /// 目的：列出引用了该连接 id 的 agent 名；空 = 没有引用。
    fn agents_using(&self, connection: &str) -> Result<Vec<String>, String>;
}

/// 目的：常驻服务操作信任记录的落盘端口（`.home/services-trust.yaml`）。**只有 service.rs 持有它**（R12）。
pub trait ServiceTrustStore: Send + Sync {
    /// 目的：信任文件所在目录（窄 watch 用）；默认空。
    fn watch_roots(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    /// 目的：读一份信任记录；文件不存在 = 空。
    /// 错误：文件读不出来或内容损坏（解码 / 摘要校验失败）——调用方 fail-closed 并如实报错。
    fn load(&self) -> Result<ServiceTrust, String>;
    /// 目的：整份写回一份信任记录（原子）。
    fn save(&self, state: &ServiceTrust) -> Result<(), String>;
}
