//! 目的：核心级 MCP 连接的配置登记、密钥边界、生命周期与操作信任——作为 `ResidentsService` 的连接来源实现。
//! 管：连接登记（增删改启停、被引用拒绝删除、删除清 vault）、连接起停 / 崩溃标记 / 租约回收、
//!   与常驻服务同一套操作基线 / 待确认 / 已拒绝状态、调用期授权门、刷新冻结与统一裁决卡。
//! 不管：MCP 协议与传输（在 `detail/mcp*.rs` 的连接适配器）；网关 / OAuth / resources / prompts（v1 明确不做）；
//!   模块服务的生命周期（在父模块 `service.rs`）。
//! 联动：`api::ResidentOps` 的连接方法转发到这里；`detail/yaml_connections.rs` 落 `data/.home/mcp-connections.yaml`；
//!   密钥只经 `catalog::secrets` 的 vault（`SecretOwner::Connection`）。契约见 docs/residents/README.md。

use super::{CallStep, Current, CurrentCandidate, Live, ResidentsService, Running};
use crate::kernel::api::fence::{FencePlan, NetPolicy};
use crate::kernel::api::types::AskOutcome;
use crate::kernel::ports::{AskUser, ask_user};
use crate::units::business::catalog::secrets::api::{SecretOwner, SecretStatus};
use crate::units::business::residents::api::{
    ConnectionDetail, ConnectionDraft, ConnectionView, Operation, Receipt, ServiceState,
};
use crate::units::business::residents::domain::connection::{
    ConnectionAuth, ConnectionConfig, ConnectionTransport, validate_api_key, validate_id,
};
use crate::units::business::residents::domain::operations::{
    candidate_digest, diff, record, validate_unique,
};
use crate::units::business::residents::domain::trust::{
    OPT_ACCEPT, OPT_KEEP_OLD, approval_state, connection_ask, judge,
};
use crate::units::business::residents::ports::ConnectionLaunchSpec;

fn config_fingerprint(cfg: &ConnectionConfig) -> String {
    serde_json::to_string(cfg).unwrap_or_default()
}

fn parse_transport(raw: &str) -> Result<ConnectionTransport, String> {
    match raw.trim() {
        "stdio" => Ok(ConnectionTransport::Stdio),
        "http" => Ok(ConnectionTransport::Http),
        other => Err(format!(
            "MCP 连接的 transport 只认 stdio / http（收到 {}）",
            if other.is_empty() { "（空）" } else { other }
        )),
    }
}

fn parse_auth(raw: &str) -> Result<ConnectionAuth, String> {
    match raw.trim() {
        "" | "none" => Ok(ConnectionAuth::None),
        "bearer" => Ok(ConnectionAuth::Bearer),
        "header" => Ok(ConnectionAuth::Header),
        other => Err(format!(
            "MCP 连接的 auth 只认 none / bearer / header（收到 {}）",
            other
        )),
    }
}

impl ResidentsService {
    /// 目的：取一份连接配置（不存在 = 如实报错）。
    fn connection_config(&self, id: &str) -> Result<ConnectionConfig, String> {
        self.snapshot()?
            .book
            .get(id)
            .cloned()
            .ok_or_else(|| format!("无此 MCP 连接：{}", id))
    }

    fn connection_definition_changed(&self, id: &str, cfg: &ConnectionConfig) -> bool {
        let fp = config_fingerprint(cfg);
        self.running_connections
            .lock()
            .expect("锁")
            .get(id)
            .is_some_and(|run| run.config_fingerprint.as_deref() != Some(fp.as_str()))
    }

    fn connection_target(cfg: &ConnectionConfig) -> String {
        match cfg.transport {
            ConnectionTransport::Http => cfg.url.trim().to_string(),
            ConnectionTransport::Stdio => cfg.command.trim().to_string(),
        }
    }

    fn connection_state(
        &self,
        id: &str,
        cfg: &ConnectionConfig,
        live: bool,
    ) -> (ServiceState, String) {
        if live {
            return (ServiceState::Ready, String::new());
        }
        if let Some((why, _)) = self.failed_connections.lock().expect("锁").get(id) {
            return (ServiceState::Failed(why.clone()), why.clone());
        }
        if !cfg.enabled {
            (ServiceState::Disabled, String::new())
        } else {
            (ServiceState::Stopped, String::new())
        }
    }

