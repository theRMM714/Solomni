//! 目的：成员回合里的工具循环——声明面 → 放行判定 → 并发调度 → 执行（内置 / 模块外部）→ 回填。
//! 管：只认 MemberTools（这一回合的工具面与观察账本）；策略（放行表、并发调度）在这里。
//! 不管：模型调用（在 llm / session 端口后）；工具机制本身（在 tools 的端口后面）。
//! 联动：执行经 tools 的 ToolExec 端口；回填顺序与转录行形状见 docs/session/session-model.md。

use super::decls::ToolDecls;
use crate::kernel::api::types::ToolOutcome;
use crate::units::business::agentloop::api::ToolFace;
use crate::units::business::agentloop::domain::member_tools::MemberTools;
use crate::units::business::llm::api::ToolInvoke;
use crate::units::business::tools::api::{Observations, ShellFacts, ToolSchema};
use crate::units::business::transcript::api::SessionEvent;

/// 目的：一次调用的结果形态（标签，结果，观察事实，shell 结构化事实），只为把签名读短。
pub(crate) type CallDone = (
    String,
    ToolOutcome,
    Vec<crate::units::business::tools::api::ObservationFact>,
    Option<ShellFacts>,
);

/// 目的：分支执行体的结果形态，在 CallDone 前多带一份观察账本副本（并发批次按原序合并）。
pub(crate) type BranchDone = (
    String,
    ToolOutcome,
    Observations,
    Vec<crate::units::business::tools::api::ObservationFact>,
    Option<ShellFacts>,
);

/// 目的：一个待执行的调用：落到哪个工具、参数是什么（原生通道的线上名已翻回模块与工具）。
/// 约束：`fault` 非空 = 参数解不出来、这条不执行而直接落失败行；`note` 记核心做过的无歧义修补，随回执给模型看。
pub(crate) struct Planned {
    pub module: Option<String>,
    pub tool: String,
    pub args: String,
    pub fault: Option<String>,
    pub note: Option<String>,
}

impl Planned {
    pub fn new(module: Option<String>, tool: String, args: String) -> Self {
        Self {
            module,
            tool,
            args,
            fault: None,
            note: None,
        }
    }
}

/// 目的：一次调用的执行上下文（问卡、取消、批前观察快照），只为把签名读短。
pub(crate) struct CallCtl<'a> {
    pub ask: Option<&'a dyn crate::kernel::ports::AskUser>,
    pub cancel: &'a std::sync::atomic::AtomicBool,
    pub gate_facts: &'a [crate::units::business::tools::api::ObservationFact],
    pub budget: crate::units::business::tools::api::ResultBudget,
}

/// 目的：执行一次工具调用：内置优先；外部工具按模块走（模块为空时由 dispatch_external 如实报错）。
///   账本经**分支副本**回到本成员（见 run_branch）——串行与并发只有这一条执行路径。
pub(crate) fn run_one(
    ctx: &mut MemberTools,
    module: Option<&str>,
    name: &str,
    args_json: &str,
    ctl: &CallCtl<'_>,
) -> CallDone {
    let (label, outcome, branch, facts, shell) = run_branch(ctx, module, name, args_json, ctl);
    // 串行：分支的副本就是"这次调用之后"的账本，直接接管（与逐个记账等价）。
    ctx.observations = branch;
    (label, outcome, facts, shell)
}

/// 目的：一次调用的执行体（**不碰本成员的账本**）：分支各持账本副本，由调用方按原始顺序合并/接管。
///   为什么这样：并发批次里多个调用同时跑，而账本是可变状态；只读类调用的结果不依赖账本，
///   所以"副本 + 按原序提交"与串行执行的结果完全相同（见 crate::units::business::tools::api::Observations::absorb）。
pub(crate) fn run_branch(
    ctx: &MemberTools,
    module: Option<&str>,
    name: &str,
    args_json: &str,
    ctl: &CallCtl<'_>,
) -> BranchDone {
    let CallCtl {
        ask,
        cancel,
        gate_facts,
        budget,
    } = ctl;
    let mut branch = ctx.observations.clone();
    branch.set_reply(ctx.reply_seq);
    let facts_before = branch.facts().len();
    // 这一趟若是一次 shell：执行层当场算好的结构化事实（耗时 / 围栏准备 / 退出码 / 状态 / 截断）。
    let mut shell: Option<ShellFacts> = None;
    let (label, outcome) = if !face_has(ctx, module, name) {
        // **按声明面校验在场性**：不在面里的调用一律如实拒绝（不静默执行、也不当表态）。
        (
            String::new(),
            crate::units::pure::tool_names::api::refuse(name),
        )
    } else if let Some(outcome) = authorized(ctx, &face_id(ctx, module, name), *ask) {
        // 在场、但这一席不给用（或问了没点头）：回执说清原因；拒绝路径不产生任何副作用。
        (String::new(), outcome)
    } else if crate::units::pure::tool_names::api::is_builtin(name) {
        // 门禁看的是"这一批调用发出时模型还能看到的观察"：批前快照，同批 read 不授权后面的 write。
        let facts = gate_facts.to_vec();
        // 审计口要交给门禁长期持有，类型收窄成不带 auto trait 的那一种（同一个对象）。
        let audit: std::sync::Arc<dyn crate::kernel::ports::Log> =
            std::sync::Arc::clone(&ctx.log) as std::sync::Arc<dyn crate::kernel::ports::Log>;
        let audit = Some(audit);
        let gate = ctx.driver.as_ref().and_then(|d| {
            d.gate(&crate::units::business::workbench::api::GateRequest {
                work: &ctx.face.bench.work_name,
                agent: &ctx.face.bench.agent,
                worktree: &ctx.face.bench.agent,
                facts: &facts,
                log: audit,
            })
        });
        let done = ctx.tools.run_builtin(
            &ctx.face.bench,
            &ctx.face.builtin_tools,
            branch,
            gate.as_deref(),
            *budget,
            name,
            args_json,
        );
        let mut outcome = done.outcome;
        branch = done.observations;
        let written = branch.take_written();
        let removed = branch.take_removed();
        if let Some(note) = ctx.driver.as_ref().and_then(|d| {
            d.after_write(&crate::units::business::workbench::api::WriteDone {
                bench: &ctx.face.bench,
                written: &written,
                removed: &removed,
                line: ctx.line.load(std::sync::atomic::Ordering::Relaxed),
            })
        }) {
            outcome.output.push_str(&note);
        }
        (String::new(), outcome)
    } else if crate::units::pure::tool_names::api::is_exec(name) {
        let (outcome, facts) = run_shell(ctx, name, args_json, *ask, cancel, *budget);
        shell = facts;
        (String::new(), outcome)
    } else if let Some(h) = handler_for(ctx, name) {
        // 核心自有工具：与内置、模块走**同一条派发路径**，不是循环里的特例。
        let refusal = ctx.driver.as_ref().and_then(|d| {
            d.before(&crate::units::business::workbench::api::CallRequest {
                bench: &ctx.face.bench,
                name,
                args_json,
                facts: gate_facts,
            })
        });
        if let Some(outcome) = refusal {
            (String::new(), outcome)
        } else {
            let tctx = crate::units::pure::exec_model::api::ToolCtx {
                session: &ctx.face.bench.session,
                agent: &ctx.face.bench.agent,
                line: ctx.line.load(std::sync::atomic::Ordering::Relaxed),
            };
            (String::new(), h.run(&tctx, name, args_json))
        }
    } else {
        let inv = ToolInvoke {
            malformed: None,
            module: module.map(|m| m.to_string()),
            name: name.to_string(),
            args_json: args_json.to_string(),
            body: String::new(),
            lead: String::new(),
        };
        dispatch_external(ctx, &inv, *ask, *budget)
    };
    // 统一兜底：无论内置、shell、模块还是核心自有工具，回执进上下文前都按这一批的预算收口。
    let mut outcome = outcome;
    crate::units::business::tools::api::cap_result_with(
        &mut outcome,
        crate::units::business::tools::api::continuation_for(module.unwrap_or(""), name),
        *budget,
    );
    let facts = if branch.facts().len() > facts_before {
        branch.facts()[facts_before..].to_vec()
    } else {
        Vec::new()
    };
    (label, outcome, branch, facts, shell)
}

