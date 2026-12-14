//! 目的：机制实现的装配面——kernel 的端口在这里落到具体实现。
//! 管：文件日志（`FileLog`）、本地时间（`clock`）、主机事实探针（`HostProbeAdapter`）、落点身份（`locus`）、跨进程文件锁（`lock`）、外部进程与围栏（`confine` / `process`）、宿主文件管理器拉起（`reveal`）、出站网络（`io::net`）。
//! 不管：端口定义（在 `ports`）；任何领域语义；配置从哪来（调用方传参）。
//! 联动：端口在 `crates/kernel/src/kernel/ports.rs`；构造它们的唯一位置是入口层的组合根。

pub mod acl;
pub mod clock;
pub mod confine;
pub mod container;
pub mod control;
pub mod cow;
pub mod file_log;
pub mod fs;
pub mod fs_meta;
pub mod host_probe;
pub mod io;
pub mod keyring;
pub mod launch;
pub mod ledger;
pub mod lock;
pub mod locus;
pub mod process;
pub mod procs;
pub mod reveal;
pub mod service;
pub mod shell_rc;
pub mod space;
pub mod tty;
pub mod unpack;
pub mod user_path;

pub use file_log::FileLog;
pub use host_probe::HostProbeAdapter;
pub use service::ServiceProcesses;
#[cfg(unix)]
pub use shell_rc::UnixShellRc;
#[cfg(windows)]
pub use user_path::WindowsUserPath;
