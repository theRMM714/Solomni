//! 目的：工作区台账用例的实现——建 / 加入 / 清点 / 删 / 改名 / 换根一个工作区。
//! 管：显示名 / 存储键规则、策略校验、外部根解析与按根复用（一根一工作区）、写记录、铺目录骨架、删除前的"还有会话树"守卫、
//!   改名只动显示名（id 不动）、换根的落点身份比对与确认闸。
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
        let known: Vec<String> = bench.list().iter().map(|p| p.id().to_string()).collect();
        Err(format!(
            "没有这个工作台策略：{}（可选：{}）",
            policy,
            known.join(" / ")
        ))
    }

    /// 目的：外部根的目录名（存储键与默认显示名的来源）；取不出合法名字时如实报错。
    fn root_base(root: &std::path::Path) -> Result<String, String> {
        let base = root
            .file_name()
            .and_then(|n| n.to_str())
            .map(str::trim)
            .filter(|n| !n.is_empty())
            .ok_or_else(|| {
                format!(
                    "无法从目录名得到工作区名：{}（换一个目录：工作区名就是目录名）",
                    root.display()
                )
            })?;
        crate::kernel::api::name::validate_dir_name(base, "工作区名")?;
        Ok(base.to_string())
    }

    pub(crate) fn create_workspace(
        &self,
        spec: &WorkspaceSpec,
        place: &PlaceCtx<'_>,
        bench: &dyn crate::units::business::workbench::api::BenchPolicies,
    ) -> Result<WorkspaceTop, String> {
        Self::check_policy(bench, &spec.policy)?;
        let root = match &spec.root {
            Some(raw) => Some(crate::units::business::workspace::api::resolve(
                raw,
                place.side,
                place.product,
                place.probe,
            )?),
            None => None,
        };
        // 一根一工作区：这个根已经有工作区就不再建第二个（要共用就直接加入那个工作区）。
        if let Some(r) = &root
            && let Some(owner) = self.by_root(r)?
        {
            return Err(format!(
                "目录 {} 已经是工作区「{}」的根：一个根只对应一个工作区（要共用就直接加入那个工作区）",
                r.display(),
                owner.name
            ));
        }
        // 存储键：根目录名（产品内 = 给名）+ 静默去重后缀；显示名：给名或根目录名，允许重名。
        let base = match &root {
            Some(r) => Self::root_base(r)?,
            None => spec
                .name
                .as_deref()
                .map(str::trim)
                .filter(|n| !n.is_empty())
                .ok_or_else(|| "产品内工作区必须给名字".to_string())?
                .to_string(),
        };
        if root.is_none() {
            crate::kernel::api::name::validate_dir_name(&base, "工作区名")?;
        }
        let name = match &spec.name {
            Some(label) => {
                crate::kernel::api::name::validate_label(label, "工作区名")?;
                label.trim().to_string()
            }
            None => base.clone(),
        };
        // 保留默认工作区的固定 id：用户同名工作区让位（default → default-2），稳定复用键不被占。
        let id = crate::kernel::api::name::dedup_suffix(&base, |k| {
            k == crate::units::business::workspace::api::DEFAULT_WORKSPACE_ID || self.dirs.exists(k)
        });
        let root_locus = root
            .as_ref()
            .and_then(|r| crate::kernel::api::locus::locus_of(r).ok())
            .map(|l| l.key());
        let top = WorkspaceTop {
            id,
            name,
            policy: spec.policy.clone(),
            root,
            root_locus,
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
        // 复用键只有外部根：同根（路径文本或落点身份）就加入已有工作区；产品内每次新建。
        if let Some(raw) = &spec.root {
            let root = crate::units::business::workspace::api::resolve(
                raw,
                place.side,
                place.product,
                place.probe,
            )?;
            if let Some(top) = self.by_root(&root)? {
                if top.policy != spec.policy {
                    return Err(format!(
                        "工作区「{}」的工作台策略是「{}」：不能改成「{}」（要换策略只能删掉这个工作区重建）",
                        top.name, top.policy, spec.policy
                    ));
                }
                return Ok(top);
            }
        }
        self.create_workspace(spec, place, bench)
    }

    /// 目的：确保产品默认工作区存在——固定 id 的稳定复用键（无外部根启动落这里）。
    /// 约束：已存在就复用，策略必须一致（首建后固定，换策略只能删掉重建）；共享区在产品内，没有外部根。
    /// 错误：策略不一致；登记或共享区布局建不起来（建一半撤掉记录，不留指向空布局的台账）。
    pub(crate) fn ensure_default_workspace(
        &self,
        policy: &str,
        bench: &dyn crate::units::business::workbench::api::BenchPolicies,
    ) -> Result<WorkspaceTop, String> {
        Self::check_policy(bench, policy)?;
        let id = crate::units::business::workspace::api::DEFAULT_WORKSPACE_ID;
        if self.dirs.exists(id) {
            let top = self.dirs.read(id)?;
            if top.policy != policy {
                return Err(format!(
                    "默认工作区的工作台策略是「{}」：不能改成「{}」（要换策略只能删掉默认工作区重建）",
                    top.policy, policy
                ));
            }
            return Ok(top);
        }
        let top = WorkspaceTop {
            id: id.to_string(),
            name: "默认工作区".to_string(),
            policy: policy.to_string(),
            root: None,
            root_locus: None,
            created_at: crate::kernel::api::procs::unix_seconds(),
        };
        self.dirs.write(&top)?;
        let store = bench.layout(policy).store;
        if let Err(e) = self.dirs.prepare(&top, store) {
            let _ = self.dirs.remove(&top.id);
            return Err(e);
        }
        Ok(top)
    }

    /// 目的：按外部根反查工作区——路径文本相同，或落点身份相同（联接 / 符号链接 / 短名别名骗不过身份）。
    pub(crate) fn by_root(&self, root: &std::path::Path) -> Result<Option<WorkspaceTop>, String> {
        let locus = crate::kernel::api::locus::locus_of(root)
            .ok()
            .map(|l| l.key());
        for top in self.dirs.list()? {
            if top.root.as_deref() == Some(root) {
                return Ok(Some(top));
            }
            if let (Some(want), Some(have)) = (&locus, &top.root_locus)
                && want == have
            {
                return Ok(Some(top));
            }
        }
        Ok(None)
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

    /// 目的：改显示名——id 是内部存储键不动（会话按 id 引用，改名不牵动任何引用），显示名允许重名。
    /// 错误：工作区不存在或名字不合法时如实报错。
    pub(crate) fn rename_workspace(
        &self,
        workspace: &str,
        name: &str,
    ) -> Result<WorkspaceTop, String> {
        let mut top = self.dirs.read(workspace)?;
        crate::kernel::api::name::validate_label(name, "工作区名")?;
        top.name = name.trim().to_string();
        self.dirs.write(&top)?;
        Ok(top)
    }

    /// 目的：换外部根（目录在产品外被改名 / 移动后把绑定接回来）：落点身份相同 = 无缝换绑（只更新路径文本与身份）；
    ///   身份不同 = 真的是另一个目录，须调用方显式确认才换（会话树与版本库都在产品侧，不受换根影响）。
    /// 约束：一根一工作区——新根已是别的工作区的根时拒绝；产品内工作区没有外部根可换。
    /// 错误：工作区不存在 / 新根不合规 / 新根被占用 / 身份不同且未确认时如实报错。
    pub(crate) fn rebind_root(
        &self,
        workspace: &str,
        root: &std::path::Path,
        place: &PlaceCtx<'_>,
        confirm: bool,
    ) -> Result<WorkspaceTop, String> {
        let mut top = self.dirs.read(workspace)?;
        if top.root.is_none() {
            return Err(format!(
                "工作区「{}」的共享区在产品内：没有外部根可换（要绑外部目录请新建工作区）",
                top.name
            ));
        }
        let resolved = crate::units::business::workspace::api::resolve(
            root,
            place.side,
            place.product,
            place.probe,
        )?;
        if let Some(owner) = self.by_root(&resolved)?
            && owner.id != top.id
        {
            return Err(format!(
                "目录 {} 已经是工作区「{}」的根：一个根只对应一个工作区",
                resolved.display(),
                owner.name
            ));
        }
        let locus = crate::kernel::api::locus::locus_of(&resolved)
            .ok()
            .map(|l| l.key());
        let same_place = top.root.as_deref() == Some(resolved.as_path())
            || (locus.is_some() && locus == top.root_locus);
        if !same_place && !confirm {
            return Err(format!(
                "新根 {} 与原根 {} 不是同一个目录（落点身份不同）：确认要换绑到另一个目录再重试（confirm=true）",
                resolved.display(),
                top.root
                    .as_ref()
                    .map(|r| r.display().to_string())
                    .unwrap_or_default()
            ));
        }
        top.root = Some(resolved);
        top.root_locus = locus;
        self.dirs.write(&top)?;
        Ok(top)
    }
}
