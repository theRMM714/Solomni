//! 目的：一席工具面与单 agent 会话对象的装配——把入站面的事实拼成能跑的会话。
//! 管：`MemberEnvParts` / `MemberSpec` / `SingleSpec` 三个参数对象（`SessionPorts` 在本单元的 `domain::ports`），
//!   `member_tools` / `single_session` 两个装配入口，以及重建与代理两场的整场装配（`rebuild_single` / `proxy_session`）。
//! 不管：落盘（会话单元的 `service.rs`）、生成驱动（`engine`）、纯派生规则（在 `session::assemble`）。
//! 联动：`turn` 侧取事实、算 `env` 并组 spec 后经本文件装配；`MemberTools`（工具面的活对象）**只在本单元内构造与持有**，不出 `api`。

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::Arc;

use crate::kernel::api::fence::FencePlan;
use crate::units::business::agentloop::domain::assemble::{FaceInput, assemble as assemble_face};
use crate::units::business::agentloop::domain::member_tools::{MemberTools, ShellSlot, ToolFace};
use crate::units::business::agentloop::domain::ports::SessionPorts;
use crate::units::business::agentloop::domain::session::{
    AgentSession, CompactChatFactory, SessionParams,
};
use crate::units::business::catalog::modules::api::Module;
use crate::units::business::llm::api::{Channel, Msg};
use crate::units::business::prompt::api::Segment;
use crate::units::business::sandbox::api::GuestOs;
use crate::units::business::tools::api::{ObservationFact, Observations};
use crate::units::business::transcript::api::{ContextUsage, SessionEvent};
use crate::units::business::workbench::api::Bench;
use crate::units::business::workbench::api::ReadFact;
use crate::units::pure::registry_model::api::AgentMeta;
use crate::units::pure::registry_model::api::ToolMode;

/// 目的：一席的工具环境事实（围栏 / 模块注入项 / 运行路径 / 工具链根）——由 `env` 能力从
///   （沙箱、权限、运行包计划、模块隐私）派生后**逐字段拷进来**的值结构。
/// 约束：本单元是 `mechanism`，不引 `env`；派生留在 turn 侧，这里只收结果，装配时不再重算。
#[derive(Debug, Clone)]
pub struct MemberEnvParts {
    /// 目的：本成员工具进程的围栏（可达范围 + 断网）。
    pub fence: FencePlan,
    /// 目的：本会话的访问计划（隔离与围栏要求）。
    pub access: crate::units::business::sandbox::api::AccessPlan,
    /// 目的：模块 id → 该模块隐私字段的注入项（env 名 → 值）；起进程时只走环境，不进命令行。
    pub module_env: BTreeMap<String, Vec<(String, String)>>,
    /// 目的：本机档运行包的生效 PATH（由 packages 计划给出；虚拟机档 / 没有包 = None）。
    pub runtime_path: Option<std::ffi::OsString>,
    /// 目的：shell 的只读工具链根：项目内基础 profile + 该 agent 模块的运行包根。
    pub runtime_roots: Vec<PathBuf>,
}

