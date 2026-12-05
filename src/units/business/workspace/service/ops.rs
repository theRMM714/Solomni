//! 目的：工作区台账用例的实现——建 / 加入 / 清点 / 删一个工作区。
//! 管：名字与策略校验、外部根解析、写记录、铺目录骨架、删除前的"还有会话树"守卫。
//! 不管：目录怎么拼（domain/topology）、怎么落盘（detail）；版本库内容（`versions`）。
//! 联动：入站面在 `api::Workspace`（create / ensure / list / remove），facade.rs 转发到这里的固有方法。

use super::*;
use crate::units::business::workspace::api::{PlaceCtx, WorkspaceSpec, WorkspaceTop};

impl WorkspaceService {
    /// 目的：策略必须在册——建工作区与建会话共用同一条报错（可选值来自策略表，不写死）。
    /// 为什么策略表在参数里：本单元不持有它（见 `service.rs` 的构造说明），由调用方传。
    fn check_policy(
        bench: &dyn crate::units::business::workbench::api::BenchPolicies,
        policy: &str,
    ) -> Result<(), String> {
        if bench.get(policy).is_some() {
            return Ok(());
        }
        let known: Vec<String> = bench
            .list()
            .iter()
            .map(|p| p.id().to_string())
            .collect();
        Err(format!(
            "没有这个工作台策略：{}（可选：{}）",
            policy,
            known.join(" / ")
        ))
    }

    /// 目的：一个工作区记录的根描述（报错文案用）。
    fn describe_root(top: &WorkspaceTop) -> String {
        match &top.root {
            Some(root) => root.display().to_string(),
            None => "产品内共享区".to_string(),
        }
    }

    pub(crate) fn create_workspace(
        &self,
        spec: &WorkspaceSpec,
        place: &PlaceCtx<'_>,
        bench: &dyn crate::units::business::workbench::api::BenchPolicies,
    ) -> Result<WorkspaceTop, String> {
        let id = spec.name.trim().to_string();
        crate::kernel::api::name::validate_dir_name(&id, "工作区名")?;
        Self::check_policy(bench, &spec.policy)?;
        if self.dirs.exists(&id) {
            return Err(format!("工作区已存在：{}", id));
        }
        let root = match &spec.root {
            Some(raw) => Some(crate::units::business::workspace::api::resolve(
                raw,
                place.side,
                place.product,
                place.probe,
            )?),
            None => None,
        };
        let top = WorkspaceTop {
            id: id.clone(),
            name: id,
            policy: spec.policy.clone(),
            root,
            created_at: crate::kernel::api::procs::unix_seconds(),
        };
        self.dirs.write(&top)?;
        let store = bench.layout(&top.policy).store;
        if let Err(e) = self.dirs.prepare(&top, store) {
            // 骨架没铺成就不要把记录留下：否则同名重试会被"工作区已存在"挡住。
            let _ = self.dirs.remove(&top.id);
            return Err(e);
        }
        Ok(top)
    }

    pub(crate) fn ensure_workspace(
        &self,
        spec: &WorkspaceSpec,
        place: &PlaceCtx<'_>,
        bench: &dyn crate::units::business::workbench::api::BenchPolicies,
    ) -> Result<WorkspaceTop, String> {
        let id = spec.name.trim().to_string();
        if !self.dirs.exists(&id) {
            return self.create_workspace(spec, place, bench);
        }
        let top = self.dirs.read(&id)?;
        if top.policy != spec.policy {
            return Err(format!(
                "工作区「{}」的工作台策略是「{}」：不能改成「{}」（要换策略只能删掉这个工作区重建）",
                top.id, top.policy, spec.policy
            ));
        }
        if let Some(raw) = &spec.root {
            let root = crate::units::business::workspace::api::resolve(
                raw,
                place.side,
                place.product,
                place.probe,
            )?;
            if top.root.as_deref() != Some(root.as_path()) {
                return Err(format!(
                    "工作区「{}」绑的是{}：不能再绑到 {}",
                    top.id,
                    Self::describe_root(&top),
                    root.display()
                ));
            }
        }
        Ok(top)
    }

    pub(crate) fn list_workspaces(&self) -> Result<Vec<WorkspaceTop>, String> {
        self.dirs.list()
    }

    pub(crate) fn remove_workspace(&self, workspace: &str) -> Result<(), String> {
        let top = self.dirs.read(workspace)?;
        let trees = self.dirs.trees(workspace)?;
        if !trees.is_empty() {
            return Err(format!(
                "工作区「{}」上还有 {} 棵会话树：先删掉这些会话，再删工作区",
                top.name,
                trees.len()
            ));
        }
        // 授权（Windows 工作区级 ACE）随工作区一起回收：入口只在删工作区这一处（阶段 5 接上）。
        self.dirs.remove(workspace)
    }
}
