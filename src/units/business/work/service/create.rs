//! 目的：建工作的两段与 guest 启动——占名、备工作区、装通道、起 guest、失败撤销。
//! 管：工作名唯一化、准备段、提交段、guest 启动装配、撤销。
//! 不管：配置改配（`config.rs`）、报告（`report.rs`）、guest 进程本身（vm 能力）。
//! 联动：句柄层按两段调用；vm / workspace / packages 的接口在这里被组合。
//!   本方法族只碰 history / registry / workspace / vm 这四个字段。

use super::*;
use crate::units::business::conversation::session::api::{
    flat_modules, guest_lease_for, guest_scope, subtree_of, tree_meta, work_root,
};
use crate::units::business::vm::api::GuestStop;

impl Work {
    /// 目的：工作名的缺省与唯一化（命名策略在 `session`；这里只提供"存在吗"）。
    pub fn unique_work_name(&self, turn: &Turn, base: &str, fallback: &str) -> String {
        crate::units::business::agentloop::api::unique_work_name(base, fallback, |n| {
            turn.holds(n) || self.history.load(n).is_ok()
        })
    }

    /// 目的：把启动目录收成外部工作区根——呈现层建会话前判一次（缺省把「在哪个目录启动」当工作区）。
    /// 约束：与建会话的 `resolve` 同一条阶梯但**不探可写**；不建目录、不落盘。
    ///   返回规范化后的根；Err 是「为什么不能当工作区」的整句文案（由呈现层回退并说明）。
    pub(crate) fn ambient_workspace(
        &self,
        probe: &dyn HostProbe,
        raw: &std::path::Path,
        sandbox: &crate::units::business::sandbox::api::SandboxDecl,
    ) -> Result<std::path::PathBuf, String> {
        let side = self.policies.facts(sandbox)?.side;
        let product = crate::units::business::workspace::api::product_root(&self.root, probe);
        crate::units::business::workspace::api::ambient(raw, side, &product, probe)
    }
}

impl Work {
    /// 目的：测试与内部编排用的同步入口（准备 → 起 guest → 提交，全在当前线程）。
    /// 约束：生产走句柄的两段（`prepare_work` / `commit_work`），核心线程不陪着等 QEMU。
    #[cfg(test)]
    pub fn create_work(
        &mut self,
        turn: &mut Turn,
        registry: &dyn Registry,
        probe: &Arc<dyn HostProbe + Send + Sync>,
        spec: WorkSpec,
    ) -> Result<WorkOpened, String> {
        self.create_work_inner(turn, registry, probe, spec, None)
    }

    /// 这棵子树里已经用过的 agent 实例名（实例名就是沙箱目录名，必须**全树唯一**）。
    /// 顶层会话名可以重复（落点是自己的目录），但共用同一个 work/ 时同名 agent 会撞同一个沙箱。
    fn subtree_agent_names(&self, root: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for sid in subtree_of(self.history.as_ref(), root) {
            if let Ok(m) = self.history.meta(&sid) {
                for a in &m.agents {
                    if !out.iter().any(|x| x == &a.name) {
                        out.push(a.name.clone());
                    }
                }
            }
        }
        out
    }

    /// 目的：建工作的同步实现（测试与内部编排用）：准备 → 起 guest → 提交。
    /// 约束：生产走句柄的两段；`parent` = 编排归属（代理建的**子工作**，与父会话共用顶层那个 work/）。
    #[cfg(test)]
    pub(crate) fn create_work_inner(
        &mut self,
        turn: &mut Turn,
        registry: &dyn Registry,
        probe: &Arc<dyn HostProbe + Send + Sync>,
        spec: WorkSpec,
        parent: Option<&str>,
    ) -> Result<WorkOpened, String> {
        let (prepared, boot) = self.prepare_work(turn, registry, probe, spec, parent)?;
        if let Some(boot) = boot
            && let Err(e) = boot.run()
        {
            self.abort_work(turn, prepared);
            return Err(e);
        }
        self.commit_work(turn, registry, probe.as_ref(), prepared)
    }

    /// 目的：把名单里每个 agent 的通道解析成**确定值**（核心默认或显式模型），失败带具体原因。
    /// 约束：建工作/起 guest 之前调用——没有可用模型就不该留下任何会话或工作区；
    ///   协作还要求核心自己的通道（编排 / 整理 / 验收都走它）。
    fn resolve_channels(
        &self,
        registry: &dyn Registry,
        metas: &[AgentMeta],
        need_core: bool,
    ) -> Result<(BTreeMap<String, Channel>, Option<Channel>), String> {
        let mut channels = BTreeMap::new();
        for a in metas {
            let c = registry
                .channel(a.model.as_deref())
                .map_err(|e| format!("agent {} 没有可用模型通道：{}", a.name, e))?;
            channels.insert(a.name.clone(), c);
        }
        let core = if need_core {
            Some(
                registry
                    .core_channel()
                    .map_err(|e| format!("核心没有可用模型通道：{}", e))?,
            )
        } else {
            None
        };
        Ok((channels, core))
    }

