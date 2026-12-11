//! 目的：围栏的机器级一次性预授（--setup fence 与首次授权后的自动那一趟共用）。
//! 管：把落点清单交给 kernel 的 confine::machine_ensure 并逐条交出进度；预授后退役旧的全应用包授权。
//! 不管：落点怎么选（kernel 的 confine/windows/machine.rs）、ACE 怎么写（acl.rs）。
//! 联动：setup 的模式分派；entry 的启动对账调 missing / ensure。

use crate::units::pure::layout::api as layout;
use std::path::Path;

/// 目的：一次性预授：没能力就如实说缺口（不算失败），有能力就逐条写并退役旧授权。
pub(crate) fn grant(root: &Path, on_line: &mut dyn FnMut(&str)) -> Result<(), String> {
    if !crate::kernel::api::platform::HAS_EXTERNAL_ACL_STEP {
        on_line("本平台没有机器级 ACL 预授（已登记缺口）：围栏的权限模型不写 ACL");
        return Ok(());
    }
    let state = layout::state(root);
    on_line("围栏机器级预授：只需成功一次；之后新会话不再重写这批 ACL");
    ensure(root, &state, on_line)?;
    on_line("围栏机器级预授完成");
    // 能力 SID 已就位才撤旧授权：不留读不到的窗口。
    crate::kernel::detail::confine::retire_legacy_machine_grants(&state, &mut |line| on_line(line))
}

/// 目的：把机器级落点一次授好（进度逐条经 on_line）。
pub(crate) fn ensure(
    root: &Path,
    state: &Path,
    on_line: &mut dyn FnMut(&str),
) -> Result<(), String> {
    crate::kernel::detail::confine::machine_ensure(root, state, &trusted_roots(root), on_line)
}

/// 目的：机器级预授的可信基座清单——由**用户态**按产品盘面算出，内核只按清单授权。
fn trusted_roots(root: &Path) -> Vec<(String, std::path::PathBuf)> {
    vec![
        ("工具链只读（递归）".to_string(), root.join(".tools")),
        (
            "运行包只读（递归）".to_string(),
            crate::units::pure::layout::api::runtimes(root),
        ),
        (
            "模块代码只读（递归）".to_string(),
            crate::units::pure::layout::api::modules_src(root),
        ),
    ]
}

/// 目的：还缺哪些机器级落点（只读；空 = 已就绪）。
pub(crate) fn missing(root: &Path) -> Result<Vec<String>, String> {
    crate::kernel::detail::confine::machine_missing(root, &trusted_roots(root))
}