/// 目的：授权判定——这一次调用准不准、要不要先问一次；没拿到点头就如实拒绝（fail-closed）。
/// 参数：`ctx` = 这一回合的工具面与身份；`name` = 要调的工具 id（已在面内）；`ask` = 会话的提问端口（没有就是没有前端）。
/// 返回：`None` = 放行；`Some(回执)` = 不执行，回执说明原因。
/// 约束：顺序固定为「在场（face_has，调用方已判）→ 授权（这里）→ 分发」；授权不写观察账本、不提交共享区。
fn authorized(
    ctx: &MemberTools,
    name: &str,
    ask: Option<&dyn crate::kernel::ports::AskUser>,
) -> Option<ToolOutcome> {
    use crate::units::business::agentloop::domain::policy::ToolRequest;
    let req = ToolRequest {
        tool: name,
        sources: &ctx.face.source_ids,
        allowed: &ctx.face.allowed,
        loop_id: &ctx.face.loop_id,
        role: &ctx.face.role,
    };
    gate(ctx.policy.decide(&req), &req, &ctx.face.bench.agent, ask)
}

/// 目的：把策略的结论落成结果：准 → 放行；不准 → 拒绝；要问 → 问一次，只有「允许这一次」才放行。
/// 参数：`agent` = 撞上这一问的 agent 实例名（卡片信封第二段）。
/// 约束：唯独 `Chosen(OPT_ALLOW)` 放行；拒绝、没人答、停止、构不出选项、没有前端一律不执行。
fn gate(
    verdict: crate::units::business::agentloop::domain::policy::Verdict,
    req: &crate::units::business::agentloop::domain::policy::ToolRequest<'_>,
    agent: &str,
    ask: Option<&dyn crate::kernel::ports::AskUser>,
) -> Option<ToolOutcome> {
    use crate::kernel::api::types::AskOutcome;
    use crate::units::business::agentloop::domain::policy::{OPT_ALLOW, Verdict, ask_card};
    match verdict {
        Verdict::Allow => None,
        Verdict::Deny(why) => Some(refuse(why)),
        Verdict::Ask { why } => {
            let card = ask_card(agent, req, &why);
            let Some(port) = ask else {
                return Some(refuse(format!(
                    "这一问没人能答（这一趟没有可回答的前端）：{}；{} 没有执行。",
                    card.title, req.tool
                )));
            };
            match port.ask(&card) {
                AskOutcome::Chosen(id) if id == OPT_ALLOW => None,
                AskOutcome::Chosen(_) => Some(refuse(format!(
                    "你这一次没有同意（{}）：{} 没有执行。",
                    card.title, req.tool
                ))),
                AskOutcome::NoAnswer => Some(refuse(format!(
                    "这一问没人答（{}）：{} 没有执行——没人点头就当没放行。",
                    card.title, req.tool
                ))),
                AskOutcome::Stopped => Some(refuse(format!(
                    "这一问被停止（{}）：{} 没有执行。",
                    card.title, req.tool
                ))),
                AskOutcome::NoOptions => Some(refuse(format!(
                    "这一问构不出可答的选项（{}）：{} 没有执行。",
                    card.title, req.tool
                ))),
            }
        }
    }
}

/// 目的：一批结束后让工作台策略采纳不透明写者（shell / 模块工具）的改动，回执挂在这一批最后一个跑成的那次调用后面。
/// 约束：只有这一批里真的跑成过不透明工具才问策略；策略不带回合钩子（不版本化）时整段不做。
fn adopt_batch(
    ctx: &MemberTools,
    plan: &[Planned],
    done: &mut [Option<CallDone>],
    facts: &[crate::units::business::tools::api::ObservationFact],
) {
    let Some(driver) = ctx.driver.as_ref() else {
        return;
    };
    if ctx.face.bench.work_name.is_empty() {
        return;
    }
    // 最后一个跑成的不透明工具：回执挂它的结果后面（下一次生成能看到的通道）。
    let mut last: Option<usize> = None;
    for (i, p) in plan.iter().enumerate() {
        // 没进过工具的调用没有副作用可言（参数都没解出来 / 越权），不参与采纳。
        if p.fault.is_some() {
            continue;
        }
        if p.module.is_none() && !crate::units::pure::tool_names::api::is_exec(&p.tool) {
            continue;
        }
        if matches!(&done[i], Some((_, o, _, _)) if o.ok) {
            last = Some(i);
        }
    }
    let Some(i) = last else {
        return;
    };
    let note = driver.after_batch(&crate::units::business::workbench::api::BatchDone {
        bench: &ctx.face.bench,
        facts,
        line: ctx.line.load(std::sync::atomic::Ordering::Relaxed),
    });
    if let Some(note) = note
        && let Some((_, outcome, _, _)) = &mut done[i]
    {
        outcome.output.push_str(&note);
    }
}

/// 目的：这次调用在**声明面**里吗（这件工具整场会话是否被声明）：内置与核心自有工具按 id 清单；
///   模块工具按限定 id `<模块>.<工具>`。判据只有这一处——执行侧与"如实说一句没有这件工具"都读它。
/// 约束：这里**不判这一席能不能调**——那由放行面在授权层判（`domain::policy::verdict_of`）。
///   两面分开是因为工具声明必须跨席恒定：把「不能调」做成「不在场」，每换一次席就要重发一份
///   不同的声明，请求体最前面那段前缀就整段作废。
pub(crate) fn face_has(ctx: &MemberTools, module: Option<&str>, name: &str) -> bool {
    face_hit(ctx, module, name).is_some()
}