    /// 目的：解析本次创建要的工作台声明：只有顶层会话能指定外部根与工作台策略（路径按档位策略校验，见
    ///   `workspace::api::resolve`）；子会话沿父链继承同一个根与同一个策略，不接受自选，自己只写一份没有外部根的声明。
    fn resolve_workspace_decl(
        &self,
        probe: &dyn HostProbe,
        raw: Option<&std::path::Path>,
        side: crate::units::pure::exec_model::api::Side,
        parent: Option<&str>,
        bench: Option<&str>,
        fenced: bool,
    ) -> Result<crate::units::business::session_model::api::WorkspaceDecl, String> {
        if let Some(p) = parent {
            if raw.is_some() {
                return Err("子会话不能自选工作区：沿父会话继承".to_string());
            }
            if bench.is_some() {
                return Err("子会话不能自选工作台：沿父会话继承".to_string());
            }
            // 策略写在**本会话**的声明里（工作台按本会话 meta 取）：沿父链走到顶，取根上那一份。
            let root = work_root(self.history.as_ref(), p)?;
            let policy = self.history.meta(&root)?.workspace.policy;
            return Ok(crate::units::business::session_model::api::WorkspaceDecl::of(policy));
        }
        // 工作台策略在这一步收口：没登记就如实拒绝（界面照 `bench_choices` 渲染，可选值只在策略表里有权威）。
        let policy = match bench.map(str::trim).filter(|s| !s.is_empty()) {
            Some(id) => {
                let Some(p) = self.bench_policies.get(id) else {
                    let known: Vec<String> = self
                        .bench_policies
                        .list()
                        .iter()
                        .map(|p| p.id().to_string())
                        .collect();
                    return Err(format!(
                        "没有这个工作台策略：{}（可选：{}）",
                        id,
                        known.join(" / ")
                    ));
                };
                // 双向判定：无沙箱只能用不需围栏的工作台；带围栏也不能用「共享区就是工作树」的工作台——
                // 那等于让围栏把整棵共享树按私有沙箱授成可写，与工具层的写归属限额变成两把尺子。
                if !fenced && p.needs_fence() {
                    let plain = self
                        .bench_policies
                        .list()
                        .into_iter()
                        .find(|p| !p.needs_fence())
                        .map(|p| p.name().to_string())
                        .unwrap_or_default();
                    return Err(format!(
                        "无沙箱只能用不需要文件围栏的工作台：「{}」需要围栏，请改选「{}」或换一个执行环境",
                        p.name(),
                        plain
                    ));
                }
                if fenced && p.shared_writable() {
                    let fenced_bench = self
                        .bench_policies
                        .list()
                        .into_iter()
                        .find(|p| p.needs_fence())
                        .map(|p| p.name().to_string())
                        .unwrap_or_default();
                    return Err(format!(
                        "带文件围栏的执行环境不能用把共享区当可写工作树的工作台：「{}」让共享区就是工作树，而围栏之下共享区必须只读；请改选「{}」或换一个无沙箱执行环境",
                        p.name(),
                        fenced_bench
                    ));
                }
                id.to_string()
            }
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
        let Some(raw) = raw else {
            return Ok(crate::units::business::session_model::api::WorkspaceDecl::of(policy));
        };
        let product = crate::units::business::workspace::api::product_root(&self.root, probe);
        let root = crate::units::business::workspace::api::resolve(raw, side, &product, probe)?;
        Ok(crate::units::business::session_model::api::WorkspaceDecl::at(root, policy))
    }

    /// 目的：创建的第一段（核心，毫秒级）——校验 / 占名 / 建工作区 / 出计划；要起 guest 时把那一段交出去。
    /// 返回：准备结果 + 可选的那段"要等 guest"的活（虚拟机档才有）。
    /// 错误：形态、名字、档位、名单、模型通道或选型不成立时如实拒绝，什么都不留下。
    pub(crate) fn prepare_work(
        &mut self,
        turn: &mut Turn,
        registry: &dyn Registry,
        probe: &Arc<dyn HostProbe + Send + Sync>,
        spec: WorkSpec,
        parent: Option<&str>,
    ) -> Result<(PreparedWork, Option<GuestBoot>), String> {
        let host: &dyn HostProbe = probe.as_ref();
        validate_work_name(&spec.name)?;
        // 选中的会话类型在这里**解析成声明**：后面所有分岔只看声明（流程 / 段与角色），不看名字。
        // 会话形状只由类型表定：没有这个类型就建不出来（没有现拼流程的旁路）。
        let decl = self.flows.decls().spec_of(&spec.kind).ok_or_else(|| {
            format!(
                "会话类型表里没有「{}」这个类型（systools/profiles.yaml）",
                spec.kind
            )
        })?;
        let driven = decl.driven();
        // 执行环境属于**主会话**：子会话整段沿用父会话的声明与事实（父会话的事实在建它时已经验过），
        // 自己给的那份不生效——代理可能照着工具契约随手填一个，不能让它换掉整棵子树的执行环境。
        let parent_meta = match parent {
            Some(p) => Some(self.history.meta(&work_root(self.history.as_ref(), p)?)?),
            None => None,
        };
        let sandbox_decl = match &parent_meta {
            Some(m) => m.sandbox.clone(),
            None => spec.sandbox.clone(),
        };
        // 执行环境的声明在这里先过策略自己的校验，再解析成事实一次：寻址、承载与运行包都读同一份派生值。
        self.policies.check(&sandbox_decl)?;
        let sandbox_facts = self.policies.facts(&sandbox_decl)?;
        // 这台机器承载不了就当场拒绝：不静默降级、也不留一个「建了但第一次执行才失败」的会话。
        // 子会话不重判：它沿用的父会话当时已验过，授权中途变化由执行期如实报。
        if parent_meta.is_none()
            && let Some(why) = self.policies.machine_refusal(&sandbox_facts.policy)
        {
            return Err(why);
        }
        if turn.holds(&spec.name)
            || self.history.load(&spec.name).is_ok()
            || turn.is_starting(&spec.name)
        {
            return Err(format!("工作名已存在：{}", spec.name));
        }
        let workspace = self.resolve_workspace_decl(
            host,
            spec.workspace.as_deref(),
            sandbox_facts.side,
            parent,
            spec.bench.as_deref(),
            self.policies.fenced(&sandbox_decl),
        )?;
        // **代理形态**（第三人形态）：没有名单、没有需求——用户选这一形态就是**授予全权**。
        // 它不是一个 agent 工作，装配与其余形态没有共同点，所以在这里就地分岔、不往下走。
        if !driven && decl.auto {
            if !spec.agents.is_empty() || spec.task.is_some() {
                return Err(
                    "代理类型不接受 agent 名单或本次需求：决定权是整块交给核心的".to_string(),
                );
            }
            if parent.is_some() {
                return Err("子工作不能建成代理类型：代理不能往里套代理".to_string());
            }
            // 代理会话跑在核心默认模型上：没有它就不建（工作区都还没有，失败什么都不留）。
            registry
                .core_channel()
                .map_err(|e| format!("代理会话没有可用模型通道：{}", e))?;
            let (sid, facts) = self.create_proxy_with_facts(
                turn,
                registry,
                ProxySeed {
                    name: &spec.name,
                    kind: &spec.kind,
                    granted_at: crate::kernel::api::procs::unix_seconds(),
                    sandbox: sandbox_decl.clone(),
                    // 代理不特殊：用的仍是这次解析出来的执行环境（创建必选，没有缺省项）。
                    profile: spec.permission,
                    workspace,
                    freshness: spec.freshness,
                },
            )?;
            return Ok((
                PreparedWork::Ready(WorkOpened {
                    sid,
                    agents: Vec::new(),
                    facts,
                }),
                None,
            ));
        }
        // 代拟路径（协作、未给 agent）允许先空着，由核心按需求拟名单；其余形态必须有 agent。
        if spec.agents.is_empty() && !spec.delegate {
            return Err("至少要有一个 agent".to_string());
        }
        // **人数由流程自己报**（讨论至少两人、执行至少一人）：不够就建不出来；代拟路径留到确认名单时再查。
        // **单模式的组合语义**：点名了多个 agent = 模块并成一个**临时组合**（去重、保序；模型取核心默认）。
        if !spec.delegate {
            let need = self.flows.decls().min_agents(&decl.flow_ids());
            if spec.agents.len() < need {
                let label = if decl.name.trim().is_empty() {
                    decl.kind.clone()
                } else {
                    decl.name.clone()
                };
                return Err(format!(
                    "{} 的流程至少要 {} 个 agent（现在 {} 个）：人数由流程的参与者位要求决定",
                    label,
                    need,
                    spec.agents.len()
                ));
            }
        }
        let mut spec = spec;
        if !driven && spec.agents.len() > 1 {
            spec.agents = vec![merge_into_one(&spec.agents, &spec.name)];
        }
        let roster = self.modules.roster();
        let reserved = self.systools.reserved_agents();
        // 校验 agent：名字合法、模块与模型真实存在；模块可跨 agent 共用（各自独立沙箱与工具面）
        for a in &spec.agents {
            crate::units::pure::registry_model::api::validate_name(&a.name)?;
            crate::units::pure::registry_model::api::check_reserved(&a.name, &reserved)?;
            for id in &a.modules {
                if !roster.modules.iter().any(|m| &m.manifest.id == id) {
                    return Err(format!("无此模块：{}", id));
                }
            }
            if let Some(mid) = &a.model {
                if !registry.has_model(mid) {
                    return Err(format!("无此模型：{}", mid));
                }
                registry.resolve(mid)?;
            }
        }
        // 类型约束（模块可以为空，上面只校验真实存在与归属不冲突）
        if driven {
            if spec.task.as_deref().unwrap_or("").trim().is_empty() {
                return Err("有流程的会话必须填写本次需求".to_string());
            }
        } else if spec.agents.len() != 1 {
            // 代理式会话在函数开头就返回了（它没有 agent 名单）。
            return Err("没有流程的会话只接受一个 agent（模块数不限）".to_string());
        }
        // 工作根：顶层会话就是自己；子会话沿父链走到顶（整棵树只有一个 work/）。
        let root = match parent {
            Some(p) => work_root(self.history.as_ref(), p)?,
            None => spec.name.clone(),
        };
        // 实例名在**整棵子树**里唯一：共用同一个 work/ 时同名 agent 会撞同一个沙箱目录。
        // 重名 → 尾号（用户不改名时的兜底），绝不重名。顶层根还不存在时子树名单为空。
        let mut taken: Vec<String> = self.subtree_agent_names(&root);
        let mut metas: Vec<AgentMeta> = Vec::new();
        for a in &spec.agents {
            let name = crate::units::business::catalog::registry::api::unique_instance_name(
                &a.name, &taken,
            );
            taken.push(name.clone());
            metas.push(AgentMeta::normalized(
                name,
                a.modules.clone(),
                a.model.clone(),
                a.chara.clone(),
                a.transient,
            ));
        }
        // **模型通道前置判据**：合并后的名单里每个 agent 都要有确定通道；协作还要求核心通道。
        // 放在建工作区 / 起 guest 之前——失败就不留下任何半成品。
        let (channels, core_channel) = self.resolve_channels(registry, &metas, driven)?;
        // 模块扁平清单（展示用；顺序按 agent 名单展开，同一模块被多个 agent 共用时只留一份）
        let module_ids = flat_modules(&metas);
        // 代拟：给了 agent 就不再代拟（名单已经有了，不让核心盖掉用户的选择）。
        let delegate = spec.delegate && metas.is_empty();

        let name = spec.name.clone();
        let agent_names: Vec<String> = metas.iter().map(|m| m.name.clone()).collect();
        // 过期内容替换与保底是**工作根**的会话级事实：顶层由创建向导决定，子会话沿根继承。
        let (freshness_on, freshness_keep) = spec.freshness.unwrap_or((false, 80));
        let mut meta = SessionMeta {
            usage_totals: Default::default(),
            context_freshness: freshness_on,
            freshness_keep_percent: freshness_keep,
            name: name.clone(),
            spec: decl,
            delegate,
            modules: module_ids.clone(),
            task: spec.task.clone(),
            ts: crate::kernel::api::procs::unix_seconds(),
            agents: metas.clone(),
            // 编排归属（代理建的子工作 = Some(父)）；节点子会话由 spawn_sub_session 另建。
            parent: parent.map(|s| s.to_string()),
            node: None,
            delegation: None,
            // 环境属于主会话：子会话整段沿用父会话的声明与事实（策略 / 参数 / 定版）；
            // 顶层来自**用户在创建向导里的选择**（必填，没有全局默认）。承载不了由下面如实拒绝。
            sandbox: sandbox_decl.clone(),
            facts: sandbox_facts.clone(),
            // 访问计划随环境声明定稿；子会话整段沿用父会话（根上那一份）。
            access: Default::default(),
            // 外部根只写在工作根上；子会话沿 parent 链继承，自己只写一份**没有根、但带着同一个策略**的声明
            // （工作台按本会话 meta 取，策略不落到自己身上就会被当成"没登记"）。
            workspace: if parent.is_none() {
                workspace.clone()
            } else {
                crate::units::business::session_model::api::WorkspaceDecl::of(
                    workspace.policy.clone(),
                )
            },
            permission: match parent {
                // 子会话只带自己的 narrowing；根 ceiling 沿祖先链现算，不再复制父权限。
                Some(_) => Default::default(),
                None => crate::units::pure::permission::api::PermissionOverride {
                    ceiling: spec.permission.map(|profile| {
                        crate::units::pure::permission::api::PermissionLayer {
                            profile: Some(profile),
                        }
                    }),
                    narrowing: None,
                },
            },
            thinking: None,
            run: RunState::Active,
        };
        // 联网档的前置条件不具备时不允许创建：先算这条会话的生效权限，再看所选策略是否具备出站能力。
        // 必须在建工作区之前收口——拒绝就该什么都不留下。
        let effective = turn.permissions_for(&meta)?;
        ensure_online_allowed(&self.policies, &meta.sandbox, effective.profile)?;
        meta.access = match &parent_meta {
            Some(m) => m.access.clone(),
            None => self
                .policies
                .access(&meta.sandbox, &meta.facts, &effective)?,
        };
        // 承载校验：默认档位的前置条件不具备时**不允许创建虚拟机档会话**（用户环境问题，不是选型问题）。
        if let Some(why) = self.policies.refusal(&meta.sandbox, &meta.target()) {
            return Err(why);
        }
        // 工作区：整棵树只有顶层一个 work/（或外部绑定的根）；各 agent 沙箱按实例名建在会话目录下。
        // 先把绑定刷成布局投影，再建沙箱；失败即失败，不假装已建。
        self.workspace.bind(&root, workspace.root.as_deref())?;
        // 铺局形状由**这一局的策略**说：不版本化的策略不建版本库目录，检索面读不到过滤规则即退回种子名单。
        self.workspace.ensure_layout(
            &root,
            &agent_names,
            self.bench_policies.layout(&workspace.policy),
        )?;
        if workspace.root.is_some()
            && let Some(policy) = self.bench_policies.get(&workspace.policy)
            && let Err(e) = policy.import_root(&root, crate::kernel::api::procs::unix_seconds())
        {
            // 首次绑定：版本库策略把工作区现有文件导入成初始提交，agent 立刻就能 pull；失败不挡建会话。
            self.log
                .warn("work::create_work", &format!("工作区初始导入失败：{}", e));
        }
        let sandboxes = turn.sandboxes(host, &meta, &roster)?;
        // 扫描事实如实埋点：本会话用到的模块里，哪些声明的运行包不在包库（缺包同样会在下面按计划拒绝，文件与 guest 声明都看）。
        // 虚拟机档缺包在「开始」前就拒绝；这里的警告只补一条扫描事实。本机档由宿主计划在工具执行时如实拒绝。
        let session_modules: Vec<Module> = roster
            .modules
            .iter()
            .filter(|m| module_ids.iter().any(|id| id == &m.manifest.id))
            .cloned()
            .collect();
        if meta.facts.on_guest() {
            let guest_runtimes = crate::units::business::sandbox::api::guest_runtimes_of(
                &self.root,
                host,
                &meta.target(),
            );
            for (id, caps) in pkgs::absent(&session_modules, &self.packages.library()) {
                let caps: Vec<String> = caps
                    .into_iter()
                    .filter(|c| !guest_runtimes.iter().any(|g| g == c))
                    .collect();
                if caps.is_empty() {
                    continue;
                }
                self.log.warn(
                    "work::create_work",
                    &format!("模块 {} 声明的运行包不在包库：{}", id, caps.join("、")),
                );
            }
        }
        // 执行选型完整性（「开始」即冻结）：选型不成立或**缺包**都如实拒绝（没有工具，用户完不成工作）。
        // 入口**按目标环境**判：虚拟机档按 guest 的 os 解析名字，跨平台还看文件形式（宿主编的产物跑不了）。
        let guest =
            crate::units::business::sandbox::api::guest_os_of(&self.root, host, &meta.target())
                .map(|g| g.as_str());
        let target_os = guest.unwrap_or(std::env::consts::OS);
        let missing: Vec<crate::units::business::catalog::modules::api::MissingEntry> =
            crate::units::business::catalog::modules::api::missing_entries_for(
                &session_modules,
                target_os,
                &|p| {
                    host.is_executable(p)
                        && (target_os == std::env::consts::OS
                            || crate::units::business::catalog::modules::api::runs_on_target(
                                p, target_os,
                            ))
                },
            );
        let plan = crate::units::business::catalog::packages::api::plan_for_spec(
            &self.root,
            host,
            &self.packages.library(),
            &meta.target(),
            &session_modules,
            &missing,
            meta.facts.guest.as_deref(),
            meta.access.net.on(),
        )?;
        self.log.info(
            "work::create_work",
            &crate::units::business::catalog::packages::api::plan_summary(&plan),
        );

        // 占名：准备与提交之间隔着一次 guest 启动，同名并发创建不能都通过上面那道检查。
        turn.mark_starting(name.clone());
        // 子会话与父会话共用同一个 session/ 目录：只对顶层会话记得"失败要撤掉空目录"。
        let discard = if parent.is_none() {
            Some((name.clone(), agent_names.clone()))
        } else {
            None
        };
        // 代拟名单还没确认：沙箱/模块都不知道，先不起 guest；第一次真正生成前 ensure_guest 再起。
        let boot = if meta.facts.on_guest() && !(meta.delegate && meta.agents.is_empty()) {
            // 共享 guest：按整棵树装配（proxy 子工作都进代理根那一台），租约取作用域根。
            let (lease, scope_meta) = guest_scope(self.history.as_ref(), &meta)?
                .ok_or_else(|| "虚拟机档会话没有解析出 guest 作用域".to_string())?;
            let tree = tree_meta(self.history.as_ref(), &scope_meta, Some(&meta))?;
            let tree_plan = self.plan_for_meta_with(host, &tree, &roster)?;
            let tree_sandboxes = turn.sandboxes(host, &tree, &roster)?;
            // 运行包不做动态加载：新子会话的包已被这台 guest 装载就直接加入；
            // 引入新包时要等树空闲后按聚合后的 meta 重建这台共享 guest。
            let want: Vec<String> = tree_plan
                .packages
                .iter()
                .map(|p| format!("{}@{}", p.id, p.version))
                .collect();
            let active = self.vm.guest_leases().iter().any(|l| l == &lease);
            let have = self.vm.guest_packages(&lease);
            let restart = needs_guest_packages_rebuild(active, &want, have.as_deref());
            if restart {
                let running = subtree_of(self.history.as_ref(), &scope_meta.name)
                    .into_iter()
                    .find(|s| turn.is_running(s));
                if let Some(s) = running {
                    return Err(format!(
                        "子会话引入了这台 guest 还没装载的运行包：先停掉正在生成的 {}，再重建共享 guest",
                        s
                    ));
                }
            }
            Some(self.guest_boot(
                registry,
                probe,
                &tree_plan,
                &tree_sandboxes,
                restart,
                &lease,
                tree.access.net.on(),
            ))
        } else {
            None
        };
        Ok((
            PreparedWork::Pending(Box::new(PendingWork {
                meta: Box::new(meta),
                metas,
                task: spec.task,
                delegate,
                name,
                agent_names,
                sandboxes,
                channels,
                core_channel,
                discard,
            })),
            boot,
        ))
    }

    /// 目的：创建的第二段（核心，毫秒级）——装配会话对象、落盘身份、开场事实。
    /// 约束：guest 已经起好了（或本机档不需要）；落盘失败要撤掉占名与刚建的空工作区目录。
    pub(crate) fn commit_work(
        &mut self,
        turn: &mut Turn,
        registry: &dyn Registry,
        probe: &dyn HostProbe,
        prepared: PreparedWork,
    ) -> Result<WorkOpened, String> {
        let pending = match prepared {
            // 代理形态在准备段里就建完了：这里原样交回。
            PreparedWork::Ready(opened) => return Ok(opened),
            PreparedWork::Pending(p) => p,
        };
        let PendingWork {
            meta,
            metas,
            task,
            delegate,
            name,
            agent_names,
            sandboxes,
            mut channels,
            core_channel,
            discard,
        } = *pending;
        let roster = self.modules.roster();

        let (session, mut events) = if !meta.spec.driven() {
            // 没有流程：单 agent（模块数不限）。代理式会话在准备段就建好返回了，不走这条装配路。
            {
                let a = metas.first().ok_or("至少要有一个 agent")?;
                let sb = sandboxes
                    .for_agent(&a.name)
                    .cloned()
                    .ok_or_else(|| format!("缺少 agent {} 的沙箱", a.name))?;
                let chosen: Vec<Module> = a
                    .modules
                    .iter()
                    .filter_map(|id| {
                        roster
                            .modules
                            .iter()
                            .find(|m| &m.manifest.id == id)
                            .cloned()
                    })
                    .collect();
                let channel = channels
                    .remove(&a.name)
                    .ok_or_else(|| format!("缺少 agent {} 的模型通道", a.name))?;
                let unavailable =
                    crate::units::business::catalog::packages::api::unavailable_modules(
                        &self.root,
                        probe,
                        &self.packages.library(),
                        &self.packages.base(),
                        &meta.target(),
                        &chosen,
                    );
                let guest = crate::units::business::sandbox::api::guest_os_of(
                    &self.root,
                    probe,
                    &meta.target(),
                );
                let host_plan =
                    if meta.facts.side == crate::units::pure::exec_model::api::Side::Host {
                        crate::units::business::catalog::packages::api::host_plan_for(
                            &self.packages.library(),
                            &self.packages.base(),
                            probe,
                            &meta.target(),
                            &chosen,
                            pkgs::PinPolicy::Require,
                        )
                    } else {
                        pkgs::PackagePlan::default()
                    };
                // 执行租约要在装配前算好：装配按它开这一席的执行面（虚拟机档 = 共享 guest 的作用域根）。
                let lease = guest_lease_for(self.history.as_ref(), &meta)?;
                let (mut s, opened) = turn.build_single(
                    registry,
                    a,
                    &chosen,
                    channel,
                    &sb,
                    unavailable,
                    guest,
                    &meta.facts,
                    &meta.sandbox,
                    &lease,
                    &host_plan,
                    &meta.access,
                    &meta.spec,
                    &meta.workspace,
                );
                // 过期清理是**落盘事实**：装配时按 meta 装回开关与保底，默认关。
                s.set_context_freshness(meta.context_freshness);
                s.set_freshness_keep_percent(meta.freshness_keep_percent);
                (Session::Single(s), opened)
            }
        } else {
            {
                let task = task.as_deref().unwrap_or("").trim().to_string();
                // 裁决队按会话 id 取：核心各关卡与这一席的工具级确认共用同一条队。
                let door = self.desk_of(turn, &name);
                let core_channel =
                    core_channel.ok_or_else(|| "有流程的会话缺少核心模型通道".to_string())?;
                // 按这条会话声明里的流程序列装配：本层不认识任何具体流程（工厂是组合根注入的）。
                let ids = meta.spec.flow_ids();
                let setup = crate::units::business::turn_state::api::FlowSetup {
                    settings: registry.snapshot(),
                    core_channel: Some(core_channel),
                    roster: metas.clone(),
                    delegated: delegate,
                    sandboxes: sandboxes.clone(),
                    ask: crate::units::business::turn_state::api::desk_face(Arc::clone(&door)),
                };
                let mut pipeline = crate::units::business::turn_state::api::sequence_of(
                    &ids,
                    &setup,
                    &*self.flows,
                    None,
                )?;
                let mut out = Vec::new();
                crate::units::business::turn_state::api::Flow::begin_with(
                    &mut pipeline,
                    &task,
                    &mut |e| out.push(e),
                );
                (Session::Flow(Box::new(pipeline)), out)
            }
        };
        // 会话身份落盘：失败即失败（名字即目录，这是承诺，不假装已保存）。
        if let Err(e) = turn.admit(&meta, session) {
            if let Some((session, agents)) = discard {
                let _ = self.workspace.discard_layout(&session, &agents);
            }
            return Err(e);
        }
        self.record_events(&name, &mut events);
        // 事实（开场转录 + 提示）随结果交出：核心不持有事件台，发布是 api 层的职责。
        Ok(WorkOpened {
            sid: name,
            agents: agent_names,
            facts: events,
        })
    }

    /// 目的：创建失败（guest 起不来 / 落盘失败）时撤销准备段占下的东西：名字占位 + 这次建出来的空工作区目录。
    pub(crate) fn abort_work(&mut self, turn: &mut Turn, prepared: PreparedWork) {
        if let PreparedWork::Pending(p) = prepared {
            turn.unmark_starting(&p.name);
            if let Some((session, agents)) = p.discard {
                let _ = self.workspace.discard_layout(&session, &agents);
            }
        }
    }

    /// 目的：把"停 guest"这一段打包成交给调用方线程的活（销毁要等它落盘，秒级）。
    pub(crate) fn guest_stop(&self, lease: &str) -> GuestStop {
        GuestStop::new(Arc::clone(&self.vm), vec![lease.to_string()])
    }

    /// 目的：按一条会话的现状准备"确保 guest"那一段（启用、发言、成员回合共用）。
    /// 返回：None = 本机档 / proxy 父会话 / 已有活 guest / 代拟名单还没确认；有 = 要在调用方线程跑。
    pub(crate) fn prepare_guest_boot(
        &self,
        turn: &Turn,
        registry: &dyn Registry,
        probe: &Arc<dyn HostProbe + Send + Sync>,
        sid: &str,
    ) -> Result<Option<GuestBoot>, String> {
        let meta = self.history.meta(sid)?;
        if meta.run == RunState::Archived {
            return Err(format!("会话 {} 已归档：先「恢复归档」再启用", sid));
        }
        let Some((lease, scope_meta)) = guest_scope(self.history.as_ref(), &meta)? else {
            return Ok(None);
        };
        if self.vm.guest_leases().iter().any(|l| l == &lease) {
            return Ok(None);
        }
        // 代拟名单还没确认：沙箱/模块都还不知道，等第一次真正生成前再起（见 guest_scope / spawn）。
        if scope_meta.agents.is_empty() && scope_meta.delegate {
            return Ok(None);
        }
        let roster = self.modules.roster();
        // 共享 guest 的装配按整棵树算：proxy 根自己没有名单，子工作的 agent / 模块 / 包都要进来。
        let tree = tree_meta(self.history.as_ref(), &scope_meta, None)?;
        let plan = self.plan_for_meta_with(probe.as_ref(), &tree, &roster)?;
        let sandboxes = turn.sandboxes(probe.as_ref(), &tree, &roster)?;
        Ok(Some(self.guest_boot(
            registry,
            probe,
            &plan,
            &sandboxes,
            false,
            &lease,
            scope_meta.access.net.on(),
        )))
    }

    /// 目的：把"起 guest"这一段打包成交给调用方线程的活——核心只准备参数，不在这里拉起。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn guest_boot(
        &self,
        registry: &dyn Registry,
        probe: &Arc<dyn HostProbe + Send + Sync>,
        plan: &crate::units::business::catalog::packages::api::ExecPlan,
        sandboxes: &crate::units::business::workbench::api::Benches,
        restart: bool,
        lease: &str,
        net: bool,
    ) -> GuestBoot {
        let tools = self.virtual_tools(registry);
        let share_tool = tools.share.located().map(str::to_string);
        // 开发/应急开关打开时，本进程的 VM 会话强制走 copy（不追加成回退链）；
        // 普通进程没有这个开关，share_chain 只给用户档。
        let shares = if crate::units::business::vm::api::copy_share_enabled() {
            vec!["copy"]
        } else {
            crate::units::business::vm::api::share_chain(
                std::env::consts::OS,
                &tools.share,
                probe.as_ref(),
            )
        };
        GuestBoot::new(
            Arc::clone(&self.vm),
            self.root.clone(),
            Arc::clone(probe),
            Arc::clone(&self.log),
            registry.app().max_guests,
            tools.qemu.located().map(str::to_string),
            share_tool,
            shares,
            lease.to_string(),
            net,
            plan.clone(),
            sandboxes.clone(),
            restart,
        )
    }
}

