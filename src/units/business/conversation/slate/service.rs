//! 目的：拟名单的用例实现——请核心报一份名单，按登记处与工作区核验，再按模式收束。
//! 管：一次模型调用与只读核实回路的驱动；picks 载荷的解析与逐条核验。
//! 不管：提示词文案（在提示词册）；模式收束的纯规则（domain/proposal.rs）；前置判据提示（归调用方）。
//! 联动：协议只有这一处——两个调用方（推荐 / 代拟）走同一条 slate 工具载荷；入口 slate::api::propose。

use crate::units::business::agentloop::api::core_operation;
use crate::units::business::catalog::registry::api::{model_listing, resolve_picks};
use crate::units::business::conversation::slate::api::{Mode, Parties, Pick, Proposal, Request};
use crate::units::business::conversation::slate::domain::proposal::collapse;
use crate::units::business::llm::api::Msg;
use crate::units::business::prompt::api::Segment;
use crate::units::business::transcript::api::SessionEvent;
use crate::units::pure::registry_model::api::RosterPick;

/// 目的：拟一份可直接开工的名单——让核心按需求提候选，再按登记处与工作区现状核验。
/// 约束：登记处有没有模型、核心默认设没设由调用方提示（怎么修），与名单合法性无关；
///   空登记处会让每个组装项因「模型不存在」被逐条拒收。
pub fn propose(
    parties: &Parties<'_>,
    req: &mut Request<'_>,
    cancel: Option<&std::sync::Arc<std::sync::atomic::AtomicBool>>,
    sink: &mut dyn FnMut(SessionEvent),
) -> Result<Proposal, String> {
    // 形态描述文案在提示词册里（代码不硬编码给模型的说明）。
    let mode_text = match req.mode {
        Mode::Single => parties.prompt.text(Segment::SlateModeSingle).to_string(),
        Mode::Collab => parties.prompt.text(Segment::SlateModeCollab).to_string(),
    };
    let user = parties.prompt.render(
        Segment::SlateUser,
        &[
            ("mode", mode_text),
            (
                "agents",
                crate::units::pure::registry_model::api::listing(parties.agents),
            ),
            (
                "modules",
                crate::units::business::catalog::modules::api::listing(parties.roster),
            ),
            ("models", model_listing(parties.models)),
            ("task", req.task.to_string()),
        ],
    );
    // 核心操作走工具调用：名单由 slate 工具承载（推荐与代拟共用的那一条协议）。
    // 核实回路是**一次性**入口：先取出来再交出去，免得从 `&mut Request` 里再借一层（端口对象不协变）。
    let verify = req.verify.take();
    let payload = core_operation(
        parties.tools,
        crate::units::business::agentloop::api::SLATE,
        req.tool_mode,
        req.chat,
        &[
            Msg::system(parties.prompt.text(Segment::SlateSystem).to_string()),
            Msg::user(user),
        ],
        req.opts.clone(),
        cancel,
        verify,
        sink,
    )?;
    // 载荷里就是名单**数组**本身（工具参数 picks 的值）。
    let parsed: Vec<RosterPick> = payload
        .get("picks")
        .cloned()
        .and_then(|v| serde_json::from_value(v).ok())
        .ok_or_else(|| {
            format!(
                "拟名单的载荷没有 picks 数组：{}",
                payload.to_string().chars().take(200).collect::<String>()
            )
        })?;
    // 逐条核验（存在性、模型真实、整份名单内模块不重复）；拒收项交回调用方如实告知。
    let (picks, rejected) = resolve_picks(parsed, parties.agents, parties.roster, parties.models);
    let picks: Vec<Pick> = picks
        .into_iter()
        .map(|(agent, why)| Pick { agent, why })
        .collect();
    Ok(Proposal {
        picks: collapse(picks, req.mode),
        rejected,
    })
}
