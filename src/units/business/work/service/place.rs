//! 目的：创建落点与回滚——这次创建落在哪个工作区，失败时撤到什么尺度。
//! 管：`Place` / `Discard` / `Rollback`、按名字落一个工作区（`land_workspace`）、解析落点（`resolve_place`）、测试入口 `open_place`。
//! 不管：两段建会话本身（`create.rs`）；工作区目录怎么拼（`workspace` 单元）。
//! 联动：`create.rs` 的 `prepare_work` 与代理分支调 `resolve_place`；`service.rs` 的 `PendingWork` 持有 `Discard`；runtime 的测试入口用 `open_place`。

use super::*;
use crate::units::business::conversation::session::api::work_root;

impl Work {
    /// 目的：这条执行环境策略是不是靠**对目标目录写访问控制项**成立围栏（Windows 容器围栏）：这种围栏只能授本产品拥有的目录。
    /// 约束：判据只此一处——创建落点（`resolve_place`）与执行环境候选（`policy_views`）共用，不另起第二套。
    pub(super) fn fences_owned_targets(&self, policy: &str) -> bool {
        self.policies
            .of(policy)
            .map(|p| {
                crate::units::business::sandbox::api::has(
                    &p.decl().capabilities,
                    crate::units::business::sandbox::api::PolicyCapability::TargetAcls,
                )
            })
            .unwrap_or(false)
    }

    /// 目的：靠写访问控制项成立的围栏不接受外部共享区——一句话说清改法（放进产品内 / 虚拟机档 / 无沙箱）。
    pub(super) fn refuse_external_root(&self, workspace: &str, root: &std::path::Path) -> String {
        format!(
            "本机围栏靠给目录写访问控制项成立，只对本产品拥有的目录授：工作区「{}」的共享区在外部目录 {}，不能这样授。请把共享区放进产品内（新建工作区时不填外部根），或把执行环境改成虚拟机档 / 无沙箱",
            workspace,
            root.display()
        )
    }

    /// 目的：选执行环境时就说清——靠写访问控制项成立的围栏不能拥有外部共享区，这一档对该工作区不可选。
    /// 约束：与 `resolve_place` 的拒绝同源（`fences_owned_targets` + 外部根）；这里面向选档，没有工作区名。
    pub(super) fn refuse_external_root_tier(&self, root: &std::path::Path) -> String {
        format!(
            "本机围栏靠给目录写访问控制项成立，只对本产品拥有的目录授：共享区在外部目录 {}，不能这样授。请把执行环境改成虚拟机档 / 无沙箱，或把共享区放进产品内",
            root.display()
        )
    }

    /// 目的：围栏档 × 工作台策略的配对拒因——创建落点（`resolve_place`）与执行环境候选（`policy_views`）共用这一处，不另起第二套。
    /// 约束：无沙箱只能用不需围栏的工作台；带围栏不能用「共享区就是工作树」的工作台（围栏之下共享区必须只读）。
    /// 返回：合时 None；不合时 Some(拒因)，文案与创建落点完全一致。
    pub(super) fn bench_fence_refusal(
        &self,
        fenced: bool,
        policy: &dyn crate::units::business::workbench::api::BenchPolicy,
    ) -> Option<String> {
        if !fenced && policy.needs_fence() {
            let plain = self
                .bench_policies
                .list()
                .into_iter()
                .find(|p| !p.needs_fence())
                .map(|p| p.name().to_string())
                .unwrap_or_default();
            return Some(format!(
                "无沙箱只能用不需要文件围栏的工作台：「{}」需要围栏，请改选「{}」或换一个执行环境",
                policy.name(),
                plain
            ));
        }
        if fenced && policy.shared_writable() {
            let fenced_bench = self
                .bench_policies
                .list()
                .into_iter()
                .find(|p| p.needs_fence())
                .map(|p| p.name().to_string())
                .unwrap_or_default();
            return Some(format!(
                "带文件围栏的执行环境不能用把共享区当可写工作树的工作台：「{}」让共享区就是工作树，而围栏之下共享区必须只读；请改选「{}」或换一个无沙箱执行环境",
                policy.name(),
                fenced_bench
            ));
        }
        None
    }
}

/// 目的：这次创建落在哪个工作区——树写进哪个工作区、工作区记录、以及是不是这次新开的。
/// 约束：`created` 决定回滚的尺度——新开的在失败时**整个撤掉**（连 workspace.yaml 与目录），复用别人的只撤自己那棵树。
pub(crate) struct Place {
    pub(crate) decl: crate::units::business::session_model::api::WorkspaceDecl,
    pub(crate) top: crate::units::business::workspace::api::WorkspaceTop,
    pub(crate) created: bool,
}

