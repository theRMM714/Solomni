//! 目的：守门进程 → 父进程的结构化回报协议与两侧端点——一条事件一行 JSON，与工具进程的输出流物理分离。
//! 管：事件的线上形状（`v` 版本 + `e` 事件名 + 该事件的字段）、宽容读法（不认识就跳过）、守门进程侧的写入口（`Sink`）与父进程侧的读入口（`Channel`）。
//! 不管：事件怎么翻成回执说明（在 `src/kernel/detail/process.rs`）；文案（`locales/`）；围栏机制本身与通道载体（各平台后端，与 `src/kernel/detail/confine/report/` 下的两个载体）。
//! 联动：`src/kernel/detail/confine/job.rs` 把 `Sink` 交给平台后端；`src/kernel/detail/process.rs` 建 `Channel`、读事件、出说明。
//!   通道不经过工具进程：Unix 走固定 fd 3（工具进程 close-on-exec 拿不到），Windows 走父进程建的回报文件
//!   （守门进程以「只许别人读」的方式持有，工具进程写不进去）。拿不到事件（通道没建起来、守门进程早死）
//!   就是未知，父进程不据此编造结论。

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;
#[cfg(not(windows))]
mod unix;
#[cfg(not(windows))]
use unix as platform;

use serde_json::{Value, json};

/// 目的：通道协议版本——父进程只认这一版；对不上就按「没有事件」处理（未知即未知，不猜）。
/// 约束：改事件字段是加版本，不是悄悄改；读的一侧必须忽略不认识的成员、缺项与事件。
pub(crate) const VERSION: u64 = 1;

/// 目的：一块围栏——事件里只说这个闭集里的稳定 id，不说人话。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Piece {
    /// 文件系统可达范围。
    Fs,
    /// 出站网络。
    Net,
    /// 进程树。
    Tree,
}

impl Piece {
    /// 目的：协议里的稳定 id（回执码与测试都按它断言）。
    pub fn id(self) -> &'static str {
        match self {
            Piece::Fs => "fs",
            Piece::Net => "net",
            Piece::Tree => "tree",
        }
    }

    /// 目的：从协议 id 还原（不认识就是 None：前向兼容，不猜）。
    fn parse(id: &str) -> Option<Piece> {
        [Piece::Fs, Piece::Net, Piece::Tree]
            .into_iter()
            .find(|piece| piece.id() == id)
    }
}

/// 目的：为什么没生效——机制词汇的闭集（日志与探针按它判定「本机不允许」还是「我们写错了」）。
/// 约束：只放稳定 id，不放 OS 原话；OS 原话只在 --fence-verify 那条探针通道上出现。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Cause {
    /// 本机环境不提供这套机制（老内核、没有私有 ABI）：如实降级，不是我们的错。
    Unavailable,
    /// 自检已过、规则却被内核拒——我们写错了。
    RulesRejected,
    /// 自检已过、profile 却被拒——我们写错了。
    ProfileRejected,
    /// 本环境建不出容器身份（Windows）：环境结论。
    EnvBlocked,
    /// 本平台没有回环中继：按次要求不能落成，拒绝执行。
    NoRelay,
    /// 自检已过、装的时候却失败了，且不属于上面几类：我们自己的步骤写错了。
    Broken,
}

impl Cause {
    /// 目的：协议里的稳定 id。
    pub fn id(self) -> &'static str {
        match self {
            Cause::Unavailable => "unavailable",
            Cause::RulesRejected => "rules-rejected",
            Cause::ProfileRejected => "profile-rejected",
            Cause::EnvBlocked => "env-blocked",
            Cause::NoRelay => "no-relay",
            Cause::Broken => "broken",
        }
    }

    /// 目的：从协议 id 还原（不认识就是 None：前向兼容，不猜）。
    fn parse(id: &str) -> Option<Cause> {
        [
            Cause::Unavailable,
            Cause::RulesRejected,
            Cause::ProfileRejected,
            Cause::EnvBlocked,
            Cause::NoRelay,
            Cause::Broken,
        ]
        .into_iter()
        .find(|cause| cause.id() == id)
    }
}

/// 目的：守门进程对本次执行说的一条结构化事实。
/// 约束：`Exec` 是「命令真的被执行过」的唯一凭据——工具自己退出 111 与守门进程拒绝执行靠它区分；
///   `Enforced` 是「本次要求的围栏真的都装上了」的唯一凭据，正向边界声明（`fence.scope`）只认它。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Event {
    /// 这块围栏没装上，按如实降级继续执行。
    Degraded { piece: Piece, cause: Cause },
    /// 按本次执行的围栏要求拒绝执行（工具进程没有起，命令未执行）。
    Refused { piece: Piece, cause: Cause },
    /// 这次要求的围栏都装上了（没有降级、没有拒绝）。
    Enforced,
    /// 围栏装好后真的起了工具进程。
    Exec,
}

impl Event {
    /// 目的：一条事件在通道里的一行（换行由写入侧补）。
    fn line(&self) -> String {
        let value = match self {
            Event::Degraded { piece, cause } => {
                json!({"v": VERSION, "e": "degraded", "piece": piece.id(), "cause": cause.id()})
            }
            Event::Refused { piece, cause } => {
                json!({"v": VERSION, "e": "refused", "piece": piece.id(), "cause": cause.id()})
            }
            Event::Enforced => json!({"v": VERSION, "e": "enforced"}),
            Event::Exec => json!({"v": VERSION, "e": "exec"}),
        };
        value.to_string()
    }
}

