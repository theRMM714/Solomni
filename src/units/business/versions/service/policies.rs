//! 目的：两种工作树会话的工作台执行者与回合钩子——独立工作树经工作副本与 work_* 动作发布，共享工作树直接改共享区并自动提交 main。
//! 管：`VersionedPolicy`（id / 能力位 / 版本工具执行者）与 `SharedPolicy`（共享区可写、写后自动提交 main）及各自开的驱动。
//! 不管：动作本身（`service/work_tools`）；门禁与回合钩子（`service/driver`）；树怎么摆（`workspace`）。
//! 联动：`turn` 按 `shared_writable`（false）造参与者位的工作面；`agentloop` 装配期按 `tools()` 取得这一策略带进工具面的固定工具组，并拿到执行者与回合钩子。

use crate::units::business::versions::api::Versions;
use crate::units::business::versions::service::driver::shared_driver;
use crate::units::business::versions::service::work_tools::work_handlers;
use crate::units::business::workbench::api::{
    BenchPlan, BenchPolicy, PLAIN_POLICY, PlanRequest, SHARED_TOOLS, VERSION_READ_TOOLS,
    VERSIONED_POLICY, VERSIONS_CAP,
};
use crate::units::pure::tool_names::api::WORK_CLONE;
use std::sync::Arc;

/// 目的：版本化的工作区策略：共享区只读、工具面 = 共享区动作、回合边界由驱动接管。
pub struct VersionedPolicy {
    versions: Arc<dyn Versions + Send + Sync>,
}

impl BenchPolicy for VersionedPolicy {
    fn id(&self) -> &'static str {
        VERSIONED_POLICY
    }

    fn capabilities(&self) -> &'static [&'static str] {
        &[VERSIONS_CAP]
    }

    fn shared_writable(&self) -> bool {
        false
    }

    fn import_root(&self, work: &str, at: i64) -> Result<(), String> {
        self.versions.work_import_root(work, at).map(|_| ())
    }

    fn plan(&self, req: &PlanRequest<'_>) -> Result<BenchPlan, String> {
        let tools = self.tools();
        let Some(bench) = req.bench else {
            return Ok(BenchPlan::default());
        };
        let handlers = work_handlers(&self.versions, bench, &tools);
        Ok(BenchPlan {
            handlers,
            ..BenchPlan::default()
        })
    }

    fn tools(&self) -> Vec<String> {
        // work_clone（宿主侧批量拷贝，与 read/write 同信任边界）与整组版本工具。
        let mut tools: Vec<String> = vec![WORK_CLONE.to_string()];
        tools.extend(VERSION_READ_TOOLS.iter().map(|t| t.to_string()));
        tools.extend(SHARED_TOOLS.iter().map(|t| t.to_string()));
        tools
    }
}

/// 目的：造版本化策略（组合根接策略表时用）。
pub fn versioned_policy(versions: Arc<dyn Versions + Send + Sync>) -> Arc<dyn BenchPolicy> {
    Arc::new(VersionedPolicy { versions })
}

/// 目的：共享工作树会话的策略：共享区就是工作树，不发 work_* 工具，回合边界把改动自动提交 main。
pub struct SharedPolicy {
    versions: Arc<dyn Versions + Send + Sync>,
}

impl BenchPolicy for SharedPolicy {
    fn id(&self) -> &'static str {
        PLAIN_POLICY
    }

    fn capabilities(&self) -> &'static [&'static str] {
        &[]
    }

    fn shared_writable(&self) -> bool {
        true
    }

    fn plan(&self, _req: &PlanRequest<'_>) -> Result<BenchPlan, String> {
        Ok(BenchPlan {
            driver: Some(shared_driver(Arc::clone(&self.versions))),
            ..BenchPlan::default()
        })
    }
}

/// 目的：造共享工作树策略（组合根接策略表时用）。
pub fn shared_policy(versions: Arc<dyn Versions + Send + Sync>) -> Arc<dyn BenchPolicy> {
    Arc::new(SharedPolicy { versions })
}