/// 目的：创建失败或回滚时要撤的东西——一棵树的沙箱目录，必要时连工作区一起。
pub(crate) struct Discard {
    pub(crate) workspace: String,
    pub(crate) tree: String,
    pub(crate) agents: Vec<String>,
    pub(crate) created: bool,
}

impl Discard {
    /// 目的：撤这次创建留下的东西；工作区是这次新开的就一并删掉。
    /// 约束：不在这里写日志——回滚点的日志标签由调用方给；返回的每条都是"没撤干净"的说明。
    ///   撤失败也**不能**盖住原始错误，调用方只把返回值记成警告。
    pub(crate) fn run(
        &self,
        places: &dyn crate::units::business::workspace::api::Workspace,
    ) -> Vec<String> {
        let mut out = Vec::new();
        if let Err(e) = places.discard_layout(&self.workspace, &self.tree, &self.agents) {
            out.push(format!("撤会话树目录未完成（{}）：{}", self.tree, e));
        }
        if self.created
            && let Err(e) = places.remove(&self.workspace)
        {
            out.push(format!("撤空工作区未完成（{}）：{}", self.workspace, e));
        }
        out
    }
}

/// 目的：准备段的回滚闸——刚开出来的工作区 / 树，只有整条会话真的立起来才算数。
/// 约束：没 `disarm` 就离开作用域（含 `?` 提前返回）时按 `Discard` 撤掉；撤不干净只记告警，不盖住原错误。
/// 约束：只给**顶层**会话用：子会话没有自己的树与工作区。
pub(super) struct Rollback {
    discard: Option<Discard>,
    places: Arc<dyn crate::units::business::workspace::api::Workspace + Send + Sync>,
    log: Arc<dyn Log + Send + Sync>,
}

impl Rollback {
    pub(super) fn new(
        place: &Place,
        tree: &str,
        places: Arc<dyn crate::units::business::workspace::api::Workspace + Send + Sync>,
        log: Arc<dyn Log + Send + Sync>,
    ) -> Self {
        Self {
            discard: Some(Discard {
                workspace: place.decl.id.clone(),
                tree: tree.to_string(),
                agents: Vec::new(),
                created: place.created,
            }),
            places,
            log,
        }
    }

    /// 目的：沙箱目录已经建出来了，回滚时要连它们一起撤。
    pub(super) fn holds(&mut self, agents: Vec<String>) {
        if let Some(d) = self.discard.as_mut() {
            d.agents = agents;
        }
    }

    /// 目的：会话已经落地，这次创建不再回滚（后续失败由 `PendingWork.discard` 接管）。
    pub(super) fn disarm(mut self) {
        self.discard = None;
    }
}

impl Drop for Rollback {
    fn drop(&mut self) {
        if let Some(d) = self.discard.take() {
            for w in d.run(self.places.as_ref()) {
                self.log.warn("work::create_work", &w);
            }
        }
    }
}

impl Work {
    /// 目的：落一个工作区——绑了外部根时同根复用（策略必须一致）、否则按根目录名新开；无外部根落产品默认工作区（固定 id 复用）。
    /// 参数：`label` = 显示名请求；`None` = 取根目录名（快速开始绑根时不拿会话名当工作区名）。
    /// 返回：工作区记录 + 是不是这次新开的（失败回滚要连它一起撤）。
    pub(super) fn land_workspace(
        &self,
        label: Option<&str>,
        policy: &str,
        root: Option<std::path::PathBuf>,
        place: &crate::units::business::workspace::api::PlaceCtx<'_>,
    ) -> Result<(crate::units::business::workspace::api::WorkspaceTop, bool), String> {
        let resolved = match &root {
            Some(raw) => Some(crate::units::business::workspace::api::resolve(
                raw,
                place.side,
                place.product,
                place.probe,
            )?),
            None => None,
        };
        // 无外部根：落产品默认工作区（固定 id 的稳定复用键），不再按会话名每次新建。
        let Some(resolved) = resolved else {
            let existed = self
                .workspace
                .top(crate::units::business::workspace::api::DEFAULT_WORKSPACE_ID)
                .is_ok();
            let top = self
                .workspace
                .ensure_default(policy, self.bench_policies.as_ref())?;
            return Ok((top, !existed));
        };
        let existed = self.workspace.by_root(&resolved)?.is_some();
        let want = crate::units::business::workspace::api::WorkspaceSpec {
            name: label.map(str::to_string),
            policy: policy.to_string(),
            root: Some(resolved),
        };
        let top = if existed {
            self.workspace
                .ensure(&want, place, self.bench_policies.as_ref())?
        } else {
            self.workspace
                .create(&want, place, self.bench_policies.as_ref())?
        };
        Ok((top, !existed))
    }

