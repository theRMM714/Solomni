//! 目的：常驻服务 / MCP 连接定义读视图组装——同一不可变快照产出版本、错误与服务 / 连接视图。
//! 管：service_views 与 state_view_with_vault。
//! 不管：快照对账与监听（definitions.rs）、连接生命周期与写入口（connection.rs）、YAML 落盘（detail/）。
//! 联动：service.rs 的 ResidentOps::residents_state 委托；web 的 state / domain-state 读取。

use super::*;

impl ResidentsService {
    /// 目的：从同一不可变定义快照构造服务视图；批准基线与版本 / 错误同源。
    pub(super) fn service_views(
        &self,
        snapshot: &ResidentsSnapshot,
    ) -> Result<Vec<ServiceView>, String> {
        let roster = self.modules.roster();
        let mut out = Vec::new();
        for m in &roster.modules {
            let run = if m
                .manifest
                .permissions
                .as_ref()
                .map(|p| p.runs_full())
                .unwrap_or(false)
            {
                "full"
            } else {
                "fenced"
            };
            for (name, decl) in &m.manifest.services {
                let k = key(&m.manifest.id, name);
                let reason = self.reason_for(decl);
                let live = self.refresh_live(&k);
                let declared = declared_ops(decl);
                let approval = snapshot.trust.approval(&m.manifest.id, name).cloned();
                let (state, _) = self.state_for(&m.manifest.id, name, live.is_some());
                let operations = match (&live, &approval) {
                    (Some(_), Some(a)) if a.has_baseline() => a
                        .operations()
                        .values()
                        .map(|r| r.operation.clone())
                        .collect(),
                    _ => declared,
                };
                let approval_state = approval_state(
                    approval.as_ref(),
                    live.as_ref().map(|l| l.operations.as_slice()),
                )?;
                out.push(ServiceView {
                    module: m.manifest.id.clone(),
                    name: name.clone(),
                    adapter: decl.adapter.clone(),
                    state,
                    operations,
                    reason,
                    run: run.to_string(),
                    approval: approval_state,
                    refresh_problem: live.and_then(|l| l.refresh_problem),
                });
            }
        }
        Ok(out)
    }
}

impl ResidentsService {
    /// 目的：在同一不可变定义快照与同一 vault 状态视图下组装版本 / 错误 / 服务 / 连接。
    pub(super) fn state_view_with_vault(
        &self,
        vault: &crate::units::business::catalog::secrets::api::VaultStateView,
    ) -> Result<ResidentsStateView, String> {
        let snapshot = self.snapshot()?;
        let services = self.service_views(&snapshot)?;
        let connections = self.connection_views(&snapshot, vault)?;
        Ok(ResidentsStateView {
            version: snapshot.version,
            error: snapshot.error.clone(),
            services,
            connections,
        })
    }
}