/// 目的：这次调用在**声明面**里的那一个 id——模块工具是限定 id `<模块>.<工具>`，其余就是名字。
///   在场性与这个 id 只有这一处判据：授权层要按同一个身份判放行面，两边各写一份就会飘。
/// 返回：`Some(面里的 id)` = 在场；`None` = 声明面没有这件事（回执走「没有这个工具」）。
pub(crate) fn face_hit<'a>(
    ctx: &'a MemberTools,
    module: Option<&str>,
    name: &str,
) -> Option<&'a str> {
    // 系统工具册里的名字（含 `compact` 这类只由系统发起的工具）也按工具面校验：
    // 不能因为“没写 module”就落进模块工具的兜底分支。
    let in_face = |id: &str| {
        ctx.face
            .declared
            .iter()
            .map(String::as_str)
            .find(|t| *t == id)
    };
    if crate::units::pure::tool_names::api::is_builtin(name)
        || crate::units::pure::tool_names::api::is_exec(name)
        || ctx.face.builtin_tools.contains_key(name)
    {
        in_face(name)
    } else if handler_for(ctx, name).is_some() {
        // 核心自有工具与内置**同口径**：名字在声明面里就算在场（能不能调由授权层判）。
        in_face(name)
    } else {
        // 模块工具按限定 id 判：声明面里有 `<模块>.<工具>` 才算在场。
        // 没写 module 不算越权：那是"派发时消歧"的事，由 dispatch_external 如实说清（多模块下不猜）。
        let hit = |m: &str| in_face(&format!("{}.{}", m, name));
        module
            .and_then(hit)
            .or_else(|| ctx.face.modules.keys().find_map(|m| hit(m)))
    }
}

/// 目的：授权层该按哪个 id 判放行面——与 `face_hit` **同一个身份**（模块工具是限定 id，其余是名字）。
///   两边各算一份就会飘：给它裸名，模块工具在放行面里永远对不上，等于每个模块调用都被误拒。
/// 约束：调用方已先判过在场性；不在面里时退回裸名只为了让签名不必到处带 Option。
pub(crate) fn face_id(ctx: &MemberTools, module: Option<&str>, name: &str) -> String {
    face_hit(ctx, module, name).unwrap_or(name).to_string()
}

/// 这一回合有没有哪个执行者认领这个名字（核心自有工具）。
/// 认领了就按**工具面**放行——判据只剩“面里有没有它”。
fn handler_for<'a>(
    ctx: &'a MemberTools,
    name: &str,
) -> Option<&'a std::sync::Arc<dyn crate::units::pure::exec_model::api::ToolHandler>> {
    ctx.handlers.iter().find(|h| h.owns(name))
}

/// 目的：现在在哪个段、哪个角色（回执里说清"我是谁"，模型才知道该换哪个来源要工具）。
fn where_of(ctx: &MemberTools) -> String {
    if ctx.face.loop_id.is_empty() {
        format!("角色 {}", ctx.face.role)
    } else {
        format!("段 {} · 角色 {}", ctx.face.loop_id, ctx.face.role)
    }
}

/// 目的：这一回合的面长什么样（前若干个 id + 总数），给越权与未知工具的回执用。
fn face_preview(ctx: &MemberTools, max: usize) -> String {
    if ctx.face.allowed.is_empty() {
        return "空".to_string();
    }
    let head: Vec<&str> = ctx
        .face
        .allowed
        .iter()
        .take(max)
        .map(String::as_str)
        .collect();
    if ctx.face.allowed.len() > max {
        format!("{}… 共 {} 个", head.join("、"), ctx.face.allowed.len())
    } else {
        format!("{}（共 {} 个）", head.join("、"), ctx.face.allowed.len())
    }
}

/// 目的：本回合的工具面之外的调用：**如实说一句**（用户可见），执行侧负责不执行（见 run_branch）。
/// 约束：回执必须说清当时在哪个段/角色、面里实际有哪些 id——模型据此换来源或改口，而不是反复试同一个名字。
pub(crate) fn note_unauthorized(
    ctx: &MemberTools,
    plan: &[Planned],
    sink: &mut dyn FnMut(SessionEvent),
) {
    for p in plan {
        // 参数都没解出来的调用不叠加"越权"：它本来就不会执行，两种回执混在一起只会更难读。
        if p.fault.is_some() {
            continue;
        }
        if !face_has(ctx, p.module.as_deref(), &p.tool) {
            sink(SessionEvent::Notice(format!(
                "[越权] 本席没有工具 {}：{}，这一回合的面有 {}。本轮不执行、不当表态（如实拒绝）",
                p.tool,
                where_of(ctx),
                face_preview(ctx, 8)
            )));
        }
    }
}

/// 目的：这个工具有没有**声明可并发**（策略在册子/清单里，代码里不写名单）：
///   内置工具看 `prompts/shared/tools.yaml` 的 `builtin_tools.<名字>.parallel`，模块工具看 `module.yaml` 的 `tools.<名字>.parallel`。
///   未声明 = 独占串行；**没写 module 的外部工具也按独占**（那要等 dispatch 才知道是哪个模块，核心不猜）。
pub(crate) fn is_parallel(face: &ToolFace, module: Option<&str>, name: &str) -> bool {
    match module {
        Some(id) => face
            .modules
            .get(id)
            .map(|m| m.parallel.contains(name))
            .unwrap_or(false),
        None => {
            crate::units::pure::tool_names::api::is_builtin(name)
                && face
                    .builtin_tools
                    .get(name)
                    .map(|s| s.parallel)
                    .unwrap_or(false)
        }
    }
}

/// 目的：模块工具的派生声明（模块不声明参数契约；参数原样交给它自己解释）。
fn module_schema() -> ToolSchema {
    ToolSchema {
        desc: String::new(),
        params: None,
        parallel: false,
        human: Vec::new(),
    }
}

/// 目的：按这次调用找到工具声明；系统工具读总表，模块工具用派生声明。
fn schema_for(ctx: &MemberTools, module: Option<&str>, tool: &str) -> Option<ToolSchema> {
    if crate::units::pure::tool_names::api::is_builtin(tool)
        || crate::units::pure::tool_names::api::is_exec(tool)
        || handler_for(ctx, tool).is_some()
    {
        return ctx.face.builtin_tools.get(tool).cloned();
    }
    let id = match module {
        Some(m) => m,
        None if ctx.face.modules.len() == 1 => ctx.face.modules.keys().next()?.as_str(),
        None => return None,
    };
    let mt = ctx.face.modules.get(id)?;
    if mt.commands.contains_key(tool) || mt.services.contains_key(tool) {
        Some(module_schema())
    } else {
        None
    }
}