    fn connection_reason(&self) -> String {
        if self.connection_adapter.is_none() {
            "未配置 MCP 连接适配器".to_string()
        } else if self.connection_store.is_none() {
            "未配置 MCP 连接登记处".to_string()
        } else {
            String::new()
        }
    }

    /// 目的：刷新并拍下一个运行中连接实例的快照（不持运行锁返回）。
    fn refresh_connection_live(&self, id: &str) -> Option<Live> {
        let mut running = self.running_connections.lock().expect("锁");
        let run = running.get_mut(id)?;
        Self::refresh(run);
        Some(Live {
            operations: run.operations.clone(),
            refresh_problem: run.refresh_problem.clone(),
        })
    }

    /// 目的：一条连接的暴露面视图（无基线时操作清单为空——未批准发现绝不进提示词）。
    fn connection_view_of(
        &self,
        snapshot: &super::ResidentsSnapshot,
        vault: &crate::units::business::catalog::secrets::api::VaultStateView,
        id: &str,
        cfg: &ConnectionConfig,
    ) -> Result<ConnectionView, String> {
        let live = self.refresh_connection_live(id);
        let (state, reason) = self.connection_state(id, cfg, live.is_some());
        let definition_changed = self.connection_definition_changed(id, cfg);
        let reason = if reason.is_empty() {
            if definition_changed {
                "连接定义已变更：请显式重启连接以应用；当前运行实例仍按启动时定义".to_string()
            } else {
                self.connection_reason()
            }
        } else {
            reason
        };
        let approval = snapshot.trust.connection_approval(id).cloned();
        let operations = approval
            .as_ref()
            .filter(|a| a.has_baseline())
            .map(|a| {
                a.operations()
                    .values()
                    .map(|r| r.operation.clone())
                    .collect()
            })
            .unwrap_or_default();
        let approval_state = approval_state(
            approval.as_ref(),
            live.as_ref().map(|l| l.operations.as_slice()),
        )?;
        Ok(ConnectionView {
            id: id.to_string(),
            definition_changed,
            transport: cfg.transport.as_str().to_string(),
            target: Self::connection_target(cfg),
            enabled: cfg.enabled,
            key_configured: vault.connection_configured(id),
            auth: cfg.auth.as_str().to_string(),
            header: cfg.header.clone(),
            timeout_secs: cfg.timeout_secs,
            state,
            reason,
            operations,
            approval: approval_state,
            refresh_problem: live.and_then(|l| l.refresh_problem),
        })
    }

    /// 目的：按需详情（完整定义 / 差异 / 批准状态）。
    fn connection_detail_of(&self, id: &str) -> Result<ConnectionDetail, String> {
        let cfg = self.connection_config(id)?;
        let live = self.refresh_connection_live(id);
        let (state, reason) = self.connection_state(id, &cfg, live.is_some());
        let definition_changed = self.connection_definition_changed(id, &cfg);
        let reason = if reason.is_empty() {
            if definition_changed {
                "连接定义已变更：请显式重启连接以应用；当前运行实例仍按启动时定义".to_string()
            } else {
                self.connection_reason()
            }
        } else {
            reason
        };
        let approval = self
            .current_snapshot()
            .trust
            .connection_approval(id)
            .cloned();
        let approved: Vec<_> = approval
            .as_ref()
            .filter(|a| a.has_baseline())
            .map(|a| a.operations().values().cloned().collect())
            .unwrap_or_default();
        let discovered = live
            .as_ref()
            .map(|l| l.operations.iter().map(record).collect())
            .unwrap_or_default();
        let empty = std::collections::BTreeMap::new();
        let changes = match &live {
            Some(l) => {
                let baseline = approval.as_ref().map(|a| a.operations()).unwrap_or(&empty);
                diff(baseline, &l.operations)?
            }
            None => Vec::new(),
        };
        let approval_state = approval_state(
            approval.as_ref(),
            live.as_ref().map(|l| l.operations.as_slice()),
        )?;
        let candidate_digest = live
            .as_ref()
            .map(|l| candidate_digest(&l.operations))
            .transpose()?;
        let rejected = approval
            .as_ref()
            .map(|a| a.rejected().iter().cloned().collect())
            .unwrap_or_default();
        Ok(ConnectionDetail {
            id: id.to_string(),
            definition_changed,
            transport: cfg.transport.as_str().to_string(),
            target: Self::connection_target(&cfg),
            enabled: cfg.enabled,
            key_configured: self.secrets.connection_configured(id),
            auth: cfg.auth.as_str().to_string(),
            header: cfg.header.clone(),
            timeout_secs: cfg.timeout_secs,
            state,
            reason,
            approval: approval_state,
            refresh_problem: live.and_then(|l| l.refresh_problem),
            approved,
            discovered,
            changes,
            candidate_digest,
            rejected,
        })
    }

