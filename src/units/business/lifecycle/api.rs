//! 目的：lifecycle 的入站面：回档目标与结果、重建要的两个入站面，以及删除收尾对象与撤权回调。
//! 管：类型的定义与文档（值的唯一家）。
//! 不管：怎么回档、怎么删（在 service 里）；呈现层的 JSON 封装。
//! 联动：runtime 与测试都从这里取类型；`SessionDelete::run()` 在调用方线程上跑。

use crate::kernel::ports::HostProbe;
use crate::units::business::catalog::registry::api::Registry;

/// 目的：重建会话要的两个入站面（`Turn::rebuild_session` 的入参）。
/// 约束：两者都按次传入、不当字段持有——`Turn` 不持登记处，本单元也不持第二份。
#[derive(Clone, Copy)]
pub(crate) struct RebuildDeps<'a> {
    pub(crate) registry: &'a dyn Registry,
    pub(crate) probe: &'a dyn HostProbe,
}

// 类型定义在 service 里（删除收尾对象要拿入站面），对外经这里取：runtime 与测试只认这个面。
pub(crate) use crate::units::business::lifecycle::service::{Lifecycle, LifecycleDeps};
/// 目的：删除收尾对象与撤权回调——生产路径由 `delete_bookkeeping` 返回（不按名字取），测试直接构造。
#[cfg(test)]
pub(crate) use crate::units::business::lifecycle::service::{ReleaseByLease, SessionDelete};
