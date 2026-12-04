//! 目的：执行入口与虚拟机档的测试脚手架——逐成员跑一遍、按档位起执行。
//! 管：`ExecLike` 的共享入口、`run_execution`、`vm_spec` 的档选型。
//! 不管：通道（`chat.rs`）、进程 runner（`runners.rs`）。
//! 联动：`src/units/session/service/engine/round.rs` 的 `converse_with` 与 `src/units/business/vm/api.rs`。

use super::*;

/// 目的：测试用的"逐成员跑一遍"：内部走**共享的 converse_with**（工具循环本身仍在生产里， 只是执行阶段的入口从平铺的 Execution::run 换成了链驱动）。
pub(crate) struct ExecLike {
    pub reports: BTreeMap<String, String>,
    pub traces: BTreeMap<String, Vec<crate::units::business::transcript::api::ToolCallView>>,
    /// 目的：每个成员的各回复原文（每条回复一份）。
    pub raws: BTreeMap<String, Vec<String>>,
}

/// 目的：执行入口的两种对象：成员本身（不带工具面）或测试用的一席（成员 + 工具环境）。
pub(crate) trait Seat {
    fn parts_mut(
        &mut self,
    ) -> (
        &mut crate::units::business::collab::service::discussion::Member,
        Option<&mut MemberTools>,
    );
}

impl Seat for crate::units::business::collab::service::discussion::Member {
    fn parts_mut(
        &mut self,
    ) -> (
        &mut crate::units::business::collab::service::discussion::Member,
        Option<&mut MemberTools>,
    ) {
        (self, None)
    }
}

impl Seat for WithTools {
    fn parts_mut(
        &mut self,
    ) -> (
        &mut crate::units::business::collab::service::discussion::Member,
        Option<&mut MemberTools>,
    ) {
        (&mut self.member, self.tools.as_mut())
    }
}

pub(crate) fn run_execution<S: Seat>(
    members: &mut [S],
    tasks: &str,
    prompt: &dyn Prompt,
) -> ExecLike {
    let mut out = ExecLike {
        reports: BTreeMap::new(),
        traces: BTreeMap::new(),
        raws: BTreeMap::new(),
    };
    for m in members.iter_mut() {
        let (member, tools) = m.parts_mut();
        if !member.present {
            continue;
        }
        let identity = member.params.identity(prompt, member.mode);
        let id = member.id.clone();
        let user = prompt.render(
            Segment::ExecuteUser,
            &[("tasks", tasks.to_string()), ("rework", String::new())],
        );
        let mut views = Vec::new();
        let mut noop = |_c: crate::units::business::llm::api::Chunk| true;
        let mut sink = |_e: crate::units::business::transcript::api::SessionEvent| {};
        let cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let rounds = crate::units::business::agentloop::engine::round::converse_with(
            member.chat.as_mut().expect("测试通道").as_mut(),
            tools,
            &identity,
            vec![crate::units::business::llm::api::Msg::user(user)],
            Default::default(),
            0,
            &id,
            &cancel,
            &mut noop,
            &mut |v: &crate::units::business::transcript::api::ToolCallView| views.push(v.clone()),
            &mut |_r: &crate::units::business::agentloop::engine::round::Round,
                  _s: &mut dyn FnMut(crate::units::business::transcript::api::SessionEvent)| {},
            &mut sink,
            // 不接工具层提问：默认路径就是"没有可回答的前端 = fail-closed 拒绝"。
            None,
            &[],
            false,
        );
        let text = rounds.last().map(|r| r.text.clone()).unwrap_or_default();
        out.reports.insert(id.clone(), text);
        out.traces.insert(id.clone(), views);
        out.raws.insert(
            id,
            rounds
                .iter()
                .map(|r| r.raw.clone())
                .filter(|r| !r.is_empty())
                .collect(),
        );
    }
    out
}

/// 目的：把一份派生选型折回会话 meta 的两个字段（声明 + 派生的侧与虚拟根）。
/// 约束：只给夹具用——生产里 meta 的这两个字段由 `work` 按策略解析后落盘。
pub(crate) fn sandbox_of(
    spec: &TargetSpec,
) -> (
    crate::units::business::sandbox::api::SandboxDecl,
    crate::units::business::sandbox::api::SandboxFacts,
) {
    use crate::units::business::sandbox::api::{SandboxDecl, SandboxFacts, VM_POLICY};
    let mut decl = if spec.side == Side::Guest {
        SandboxDecl::of(VM_POLICY)
    } else {
        SandboxDecl::host()
    };
    decl.pins = spec.pins.clone();
    if spec.side == Side::Guest
        && let Some(g) = spec.guest.as_deref()
    {
        decl.params = serde_json::json!({ "guest": g });
    }
    let facts = match spec.guest.as_deref() {
        Some(g) if spec.side == Side::Guest => SandboxFacts::guest(g),
        _ => SandboxFacts::host(),
    };
    (decl, facts)
}

/// 目的：按「哪一侧 + 虚拟根名」造一份执行环境声明（夹具里替代已删的 tier / guest 两格）。
pub(crate) fn decl_of(
    side: Side,
    guest: Option<&str>,
) -> crate::units::business::sandbox::api::SandboxDecl {
    let spec = TargetSpec {
        side,
        guest: guest.map(str::to_string),
        pins: BTreeMap::new(),
    };
    sandbox_of(&spec).0
}

/// 目的：无沙箱的执行环境声明（已确认风险）：这一档只能配不版本控制的工作台，见 `work` 的创建判定。
pub(crate) fn none_decl() -> crate::units::business::sandbox::api::SandboxDecl {
    crate::units::business::sandbox::api::SandboxDecl {
        policy: crate::units::business::sandbox::api::NONE_POLICY.to_string(),
        params: serde_json::Value::Null,
        pins: BTreeMap::new(),
        acknowledge: true,
    }
}

/// 目的：虚拟机档选型：基础根 + 不联网（定版留空 = 让库自己决定；多版本时报歧义）。
pub(crate) fn vm_spec() -> TargetSpec {
    TargetSpec {
        side: Side::Guest,
        guest: Some(crate::tests::test_guest("vm-spec")),
        pins: BTreeMap::new(),
    }
}