/// 目的：装配一席工具面所需的全部事实（模块、沙箱、形态、档位、参与者位、shell 槽与工具环境事实）。
pub struct MemberSpec<'a> {
    /// 目的：这一席挂的模块（工具表与隐私注入项按它算）。
    pub modules: &'a [Module],
    /// 目的：这一席的沙箱（工作名、agent 实例名与生效权限）。
    pub bench: &'a Bench,
    /// 目的：本档位下缺运行包、不能执行工具的模块（机制侧据此拒绝执行）。
    pub unavailable: BTreeMap<String, Vec<String>>,
    /// 目的：工具形态（原生 / 信封）。
    pub mode: ToolMode,
    /// 目的：这一回合坐的流程段 id（standard / discuss / execute / proxy）。
    pub loop_id: &'a str,
    /// 目的：这一回合的参与者 id（用户建的单 agent 会话 = solo，协作子会话 = executor）。
    pub role: &'a str,
    /// 目的：这一会话的执行环境声明（策略 id + 不透明参数）：装配时据此开一个执行面。
    pub decl: &'a crate::units::business::sandbox::api::SandboxDecl,
    /// 目的：这一席的执行租约（虚拟机档 = 共享 guest 的租约；本机档为空串）。
    pub lease: &'a str,
    /// 目的：这一席的 shell 活进程槽（成员工具面与状态栏共用同一份）。
    pub shell: Arc<ShellSlot>,
    /// 目的：工具环境事实（围栏 / 注入项 / 运行路径 / 工具链根），由 turn 侧的 `env` 派生后拷入。
    pub env: MemberEnvParts,
    /// 目的：会话类型声明挂哪些工具来源（来源 id）。
    pub source_ids: &'a [String],
    /// 目的：会话 meta 里的 system 工具 id（会话类型展开；成员回合为空）。
    pub system_tools: &'a [String],
    /// 目的：这个 agent 的能力组（读面 / 工作面 / 执行面按它发）。
    pub abilities: &'a [String],
    /// 目的：显式开放给 Agent 的命令/工具模式；None = 沿用来源声明。
    pub open_commands: Option<&'a [String]>,
    /// 目的：会话类型 id。
    pub profile: &'a str,
    /// 目的：这一会话所在的工作台策略 id（工作区的属性，不在会话声明里）：共享区动作与回合钩子按它开。
    pub policy: &'a str,
    /// 目的：这一会话工作区的不透明参数：共享区归属按它派生。
    pub workspace: &'a crate::units::business::session_model::api::WorkspaceDecl,
}

/// 目的：装配一份单 agent 会话所需的全部事实（agent、席事实、通道、guest、上下文预算与核心默认模型）。
pub struct SingleSpec<'a> {
    /// 目的：这一场的 agent 登记事实。
    pub agent: &'a AgentMeta,
    /// 目的：这一席的工具面事实。
    pub member: MemberSpec<'a>,
    /// 目的：解析好的模型通道。
    pub channel: Channel,
    /// 目的：虚拟机档的 guest 形态（本机档为 None）。
    pub guest: Option<GuestOs>,
    /// 目的：上下文预算三元组（窗口、压缩阈值百分比、保留百分比）。
    pub context: (u64, u8, u8),
    /// 目的：登记处的核心默认模型（agent 没填模型时用它）。
    pub core_model: Option<String>,
}

/// 目的：重建一席单 agent 会话所需的全部事实（参数、席事实、通道、回放出的对话与簿记、续号、预算与用量）。
pub struct RebuildSpec<'a> {
    /// 目的：会话参数：身份块每回合由它现渲染（与建立时同一口径）。
    pub params: SessionParams,
    /// 目的：这一席的工具面事实。
    pub member: MemberSpec<'a>,
    /// 目的：解析好的模型通道。
    pub channel: Channel,
    /// 目的：回放出的对话（只有真正发生过的事）。
    pub dialogue: Vec<Msg>,
    /// 目的：每行对应的历史长度（回档按它截断）。
    pub marks: Vec<usize>,
    /// 目的：每行属于哪次模型回复（回档按回复原子截断靠它）。
    pub line_reply: Vec<u64>,
    /// 目的：每一行对应的行 id（与 `marks` / `line_reply` 同长）。
    pub line_ids: Vec<u64>,
    /// 目的：压缩点（`up_to` 之前的行由摘要代替）。
    pub compacted_upto: u64,
    /// 目的：压缩记录行的 id。
    pub compacted_line: u64,
    /// 目的：回复 id 的续号起点（转录里的最大值）。
    pub reply_seq: u64,
    /// 目的：上下文预算三元组（窗口、压缩阈值百分比、保留百分比）。
    pub context: (u64, u8, u8),
    /// 目的：本会话的模型（agent 没填就是核心默认）。
    pub model: Option<String>,
    /// 目的：过期内容自动清理的开关（落盘在**工作根** meta）。
    pub freshness: bool,
    /// 目的：过期内容保底百分比（0 = 不保底；与开关一样从工作根 meta 取）。
    pub freshness_keep_percent: u8,
    /// 目的：读台账（回复 id + 正文 + 读事实），重建后与实时一致。
    pub reads: Vec<(u64, String, ReadFact)>,
    /// 目的：观察账本（写门禁的授权证据），重建后与实时一致。
    pub observations: Vec<ObservationFact>,
    /// 目的：约定文档名单（工作根 meta 的副本）：重建后回合边界仍按它收敛，与实时同一条判据。
    pub context_docs: Vec<String>,
    /// 目的：约定文档账本（路径 → 整份指纹与可用正文），重建后与实时一致。
    /// 约束：由转录里的注入行 / 回执行派生（`replay_docs`，按上面那份名单过滤），不另存一份落盘事实。
    pub docs: BTreeMap<String, crate::units::business::agentloop::api::DocSeen>,
    /// 目的：最近一次调用的用量（状态栏与压缩判定读它）。
    pub usage: Option<ContextUsage>,
}

