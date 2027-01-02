//! 目的：路由测试假入站面的常驻服务 / MCP 连接视图——静态最小形状，支持测试切换运行态与连接配置。
//! 管：FakeFaces 的 ResidentOps 实现。
//! 不管：真实定义快照（tests::mcp_connections）、路由契约（domain_state.rs）。
//! 联动：routes.rs 的 FakeFaces 与 faces_of_fake。

use super::FakeFaces;
use std::sync::atomic::Ordering;

impl crate::units::business::residents::api::ResidentOps for FakeFaces {
    fn residents_state_with_vault(
        &self,
        _vault: &crate::units::business::catalog::secrets::api::VaultStateView,
    ) -> Result<crate::units::business::residents::api::ResidentsStateView, String> {
        self.residents_state_calls.fetch_add(1, Ordering::SeqCst);
        self.residents_state()
    }

    fn services(&self) -> Result<Vec<crate::units::business::residents::api::ServiceView>, String> {
        self.guard()?;
        if !self.service_live.load(Ordering::SeqCst) {
            return Ok(Vec::new());
        }
        Ok(vec![crate::units::business::residents::api::ServiceView {
            module: "demo".to_string(),
            name: "worker".to_string(),
            adapter: "fake".to_string(),
            state: crate::units::business::residents::api::ServiceState::Ready,
            operations: Vec::new(),
            reason: String::new(),
            run: "fenced".to_string(),
            approval: crate::units::business::residents::api::ApprovalState::Unconfirmed,
            refresh_problem: None,
        }])
    }
    fn start(
        &self,
        _m: &str,
        _n: &str,
        _l: &str,
    ) -> Result<Vec<crate::units::business::residents::api::Operation>, String> {
        self.guard()?;
        Ok(Vec::new())
    }
    fn stop(&self, _m: &str, _n: &str) -> Result<(), String> {
        self.guard()
    }
    fn call(
        &self,
        _m: &str,
        _n: &str,
        _op: &str,
        _a: &serde_json::Value,
        _ask: Option<&dyn crate::kernel::ports::AskUser>,
    ) -> Result<crate::units::business::residents::api::Receipt, String> {
        self.guard()?;
        Ok(crate::units::business::residents::api::Receipt {
            ok: true,
            output: String::new(),
        })
    }
    fn reap(&self, _l: &str) -> Result<(), String> {
        self.guard()
    }
    fn service_detail(
        &self,
        module: &str,
        name: &str,
    ) -> Result<crate::units::business::residents::api::ServiceDetail, String> {
        self.guard()?;
        Ok(crate::units::business::residents::api::ServiceDetail {
            module: module.to_string(),
            name: name.to_string(),
            adapter: "fake".to_string(),
            definition_changed: false,
            state: crate::units::business::residents::api::ServiceState::Stopped,
            reason: String::new(),
            approval: crate::units::business::residents::api::ApprovalState::Unconfirmed,
            refresh_problem: None,
            approved: Vec::new(),
            discovered: Vec::new(),
            declared: Vec::new(),
            changes: Vec::new(),
            candidate_digest: None,
            rejected: Vec::new(),
        })
    }
    fn approve_operations(
        &self,
        _expected: u64,
        module: &str,
        name: &str,
    ) -> Result<crate::units::business::residents::api::ServiceDetail, String> {
        self.service_detail(module, name)
    }
    fn connections(
        &self,
    ) -> Result<Vec<crate::units::business::residents::api::ConnectionView>, String> {
        self.guard()?;
        Ok(vec![
            crate::units::business::residents::api::ConnectionView {
                id: "pending-one".to_string(),
                definition_changed: false,
                transport: "http".to_string(),
                target: "https://mcp.example/rpc".to_string(),
                enabled: true,
                key_configured: self.connection_key_configured.load(Ordering::SeqCst),
                auth: "bearer".to_string(),
                header: String::new(),
                timeout_secs: 60,
                state: crate::units::business::residents::api::ServiceState::Ready,
                reason: String::new(),
                operations: Vec::new(),
                approval: crate::units::business::residents::api::ApprovalState::Pending,
                refresh_problem: None,
            },
        ])
    }

    fn connection_detail(
        &self,
        id: &str,
    ) -> Result<crate::units::business::residents::api::ConnectionDetail, String> {
        self.guard()?;
        Ok(crate::units::business::residents::api::ConnectionDetail {
            id: id.to_string(),
            definition_changed: false,
            transport: "http".to_string(),
            target: "https://mcp.example/rpc".to_string(),
            enabled: true,
            key_configured: false,
            auth: "none".to_string(),
            header: String::new(),
            timeout_secs: 60,
            state: crate::units::business::residents::api::ServiceState::Stopped,
            reason: String::new(),
            approval: crate::units::business::residents::api::ApprovalState::Unconfirmed,
            refresh_problem: None,
            approved: Vec::new(),
            discovered: Vec::new(),
            changes: Vec::new(),
            candidate_digest: None,
            rejected: Vec::new(),
        })
    }
    fn keep_old_operations(
        &self,
        _expected: u64,
        module: &str,
        name: &str,
    ) -> Result<crate::units::business::residents::api::ServiceDetail, String> {
        self.service_detail(module, name)
    }
    fn forget_module(&self, _expected: u64, _m: &str) -> Result<(), String> {
        self.guard()
    }
}
