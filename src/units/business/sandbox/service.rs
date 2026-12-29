//! 目的：沙箱注册表与执行服务——按策略 id 找实现、把声明翻成事实，并持有宿主执行端口。
//! 管：`SandboxPolicies`（登记、查找、事实、就绪与自带能力、开执行句柄）、`exec`（执行服务）与 `fence`（围栏裁决）。
//! 不管：策略内部怎么算（实现方）；会话怎么建（`work`）。
//! 联动：组合根在装配期登记；消费方只经本单元的 `api` 取。

pub mod exec;
pub mod fence;

use crate::units::business::sandbox::domain::decl::SandboxDecl;
use crate::units::business::sandbox::domain::exec::Sandbox;
use crate::units::business::sandbox::domain::facts::SandboxFacts;
use crate::units::business::sandbox::domain::policy::{OpenRequest, SandboxPolicy};
use crate::units::business::sandbox::domain::readiness::{Machine, PolicyView, Readiness};
use crate::units::pure::exec_model::api::{Fixer, TargetSpec};
use std::sync::Arc;

/// 目的：执行环境策略的注册表（键是策略 id）。
#[derive(Clone)]
pub struct SandboxPolicies {
    policies: Vec<Arc<dyn SandboxPolicy>>,
}

impl SandboxPolicies {
    /// 目的：按登记顺序建表；没有缺省项（创建必须显式选 id）。
    pub fn new(policies: Vec<Arc<dyn SandboxPolicy>>) -> SandboxPolicies {
        SandboxPolicies { policies }
    }

    /// 目的：按 id 找策略实现。
    pub fn of(&self, id: &str) -> Option<Arc<dyn SandboxPolicy>> {
        self.policies.iter().find(|p| p.decl().id == id).cloned()
    }

    /// 目的：这个策略声明的这一侧有没有围栏（工作台规则按它分支，不按策略 id 编话）。
    pub fn fenced(&self, decl: &SandboxDecl) -> bool {
        self.of(&decl.policy)
            .map(|p| {
                crate::units::business::sandbox::domain::capability::has(
                    &p.decl().capabilities,
                    crate::units::business::sandbox::domain::capability::PolicyCapability::Fenced,
                )
            })
            .unwrap_or(false)
    }

    /// 目的：登记的策略 id（诊断与报错用）。
    pub fn ids(&self) -> Vec<String> {
        self.policies.iter().map(|p| p.decl().id).collect()
    }

    /// 目的：全部策略的全貌（按登记顺序）：呈现层按这张表渲染选择器，不写死任何策略名。
    pub fn catalog(&self) -> Vec<PolicyView> {
        self.policies
            .iter()
            .map(|p| PolicyView {
                decl: p.decl(),
                machine: p.machine(),
            })
            .collect()
    }

    /// 目的：这个策略的补齐端口（没登记或这个策略补不了 = None）。
    /// 约束：呈现层只问"能不能补"，不关心谁来补。
    pub fn fixer(&self, policy: &str) -> Option<Arc<dyn Fixer>> {
        self.of(policy).and_then(|p| p.fixer())
    }

    /// 目的：按策略自己的规则校验声明（建会话时先过这一关，非法参数当场拒）。
    /// 错误：策略 id 没登记，或策略自己报的问题（多条用「；」连起来）。
    pub fn check(&self, decl: &SandboxDecl) -> Result<(), String> {
        match self.of(&decl.policy) {
            Some(p) => {
                let problems = p.check(decl);
                if problems.is_empty() {
                    Ok(())
                } else {
                    Err(problems.join("；"))
                }
            }
            None => Err(format!(
                "没有这个执行环境策略：{}（登记的有：{}）",
                decl.policy,
                self.ids().join(" / ")
            )),
        }
    }

    /// 目的：按声明开一席的执行句柄。
    /// 错误：策略 id 没登记，或策略自己报的问题。
    pub fn open(&self, req: &OpenRequest<'_>) -> Result<Arc<dyn Sandbox>, String> {
        match self.of(&req.decl.policy) {
            Some(p) => p.open(req),
            None => Err(format!(
                "没有这个执行环境策略：{}（登记的有：{}）",
                req.decl.policy,
                self.ids().join(" / ")
            )),
        }
    }

    /// 目的：把声明与会话权限归一成这次执行的权限语义（创建时解析一次）。
    /// 错误：策略 id 没登记，或策略自己的参数不合法。
    pub fn access(
        &self,
        decl: &SandboxDecl,
        facts: &SandboxFacts,
        permission: &crate::units::pure::permission::api::PermissionSet,
    ) -> Result<crate::units::business::sandbox::domain::access::AccessPlan, String> {
        match self.of(&decl.policy) {
            Some(p) => p.access(decl, facts, permission),
            None => Err(format!(
                "没有这个执行环境策略：{}（登记的有：{}）",
                decl.policy,
                self.ids().join(" / ")
            )),
        }
    }

    /// 目的：声明对应的事实。
    /// 错误：策略 id 没登记，或策略自己的参数不合法。
    pub fn facts(&self, decl: &SandboxDecl) -> Result<SandboxFacts, String> {
        match self.of(&decl.policy) {
            Some(p) => p.facts(decl),
            None => Err(format!(
                "没有这个执行环境策略：{}（登记的有：{}）",
                decl.policy,
                self.ids().join(" / ")
            )),
        }
    }
    /// 目的：机器能力不成立时的可读拒绝理由（能选 = None）。
    pub fn machine_refusal(&self, policy: &str) -> Option<String> {
        match self.of(policy) {
            Some(p) => p.machine_refusal(),
            None => Machine::absent(policy)
                .requirements
                .first()
                .map(|r| r.detail.clone()),
        }
    }

    /// 目的：这条执行目标在这个策略下的逐项前置（空表 = 齐了）。
    /// 约束：判据只在策略实现里；调用方不按策略 id 分支。
    pub fn readiness(&self, decl: &SandboxDecl, target: &TargetSpec) -> Readiness {
        match self.of(&decl.policy) {
            Some(p) => p.readiness(target),
            None => Readiness {
                requirements: Machine::absent(&decl.policy).requirements,
            },
        }
    }

    /// 目的：这条目标的执行环境自带哪些运行能力（本机侧为空）。
    pub fn provided(&self, decl: &SandboxDecl, target: &TargetSpec) -> Vec<String> {
        match self.of(&decl.policy) {
            Some(p) => p.provided(target),
            None => Vec::new(),
        }
    }

    /// 目的：承载不成立时的可读拒绝理由（能承载 = None）。
    pub fn refusal(&self, decl: &SandboxDecl, target: &TargetSpec) -> Option<String> {
        match self.of(&decl.policy) {
            Some(p) => p.refusal(target),
            None => Machine::absent(&decl.policy)
                .requirements
                .first()
                .map(|r| r.detail.clone()),
        }
    }
}