/// 目的：装配一条代理会话所需的全部事实（参数、席事实、通道、预算、模型与过期清理开关）。
pub struct ProxySpec<'a> {
    /// 目的：会话参数（身份是参与者提示词 `proxy`）。
    pub params: SessionParams,
    /// 目的：这一席的工具面事实。
    pub member: MemberSpec<'a>,
    /// 目的：解析好的核心通道。
    pub channel: Channel,
    /// 目的：上下文预算三元组（窗口、压缩阈值百分比、保留百分比）。
    pub context: (u64, u8, u8),
    /// 目的：本会话的模型（None = 核心默认）。
    pub model: Option<String>,
    /// 目的：过期内容自动清理的开关（落盘在**工作根** meta）。
    pub freshness: bool,
    /// 目的：过期内容保底百分比（0 = 不保底；与开关一样从工作根 meta 取）。
    pub freshness_keep_percent: u8,
    /// 目的：约定文档名单（与开关一样从工作根 meta 取；顺序即注入顺序）。
    pub context_docs: Vec<String>,
}

/// 目的：按这一会话的执行环境声明开一个执行面（本机 / 虚拟机都由策略给）；开不出来时给一个"什么都不跑"的句柄。
/// 约束：开不出来不打断整场会话——每次调用都会如实回执理由；决策在策略里，这里只搬运。
fn open_exec(
    ports: &SessionPorts,
    spec: &MemberSpec<'_>,
) -> Arc<dyn crate::units::business::sandbox::api::Sandbox> {
    let opened = ports.policies.facts(spec.decl).and_then(|facts| {
        ports
            .policies
            .open(&crate::units::business::sandbox::api::OpenRequest {
                session: &spec.bench.session,
                lease: spec.lease,
                decl: spec.decl,
                facts: &facts,
                runtime_path: spec.env.runtime_path.as_deref().map(std::path::Path::new),
            })
    });
    opened.unwrap_or_else(crate::units::business::sandbox::api::refused)
}