    fn approve_connection_current(
        &self,
        base: &super::ResidentsSnapshot,
        id: &str,
        discovered: &[Operation],
    ) -> Result<(), String> {
        let mut next = base.trust.clone();
        next.approve_connection(id, discovered)?;
        self.commit_trust(base, next)
    }

    fn reject_connection_current(
        &self,
        base: &super::ResidentsSnapshot,
        id: &str,
        digest: &str,
    ) -> Result<(), String> {
        let mut next = base.trust.clone();
        next.reject_connection(id, digest);
        self.commit_trust(base, next)
    }

    fn approve_connection_on_current(
        &self,
        id: &str,
        discovered: &[Operation],
    ) -> Result<(), String> {
        let expected = self.snapshot()?.version;
        let base = self.preflight_write(expected)?;
        self.approve_connection_current(&base, id, discovered)
    }

    fn reject_connection_on_current(&self, id: &str, digest: &str) -> Result<(), String> {
        let expected = self.snapshot()?.version;
        let base = self.preflight_write(expected)?;
        self.reject_connection_current(&base, id, digest)
    }

    /// 目的：在连接运行锁之外按当前状态重新判定一个待确认工具（问卡前 / 问卡后共用，过期候选不写回）。
    fn current_connection_candidate(&self, id: &str, tool: &str) -> Result<Current, String> {
        let definition = self.snapshot()?;
        if let Some(error) = &definition.error {
            return Ok(Current::FinishedErr(format!(
                "MCP 连接定义错误：{}（调用已冻结，修复并刷新后重试）",
                error
            )));
        }
        let Some(cfg) = definition.book.get(id) else {
            return Ok(Current::FinishedErr(format!("无此 MCP 连接：{}", id)));
        };
        if self.connection_definition_changed(id, cfg) {
            return Ok(Current::FinishedErr(format!(
                "MCP 连接 {} 的定义已变更：请先显式重启连接后再调用 / 确认",
                id
            )));
        }
        let mut running = self.running_connections.lock().expect("锁");
        let Some(run) = running.get_mut(id) else {
            return Ok(Current::FinishedErr(format!(
                "MCP 连接 {} 不可用：未启动",
                id
            )));
        };
        Self::refresh(run);
        if run.refresh_problem.is_some() {
            return Ok(Current::FinishedErr(format!(
                "MCP 连接 {} 的工具 {} 当前不可用：工具定义刷新验证失败，已冻结该连接的调用直到验证成功（详情见管理面）",
                id, tool
            )));
        }
        let discovered = run.operations.clone();
        let approval = definition.trust.connection_approval(id).cloned();
        match judge(approval.as_ref(), &discovered, tool)? {
            crate::units::business::residents::domain::trust::OpVerdict::Allowed => {
                Ok(Current::Allowed)
            }
            crate::units::business::residents::domain::trust::OpVerdict::Denied {
                affected: false,
            } => Ok(Current::FinishedErr(format!(
                "MCP 连接 {} 没有工具 {}",
                id, tool
            ))),
            crate::units::business::residents::domain::trust::OpVerdict::Denied {
                affected: true,
            } => {
                let digest = candidate_digest(&discovered)?;
                if approval
                    .as_ref()
                    .is_some_and(|a| a.rejected().contains(&digest))
                {
                    return Ok(Current::FinishedErr(format!(
                        "MCP 连接 {} 的工具 {} 当前不可用：工具定义与已批准基线不一致，且用户已选择保留旧清单",
                        id, tool
                    )));
                }
                Ok(Current::Candidate(CurrentCandidate {
                    approval,
                    discovered,
                    digest,
                }))
            }
        }
    }