    /// 目的：按策略直接落一个工作区并给出**落点**——代理的测试入口不经创建向导，走这里补齐同一套前置。
    #[cfg(test)]
    pub(crate) fn open_place(
        &self,
        name: &str,
        policy: &str,
        root: Option<std::path::PathBuf>,
        sandbox: &crate::units::business::sandbox::api::SandboxDecl,
        probe: &dyn HostProbe,
    ) -> Result<Place, String> {
        let side = self.policies.facts(sandbox)?.side;
        let product = crate::units::business::workspace::api::product_root(&self.root, probe);
        let ctx = crate::units::business::workspace::api::PlaceCtx {
            product: &product,
            side,
            probe,
        };
        let (top, created) = self.land_workspace(Some(name), policy, root, &ctx)?;
        let decl = crate::units::business::session_model::api::WorkspaceDecl::of(top.id.clone());
        Ok(Place { decl, top, created })
    }

    /// 目的：单独开一个工作区（不带会话）——显示名默认取根目录名、也可由用户给；产品内必须给名。
    /// 约束：本机 / 虚拟两侧都还不知道，外部根按**虚拟侧**过策略（网络路径留给虚拟机档；加入时按会话档位再复核）。
    ///   同根同策略再来一次是幂等的（`ensure` 按根复用）：重复选同一个目录不会报错，也不会建出第二个工作区。
    pub(crate) fn open_workspace(
        &self,
        spec: crate::units::business::workspace::api::WorkspaceSpec,
        probe: &dyn HostProbe,
    ) -> Result<WorkspaceView, String> {
        let product = crate::units::business::workspace::api::product_root(&self.root, probe);
        let side = crate::units::pure::exec_model::api::Side::Guest;
        let ctx = crate::units::business::workspace::api::PlaceCtx {
            product: &product,
            side,
            probe,
        };
        let top = self
            .workspace
            .ensure(&spec, &ctx, self.bench_policies.as_ref())?;
        self.workspace_view(&top)
    }

    /// 目的：改工作区显示名（动作面 `rename_workspace` 的落点）——id 不动，会话引用不受影响。
    pub(crate) fn rename_workspace(&self, id: &str, name: &str) -> Result<WorkspaceView, String> {
        let top = self.workspace.rename(id, name)?;
        self.workspace_view(&top)
    }

    /// 目的：换工作区的外部根（动作面 `rebind_workspace_root` 的落点）——外部根按**虚拟侧**过策略（与开工作区同源）。
    /// 约束：落点身份相同无缝换绑；身份不同须确认；一根一工作区由 workspace 用例守卫。
    pub(crate) fn rebind_workspace_root(
        &self,
        id: &str,
        root: &std::path::Path,
        confirm: bool,
        probe: &dyn HostProbe,
    ) -> Result<WorkspaceView, String> {
        let product = crate::units::business::workspace::api::product_root(&self.root, probe);
        let ctx = crate::units::business::workspace::api::PlaceCtx {
            product: &product,
            side: crate::units::pure::exec_model::api::Side::Guest,
            probe,
        };
        let top = self.workspace.rebind_root(id, root, &ctx, confirm)?;
        self.workspace_view(&top)
    }