/// 目的：执行前的预检——未知工具、非法的 shell 参数（命令长度 / timeout）都在这里如实拒绝。
/// 约束：预检不过的调用不执行、不加进并发批；返回的 Err 就是回给模型的那句事实。
fn check_call(
    ctx: &MemberTools,
    module: Option<&str>,
    tool: &str,
    args_json: &str,
) -> Result<(), String> {
    let schema = match schema_for(ctx, module, tool) {
        Some(s) => s,
        // 模块工具的名字/归属由 dispatch 如实说清（没指明模块、没有这个模块、模块没声明这个工具）。
        None if !ctx.face.modules.is_empty() => module_schema(),
        None => {
            return Err(format!(
                "未知工具：{}（{}，这一回合的面有 {}）",
                tool,
                where_of(ctx),
                face_preview(ctx, 8)
            ));
        }
    };
    // shell 的语义校验（命令长度 / timeout）放在执行前：非法命令不落进程。
    if crate::units::pure::tool_names::api::is_exec(tool) {
        crate::units::business::tools::api::parse_shell(&schema, args_json)?;
    }
    Ok(())
}

/// 目的：执行一批调用：连续声明可并发的合成一批并发跑，其余各自独占；结果按原始下标返回。
///   每次调用先过预检：未知工具 / 非法 shell 参数如实拒绝、不执行。
pub(crate) fn run_batch(
    ctx: &mut MemberTools,
    plan: &[Planned],
    ask: Option<&dyn crate::kernel::ports::AskUser>,
    cancel: &std::sync::atomic::AtomicBool,
    budget: crate::units::business::tools::api::ResultBudget,
) -> Vec<CallDone> {
    // 预检：剩余上下文连一条最小回执都放不下时，整批都不执行——避免 shell 已经产生副作用却看不到输出。
    if budget.exhausted() {
        let why = "上下文剩余不足：这次调用没有执行；请先压缩会话，再重试。".to_string();
        return plan
            .iter()
            .map(|p| {
                (
                    p.module.clone().unwrap_or_default(),
                    ToolOutcome::new(false, why.clone()),
                    Vec::new(),
                    None,
                )
            })
            .collect();
    }
    let mut done: Vec<Option<CallDone>> = (0..plan.len()).map(|_| None).collect();
    // 参数在进工具前就解不出来的（自由格式正文坏到修不了）走同一条路：不执行、落一条说清原因的失败行。
    let checks: Vec<Result<(), String>> = plan
        .iter()
        .map(|p| match &p.fault {
            Some(why) => Err(why.clone()),
            None => check_call(ctx, p.module.as_deref(), &p.tool, &p.args),
        })
        .collect();
    // 同批调用共享批前观察快照：这一批里 read 出来的内容，模型还没看到，不能授权同批后面的写。
    let gate_facts = ctx.observations.facts().to_vec();
    let mut i = 0;
    while i < plan.len() {
        let p = &plan[i];
        let label = p.module.clone().unwrap_or_default();
        if let Err(why) = &checks[i] {
            // 参数坏了不附工具清单（清单与"正文没解出来"无关，只会扰民）。
            let outcome = if p.fault.is_some() {
                refuse(why.clone())
            } else {
                deny(&ctx.face, why.clone())
            };
            done[i] = Some((label, outcome, Vec::new(), None));
            i += 1;
            continue;
        }
        if is_parallel(&ctx.face, p.module.as_deref(), &p.tool) {
            let mut j = i;
            while j < plan.len()
                && is_parallel(&ctx.face, plan[j].module.as_deref(), &plan[j].tool)
                && checks[j].is_ok()
            {
                j += 1;
            }
            let ctx_ref: &MemberTools = ctx;
            let batch: Vec<BranchDone> = std::thread::scope(|s| {
                let handles: Vec<_> = plan[i..j]
                    .iter()
                    .map(|p| {
                        let facts = gate_facts.clone();
                        s.spawn(move || {
                            run_branch(
                                ctx_ref,
                                p.module.as_deref(),
                                &p.tool,
                                &p.args,
                                &CallCtl {
                                    ask,
                                    cancel,
                                    gate_facts: &facts,
                                    budget,
                                },
                            )
                        })
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|h| h.join().unwrap_or_else(|e| std::panic::resume_unwind(e)))
                    .collect()
            });
            for (k, (label, outcome, branch, facts, shell)) in batch.into_iter().enumerate() {
                ctx.observations.absorb(&branch);
                done[i + k] = Some((label, outcome, facts, shell));
            }
            i = j;
        } else {
            done[i] = Some(run_one(
                ctx,
                p.module.as_deref(),
                &p.tool,
                &p.args,
                &CallCtl {
                    ask,
                    cancel,
                    gate_facts: &gate_facts,
                    budget,
                },
            ));
            i += 1;
        }
    }
    adopt_batch(ctx, plan, &mut done, &gate_facts);
    // 每一次调用都留一条**同形状的审计记录**（与呈现层的动作记录同一处格式化）：可查、可对账。
    for (p, slot) in plan.iter().zip(done.iter()) {
        if let Some((_label, outcome, _facts, _shell)) = slot {
            let name =
                crate::units::business::transcript::api::qualify(p.module.as_deref(), &p.tool);
            ctx.log.info(
                "action",
                &crate::units::business::tools::api::action_audit(
                    &ctx.face.role,
                    &name,
                    outcome.ok,
                    &outcome.output,
                ),
            );
        }
    }
    done.into_iter()
        .map(|d| d.expect("每个调用都有执行结果"))
        .collect()
}

/// 目的：把自由格式工具（patch）的参数解成**正文**——参数是 JSON 字符串，模型漏了转义时先在核心补，
///   补不了就如实说清坏在哪；绝不退化成"工具收到空参数"，让模型去猜补丁哪里写错。
/// 约束：只走无歧义修补（llm 的信封修复端口），不做猜测性重写；原生通道与信封通道的自由格式共用这一条路径。
pub(crate) fn decode_freeform(
    ctx: &MemberTools,
    tool: &str,
    raw: &str,
) -> Result<(String, Option<String>), String> {
    let (value, note) = match serde_json::from_str::<serde_json::Value>(raw) {
        Ok(v) => (v, None),
        Err(err) => {
            let kind = crate::units::business::llm::api::classify_broken(raw);
            let fixed = ctx.llm.repair(raw, &kind);
            let again = fixed
                .repaired
                .as_deref()
                .and_then(|t| serde_json::from_str::<serde_json::Value>(t).ok());
            match again {
                Some(v) => {
                    let what = if fixed.what.is_empty() {
                        "转义".to_string()
                    } else {
                        fixed.what.join("；")
                    };
                    ctx.log.warn(
                        "engine::tool_args",
                        &format!(
                            "{tool} 的参数 JSON 不合法（{err}），核心按无歧义方式补好了：{what}"
                        ),
                    );
                    (
                        v,
                        Some(format!(
                            "参数 JSON 曾被核心按无歧义方式补过 {what}；这次就这么用，但下次请直接输出合法 JSON（换行写 \\n）。"
                        )),
                    )
                }
                None => {
                    // 不是 JSON、也压根不像 JSON（不以 { 或 " 开头）= 模型把正文原样发了过来：
                    // 自由格式本来就是"一段原样文本"，照原文收下，正文对不对交给补丁解析器判。
                    let head = raw.trim_start();
                    if !head.is_empty() && !head.starts_with('{') && !head.starts_with('"') {
                        ctx.log.warn(
                            "engine::tool_args",
                            &format!(
                                "{tool} 的参数不是 JSON 对象，按正文原文收下（{} 字符）",
                                raw.chars().count()
                            ),
                        );
                        return Ok((raw.to_string(), None));
                    }
                    ctx.log.warn(
                        "engine::tool_args",
                        &format!(
                            "{tool} 的参数解不出来：{err}；原文：{}",
                            first_chars(raw, 4000)
                        ),
                    );
                    return Err(format!(
                        "[{tool}] 的参数**不是合法 JSON**：{err}\n{}\n补丁正文是 JSON 字符串：换行要写成 \\n、引号前加反斜杠，正文的每一行都不能直接换行。核心没有执行这一次调用——把参数改好再发。",
                        broken_hint(&kind)
                    ));
                }
            }
        }
    };
    // 参数整体只写成一段 JSON 字符串（少了一层 {"body": …}）也照收：内容在，就别让它白丢。
    if let serde_json::Value::String(text) = &value {
        ctx.log.warn(
            "engine::tool_args",
            &format!("{tool} 的参数是裸字符串，按正文收下"),
        );
        if text.trim().is_empty() {
            return Err(format!(
                "[{tool}] 的 body 是空的：补丁正文一个字都没有。正文要完整写进 body（换行写 \\n），核心没有执行这一次调用。"
            ));
        }
        return Ok((text.clone(), note));
    }
    let serde_json::Value::Object(fields) = value else {
        return Err(format!(
            "[{tool}] 的参数该是一个 JSON 对象（形如 {{\"body\": \"…\"}}），收到的是 {}。核心没有执行这一次调用。",
            json_kind(&value)
        ));
    };
    let Some(body) = fields.get("body") else {
        let keys: Vec<&str> = fields.keys().map(String::as_str).collect();
        return Err(format!(
            "[{tool}] 的参数里**没有 body**：补丁正文一个字都没收到（收到的键：{}）。正文必须写在 body 里——JSON 字符串，换行写 \\n。核心没有执行这一次调用。",
            keys.join("、")
        ));
    };
    let Some(text) = body.as_str() else {
        return Err(format!(
            "[{tool}] 的 body 不是字符串（收到的是 {}）：补丁正文要当整段文本放进 body。核心没有执行这一次调用。",
            json_kind(body)
        ));
    };
    if text.trim().is_empty() {
        return Err(format!(
            "[{tool}] 的 body 是空的：补丁正文一个字都没有。正文要完整写进 body（换行写 \\n），核心没有执行这一次调用。"
        ));
    }
    Ok((text.to_string(), note))
}

/// 目的：把"坏在哪"写成一句人话——只说事实（位置 / 缺什么），不猜模型想写什么。
fn broken_hint(kind: &crate::units::business::llm::api::Malformed) -> String {
    use crate::units::business::llm::api::Malformed;
    match kind {
        Malformed::RawControl { ch, line, tail } => {
            let mut why = format!(
                "第 {line} 行的字符串里出现了没转义的{}（U+{:04X}），JSON 不允许这样写。",
                control_name(*ch),
                *ch as u32
            );
            if let Some(t) = tail {
                why.push(' ');
                why.push_str(&tail_hint(t));
            }
            why
        }
        Malformed::Unclosed(t) => tail_hint(t),
        Malformed::Syntax(why) => format!("JSON 语法错误：{why}"),
        Malformed::Shape(why) => format!("JSON 形状不对：{why}"),
    }
}

/// 目的：未闭合时"还差什么"的那半句（与信封通道同一口径：断在字符串里 = 内容可能也没写完）。
fn tail_hint(t: &crate::units::business::llm::api::Tail) -> String {
    if t.in_string {
        "JSON 断在字符串中间：缺收尾的引号与右花括号，内容也可能没写完。".to_string()
    } else if t.missing.is_empty() {
        "JSON 没写完。".to_string()
    } else {
        format!("JSON 没写完：还差 {}", t.missing)
    }
}

/// 目的：控制字符的通俗名字（回执里给模型看的是"换行"，不是码点）。
fn control_name(ch: char) -> &'static str {
    match ch {
        '\n' => "换行",
        '\r' => "回车",
        '\t' => "制表符",
        _ => "控制字符",
    }
}