    /// 目的：一次连接工具调用在运行锁内完成「刷新 → 判定 →（放行时）调用 → 调用后再刷新」。
    fn try_connection_call_once(
        &self,
        id: &str,
        tool: &str,
        args: &serde_json::Value,
        ask_available: bool,
    ) -> CallStep {
        let definition = match self.snapshot() {
            Ok(s) => s,
            Err(e) => return CallStep::Finished(Err(e)),
        };
        if let Some(error) = &definition.error {
            return CallStep::Finished(Err(format!(
                "MCP 连接定义错误：{}（调用已冻结，修复并刷新后重试）",
                error
            )));
        }
        if let Some(cfg) = definition.book.get(id)
            && self.connection_definition_changed(id, cfg)
        {
            return CallStep::Finished(Err(format!(
                "MCP 连接 {} 的定义已变更：请先显式重启连接后再调用",
                id
            )));
        }
        let mut running = self.running_connections.lock().expect("锁");
        let Some(run) = running.get_mut(id) else {
            let last = self.failed_connections.lock().expect("锁").get(id).cloned();
            let why = match last {
                Some((why, _)) => format!("MCP 连接 {} 不可用：连接已结束（上次：{}）", id, why),
                None => format!("MCP 连接 {} 不可用：未启动", id),
            };
            return CallStep::Finished(Err(why));
        };
        Self::refresh(run);
        if run.refresh_problem.is_some() {
            return CallStep::Finished(Err(format!(
                "MCP 连接 {} 的工具 {} 当前不可用：工具定义刷新验证失败，已冻结该连接的调用直到验证成功（详情见管理面）",
                id, tool
            )));
        }
        let discovered = run.operations.clone();
        let approval = definition.trust.connection_approval(id).cloned();
        let verdict = match judge(approval.as_ref(), &discovered, tool) {
            Ok(v) => v,
            Err(e) => {
                return CallStep::Finished(Err(format!("MCP 连接 {} 的工具清单非法：{}", id, e)));
            }
        };
        match verdict {
            crate::units::business::residents::domain::trust::OpVerdict::Allowed => {
                let receipt = match run.instance.call(tool, args) {
                    Ok(output) => Receipt { ok: true, output },
                    Err(e) => Receipt {
                        ok: false,
                        output: e,
                    },
                };
                Self::refresh(run);
                let alive = run.instance.is_alive();
                let lease = run.lease.clone();
                let dead = if !alive { running.remove(id) } else { None };
                drop(running);
                if let Some(mut dead) = dead {
                    dead.instance.stop();
                    let _ = self.release_instance(&dead);
                    self.failed_connections
                        .lock()
                        .expect("锁")
                        .insert(id.to_string(), ("连接已结束".to_string(), lease));
                }
                let output = match self.secrets.redact_connection(id, &receipt.output) {
                    Ok(output) => output,
                    Err(e) => return CallStep::Finished(Err(e)),
                };
                CallStep::Finished(Ok(Receipt {
                    ok: receipt.ok,
                    output,
                }))
            }
            crate::units::business::residents::domain::trust::OpVerdict::Denied {
                affected: false,
            } => CallStep::Finished(Err(format!("MCP 连接 {} 没有工具 {}", id, tool))),
            crate::units::business::residents::domain::trust::OpVerdict::Denied {
                affected: true,
            } => {
                let digest = match candidate_digest(&discovered) {
                    Ok(d) => d,
                    Err(e) => {
                        return CallStep::Finished(Err(format!(
                            "MCP 连接 {} 的工具清单非法：{}",
                            id, e
                        )));
                    }
                };
                if approval
                    .as_ref()
                    .is_some_and(|a| a.rejected().contains(&digest))
                {
                    return CallStep::Finished(Err(format!(
                        "MCP 连接 {} 的工具 {} 当前不可用：工具定义与已批准基线不一致，且用户已选择保留旧清单",
                        id, tool
                    )));
                }
                if !ask_available {
                    return CallStep::Finished(Err(format!(
                        "MCP 连接 {} 的工具 {} 当前未获准调用：工具定义待用户确认（请在管理面查看并确认）",
                        id, tool
                    )));
                }
                CallStep::Ask
            }
        }
    }

