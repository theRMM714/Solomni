//! 目的：`service` 的 Windows 后端——常驻服务拉起前的容器围栏准备。
//! 管：写 ACL 授权、未授权只提示一次、机制自检失败时 fail-closed。
//! 不管：管道、按行收发与进程账（在门面）；围栏策略。
//! 联动：由 `crates/kernel/src/kernel/detail/service.rs` 按平台选中；围栏机制在 `confine`。

use super::*;
use crate::kernel::contracts::note::{Note, codes};
use crate::kernel::domain::render::render;
use crate::kernel::ports::Log;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

/// 目的：Windows 侧需要随会话宿主一起持有的状态。
pub(super) struct State {
    root: PathBuf,
    dir: PathBuf,
    write_allowed: Arc<AtomicBool>,
    disclosed: Arc<AtomicBool>,
}

impl State {
    /// 目的：保存组合根注入的产品私有区与写权限开关。
    pub(super) fn new(root: PathBuf, dir: PathBuf, write_allowed: Arc<AtomicBool>) -> State {
        State {
            root,
            dir,
            write_allowed,
            disclosed: Arc::new(AtomicBool::new(false)),
        }
    }
}

/// 目的：拉起常驻服务前先准备容器围栏；必要落点授不上时 fail-closed。
/// 约束：无沙箱（系统任务）直接放行，不写 ACL、不建 profile，也不做机制自检。
pub(super) fn prepare(
    state: &State,
    spec: &ServiceSpec,
    log: &(dyn Log + Send + Sync),
) -> Result<(bool, Option<PathBuf>), String> {
    // 常驻服务是系统任务，固定「无沙箱」：与 process 后端对齐，不碰本机权限。
    // 否则每次启动都会对模块目录与 userdata 重写 ACL，还会多跑一次机制自检。
    if spec.policy.unfenced {
        return Ok((false, Some(state.root.clone())));
    }
    let mut prepared = false;
    if state.write_allowed.load(Ordering::Relaxed) {
        let prep = crate::kernel::detail::confine::windows::prepare_fence(
            &spec.fence,
            &spec.command,
            &state.root,
            &state.dir,
            log,
        );
        // 可选落点授不上只记事实（不牵动这次拉起）。
        for n in &prep.notes {
            log.info(
                "fence::windows",
                &render(
                    &Note::info(codes::FENCE_MECH_OPTIONAL_NOTE)
                        .arg("note", crate::kernel::domain::render::blocked(n)),
                ),
            );
        }
        if prep.ok() {
            prepared = true;
        } else if let Some(blocked) = &prep.blocked {
            return Err(render(
                &Note::error(codes::FENCE_MECH_SERVICE_BLOCKED)
                    .arg("detail", crate::kernel::domain::render::blocked(blocked)),
            ));
        }
    } else if !state.disclosed.swap(true, Ordering::Relaxed) {
        log.warn(
            "fence::windows",
            &render(&Note::warning(codes::FENCE_MECH_UNAUTHORIZED_SERVICE)),
        );
    }
    if !prepared
        && let Some(outcome) = crate::kernel::detail::process::refuse_when_broken(
            crate::kernel::detail::confine::verify(&spec.fence, &spec.command),
            log,
        )
    {
        // 启动失败只留一句话：说明在目录里，源语言渲染（界面语言迁移见 tests/gaps.yaml 的 P1 缺口）。
        return Err(crate::kernel::domain::render::render_receipt(
            &outcome.output,
            &outcome.notes,
        ));
    }
    Ok((prepared, Some(state.root.clone())))
}

#[cfg(test)]
mod tests {
    use super::{State, prepare};
    use crate::kernel::contracts::fence::{FencePlan, FenceRunPolicy};
    use crate::kernel::ports::ServiceSpec;
    use std::sync::Arc;
    use std::sync::atomic::AtomicBool;

    /// 目的：无沙箱的常驻服务不应碰本机 ACL，也不应因围栏准备失败而起不来。
    /// 夹具：根指向普通文件——旧实现若真去准备围栏，会在建台账时失败；回归不会留下 profile 或 ACE。
    #[test]
    fn an_unfenced_service_does_not_prepare_the_fence() {
        let base = std::env::temp_dir().join(format!(
            "solomni-session-unfenced-{}-{}",
            std::process::id(),
            line!()
        ));
        let _ = std::fs::remove_file(&base);
        std::fs::write(&base, b"not a directory").expect("写测试夹具");
        let state = State::new(
            base.clone(),
            crate::kernel::layout_fixture::state(&base),
            Arc::new(AtomicBool::new(true)),
        );
        let spec = ServiceSpec {
            fence: FencePlan {
                tag: "test".to_string(),
                lease: String::new(),
                cwd: base.clone(),
                net: crate::kernel::contracts::fence::NetPolicy::Off,
                home: base.clone(),
                grants: vec![crate::kernel::contracts::fence::Grant::trusted_read_tree(
                    base.clone(),
                )],
            },
            policy: FenceRunPolicy {
                unfenced: true,
                ..Default::default()
            },
            command: "cmd".to_string(),
            env: Vec::new(),
            path: None,
        };
        let (prepared, home) =
            prepare(&state, &spec, &crate::kernel::ports::NoopLog).expect("无沙箱服务不应准备围栏");
        assert!(!prepared);
        assert_eq!(home.as_deref(), Some(base.as_path()));
        std::fs::remove_file(&base).ok();
    }
}