/// 目的：JSON 值的种类名（回执里说"收到的是数字"，不把一整段原文倒回去）。
fn json_kind(v: &serde_json::Value) -> &'static str {
    match v {
        serde_json::Value::Null => "null",
        serde_json::Value::Bool(_) => "布尔值",
        serde_json::Value::Number(_) => "数字",
        serde_json::Value::String(_) => "字符串",
        serde_json::Value::Array(_) => "数组",
        serde_json::Value::Object(_) => "对象",
    }
}

/// 目的：日志里留原始参数时按字符截断（不切坏 UTF-8，也不把整段补丁灌进日志）。
fn first_chars(s: &str, max: usize) -> String {
    let mut out: String = s.chars().take(max).collect();
    if s.chars().nth(max).is_some() {
        out.push('…');
    }
    out
}

/// 目的：本成员这次请求要声明的工具（原生通道用）：内置工具 + 模块工具。
///   原生协议里**没有 module 字段**，所以跨模块同名工具靠线上名消歧（{模块}_{工具}，撞名再加序号）；
///   返回的映射把线上名翻回（模块, 工具）。模块没声明参数的照旧声明（参数结构交回给工具自己解释）。
pub(crate) fn tool_decls(face: &ToolFace) -> ToolDecls {
    let mut decls = ToolDecls::default();
    let mut taken: Vec<String> = Vec::new();
    // **声明按声明面**：整场会话恒定的一份，换席不改一个字节——声明处在请求体最前面，动一下就作废整段
    // 历史的前缀。「这一席调不动」由授权层拒并在回执里说明（`domain::policy::verdict_of`）。
    for (name, schema) in &face.builtin_tools {
        if !face.declared.iter().any(|t| t == name) {
            continue;
        }
        // patch 是自由格式：它的声明单独写（参数是 body 字符串，不是 JSON 信封的 args）
        if crate::units::pure::tool_names::api::is_freeform(name) {
            continue;
        }
        decls.list.push(schema.decl(name));
        taken.push(name.clone());
        decls.wire.insert(name.clone(), (None, name.clone()));
    }
    if face
        .declared
        .iter()
        .any(|t| t == crate::units::pure::tool_names::api::PATCH)
    {
        let patch = crate::units::business::tools::api::patch_decl();
        taken.push(patch.name.clone());
        decls.wire.insert(
            patch.name.clone(),
            (None, crate::units::pure::tool_names::api::PATCH.to_string()),
        );
        decls.list.push(patch);
    }
    // 模块工具按**成员归属**发放（不是参与者位的通用属性）：面里没有 `<模块>.<工具>` 就不声明它们。
    for (id, mt) in &face.modules {
        for tool in mt.commands.keys() {
            if !face
                .declared
                .iter()
                .any(|t| t == &format!("{}.{}", id, tool))
            {
                continue;
            }
            let mut wire_name = format!("{}_{}", id, tool);
            let mut n = 2;
            while taken.contains(&wire_name) {
                wire_name = format!("{}_{}_{}", id, tool, n);
                n += 1;
            }
            taken.push(wire_name.clone());
            decls
                .wire
                .insert(wire_name.clone(), (Some(id.clone()), tool.clone()));
            // canonical id 也认：native 的线上名只是传输编码；模型偶尔写点号也能落回同一工具。
            decls
                .wire
                .insert(format!("{}.{}", id, tool), (Some(id.clone()), tool.clone()));
            let decl = match mt.books.get(tool) {
                Some(schema) => schema.decl(&wire_name),
                // 没声明参数：如实说明参数由工具自己解释（不编 schema）
                None => crate::units::business::llm::api::ToolDecl {
                    name: wire_name.clone(),
                    description: format!("模块 {} 的外部工具 {}（参数由工具自己解释）", id, tool),
                    parameters: serde_json::json!({ "type": "object", "additionalProperties": true }),
                },
            };
            decls.list.push(decl);
        }
        // 已启动常驻服务的操作：与外部工具同一条声明路径（线上名里的点换成下划线，供应商函数名不收点）。
        for tool in mt.services.keys() {
            if !face
                .declared
                .iter()
                .any(|t| t == &format!("{}.{}", id, tool))
            {
                continue;
            }
            let flat = tool.replace('.', "_");
            let mut wire_name = format!("{}_{}", id, flat);
            let mut n = 2;
            while taken.contains(&wire_name) {
                wire_name = format!("{}_{}_{}", id, flat, n);
                n += 1;
            }
            taken.push(wire_name.clone());
            decls
                .wire
                .insert(wire_name.clone(), (Some(id.clone()), tool.clone()));
            decls
                .wire
                .insert(format!("{}.{}", id, tool), (Some(id.clone()), tool.clone()));
            let op = &mt.services[tool];
            decls.list.push(crate::units::business::llm::api::ToolDecl {
                name: wire_name.clone(),
                description: if op.description.is_empty() {
                    format!("模块 {} 的常驻服务 {} 操作 {}", id, op.service, op.op)
                } else {
                    op.description.clone()
                },
                // 参数契约原样声明（服务给的 JSON Schema）：没有就退回"任意对象"，不编造。
                parameters: op.parameters.clone().unwrap_or_else(
                    || serde_json::json!({ "type": "object", "additionalProperties": true }),
                ),
            });
        }
    }
    decls
}

