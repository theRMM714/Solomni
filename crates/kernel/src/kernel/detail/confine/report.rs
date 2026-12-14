//! 目的：守门进程 → 父进程的结构化回报协议与两侧端点——一条事件一行 JSON，与工具进程的输出流物理分离。
//! 管：事件的线上形状（`v` 版本 + `e` 事件名 + 该事件的字段）、宽容读法（不认识就跳过）、守门进程侧的写入口（`Sink`）与父进程侧的读入口（`Channel`）。
//! 不管：事件怎么翻成回执说明（在 `crates/kernel/src/kernel/detail/process.rs`）；文案（`locales/`）；围栏机制本身与通道载体（各平台后端，与 `crates/kernel/src/kernel/detail/confine/report/` 下的两个载体）。
//! 联动：`crates/kernel/src/kernel/detail/confine/job.rs` 把 `Sink` 交给平台后端；`crates/kernel/src/kernel/detail/process.rs` 建 `Channel`、读事件、出说明。
//!   通道不经过工具进程：Unix 走父进程 dup2 过去的固定 fd（工具进程 close-on-exec 拿不到），Windows 走父进程建的回报文件
//!   （守门进程以「只许别人读」的方式持有，工具进程写不进去）。通道由作业里的 `channel` 字段点名，
//!   **没点名就是没有通道**：守门侧不得因为某个 fd 号可用来就接手，那是别人的 fd。拿不到事件（通道没建起来、
//!   守门进程早死）就是未知，父进程不据此编造结论。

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
    /// 本机落不出回环中继（没有容器面，或建不出网络命名空间）：按次要求不能落成，拒绝执行。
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
    /// 目的：在守门进程里接上通道——载体按平台在 `report/unix.rs` 与 `report/windows.rs`。
    /// 参数：`channel` = 父进程点名的通道（形如 `fd:3`）；`report` = 点名的回报文件路径（探针与跨平台测试用这条）。
    /// 约束：两者都没点名就是空通道（本次执行照跑，父进程按「未知」处理）——**不拿「某个 fd 恰好可用」当有通道**，
    ///   接手别人的 fd 会在 drop 时二次关闭，触发 IO-safety abort。接上之后工具进程也拿不到它。
    pub fn attach(report: Option<&str>, channel: Option<&str>) -> Sink {
        Sink {
            out: std::cell::RefCell::new(platform::open_writer(report, channel)),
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

    /// 目的：没点名通道时写入是空操作——通道是旁路，接不上不许影响本次执行。
    /// 约束：这里必须走「作业没点名」这条路，而不是靠「fd 3 恰好空闲」：本进程里 fd 3 常属于别的对象，
    ///   接手它会把它关掉，那个对象再 drop 就是二次关闭 → 整个测试进程 IO-safety abort。
    #[test]
    fn sink_without_channel_says_nothing() {
        let sink = Sink::attach(None, None);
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
        let sink = Sink::attach(Some(&path.to_string_lossy()), None);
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

    /// 目的：作业没点名通道就是没有通道——与本进程当时有没有可用的 fd 无关。
    /// 约束：判据与「本进程当时有没有可用的 fd」无关——接手一个没点名的号就是替别人关掉它的 fd，
    ///   原主随后 drop 即二次关闭，整个进程被 IO 安全守卫中止。
    #[test]
    fn an_unnamed_channel_is_never_adopted() {
        assert!(
            platform::open_writer(None, None).is_none(),
            "没点名的通道不许接手"
        );
    }

    /// 目的：点名了一条不存在的通道就是不接手（返回空，不 panic、不关别人的东西）。
    #[test]
    fn a_channel_naming_an_unusable_target_is_no_channel() {
        let far = format!("fd:{}", i32::MAX);
        assert!(
            platform::open_writer(None, Some(&far)).is_none(),
            "fd {} 不存在，不该接得上",
            i32::MAX
        );
        assert!(
            platform::open_writer(None, Some("socket")).is_none(),
            "认不出的通道形态按没有通道处理"
        );
    }

    /// 目的：点名了回报文件而没点名通道时，仍按文件落笔（探针与跨平台测试那条路不受通道字段影响）。
    #[cfg(unix)]
    #[test]
    fn a_report_file_still_wins_when_no_channel_is_named() {
        let path = crate::kernel::detail::io::env::temp_dir().join(format!(
            "solomni-fence-report-unnamed-{}-{}.jsonl",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.subsec_nanos())
                .unwrap_or(0)
        ));
        std::fs::write(&path, "").expect("建得起临时回报文件");
        let sink = Sink::attach(Some(&path.to_string_lossy()), None);
        sink.exec();
        drop(sink);
        let text = std::fs::read_to_string(&path).expect("读得回回报文件");
        let _ = std::fs::remove_file(&path);
        assert_eq!(parse(&text), vec![Event::Exec]);
    }
}
