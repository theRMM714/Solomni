//! 目的：围栏机制验证、授权预写与运行期环境白名单探针（隐藏模式 --fence-env / --fence-verify / --fence-prepare）。
//! 管：守门协议 JSON 的解析、命令取法与三态结论打印。
//! 不管：围栏安装与平台差异（在 kernel::detail::confine）；用户帮助。
//! 联动：由 main 在对应分支调用；入参是守门进程那份 JSON。

/// 目的：按 KEY=VALUE 逐行打出运行期给工具进程的环境白名单（入参 = 守门进程那份 JSON，`--` 之后是命令）。
pub fn print_fence_env(args: &[String], flag: usize) -> i32 {
    let raw = args.get(flag + 1).cloned().unwrap_or_default();
    let command = command_after_separator(args);
    match crate::kernel::detail::confine::FenceJob::from_json(&raw) {
        Ok(job) => {
            for (k, v) in crate::kernel::detail::confine::fence_env(&job.plan, &command) {
                println!("{}={}", k.to_string_lossy(), v.to_string_lossy());
            }
            0
        }
        Err(e) => {
            eprintln!("[围栏] {}", e);
            crate::kernel::detail::confine::FENCE_FAILED
        }
    }
}

/// 目的：`--fence-prepare`：把这份计划要的本机围栏授权写进本机，**不执行命令**——
///   真实会话里由外层工具进程做的是同一件事，这个入口让「授权」与「执行」能分两步验。
/// 返回：0 = 必要落点全授上（或本平台不需要写）；111 = 授不上（原因已逐条打到 stderr）。
pub fn fence_prepare(args: &[String], flag: usize) -> i32 {
    let raw = args.get(flag + 1).cloned().unwrap_or_default();
    let command = command_after_separator(args);
    match crate::kernel::detail::confine::FenceJob::from_json(&raw) {
        Ok(job) => crate::kernel::detail::confine::prep::prepare_entry(&job, &command),
        Err(e) => {
            eprintln!("[围栏] {}", e);
            crate::kernel::detail::confine::FENCE_FAILED
        }
    }
}

/// 目的：命令行里 `--` 之后的命令（守门进程与两个探针入口共用同一份取法：少一处就不一致）。
fn command_after_separator(args: &[String]) -> String {
    args.iter()
        .position(|a| a == "--")
        .and_then(|j| args.get(j + 1))
        .cloned()
        .unwrap_or_default()
}

/// 目的：只做机制验证，如实报三态（enforced / env-unavailable / broken），恒退出 0——
///   判定归调用方（探针按性质决定 env-skip 还是失败）。入参 = 守门进程那份 JSON，`--` 之后是命令。
pub fn fence_verify(args: &[String], flag: usize) -> i32 {
    let raw = args.get(flag + 1).cloned().unwrap_or_default();
    let command = command_after_separator(args);
    let job = match crate::kernel::detail::confine::FenceJob::from_json(&raw) {
        Ok(j) => j,
        Err(e) => {
            eprintln!("[围栏] {}", e);
            return crate::kernel::detail::confine::FENCE_FAILED;
        }
    };
    match crate::kernel::detail::confine::verify(&job.plan, &command) {
        crate::kernel::detail::confine::FenceVerdict::Enforced => {
            println!("enforced");
            0
        }
        crate::kernel::detail::confine::FenceVerdict::EnvUnavailable(note) => {
            println!(
                "env-unavailable {}",
                crate::units::business::i18n::api::render(
                    crate::units::business::i18n::api::Lang::source(),
                    &note
                )
            );
            0
        }
        crate::kernel::detail::confine::FenceVerdict::Broken(note) => {
            println!(
                "broken {}",
                crate::units::business::i18n::api::render(
                    crate::units::business::i18n::api::Lang::source(),
                    &note
                )
            );
            0
        }
    }
}