impl Work {
    /// 目的：建一个**代理会话**的真身（`mode="proxy"` + 全权委托）：核心在这里跟用户对话，用代理工具代他决定。
    ///  没有 agent、没有模块工具；这一回合的工具面是 `proxy`（六项代理工具 + 只读核实）。
    /// 返回：（会话引用, **开场事实**）——事实交给 api 层发布到事件台（核心不持有事件台）。
    ///  `side` 是用户在向导里选的档位：它既是这条会话自己的工作区档位，也是它**建子工作时的默认档位**
    ///  （`proxy_create` 取 `pmeta.facts.side`）。承载不了就如实拒绝，不偷偷降级。
    pub(crate) fn create_proxy_with_facts(
        &mut self,
        turn: &mut Turn,
        registry: &dyn Registry,
        seed: ProxySeed<'_>,
    ) -> Result<(String, Vec<SessionEvent>), String> {
        let ProxySeed {
            name,
            kind,
            granted_at,
            sandbox,
            profile,
            workspace,
            freshness,
        } = seed;
        validate_work_name(name)?;
        if turn.holds(name) || self.history.load(name).is_ok() {
            return Err(format!("工作名已存在：{}", name));
        }
        // 执行环境的事实在这里求一次：承载判定与落盘都用它，策略实现由注册表给。
        self.policies.check(&sandbox)?;
        let facts = self.policies.facts(&sandbox)?;
        if let Some(why) = self.policies.machine_refusal(&facts.policy) {
            return Err(why);
        }
        let target = sandbox.target(&facts);
        // 与其余形态同一把尺子：虚拟机档的承载不成立就不建（用户环境问题，不是选型问题）。
        if let Some(why) = self.policies.refusal(&sandbox, &target) {
            return Err(why);
        }
        // 先解析核心通道：没有模型就不建（工作区都还没有，失败什么都不留）。
        registry.core_channel()?;
        let (freshness_on, freshness_keep) = freshness.unwrap_or((false, 80));
        // 形状取类型表里那一份（含它挂的工具来源与 system 工具）：代理类型只挂 profile 来源。
        let spec = self.flows.decls().spec_of(kind).ok_or_else(|| {
            format!(
                "会话类型表里没有「{}」这个类型（systools/profiles.yaml）",
                kind
            )
        })?;
        let mut meta = SessionMeta {
            usage_totals: Default::default(),
            context_freshness: freshness_on,
            freshness_keep_percent: freshness_keep,
            name: name.to_string(),
            spec,
            delegate: false,
            modules: Vec::new(),
            task: None,
            ts: crate::kernel::api::procs::unix_seconds(),
            agents: Vec::new(),
            sandbox: sandbox.clone(),
            facts,
            access: Default::default(),
            permission: crate::units::pure::permission::api::PermissionOverride {
                ceiling: profile.map(|p| crate::units::pure::permission::api::PermissionLayer {
                    profile: Some(p),
                }),
                narrowing: None,
            },
            parent: None,
            node: None,
            delegation: Some(Delegation { granted_at }),
            thinking: None,
            workspace: workspace.clone(),
            run: RunState::Active,
        };
        // 代理会话与普通会话同一把尺子：生效档为联网时，所选策略必须声明具备出站能力。
        let effective = turn.permissions_for(&meta)?;
        ensure_online_allowed(&self.policies, &meta.sandbox, effective.profile)?;
        meta.access = self
            .policies
            .access(&meta.sandbox, &meta.facts, &effective)?;
        self.workspace.bind(name, workspace.root.as_deref())?;
        self.workspace.ensure_layout(
            name,
            &[PROXY_PRIVATE_DIR.to_string()],
            self.bench_policies.layout(&workspace.policy),
        )?;
        if workspace.root.is_some()
            && let Some(policy) = self.bench_policies.get(&workspace.policy)
            && let Err(e) = policy.import_root(name, crate::kernel::api::procs::unix_seconds())
        {
            self.log
                .warn("work::create_proxy", &format!("工作区初始导入失败：{}", e));
        }
        let mut session = turn.build_proxy(&meta, registry)?;
        let mut events = Vec::new();
        // 授予事实既是 meta 的 `delegation`（可重建），也留一条**可回放记录**：
        // 打开这条会话的人应当看得见"决定权是整块交出去的"，而不是只能去读 meta。
        events
            .extend(session.note_notice("[授予] 用户选定了代理形态——决定权整块交给核心（全权）。"));
        self.history.create(&meta)?;
        turn.put(name.to_string(), Session::Single(session));
        self.record_events(name, &mut events);
        Ok((name.to_string(), events))
    }
}