    pub(super) fn connection_list(&self) -> Result<Vec<ConnectionView>, String> {
        let snapshot = self.snapshot()?;
        let vault = self.secrets.vault_state();
        self.connection_views(&snapshot, &vault)
    }

    /// 目的：从同一不可变定义快照与同一 vault 状态视图构造连接视图，不额外读盘。
    pub(super) fn connection_views(
        &self,
        snapshot: &super::ResidentsSnapshot,
        vault: &crate::units::business::catalog::secrets::api::VaultStateView,
    ) -> Result<Vec<ConnectionView>, String> {
        let mut out = Vec::new();
        for (id, cfg) in &snapshot.book {
            out.push(self.connection_view_of(snapshot, vault, id, cfg)?);
        }
        Ok(out)
    }

    pub(super) fn connection_upsert(
        &self,
        expected_version: u64,
        draft: ConnectionDraft,
    ) -> Result<(), String> {
        let base = self.preflight_write(expected_version)?;
        let id = draft.id.trim().to_string();
        validate_id(&id)?;
        let transport = parse_transport(&draft.transport)?;
        let auth = parse_auth(&draft.auth)?;
        let modules = self.modules.state_view();
        if let Some(error) = &modules.error {
            return Err(format!("模块清单错误，无法校验 MCP 连接定义：{error}"));
        }
        if modules.roster.modules.iter().any(|m| m.manifest.id == id) {
            return Err(format!("连接 id {} 已被模块占用：换一个连接 id", id));
        }
        let existing = base.book.get(&id).cloned();
        let enabled = draft
            .enabled
            .unwrap_or_else(|| existing.as_ref().map(|c| c.enabled).unwrap_or(true));
        let timeout_secs = draft
            .timeout_secs
            .unwrap_or_else(|| existing.as_ref().map(|c| c.timeout_secs).unwrap_or(60));
        let config = ConnectionConfig {
            enabled,
            transport,
            url: draft.url.trim().to_string(),
            command: draft.command.trim().to_string(),
            auth,
            header: draft.header.trim().to_string(),
            timeout_secs,
        };
        config
            .validate(&id)
            .map_err(|e| format!("mcp-connections.yaml 配置非法：{e}"))?;
        let key = draft.api_key;
        if !key.is_empty() {
            validate_api_key(&key)?;
        }
        let needs_key = auth != ConnectionAuth::None;
        if needs_key && key.is_empty() && !self.secrets.connection_configured(&id) {
            return Err(format!(
                "MCP 连接 {} 需要 API key：在管理面填写（密钥只进加密 vault，不回显）",
                id
            ));
        }
        if !key.is_empty() {
            self.secrets
                .set(&SecretOwner::Connection(id.clone()), "api_key", &key)?;
        }
        let mut next = base.book.clone();
        next.insert(id.clone(), config);
        if let Some(store) = &self.connection_store {
            store.save(&next)?;
        }
        self.publish_write(&base, base.trust.clone(), next, base.module_version);
        Ok(())
    }

    pub(super) fn connection_remove(
        &self,
        expected_version: u64,
        id: &str,
    ) -> Result<bool, String> {
        let base = self.preflight_write(expected_version)?;
        if !base.book.contains_key(id) {
            return Ok(false);
        }
        if self.secrets.status() != SecretStatus::Unlocked {
            return Err(
                "密钥 vault 已锁定 / 失效：先显式解除再删除 MCP 连接（避免留下无法清理的密钥）"
                    .to_string(),
            );
        }
        if let Some(refs) = &self.connection_refs {
            let users = refs.agents_using(id)?;
            if !users.is_empty() {
                return Err(format!(
                    "MCP 连接 {} 仍被 agent 引用：{}；请先把这些 agent 的连接成员移除",
                    id,
                    users.join("、")
                ));
            }
        }
        let stopped = self.connection_stop_inner(id);
        let mut next = base.book.clone();
        next.remove(id);
        let mut next_trust = base.trust.clone();
        next_trust.forget_connection(id);
        if let Some(store) = &self.connection_store {
            store.save(&next)?;
        }
        self.trust_store.save(&next_trust)?;
        self.publish_write(&base, next_trust, next, base.module_version);
        self.failed_connections.lock().expect("锁").remove(id);
        let cleared = self.secrets.clear_connection_key(id);
        stopped?;
        cleared?;
        Ok(true)
    }

