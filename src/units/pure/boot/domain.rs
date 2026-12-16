//! 目的：启动相**步骤表**的骨架——阶段顺序是声明式的，执行与报告是统一的。
//! 管：`Phase`（启动相一共有哪些阶段、先后顺序）、`Step`（一步的标识与要跑的事）、`run`（按表执行、如实收结论）。
//! 不管：每一步具体做什么（由入口装配好后作为闭包传进来）；输出与人读文案（由调用方给）。
//! 联动：入口 `main` 把启动事实与对账包成步骤；未来新增阶段只改这张表与对应步骤。

/// 目的：启动相的一个阶段——顺序即产品承诺的启动次序。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    /// 目的：终端先立：能力判定、启动页与 Ctrl+C 处理器。
    Terminal,
    /// 目的：项目内工具链与路径提示。
    Toolchains,
    /// 目的：产品根结论（视图盘 / 便携根等）。
    Root,
    /// 目的：工具链的日志落盘（信息与警告）。
    ToolchainLogs,
    /// 目的：围栏台账的启动对账。
    FenceLedger,
    /// 目的：长驻子进程账的启动对账。
    Processes,
    /// 目的：围栏能力如实告知。
    FenceCapability,
    /// 目的：装配：端口、单元与依赖线。
    Assembly,
    /// 目的：常驻服务启动。
    Residents,
    /// 目的：进入呈现层主循环。
    Cli,
}

/// 目的：启动相阶段的唯一顺序表——步骤表必须按它排列（子序列允许，跳跃与倒序不允许）。
pub const PHASES: &[Phase] = &[
    Phase::Terminal,
    Phase::Toolchains,
    Phase::Root,
    Phase::ToolchainLogs,
    Phase::FenceLedger,
    Phase::Processes,
    Phase::FenceCapability,
    Phase::Assembly,
    Phase::Residents,
    Phase::Cli,
];

/// 目的：一步跑完的如实结论。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Status {
    /// 目的：做完了（有没有输出由这一步自己决定）。
    Done,
    /// 目的：本机条件不具备，如实跳过。
    Skipped(String),
    /// 目的：失败了，但启动继续。
    Failed(String),
}

/// 目的：启动相的一步：属于哪个阶段、要跑什么。
pub struct Step<'a> {
    /// 目的：这一步属于哪个阶段。
    pub phase: Phase,
    /// 目的：稳定标识（日志与问题摘要用它点名）。
    pub id: &'static str,
    /// 目的：这一步要做的事。
    pub run: Box<dyn FnOnce() -> Status + 'a>,
}

impl<'a> Step<'a> {
    /// 目的：造一步。
    pub fn new(phase: Phase, id: &'static str, run: impl FnOnce() -> Status + 'a) -> Step<'a> {
        Step {
            phase,
            id,
            run: Box::new(run),
        }
    }
}

/// 目的：一次启动相执行的完整结论。
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Summary {
    /// 目的：逐步结论（按执行顺序）。
    pub results: Vec<(&'static str, Status)>,
    /// 目的：步骤表本身不合法时的说明（阶段倒序 / 跳跃）。
    pub order_error: Option<String>,
}

impl Summary {
    /// 目的：有没有失败或跳过（给启动相收尾的统一日志用）。
    pub fn has_problems(&self) -> bool {
        self.order_error.is_some()
            || self
                .results
                .iter()
                .any(|(_, s)| matches!(s, Status::Failed(_) | Status::Skipped(_)))
    }

    /// 目的：有没有真正失败或步骤表错误——跳过是正常结论，不算失败。
    pub fn has_failures(&self) -> bool {
        self.order_error.is_some()
            || self
                .results
                .iter()
                .any(|(_, s)| matches!(s, Status::Failed(_)))
    }

    /// 目的：失败与跳过的一行摘要（没有问题时为空）。
    pub fn problems(&self) -> String {
        let mut parts: Vec<String> = Vec::new();
        if let Some(err) = &self.order_error {
            parts.push(format!("步骤表不合法：{err}"));
        }
        for (id, status) in &self.results {
            match status {
                Status::Done => {}
                Status::Skipped(why) => parts.push(format!("{id} 跳过：{why}")),
                Status::Failed(why) => parts.push(format!("{id} 失败：{why}")),
            }
        }
        parts.join("；")
    }
}

/// 目的：按声明式阶段表执行步骤；单步失败只记结论、不打断启动。
pub fn run<'a>(steps: Vec<Step<'a>>) -> Summary {
    let mut summary = Summary::default();
    let mut last = 0usize;
    for step in steps {
        let Some(at) = PHASES.iter().position(|p| *p == step.phase) else {
            summary.order_error = Some(format!("{:?} 不在阶段表里", step.phase));
            break;
        };
        if at < last {
            summary.order_error = Some(format!("{:?} 排在了 {:?} 之后", step.phase, PHASES[last]));
            break;
        }
        last = at;
        let status = (step.run)();
        summary.results.push((step.id, status));
    }
    summary
}

