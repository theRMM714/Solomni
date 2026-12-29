//! 目的：业务单元的角色桶——有副作用、有状态或编排用例的单元住这里，是 `src/units/` 下数量最多的一桶。
//! 管：二十五个业务单元的模块根声明；桶是角色不是种类，种类仍由 units.yaml 决定（本桶同时住 `mechanism` 与 `usecase`）。
//! 不管：单元内部实现与跨单元契约（在各单元 api / domain）；盘面归属（resource 桶 + tests/gates/structure/disk-owners.js）；纯逻辑（pure 桶）。
//! 联动：src/units.rs 声明本桶；rules/architecture/direction.md 记三角色桶口径；单元名判据一律走 tests/gates/structure/unitpath.js。
pub mod agentloop;
pub mod catalog;
pub mod context;
pub mod conversation;
pub mod download;
pub mod filetools;
pub mod i18n;
pub mod lifecycle;
pub mod llm;
pub mod maintenance;
pub mod prompt;
pub mod provision;
pub mod proxy;
pub mod residents;
pub mod runtime;
pub mod sandbox;
pub mod session_model;
pub mod session_ops;
pub mod shell;
pub mod system;
pub mod terminal;
pub mod transcript;
pub mod turn;
pub mod turn_state;
pub mod versions;
pub mod viewdrive;
pub mod vm;
pub mod workbench;
pub mod workspace;