    pub(super) fn connection_set_enabled(
        &self,
        expected_version: u64,
        id: &str,
        enabled: bool,
    ) -> Result<(), String> {
        let base = self.preflight_write(expected_version)?;
        let mut next = base.book.clone();
        let cfg = next
            .get_mut(id)
            .ok_or_else(|| format!("无此 MCP 连接：{}", id))?;
        cfg.enabled = enabled;
        if let Some(store) = &self.connection_store {
            store.save(&next)?;
        }
        self.publish_write(&base, base.trust.clone(), next, base.module_version);
        if !enabled {
            self.connection_stop_inner(id)?;
        }
        Ok(())
    }

    pub(super) fn connection_start_impl(
        &self,
        id: &str,
        lease: &str,
    ) -> Result<Vec<Operation>, String> {
        let snapshot = self.snapshot()?;
        if let Some(error) = &snapshot.error {
            return Err(format!("MCP 连接定义错误：{}（修复并刷新后重试）", error));
        }
        let cfg = snapshot
            .book
            .get(id)
            .cloned()
            .ok_or_else(|| format!("无此 MCP 连接：{}", id))?;
        if !cfg.enabled {
            return Err(format!("MCP 连接 {} 未启用：先启用再启动", id));
        }
        let fp = config_fingerprint(&cfg);
        let adapter = self
            .connection_adapter
            .as_ref()
            .ok_or_else(|| "未配置 MCP 连接适配器".to_string())?;
        {
            let running = self.running_connections.lock().expect("锁");
            if let Some(run) = running.get(id)
                && run.config_fingerprint.as_deref() == Some(fp.as_str())
            {
                return Ok(run.operations.clone());
            }
        }
        // 显式 start / 重连才允许替换旧定义实例；外部定义变化本身不会走到这里。
        self.connection_stop_inner(id)?;
        let api_key = if cfg.auth == ConnectionAuth::None {
            None
        } else {
            match self.secrets.connection_key(id)? {
                Some(key) if !key.is_empty() => Some(key),
                _ => {
                    return Err(format!(
                        "MCP 连接 {} 没有 API key：在管理面填写，或先解锁密钥 vault",
                        id
                    ));
                }
            }
        };
        let spec = ConnectionLaunchSpec {
            id: id.to_string(),
            transport: cfg.transport.as_str().to_string(),
            url: cfg.url.trim().to_string(),
            command: cfg.command.trim().to_string(),
            auth: cfg.auth.as_str().to_string(),
            header: cfg.header.trim().to_string(),
            api_key,
            timeout_secs: cfg.timeout_secs,
        };
        let (mut instance, operations) = adapter.start_connection(&spec)?;
        if let Err(e) = validate_unique(&operations) {
            instance.stop();
            return Err(format!("MCP 连接 {} 交回的工具清单非法：{}", id, e));
        }
        self.failed_connections.lock().expect("锁").remove(id);
        let owner_lease = lease.to_string();
        let fence = FencePlan {
            tag: format!("mcp-connection/{}", id),
            lease: if owner_lease.is_empty() {
                crate::kernel::api::fence::call_lease(&format!("mcp-connection/{}", id))
            } else {
                owner_lease.clone()
            },
            home: std::path::PathBuf::new(),
            cwd: std::path::PathBuf::new(),
            grants: Vec::new(),
            net: NetPolicy::Off,
        };
        self.running_connections.lock().expect("锁").insert(
            id.to_string(),
            Running {
                instance,
                operations: operations.clone(),
                adapter: "mcp".to_string(),
                lease: owner_lease,
                fence,
                fenced: false,
                refresh_problem: None,
                config_fingerprint: Some(fp),
            },
        );
        Ok(operations)
    }