/// 目的：带产物的启动步骤——装配这一步要把 `Booted` 与租约交给后面的步骤，不能只回一个结论。
pub struct StepWith<'a, C> {
    /// 目的：这一步属于哪个阶段。
    pub phase: Phase,
    /// 目的：稳定标识。
    pub id: &'static str,
    /// 目的：这一步要做的事（可以读写共享的启动上下文）。
    pub run: Box<dyn FnOnce(&mut C) -> Status + 'a>,
}

impl<'a, C> StepWith<'a, C> {
    /// 目的：造一个带上下文的步骤。
    pub fn new(phase: Phase, id: &'static str, run: impl FnOnce(&mut C) -> Status + 'a) -> Self {
        StepWith {
            phase,
            id,
            run: Box::new(run),
        }
    }
}

/// 目的：按阶段表执行带上下文的步骤；顺序与 `run` 同一判据，单步失败不打断。
pub fn run_with<'a, C>(ctx: &mut C, steps: Vec<StepWith<'a, C>>) -> Summary {
    let mut summary = Summary::default();
    let mut last = 0usize;
    for step in steps {
        let Some(at) = PHASES.iter().position(|p| *p == step.phase) else {
            summary.order_error = Some(format!("{:?} 不在阶段表里", step.phase));
            break;
        };
        if at < last {
            summary.order_error = Some(format!("{:?} 排在了 {:?} 之后", step.phase, PHASES[last]));
            break;
        }
        last = at;
        let status = (step.run)(ctx);
        summary.results.push((step.id, status));
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 目的：按传入顺序执行，结论按顺序记下。
    #[test]
    fn steps_run_in_order_and_record_status() {
        let steps = vec![
            Step::new(Phase::Toolchains, "a", || Status::Done),
            Step::new(Phase::Root, "b", || Status::Skipped("无根结论".into())),
            Step::new(Phase::FenceLedger, "c", || {
                Status::Failed("读台账失败".into())
            }),
        ];
        let summary = run(steps);
        assert_eq!(summary.results.len(), 3);
        assert_eq!(summary.results[0].0, "a");
        assert!(matches!(summary.results[1].1, Status::Skipped(_)));
        assert!(matches!(summary.results[2].1, Status::Failed(_)));
        assert!(summary.has_problems());
        assert!(summary.has_failures(), "失败要能被单独判出来");
        assert!(summary.problems().contains("c 失败"));
    }

    /// 目的：只有正常跳过时不算失败——启动收尾不能因此把它打成警告。
    #[test]
    fn skipped_only_is_not_a_failure() {
        let summary = run(vec![Step::new(Phase::Root, "root", || {
            Status::Skipped("无根结论".into())
        })]);
        assert!(summary.has_problems(), "摘要仍如实记这条跳过");
        assert!(!summary.has_failures(), "跳过不等于失败");
    }

    /// 目的：阶段倒序是程序错误，执行在发现处停下并如实报出来。
    #[test]
    fn out_of_order_steps_are_reported_and_stop_the_run() {
        let steps = vec![
            Step::new(Phase::Root, "root", || Status::Done),
            Step::new(Phase::Toolchains, "toolchains", || Status::Done),
        ];
        let summary = run(steps);
        assert!(summary.order_error.is_some(), "倒序必须报出来");
        assert_eq!(summary.results.len(), 1, "发现倒序后不再执行");
    }

    /// 目的：单步失败不打断后面的步骤（启动相要尽量把能做的做完）。
    #[test]
    fn a_failed_step_does_not_abort_the_rest() {
        let steps = vec![
            Step::new(Phase::Toolchains, "a", || Status::Failed("x".into())),
            Step::new(Phase::Root, "b", || Status::Done),
        ];
        let summary = run(steps);
        assert_eq!(summary.results.len(), 2);
        assert!(summary.order_error.is_none());
    }
}
