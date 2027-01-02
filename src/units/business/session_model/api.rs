//! 目的：会话身份与声明的入站面——别的单元与呈现层只准用这里。
//! 管：重导出权限链派生、会话元信息与历史视图、工具快照、落盘策略、工作台声明。
//! 不管：会话对象与回合（在会话单元）。
//! 联动：会话单元、work、turn、runtime、presentation 与测试都经这里取会话身份的形状。

/// 目的：会话标识 = 工作名（用户的命名，也是落盘目录名）。
pub type SessionId = String;

#[allow(unused_imports)]
pub use crate::units::business::session_model::domain::access::permissions;
#[allow(unused_imports)]
pub use crate::units::business::session_model::domain::history::{
    CONTEXT_DOC_MAX_BYTES, DamagedHistoryView, HistorySnapshot, HistoryView, RunState, SessionMeta,
    SessionRecord, UsageTotals,
};
#[allow(unused_imports)]
pub use crate::units::business::session_model::domain::persist::{
    PersistPolicy, is_system_session, persist_policy_for,
};
#[allow(unused_imports)]
pub use crate::units::business::session_model::domain::spec::ServiceSpec;
#[allow(unused_imports)]
pub use crate::units::business::session_model::domain::workspace::WorkspaceDecl;