/// 目的：装配一席的工具环境：把参与者位声明与端口面交给**会话唯一的装配机**（`domain::assemble`），再包成活的工具面对象。
pub fn member_tools(ports: &SessionPorts, spec: &MemberSpec<'_>) -> MemberTools {
    let sb = spec.bench;
    // 工作台策略按**工作区**取：没有这个策略时这一席没有共享区动作（组合根装配期已校验）。
    let bench_policy = ports.bench_policies.get(spec.policy);
    let mut seat = assemble_face(FaceInput {
        loop_id: spec.loop_id,
        role: spec.role,
        agent: &sb.agent,
        workspace_name: Some(sb.work_name.as_str()).filter(|n| !n.is_empty()),
        abilities: spec.abilities,
        open_commands: spec.open_commands,
        profile: spec.profile,
        source_ids: spec.source_ids,
        system_tools: spec.system_tools,
        loops: Some(ports.decls.loops()),
        modules: spec.modules,
        bench: sb,
        prompt: &*ports.prompt,
        residents: &*ports.residents,
        policy: bench_policy.clone(),
        workspace_params: &spec.workspace.params,
    });
    // shell-only：原生声明/放行只留 shell；模块表与核心 handler 保留给 CLI 门（full_* 记完整面）。
    let full_allowed = seat.allowed.clone();
    let full_declared = seat.declared.clone();
    if spec.mode == ToolMode::ShellOnly {
        let only_shell = |id: &String| crate::units::pure::tool_names::api::is_exec(id);
        seat.allowed.retain(only_shell);
        seat.declared.retain(only_shell);
    }
    let context = ports
        .context
        .view(crate::units::business::context::api::ContextRoots {
            shared: sb.shared.clone(),
            private: sb.private.clone(),
            private_id: sb.agent.clone(),
        });
    MemberTools {
        face: ToolFace {
            mode: spec.mode,
            full_allowed,
            full_declared,
            modules: seat.modules,
            bench: sb.clone(),
            tools_this_turn: ports.prompt.text(Segment::ToolsThisTurn).to_string(),
            builtin_tools: ports.systools.book(),
            unavailable: spec.unavailable.clone(),
            // 围栏、模块注入项、运行路径与工具链根都由 turn 侧的 env 派生后拷进来（本文件不给第二份）。
            fence: spec.env.fence.clone(),
            access: spec.env.access.clone(),
            module_env: spec.env.module_env.clone(),
            runtime_roots: spec.env.runtime_roots.clone(),
            // 这一席的系统工具面**由装配机按参与者位合成**（越权校验的唯一判据）：给什么写什么，代码里不留第二份名单。
            allowed: seat.allowed,
            declared: seat.declared,
            loop_id: spec.loop_id.to_string(),
            role: seat.role,
            source_ids: spec.source_ids.to_vec(),
            system_tools: spec.system_tools.to_vec(),
            abilities: spec.abilities.to_vec(),
            open_commands: spec.open_commands.map(|v| v.to_vec()),
            profile: spec.profile.to_string(),
            // 能不能用自己模块的工具由参与者位声明；说明块素材在同一个装配机里算好（服务操作已并进模块表）。
            with_modules: seat.with_modules,
            notes: seat.notes,
        },
        llm: Arc::clone(&ports.llm),
        log: Arc::clone(&ports.log),
        tools: Arc::clone(&ports.tools),
        // 执行面：按这一会话的声明开一个句柄（本机 / 虚拟机都是同一个端口，引擎只认它）。
        exec: open_exec(ports, spec), // 常驻服务的统一管理面：模块的 services 操作经它调用。
        residents: Arc::clone(&ports.residents),
        driver: seat.driver,
        context,
        bench_policy: bench_policy.clone(),
        workspace_params: spec.workspace.params.clone(),
        observations: Observations::default(),
        shell_live: Some(Arc::clone(&spec.shell)),
        // 从零开始；按落盘转录重建时由调用方按转录里的最大值续号（见 rebuild_single）。
        reply_seq: 0,
        line: Default::default(),
        handlers: seat.handlers,
        // 换席要现拼一席：模块、参与者位与说明块素材都留在活对象上（不靠会话外再传一遍）。
        modules: spec.modules.to_vec(),
        prompt: Arc::clone(&ports.prompt),
        // 授权：装配期按当前段的声明拍平（抑制哪些能力组、哪些要点头）；换策略只换这一处注入。
        policy: Arc::new(
            crate::units::business::agentloop::domain::policy::LoopPolicy::of(
                ports.decls.loops(),
                spec.loop_id,
            ),
        ),
        decls: Arc::clone(&ports.decls),
    }
}

/// 目的：只取装配出的工具面（纯值，不带工具面的活对象）：给只看围栏 / 工具链根的测试用。
///   约束：生产路径都直接建会话（工具面归会话），所以它只在测试里编译。
#[cfg(test)]
pub fn member_face(ports: &SessionPorts, spec: &MemberSpec<'_>) -> ToolFace {
    member_tools(ports, spec).face
}