/// 目的：把一段通道文本解析成事件序列——坏行、版本不符、缺项、不认识的事件一律跳过（前向兼容）。
pub(crate) fn parse(text: &str) -> Vec<Event> {
    text.lines()
        .filter_map(|raw| {
            let raw = raw.trim();
            if raw.is_empty() {
                return None;
            }
            let value: Value = serde_json::from_str(raw).ok()?;
            if value.get("v")?.as_u64()? != VERSION {
                return None;
            }
            let piece = value
                .get("piece")
                .and_then(Value::as_str)
                .and_then(Piece::parse);
            let cause = value
                .get("cause")
                .and_then(Value::as_str)
                .and_then(Cause::parse);
            match value.get("e")?.as_str()? {
                "degraded" => Some(Event::Degraded {
                    piece: piece?,
                    cause: cause?,
                }),
                "refused" => Some(Event::Refused {
                    piece: piece?,
                    cause: cause?,
                }),
                "enforced" => Some(Event::Enforced),
                "exec" => Some(Event::Exec),
                _ => None,
            }
        })
        .collect()
}

/// 目的：守门进程侧的写入口——只写不读，写不进去就算了（不抛错、不改变本次执行）。
pub(crate) struct Sink {
    /// 目的：写端只在这一趟执行的主线程里用；emit 拿的是 &self，所以用 RefCell 让写操作可变。
    out: std::cell::RefCell<Option<Box<dyn std::io::Write + Send>>>,
}

impl Sink {
    /// 目的：在守门进程里接上通道——载体按平台在 `report/unix.rs` 与 `report/windows.rs`；两者都先认计划里点名的回报文件。
    /// 约束：接不上就是空的（本次执行照跑，父进程按「未知」处理）；接上之后工具进程也拿不到它。
    ///   计划里点名了路径时按路径落笔（探针与跨平台测试走的这条：那里没有父进程替你接 fd）。
    pub fn attach(report: Option<&str>) -> Sink {
        Sink {
            out: std::cell::RefCell::new(platform::open_writer(report)),
        }
    }

    /// 目的：写一行事件；写入失败不影响本次执行（通道是旁路，不是前置条件）。
    fn emit(&self, event: Event) {
        use std::io::Write;
        let mut slot = self.out.borrow_mut();
        let Some(out) = slot.as_mut() else {
            return;
        };
        let _ = writeln!(out, "{}", event.line());
        let _ = out.flush();
    }

    /// 目的：这块围栏没装上，按如实降级继续执行。
    pub fn degraded(&self, piece: Piece, cause: Cause) {
        self.emit(Event::Degraded { piece, cause });
    }

    /// 目的：按本次执行的围栏要求拒绝执行（命令没有起）。
    pub fn refused(&self, piece: Piece, cause: Cause) {
        self.emit(Event::Refused { piece, cause });
    }

    /// 目的：这次要求的围栏都装上了——正向边界声明（`fence.scope`）的凭据。
    pub fn enforced(&self) {
        self.emit(Event::Enforced);
    }

    /// 目的：工具进程已经起来（围栏装完之后）——「命令执行过」的凭据。
    pub fn exec(&self) {
        self.emit(Event::Exec);
    }
}

pub(crate) use platform::Channel;

#[cfg(test)]
mod tests {
    use super::*;

    /// 目的：每种事件写成一行、读回来还是它自己（写读两侧的形状不许各说各话）。
    #[test]
    fn events_round_trip_through_one_line_each() {
        let cases = [
            Event::Degraded {
                piece: Piece::Fs,
                cause: Cause::Unavailable,
            },
            Event::Degraded {
                piece: Piece::Net,
                cause: Cause::RulesRejected,
            },
            Event::Refused {
                piece: Piece::Tree,
                cause: Cause::Broken,
            },
            Event::Exec,
        ];
        for event in cases {
            let text = format!("{}\n", event.line());
            assert_eq!(text.lines().count(), 1, "一条事件就是一行");
            assert_eq!(parse(&text), vec![event]);
        }
    }

    /// 目的：坏行、版本不符、不认识的事件、缺字段的行都跳过——认不出来的不当成事实。
    #[test]
    fn reader_ignores_what_it_does_not_understand() {
        let text = [
            "不是 JSON",
            "{\"v\":2,\"e\":\"exec\"}",
            "{\"v\":1,\"e\":\"scope\",\"read\":[],\"write\":[]}",
            "{\"v\":1,\"e\":\"degraded\",\"piece\":\"fs\"}",
            "{\"v\":1,\"e\":\"degraded\",\"piece\":\"disk\",\"cause\":\"unavailable\"}",
            "{\"v\":1,\"e\":\"exec\"}",
            "",
        ]
        .join("\n");
        assert_eq!(parse(&text), vec![Event::Exec]);
    }

    /// 目的：没有通道时写入是空操作——通道是旁路，接不上不许影响本次执行。
    #[test]
    fn sink_without_channel_says_nothing() {
        let sink = Sink::attach(None);
        sink.exec();
        sink.degraded(Piece::Fs, Cause::Unavailable);
    }

    /// 目的：计划里点名的回报文件可用（探针与跨平台测试走的这条通道）。
    #[cfg(unix)]
    #[test]
    fn sink_writes_to_the_named_report_file() {
        let path = crate::kernel::detail::io::env::temp_dir().join(format!(
            "solomni-fence-report-test-{}-{}.jsonl",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0)
        ));
        std::fs::write(&path, "").expect("建得起临时回报文件");
        let sink = Sink::attach(Some(&path.to_string_lossy()));
        sink.degraded(Piece::Net, Cause::NoRelay);
        sink.exec();
        let text = std::fs::read_to_string(&path).expect("读得回回报文件");
        let _ = std::fs::remove_file(&path);
        assert_eq!(
            parse(&text),
            vec![
                Event::Degraded {
                    piece: Piece::Net,
                    cause: Cause::NoRelay,
                },
                Event::Exec,
            ]
        );
    }
}