    /// 目的：解析本次创建落在**哪个工作区**——只有顶层会话能新建工作区或加入一个已有工作区；
    ///   子会话沿父链继承同一个工作区，不接受自选（工作区与围栏档是整棵树的事实）。
    /// 返回：落点（工作区记录 + 声明 + 这次是不是新开的工作区，失败回滚要连它一起撤）。
    pub(super) fn resolve_place(
        &self,
        spec: &WorkSpec,
        side: crate::units::pure::exec_model::api::Side,
        parent: Option<&str>,
        fenced: bool,
        probe: &dyn HostProbe,
    ) -> Result<Place, String> {
        if let Some(p) = parent {
            if spec.workspace.is_some() {
                return Err("子会话不能自选工作区：沿父会话继承".to_string());
            }
            if spec.root.is_some() {
                return Err("子会话不能自选工作区根：沿父会话继承".to_string());
            }
            if spec.bench.is_some() {
                return Err("子会话不能自选工作台：沿父会话继承".to_string());
            }
            // 工作区是**整棵树**的事实：沿父链走到顶，取根上那一份声明。
            let root = work_root(self.history.as_ref(), p)?;
            let id = self.history.meta(&root)?.workspace.id;
            // 工作区可能已经被删掉：子会话进来时如实说"没有这个工作区"，不要建在虚空里。
            let top = self.workspace.top(&id)?;
            return Ok(Place {
                decl: crate::units::business::session_model::api::WorkspaceDecl::of(top.id.clone()),
                top,
                created: false,
            });
        }
        // 工作台策略是**工作区**的属性：加入已有工作区时由它自己的记录说了算，新开时由这次选型定下。
        let product = crate::units::business::workspace::api::product_root(&self.root, probe);
        let place = crate::units::business::workspace::api::PlaceCtx {
            product: &product,
            side,
            probe,
        };
        let requested = spec
            .workspace
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let bench = spec
            .bench
            .as_deref()
            .map(str::trim)
            .filter(|s| !s.is_empty());
        let (top, created) = match requested {
            Some(id) => {
                // 加入已有工作区：策略与共享区由它自己的记录说了算，会话自选即拒绝。
                let top = self.workspace.top(id).map_err(|_| {
                    format!(
                        "没有这个工作区：{}（要新开就把工作区留空：绑了根按目录名开或同根复用，产品内按会话名开）",
                        id
                    )
                })?;
                if let Some(want) = bench
                    && want != top.policy
                {
                    return Err(format!(
                        "工作台策略由工作区决定：工作区「{}」用的是「{}」，会话不能改选「{}」",
                        top.id, top.policy, want
                    ));
                }
                if spec.root.is_some() {
                    return Err(format!(
                        "共享区由工作区决定：工作区「{}」已经绑好，会话不能再指定根",
                        top.id
                    ));
                }
                // 工作区的外部根按**这次会话的档位**再复检一次：建工作区时还不知道跑在哪一侧，
                // 本机档不能加入网络路径的工作区（建工作区时按虚拟侧放过了）。
                if let Some(root) = top.root.as_ref() {
                    crate::units::business::workspace::api::recheck(root, side, &product, probe)?;
                }
                (top, false)
            }
            None => {
                // 没指定工作区 = 新开或按根复用：绑了外部根时显示名取目录名、同根复用已有工作区；
                // 产品内没有复用键，按会话名新开一个（会话名不是工作区标识，只是这次的给名）。
                let policy = match bench {
                    Some(id) => id.to_string(),
                    // 没自选工作台：按这一侧有没有围栏取**登记表里第一个**合适的，不写死某个策略。
                    None => match self.bench_policies.default_for(fenced) {
                        Some(p) => p.id().to_string(),
                        None => {
                            return Err(format!(
                                "工作台策略表里没有{}的策略，无法创建会话",
                                if fenced {
                                    "带文件围栏"
                                } else {
                                    "无文件围栏"
                                }
                            ));
                        }
                    },
                };
                if let Some(root) = spec.root.as_ref()
                    && self.fences_owned_targets(&spec.sandbox.policy)
                {
                    return Err(self.refuse_external_root(&spec.name, root));
                }
                let label = if spec.root.is_some() {
                    None
                } else {
                    Some(spec.name.as_str())
                };
                self.land_workspace(label, &policy, spec.root.clone(), &place)?
            }
        };
        if let Some(root) = top.root.as_ref()
            && self.fences_owned_targets(&spec.sandbox.policy)
        {
            return Err(self.refuse_external_root(&top.id, root));
        }
        let decl = crate::units::business::session_model::api::WorkspaceDecl::of(top.id.clone());
        // 围栏档与工作台策略必须互相成立：无沙箱只能用不需围栏的工作台；带围栏也不能用「共享区就是工作树」
        // 的工作台——那等于让围栏把整棵共享树按私有沙箱授成可写，与工具层的写归属限额变成两把尺子。
        let Some(policy) = self.bench_policies.get(&top.policy) else {
            return Err(format!(
                "工作区「{}」的工作台策略「{}」不在登记表里：先登记这个策略，或删掉这个工作区重建",
                top.id, top.policy
            ));
        };
        if let Some(refusal) = self.bench_fence_refusal(fenced, policy.as_ref()) {
            return Err(refusal);
        }
        Ok(Place { decl, top, created })
    }
}
