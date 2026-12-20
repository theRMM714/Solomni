//! 目的：生成的长步骤：各自在自己的工作线程上跑，核心队列只占「取 / 交」两步。
//! 管：每条循环自己的线程与收尾；脱离调用方的点火器也在这里。
//! 不管：命令分发、会话装配、呈现层（宿主）。线程名与错误文案是对外可见的运行时事实，不进不出。
//! 联动：`turn::api::TurnHost`（宿主的队列与状态入口）、`service/{turn,store}`（推进规则）、docs/presentation/contracts.md

mod compact;
mod single;

pub(crate) use compact::compact;
pub(crate) use single::{node_generation, single_generation};

use crate::units::business::turn::turn::api::{Output, TurnHost};

/// 目的：起一轮**脱离调用方**的节点执行：核心注入任务 + 不等它跑完。 完成后由叫醒逻辑推进父会话——所以这里只是"点火"。
pub(crate) fn spawn_detached_node<H: TurnHost>(host: &H, sid: &str, objective: &str) {
    let me = host.clone();
    let (sid, objective) = (sid.to_string(), objective.to_string());
    let _ = std::thread::Builder::new()
        .name("solomni-node".to_string())
        .spawn(move || {
            if let Err(error) = node_generation(&me, &sid, &objective) {
                super::multi::multi_node_failed(&me, &sid, &error);
            }
        });
}

/// 目的：起一轮**脱离调用方**的"继续"（恢复被暂停的单 agent 会话用）：不等它跑完。 与"派活"的区别：不注入新任务，接着上一次的断点走。
pub(crate) fn spawn_detached_continue<H: TurnHost>(host: &H, sid: &str) {
    let me = host.clone();
    let sid = sid.to_string();
    let _ = std::thread::Builder::new()
        .name("solomni-resume".to_string())
        .spawn(move || {
            let _ = single_generation(&me, &sid, None, Output::Stream);
        });
}

/// 目的：起一次**脱离调用方**的代理回合（子会话停下后叫醒代理用）：不等它跑完。 代理那边是一轮普通单 agent 生成；它自己决定继续观察、追问、返工还是收敛。
pub(crate) fn spawn_detached_proxy<H: TurnHost>(host: &H, sid: &str) {
    let me = host.clone();
    let sid = sid.to_string();
    let _ = std::thread::Builder::new()
        .name("solomni-proxy".to_string())
        .spawn(move || {
            let _ = single_generation(&me, &sid, None, Output::Stream);
        });
}