    fn connection_stop_inner(&self, id: &str) -> Result<(), String> {
        self.failed_connections.lock().expect("锁").remove(id);
        let removed = self.running_connections.lock().expect("锁").remove(id);
        if let Some(mut run) = removed {
            run.instance.stop();
            self.release_instance(&run)?;
        }
        Ok(())
    }

    pub(super) fn connection_stop_impl(&self, id: &str) -> Result<(), String> {
        if !self.snapshot()?.book.contains_key(id) {
            return Err(format!("无此 MCP 连接：{}", id));
        }
        self.connection_stop_inner(id)
    }

    pub(super) fn connection_call_impl(
        &self,
        id: &str,
        tool: &str,
        args: &serde_json::Value,
        ask: Option<&dyn AskUser>,
    ) -> Result<Receipt, String> {
        let snapshot = self.snapshot()?;
        if let Some(error) = &snapshot.error {
            return Err(format!(
                "MCP 连接定义错误：{}（调用已冻结，修复并刷新后重试）",
                error
            ));
        }
        let cfg = snapshot
            .book
            .get(id)
            .cloned()
            .ok_or_else(|| format!("无此 MCP 连接：{}", id))?;
        if !cfg.enabled {
            return Err(format!("MCP 连接 {} 不可用：已停用（需先启用）", id));
        }
        if self.connection_definition_changed(id, &cfg) {
            return Err(format!(
                "MCP 连接 {} 的定义已变更：请显式重启连接后再调用",
                id
            ));
        }
        loop {
            match self.try_connection_call_once(id, tool, args, ask.is_some()) {
                CallStep::Finished(result) => return result,
                CallStep::Ask => {
                    let Some(ask) = ask else {
                        return Err(format!(
                            "MCP 连接 {} 的工具 {} 当前未获准调用：工具定义待用户确认（请在管理面查看并确认）",
                            id, tool
                        ));
                    };
                    let k = format!("connection/{}", id);
                    let Some(_guard) = self.begin_ask(&k) else {
                        return Err(format!(
                            "MCP 连接 {} 的工具 {} 当前不可用：工具定义正在等待用户裁决",
                            id, tool
                        ));
                    };
                    let current = match self.current_connection_candidate(id, tool) {
                        Ok(Current::Allowed) => continue,
                        Ok(Current::FinishedErr(e)) => return Err(e),
                        Ok(Current::Candidate(c)) => c,
                        Err(e) => return Err(e),
                    };
                    let request = connection_ask(
                        id,
                        current.approval.as_ref(),
                        &current.discovered,
                        &current.digest,
                    )?;
                    let shown = current.digest;
                    let outcome = ask_user(Some(ask), &request);
                    match outcome {
                        AskOutcome::Chosen(chosen) if chosen == OPT_ACCEPT => {
                            match self.current_connection_candidate(id, tool) {
                                Ok(Current::Candidate(c)) if c.digest == shown => {
                                    self.approve_connection_on_current(id, &c.discovered)?;
                                    continue;
                                }
                                Ok(Current::Allowed) => continue,
                                Ok(Current::Candidate(_)) => continue,
                                Ok(Current::FinishedErr(e)) => return Err(e),
                                Err(e) => return Err(e),
                            }
                        }
                        AskOutcome::Chosen(chosen) if chosen == OPT_KEEP_OLD => {
                            match self.current_connection_candidate(id, tool) {
                                Ok(Current::Candidate(c)) if c.digest == shown => {
                                    self.reject_connection_on_current(id, &c.digest)?;
                                    return Err(format!(
                                        "MCP 连接 {} 的工具 {} 当前不可用：已按你的选择保留旧清单（当前工具定义未获准）",
                                        id, tool
                                    ));
                                }
                                Ok(Current::Allowed) => continue,
                                Ok(Current::Candidate(_)) => continue,
                                Ok(Current::FinishedErr(e)) => return Err(e),
                                Err(e) => return Err(e),
                            }
                        }
                        _ => {
                            return Err(format!(
                                "MCP 连接 {} 的工具 {} 当前不可用：工具定义待用户确认（未获裁决，按保留旧清单处理）",
                                id, tool
                            ));
                        }
                    }
                }
            }
        }
    }