/// 目的：可用的外部工具清单：**只列这一回合工具面上真有的东西**（模块工具 + 系统工具），
///   三种失败（模块不存在 / 模块没这个工具 / 缺 module 且模块不唯一）都用它把可选范围说回去。
/// 约束：模块工具按 `with_modules` 的发放口径列；系统工具只列 `allowed`——总表不是这一回合的面，
///   列出去会让模型以为能调，同一句回执里再说「没有这个工具」就自相矛盾了。
pub(crate) fn available_tools(face: &ToolFace) -> String {
    let mut list: Vec<String> = Vec::new();
    for (id, mt) in &face.modules {
        for name in mt.commands.keys().chain(mt.services.keys()) {
            let canonical = format!("{}.{}", id, name);
            if face.allowed.contains(&canonical) {
                // 原生线上名不收点：错误回执列**模型真正能发的名字**；信封列 canonical id。
                let label = if face.mode.native_surface() {
                    format!("{}_{}", id, name)
                } else {
                    canonical
                };
                if !list.contains(&label) {
                    list.push(label);
                }
            }
        }
    }
    for id in face.allowed.iter().filter(|id| !id.contains('.')) {
        if !list.contains(id) {
            list.push(id.clone());
        }
    }
    list.join("、")
}

/// 目的：拒绝回执，**不**附工具清单——档位、确认、放行、参数这类拒绝与「换个工具」无关，清单只会扰民。
pub(crate) fn refuse(why: String) -> ToolOutcome {
    ToolOutcome::new(false, why)
}

/// 目的：发现类拒绝（没指明模块 / 没有这个模块 / 模块没声明这个工具）：把可选范围说回去。
/// 约束：`why` 自带的句号先去掉，别拼出「。。」。
pub(crate) fn deny(face: &ToolFace, why: String) -> ToolOutcome {
    ToolOutcome::new(
        false,
        format!(
            "{}\n可用：{}",
            why.trim_end_matches('。'),
            available_tools(face)
        ),
    )
}

