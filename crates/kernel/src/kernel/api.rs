//! 目的：地基库的对外面——按「对外概念」分文件，一个文件一个面；单元只经这里取形状与机制。
//! 管：二十七个面的模块声明（`budget` / `fence` / `note` / `run` / `types` / `clock` / `env` / `fs` / `hash` / `host_probe` / `path_bridge` / `i18n` / `locus` / `process` / `procs` / `reveal` / `lock` / `view_drive` / `actor` / `jobs` / `layout` / `name` / `net` / `path` / `platform` / `admit` / `watch`）。
//! 不管：任何条目的实现（在 `contracts/`、`domain/`、`detail/`）；也不给内核内部用——内核内部直接取所属机制，绕道本面由 `structure/kernel-mechanisms` 拦住。
//! 联动：消费方是核心（`src/units/business/runtime/api/`）与各单元；面的取舍见 `docs/kernel/README.md`「对外面」。

pub mod actor;
pub mod admit;
pub mod clock;
pub mod control;
pub mod crypto;
pub mod env;
pub mod fence;
pub mod fs;
pub mod hash;
pub mod host_probe;
pub mod keyring;
pub mod lock;
pub mod locus;
pub mod name;
pub mod net;
pub mod note;
pub mod path;
pub mod path_bridge;
pub mod platform;
pub mod process;
pub mod procs;
pub mod render;
pub mod reveal;
pub mod run;
pub mod tty;
pub mod types;
pub mod watch;