    pub(super) fn connection_detail_impl(&self, id: &str) -> Result<ConnectionDetail, String> {
        self.connection_detail_of(id)
    }

    pub(super) fn connection_approve_impl(
        &self,
        expected_version: u64,
        id: &str,
    ) -> Result<ConnectionDetail, String> {
        let base = self.preflight_write(expected_version)?;
        let cfg = base
            .book
            .get(id)
            .ok_or_else(|| format!("无此 MCP 连接：{}", id))?;
        if self.connection_definition_changed(id, cfg) {
            return Err(format!(
                "MCP 连接 {} 的定义已变更：请先显式重启连接后再确认",
                id
            ));
        }
        let discovered = {
            let mut running = self.running_connections.lock().expect("锁");
            let Some(run) = running.get_mut(id) else {
                return Err(format!(
                    "MCP 连接 {} 未运行：先启动并发现工具定义，再确认",
                    id
                ));
            };
            Self::refresh(run);
            if let Some(problem) = &run.refresh_problem {
                return Err(format!(
                    "MCP 连接 {} 的工具定义刷新验证失败，不能确认：{}",
                    id, problem
                ));
            }
            let discovered = run.operations.clone();
            validate_unique(&discovered)?;
            discovered
        };
        self.approve_connection_current(&base, id, &discovered)?;
        self.connection_detail_of(id)
    }

    pub(super) fn connection_keep_old_impl(
        &self,
        expected_version: u64,
        id: &str,
    ) -> Result<ConnectionDetail, String> {
        let base = self.preflight_write(expected_version)?;
        let cfg = base
            .book
            .get(id)
            .ok_or_else(|| format!("无此 MCP 连接：{}", id))?;
        if self.connection_definition_changed(id, cfg) {
            return Err(format!(
                "MCP 连接 {} 的定义已变更：请先显式重启连接后再保留旧清单",
                id
            ));
        }
        let digest = {
            let mut running = self.running_connections.lock().expect("锁");
            let Some(run) = running.get_mut(id) else {
                return Err(format!("MCP 连接 {} 未运行：没有待确认的工具定义", id));
            };
            Self::refresh(run);
            if let Some(problem) = &run.refresh_problem {
                return Err(format!(
                    "MCP 连接 {} 的工具定义刷新验证失败，不能保留旧清单：{}",
                    id, problem
                ));
            }
            let discovered = run.operations.clone();
            candidate_digest(&discovered)?
        };
        self.reject_connection_current(&base, id, &digest)?;
        self.connection_detail_of(id)
    }

    #[allow(dead_code)]
    pub(super) fn forget_connection_trust(
        &self,
        expected_version: u64,
        id: &str,
    ) -> Result<(), String> {
        let base = self.preflight_write(expected_version)?;
        let mut next = base.trust.clone();
        next.forget_connection(id);
        self.commit_trust(&base, next)
    }

    pub(super) fn start_enabled_connections(&self) -> Vec<String> {
        let ids: Vec<String> = self
            .current_snapshot()
            .book
            .iter()
            .filter(|(_, cfg)| cfg.enabled)
            .map(|(id, _)| id.clone())
            .collect();
        let mut out = Vec::new();
        for id in ids {
            match self.connection_start_impl(&id, "") {
                Ok(_) => out.push(format!("[MCP 连接] 已拉起 {}", id)),
                Err(e) => out.push(format!("[MCP 连接] {} 拉起失败：{}", id, e)),
            }
        }
        out
    }

    pub(super) fn reap_connections(&self, lease: &str, errors: &mut Vec<String>) {
        let runs: Vec<Running> = {
            let mut running = self.running_connections.lock().expect("锁");
            let keys: Vec<String> = running
                .iter()
                .filter(|(_, r)| r.lease == lease)
                .map(|(k, _)| k.clone())
                .collect();
            keys.into_iter()
                .filter_map(|k| running.remove(&k))
                .collect()
        };
        for mut run in runs {
            run.instance.stop();
            if let Err(e) = self.release_instance(&run) {
                errors.push(e);
            }
        }
        self.failed_connections
            .lock()
            .expect("锁")
            .retain(|_, (_, lease_of)| lease_of != lease);
    }
}