/// 目的：装配单 agent 会话对象（不插入会话中心；插入与落盘由调用方统一做）。
pub fn single_session(
    ports: &SessionPorts,
    spec: &SingleSpec<'_>,
) -> (AgentSession, Vec<SessionEvent>) {
    let a = spec.agent;
    let chat = ports.llm.member_channel(&spec.channel, &a.name);
    ports.log.info(
        "turn::session",
        &format!(
            "单 agent 工作：agent {}，模块 {}，模型 {}",
            a.name,
            a.modules.join("+"),
            spec.channel.model
        ),
    );
    // **会话参数**：身份块每回合由它现渲染（不存进消息列表）。
    let params = SessionParams::from_workspace(
        &a.name,
        spec.member.bench,
        spec.member.modules,
        spec.member.loop_id,
        spec.member.role,
    )
    .with_chara(a.chara.clone())
    .with_guest(spec.guest);
    // 单 agent 工作：用户自己开的那场对话（不是任务链的节点）——身份是 solo。
    let tools = member_tools(ports, &spec.member);
    let mut s = AgentSession::new(
        &a.name,
        params,
        chat,
        Some(tools),
        ports.prompt.text(Segment::CompactPrompt).to_string(),
    );
    // 自动压缩的预算按**这个 agent 的模型**窗口算（见 session/session-model.md 六）。
    apply_knobs(
        &mut s,
        spec.context,
        a.model.clone().or_else(|| spec.core_model.clone()),
        &ports.compact,
        None,
    );
    (s, Vec::new())
}

/// 目的：按落盘转录重建一席单 agent 会话的整场装配（不插入会话中心；插入与落盘由调用方统一做）。
/// 约束：回复 id 跨重启单调——从转录里的最大值续号，否则新回复会与旧回复并成一组。
pub fn rebuild_single(ports: &SessionPorts, spec: RebuildSpec<'_>) -> AgentSession {
    let id = spec.params.agent.clone();
    let chat = ports.llm.member_channel(&spec.channel, &id);
    let mut tools = member_tools(ports, &spec.member);
    tools.reply_seq = spec.reply_seq;
    tools.observations.restore_facts(spec.observations);
    let mut s = AgentSession::restore(
        &id,
        spec.params,
        spec.dialogue,
        spec.marks,
        spec.line_reply,
        spec.line_ids,
        spec.compacted_upto,
        spec.compacted_line,
        chat,
        Some(tools),
        ports.prompt.text(Segment::CompactPrompt).to_string(),
    );
    // 重建也要恢复上下文预算与最近一次用量：否则重启后自动压缩与状态栏都失忆。
    apply_knobs(
        &mut s,
        spec.context,
        spec.model,
        &ports.compact,
        Some((spec.freshness, spec.freshness_keep_percent)),
    );
    s.set_context_docs(spec.context_docs);
    s.set_docs(spec.docs);
    for (reply, body, fact) in spec.reads {
        s.note_read_at(body, reply, fact);
    }
    s.set_last_usage(spec.usage);
    s
}

/// 目的：装配一条代理会话（核心身份、私有沙箱、core 通道）的整场装配。
pub fn proxy_session(ports: &SessionPorts, spec: ProxySpec<'_>) -> AgentSession {
    let id = spec.params.agent.clone();
    let chat = ports.llm.core_channel(&spec.channel);
    let tools = member_tools(ports, &spec.member);
    let mut s = AgentSession::new(
        &id,
        spec.params,
        chat,
        Some(tools),
        ports.prompt.text(Segment::CompactPrompt).to_string(),
    );
    apply_knobs(
        &mut s,
        spec.context,
        spec.model,
        &ports.compact,
        Some((spec.freshness, spec.freshness_keep_percent)),
    );
    // 名单在建场与重建时装一次：之后盘上怎么改都由回合边界按它收敛（见 docs/session/session-model.md 二）。
    s.set_context_docs(spec.context_docs);
    s
}

/// 目的：三处整场装配共用的会话参数尾巴：上下文预算、模型、压缩工厂（新鲜度只有重建与代理要恢复）。
/// 约束：只设参数，不碰转录；顺序保持"先预算、后模型"——预算的上限由模型决定。
fn apply_knobs(
    s: &mut AgentSession,
    context: (u64, u8, u8),
    model: Option<String>,
    compact: &Arc<dyn CompactChatFactory>,
    freshness: Option<(bool, u8)>,
) {
    let (window, percent, keep_percent) = context;
    s.set_context_budget(window, percent, keep_percent);
    s.set_model(model);
    s.set_compact_factory(Arc::clone(compact));
    if let Some((on, keep_percent)) = freshness {
        s.set_context_freshness(on);
        s.set_freshness_keep_percent(keep_percent);
    }
}