/// 目的：执行一次 shell：按会话的固定授予派生围栏，host 走 ProcessRunner，VM 走 guest。
/// 约束：没有 scope 这类范围旋钮；围栏恒为沙箱 rw + 模块目录只读，网络按会话档位。
pub(crate) fn run_shell(
    ctx: &MemberTools,
    name: &str,
    args_json: &str,
    ask: Option<&dyn crate::kernel::ports::AskUser>,
    cancel: &std::sync::atomic::AtomicBool,
    budget: crate::units::business::tools::api::ResultBudget,
) -> (ToolOutcome, Option<ShellFacts>) {
    use crate::units::business::tools::api;
    let Some(schema) = ctx.face.builtin_tools.get(name) else {
        return (crate::units::pure::tool_names::api::refuse(name), None);
    };
    let call = match api::parse_shell(schema, args_json) {
        Ok(c) => c,
        Err(e) => {
            return (ToolOutcome::new(false, e), None);
        }
    };
    if ctx.face.bench.private.as_os_str().is_empty() {
        return (
            ToolOutcome::new(
                false,
                "shell 没有私有沙箱（cwd 为空），这次调用没有执行。".to_string(),
            ),
            None,
        );
    }
    let mut fence =
        crate::units::business::tools::api::plan_for_call(&ctx.face.bench, None, &ctx.face.fence)
            .at(&ctx.face.bench.private);
    fence.extend_read_tree(ctx.face.runtime_roots.iter().cloned());
    // 要连宿主回环时才换网络档：容器侧起中继、按端口放行（宿主侧还会拒产品自己的端口）。
    // 能不能在本档这么做由执行面自己判（虚拟机档的 guest 回环不映射宿主端口）。
    if !call.local_ports.is_empty() {
        fence.net = crate::kernel::api::fence::NetPolicy::Local {
            ports: call.local_ports.clone(),
        };
    }
    let started = std::time::Instant::now();
    // cwd 用**本环境写法**：本机档是宿主路径，虚拟机档是 guest 内路径（与文件工具、提示词同一座路径桥）。
    let cwd_view = match ctx.face.bench.path_codec.as_ref() {
        Some(codec) => codec.to_view(&ctx.face.bench.private),
        None => ctx.face.bench.private.display().to_string(),
    };
    let slot = ctx.shell_live.clone();
    if let Some(slot) = &slot {
        slot.start(&call.script, &cwd_view);
    }
    // 执行面自己认这一档（本机 / 虚拟机），引擎只递请求：档位差异不外泄到这里。
    let exec = crate::units::business::sandbox::api::ExecRequest {
        kind: crate::units::business::sandbox::api::ExecKind::Shell {
            script: &call.script,
        },
        cwd: &ctx.face.bench.private,
        access: &ctx.face.access,
        fence,
        timeout: call.timeout,
        ask,
        cancel: Some(cancel),
        budget,
    };
    if let Some(why) = ctx.exec.precheck(&exec) {
        return (refuse(why), None);
    }
    let got = ctx.exec.run(&exec);
    let fence_prep = got.fence_prep;
    let mut outcome = got.outcome;
    // 共享区不承载执行位：相对路径脚本被直接执行（EACCES）时，补一条"用解释器跑"的说明。
    if let Some(note) = api::shared_exec_note(&call.script, &outcome.output) {
        outcome.push_note(note);
    }
    // 回执补「落点 + 本次耗时」：模型据此判断相对路径与耗时（围栏准备到一秒才单独报一条）。
    // 只对执行层给出收尾说明的调用追加；耗时只取一次：回执行与结构化事实同源（不让两处各测一次）。
    let elapsed = started.elapsed();
    let ran = api::did_run(&outcome.notes);
    if ran {
        for note in api::place_notes(
            &cwd_view,
            elapsed.as_secs(),
            fence_prep.map(|t| t.as_secs()),
        ) {
            outcome.push_note(note);
        }
    }
    // 事实只从这一次执行产出：实况槽与会话回放读同一份，呈现层不再解析回执。
    // 没跑成（围栏拒绝、启动失败）也留一条：落点与耗时是真的，退出码与状态缺省，界面据此显示"最近一次尝试"。
    let facts = api::shell_facts(&cwd_view, elapsed, fence_prep, &outcome.notes);
    if let Some(slot) = &slot {
        slot.finish(Some(&facts), outcome.ok, &outcome.output);
    }
    (outcome, Some(facts))
}

/// 目的：外部工具派发：先定模块（信封里的 module；省略时只有唯一模块才兜底），再查该模块的工具表。
///   返回（实际使用的模块 id, 执行结果）。不猜：多模块 agent 下省略 module 直接如实报错。
pub(crate) fn dispatch_external(
    ctx: &MemberTools,
    inv: &ToolInvoke,
    ask: Option<&dyn crate::kernel::ports::AskUser>,
    budget: crate::units::business::tools::api::ResultBudget,
) -> (String, ToolOutcome) {
    let module = match inv.module.as_deref() {
        Some(m) => m.to_string(),
        None if ctx.face.modules.len() == 1 => {
            ctx.face.modules.keys().next().cloned().unwrap_or_default()
        }
        None => {
            // canonical id（module.tool）先拆一次；裸名只在**恰好一个**模块声明它时采用。
            let split = inv.name.split_once('.').filter(|(m, t)| {
                ctx.face
                    .modules
                    .get(*m)
                    .is_some_and(|mt| mt.commands.contains_key(*t) || mt.services.contains_key(*t))
            });
            if let Some((m, _)) = split {
                m.to_string()
            } else {
                let hits: Vec<&String> = ctx
                    .face
                    .modules
                    .iter()
                    .filter(|(_, mt)| {
                        mt.commands.contains_key(&inv.name) || mt.services.contains_key(&inv.name)
                    })
                    .map(|(id, _)| id)
                    .collect();
                match hits.as_slice() {
                    [one] => (*one).clone(),
                    [] => {
                        let why = format!("没有工具 {}（本回合工具面里没有它）", inv.name);
                        return (String::new(), deny(&ctx.face, why));
                    }
                    _ => {
                        let why = format!(
                            "工具 {} 在多个模块里同名，核心不替你猜：请用 <module>.<tool> 指定",
                            inv.name
                        );
                        return (String::new(), deny(&ctx.face, why));
                    }
                }
            }
        }
    };
    let Some(mt) = ctx.face.modules.get(&module) else {
        let why = format!("本 agent 没有模块 {}", module);
        return (module.clone(), deny(&ctx.face, why));
    };
    // 运行包未就绪（本档位下该模块的工具不执行）：如实报缺哪个能力，让模型换工具或告诉用户。
    if let Some(caps) = ctx.face.unavailable.get(&module) {
        let why = format!(
            "模块 {} 的运行包 {} 未装载，本会话不执行它的工具；请如实告知用户，并改用其它可用工具。",
            module,
            caps.join("、")
        );
        return (module.clone(), deny(&ctx.face, why));
    }
    // 常驻服务的操作：不走外部命令，转给常驻服务单元（服务进程已在它自己的围栏里跑着）。
    if let Some(op) = mt.services.get(&inv.name) {
        let args: serde_json::Value = match serde_json::from_str(&inv.args_json) {
            Ok(a) => a,
            Err(e) => {
                let why = format!("参数不是合法 JSON：{}", e);
                return (module.clone(), refuse(why));
            }
        };
        let outcome = match ctx.residents.call(&module, &op.service, &op.op, &args) {
            Ok(receipt) => ToolOutcome::new(receipt.ok, receipt.output),
            Err(e) => ToolOutcome::new(false, e),
        };
        return (module.clone(), outcome);
    }
    match mt.commands.get(&inv.name) {
        // 工具进程的工作目录 = 它所属模块的根目录；围栏按该模块的根收口。
        Some(command) => {
            // 模块声明了参数契约就按它校验（参数错了不必启动进程）：没声明就照旧把 args 原样交给工具。
            if let Some(book) = mt.books.get(&inv.name) {
                let full = format!("{}.{}", module, inv.name);
                match serde_json::from_str::<serde_json::Value>(&inv.args_json) {
                    Ok(args) => {
                        if let Err(fault) = book.check_model(&args) {
                            let why = crate::units::business::tools::api::arg_fault_text(
                                &full, book, &fault,
                            );
                            return (module.clone(), refuse(why));
                        }
                    }
                    Err(e) => {
                        let why = format!("参数不是合法 JSON：{}", e);
                        return (module.clone(), refuse(why));
                    }
                }
            }
            let env = ctx
                .face
                .module_env
                .get(&module)
                .map(|v| v.as_slice())
                .unwrap_or(&[]);
            // 每次调用按固定授予派生围栏：sh 与模块工具同一把尺子（模块目录恒只读，该模块 userdata 可写）。
            // 容器身份 = 租约 + agent（见 container_name）：换模块/换 cwd 不换身份，可达范围由按次 ACE 与模块数据能力表达。
            let fence = crate::units::business::tools::api::plan_for_call(
                &ctx.face.bench,
                Some(&module),
                &ctx.face.fence,
            )
            .at(&mt.root);
            // 模块声明了 permissions.run: full（宿主同权限）就换一份无围栏访问计划：不 prepare 围栏、不写容器 SID。
            // 虚拟机档给不了宿主权限（guest 是另一台机器）：如实拒收，不静默降级成"围栏里跑"。
            let declared_full = ctx
                .face
                .bench
                .module_access
                .get(&module)
                .map(|a| a.run_full)
                .unwrap_or(false);
            let switched = match crate::units::business::sandbox::api::AccessPlan::for_module(
                declared_full,
                &ctx.face.access,
            ) {
                Ok(switched) => switched,
                // 虚拟机档给不了宿主权限：如实拒收，不静默降级成"围栏里跑"。
                Err(why) => return (module.clone(), refuse(format!("模块 {}：{}", module, why))),
            };
            let access = switched.as_ref().unwrap_or(&ctx.face.access);
            // 执行面自己认这一档：本机直接起进程，虚拟机先把相对入口落进 guest 本地副本再跑。
            let exec = crate::units::business::sandbox::api::ExecRequest {
                kind: crate::units::business::sandbox::api::ExecKind::Module {
                    module: &module,
                    command,
                    args_json: &inv.args_json,
                    env,
                    parallel: mt.parallel.contains(&inv.name),
                },
                cwd: &mt.root,
                access,
                fence,
                timeout: std::time::Duration::from_secs(30),
                ask,
                cancel: None,
                budget,
            };
            if let Some(why) = ctx.exec.precheck(&exec) {
                return (module, refuse(why));
            }
            let outcome = ctx.exec.run(&exec).outcome;
            (module, outcome)
        }
        None => {
            let why = format!("模块 {} 未声明工具 {}", module, inv.name);
            (module.clone(), deny(&ctx.face, why))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::api::types::{Ask, AskOutcome};
    use crate::kernel::ports::AskUser;
    use crate::units::business::agentloop::domain::policy::{
        OPT_ALLOW, OPT_DENY, ToolRequest, Verdict,
    };

    /// 目的：按固定答复回话的提问端口——同时记下问过哪几张卡。
    struct Answering {
        /// 这一次的答复。
        reply: AskOutcome,
        /// 问过的卡片标题（断言"该问才问"）。
        seen: std::sync::Mutex<Vec<String>>,
    }

    impl Answering {
        /// 目的：造一个只会回 \`reply\` 的端口。
        fn new(reply: AskOutcome) -> Answering {
            Answering {
                reply,
                seen: std::sync::Mutex::new(Vec::new()),
            }
        }
    }

    impl AskUser for Answering {
        fn ask(&self, ask: &Ask) -> AskOutcome {
            self.seen.lock().expect("锁没坏").push(ask.title.clone());
            self.reply.clone()
        }
        fn halt(&self, _why: &str) {}
    }

    /// 目的：答了「允许这一次」才放行——这是唯一的放行路径。
    #[test]
    fn an_allowed_answer_lets_the_call_through() {
        let sources: Vec<String> =
            vec![crate::units::business::session_model::api::SOURCE_AGENT.to_string()];
        let req = ToolRequest {
            tool: crate::units::pure::tool_names::api::WRITE,
            sources: &sources,
            allowed: &[],
            loop_id: "asking",
            role: "solo",
        };
        let port = Answering::new(AskOutcome::Chosen(OPT_ALLOW.to_string()));
        let verdict = Verdict::Ask {
            why: "要你点头".to_string(),
        };
        assert!(gate(verdict, &req, "甲", Some(&port)).is_none());
        assert_eq!(port.seen.lock().expect("锁没坏").len(), 1, "该问且只问一次");
    }

    /// 目的：答「不允许」就不执行，回执说清是哪一问没通过。
    #[test]
    fn a_refused_answer_stops_the_call() {
        let sources: Vec<String> =
            vec![crate::units::business::session_model::api::SOURCE_AGENT.to_string()];
        let req = ToolRequest {
            tool: crate::units::pure::tool_names::api::WRITE,
            sources: &sources,
            allowed: &[],
            loop_id: "asking",
            role: "solo",
        };
        let port = Answering::new(AskOutcome::Chosen(OPT_DENY.to_string()));
        let verdict = Verdict::Ask {
            why: "要你点头".to_string(),
        };
        let out = gate(verdict, &req, "甲", Some(&port)).expect("不许放行");
        assert!(!out.ok);
        assert!(out.output.contains("没有执行"), "{}", out.output);
    }

    /// 目的：没人答就当没放行（不静默执行）。
    #[test]
    fn nobody_answering_stops_the_call() {
        let sources: Vec<String> =
            vec![crate::units::business::session_model::api::SOURCE_AGENT.to_string()];
        let req = ToolRequest {
            tool: crate::units::pure::tool_names::api::WRITE,
            sources: &sources,
            allowed: &[],
            loop_id: "asking",
            role: "solo",
        };
        let port = Answering::new(AskOutcome::NoAnswer);
        let verdict = Verdict::Ask {
            why: "要你点头".to_string(),
        };
        let out = gate(verdict, &req, "甲", Some(&port)).expect("不许放行");
        assert!(!out.ok);
        assert!(out.output.contains("没人点头"), "{}", out.output);
    }

    /// 目的：没有前端就不问、也不执行。
    #[test]
    fn with_no_frontend_the_call_never_runs() {
        let sources: Vec<String> =
            vec![crate::units::business::session_model::api::SOURCE_AGENT.to_string()];
        let req = ToolRequest {
            tool: crate::units::pure::tool_names::api::WRITE,
            sources: &sources,
            allowed: &[],
            loop_id: "asking",
            role: "solo",
        };
        let verdict = Verdict::Ask {
            why: "要你点头".to_string(),
        };
        let out = gate(verdict, &req, "甲", None).expect("不许放行");
        assert!(!out.ok);
        assert!(out.output.contains("没有可回答的前端"), "{}", out.output);
    }

    /// 目的：策略直接拒绝的动作不去问用户（问了也放行不了）。
    #[test]
    fn a_denied_policy_never_asks() {
        let sources: Vec<String> =
            vec![crate::units::business::session_model::api::SOURCE_AGENT.to_string()];
        let req = ToolRequest {
            tool: crate::units::pure::tool_names::api::WRITE,
            sources: &sources,
            allowed: &[],
            loop_id: "discuss",
            role: "discussant",
        };
        let port = Answering::new(AskOutcome::Chosen(OPT_ALLOW.to_string()));
        let out = gate(
            Verdict::Deny("这一段不给写".to_string()),
            &req,
            "甲",
            Some(&port),
        )
        .expect("不许放行");
        assert!(!out.ok);
        assert!(out.output.contains("这一段不给写"), "{}", out.output);
        assert!(port.seen.lock().expect("锁没坏").is_empty(), "不许问");
    }
}
