<!-- docs-template: spec -->
# 依赖地图
> 定位：单元之间依赖边的唯一权威：跨种类与同种类各有哪几条边、各多少处、怎么重算、漂移怎么判。
> 效力：规范｜核对：2026-12-13｜依据：`units.yaml`、`tests/gates/structure/units.js`、`tests/gates/structure/graph.js`、`tests/docs-sync.mjs`

## 适用与判据
- 要看「谁依赖谁」读本文；单元种类与闭包规则（B/C）的定义以 [direction.md](direction.md) 为准，本文只把边摊开成可核对的三张表。
- 边不是手写的：扫 `src/units/[桶/]<单元>/` 下全部 `.rs`，先剥注释与测试模块，再取 `crate::units::[桶::]<单元>` 引用；同一对单元只记首次命中文件与引用处数（判据 `tests/gates/structure/units.js` 的 `edgesOf`）。

## 一、种类级：跨种类只有向内一条路
- 跨种类边只许指向更内的种类（`usecase` → `mechanism` → `pure`）；图与表同源，节点是种类、边是本表的聚合（判据 `tests/gates/structure/units.js` 的 `directionProblems`）。

<!-- BEGIN:dependency-kinds -->
```mermaid
flowchart RL
  K_usecase["usecase · 用例<br/>9 个单元"]
  K_mechanism["mechanism · 状态与机制<br/>24 个单元"]
  K_pure["pure · 纯<br/>8 个单元"]
  K_mechanism -->|"154 处 / 41 对"| K_pure
  K_usecase -->|"144 处 / 22 对"| K_pure
  K_usecase -->|"672 处 / 91 对"| K_mechanism
```

| 从 | 到 | 单元对 | 引用处 |
| --- | --- | --- | --- |
| mechanism · 状态与机制 | pure · 纯 | 41 | 154 |
| usecase · 用例 | pure · 纯 | 22 | 144 |
| usecase · 用例 | mechanism · 状态与机制 | 91 | 672 |

> 3 种跨种类边、154 对单元、970 处引用；本段由 `tests/gates/structure/units.js` 现算（`node tests/docs-sync.mjs --write`），不手写。
<!-- END:dependency-kinds -->

## 二、同种类：没有先后，只有不成环
- 同种类边只受「不成环」约束，由 `tests/gates/structure/dependency.js` 的强连通分量判（R2）；不再有 rank 序这类二阶顺序，扇出（引用处数）只回执、不设预算。
- 同种类互用的正当处置以 [direction.md](direction.md) 为准；本文只摊开边，不复述处置。

<!-- BEGIN:dependency-same -->
| 种类 | 从 | 到 | 引用处 |
| --- | --- | --- | --- |
| mechanism · 状态与机制 | `agentloop` | `llm` | 43 |
| mechanism · 状态与机制 | `agentloop` | `tools` | 38 |
| mechanism · 状态与机制 | `agentloop` | `transcript` | 33 |
| mechanism · 状态与机制 | `agentloop` | `workbench` | 22 |
| mechanism · 状态与机制 | `agentloop` | `prompt` | 21 |
| mechanism · 状态与机制 | `tools` | `workbench` | 20 |
| mechanism · 状态与机制 | `workspace` | `workbench` | 20 |
| mechanism · 状态与机制 | `agentloop` | `sandbox` | 19 |
| mechanism · 状态与机制 | `vm` | `sandbox` | 18 |
| mechanism · 状态与机制 | `agentloop` | `session_model` | 13 |
| mechanism · 状态与机制 | `tools` | `i18n` | 13 |
| mechanism · 状态与机制 | `turn_state` | `session_model` | 11 |
| mechanism · 状态与机制 | `versions` | `workbench` | 10 |
| mechanism · 状态与机制 | `catalog` | `llm` | 9 |
| mechanism · 状态与机制 | `provision` | `vm` | 9 |
| mechanism · 状态与机制 | `agentloop` | `catalog` | 7 |
| mechanism · 状态与机制 | `agentloop` | `residents` | 6 |
| mechanism · 状态与机制 | `agentloop` | `context` | 6 |
| mechanism · 状态与机制 | `agentloop` | `i18n` | 6 |
| mechanism · 状态与机制 | `session_model` | `sandbox` | 6 |
| mechanism · 状态与机制 | `turn_state` | `transcript` | 6 |
| mechanism · 状态与机制 | `turn_state` | `agentloop` | 6 |
| mechanism · 状态与机制 | `provision` | `vmstore` | 5 |
| mechanism · 状态与机制 | `tools` | `sandbox` | 5 |
| mechanism · 状态与机制 | `catalog` | `home` | 4 |
| mechanism · 状态与机制 | `tools` | `llm` | 4 |
| mechanism · 状态与机制 | `turn_state` | `workbench` | 4 |
| mechanism · 状态与机制 | `turn_state` | `catalog` | 4 |
| mechanism · 状态与机制 | `provision` | `sandbox` | 3 |
| mechanism · 状态与机制 | `residents` | `catalog` | 3 |
| mechanism · 状态与机制 | `turn_state` | `llm` | 3 |
| mechanism · 状态与机制 | `vm` | `catalog` | 3 |
| mechanism · 状态与机制 | `agentloop` | `viewdrive` | 2 |
| mechanism · 状态与机制 | `context` | `workbench` | 2 |
| mechanism · 状态与机制 | `session_model` | `transcript` | 2 |
| mechanism · 状态与机制 | `tools` | `catalog` | 2 |
| mechanism · 状态与机制 | `tools` | `prompt` | 2 |
| mechanism · 状态与机制 | `transcript` | `tools` | 2 |
| mechanism · 状态与机制 | `turn_state` | `context` | 2 |
| mechanism · 状态与机制 | `workspace` | `prompt` | 2 |
| mechanism · 状态与机制 | `catalog` | `content` | 1 |
| mechanism · 状态与机制 | `catalog` | `sandbox` | 1 |
| mechanism · 状态与机制 | `catalog` | `i18n` | 1 |
| mechanism · 状态与机制 | `prompt` | `assets` | 1 |
| mechanism · 状态与机制 | `residents` | `tools` | 1 |
| mechanism · 状态与机制 | `sandbox` | `vmstore` | 1 |
| mechanism · 状态与机制 | `sandbox` | `viewdrive` | 1 |
| mechanism · 状态与机制 | `session_model` | `assets` | 1 |
| mechanism · 状态与机制 | `tools` | `assets` | 1 |
| mechanism · 状态与机制 | `tools` | `context` | 1 |
| mechanism · 状态与机制 | `transcript` | `llm` | 1 |
| mechanism · 状态与机制 | `turn_state` | `prompt` | 1 |
| mechanism · 状态与机制 | `turn_state` | `residents` | 1 |
| mechanism · 状态与机制 | `turn_state` | `sandbox` | 1 |
| mechanism · 状态与机制 | `turn_state` | `tools` | 1 |
| mechanism · 状态与机制 | `turn_state` | `workspace` | 1 |
| mechanism · 状态与机制 | `versions` | `workspace` | 1 |
| mechanism · 状态与机制 | `vm` | `i18n` | 1 |
| mechanism · 状态与机制 | `vm` | `vmstore` | 1 |
| usecase · 用例 | `runtime` | `turn` | 21 |
| usecase · 用例 | `runtime` | `work` | 18 |
| usecase · 用例 | `work` | `conversation` | 12 |
| usecase · 用例 | `turn` | `conversation` | 9 |
| usecase · 用例 | `runtime` | `conversation` | 7 |
| usecase · 用例 | `system` | `maintenance` | 6 |
| usecase · 用例 | `runtime` | `lifecycle` | 5 |
| usecase · 用例 | `runtime` | `proxy` | 5 |
| usecase · 用例 | `collab` | `conversation` | 4 |
| usecase · 用例 | `runtime` | `maintenance` | 3 |
| usecase · 用例 | `lifecycle` | `conversation` | 2 |
| usecase · 用例 | `lifecycle` | `collab` | 2 |
| usecase · 用例 | `turn` | `collab` | 2 |
| usecase · 用例 | `proxy` | `collab` | 1 |
| usecase · 用例 | `runtime` | `collab` | 1 |
| usecase · 用例 | `work` | `turn` | 1 |

> 75 对同种类边；同种类之间没有先后，只受「不成环」约束（判据 `structure/dependency` 的强连通分量）。
<!-- END:dependency-same -->

## 三、跨种类：每条边都要向内
- 这张表是闭包 B/C 的证据面：方向列一律是「更外 → 更内」；闭包越界由 `tests/gates/structure/units.js` 判红，成环由 `structure/dependency` 判红（`node run-tests.js --only=structure/units` 复现）。
- 纯转发（只 `pub use` 再导出）`edgesOf` 也记，但不算真依赖，只回执。

<!-- BEGIN:dependency-cross -->
| 从 | 到 | 方向 | 引用处 |
| --- | --- | --- | --- |
| `collab` | `transcript` | usecase · 用例 → mechanism · 状态与机制 | 39 |
| `work` | `catalog` | usecase · 用例 → mechanism · 状态与机制 | 33 |
| `collab` | `llm` | usecase · 用例 → mechanism · 状态与机制 | 31 |
| `turn` | `turn_state` | usecase · 用例 → mechanism · 状态与机制 | 31 |
| `turn` | `transcript` | usecase · 用例 → mechanism · 状态与机制 | 29 |
| `collab` | `agentloop` | usecase · 用例 → mechanism · 状态与机制 | 27 |
| `turn` | `agentloop` | usecase · 用例 → mechanism · 状态与机制 | 27 |
| `work` | `sandbox` | usecase · 用例 → mechanism · 状态与机制 | 27 |
| `work` | `workspace` | usecase · 用例 → mechanism · 状态与机制 | 25 |
| `runtime` | `catalog` | usecase · 用例 → mechanism · 状态与机制 | 23 |
| `collab` | `taskchain` | usecase · 用例 → pure · 纯 | 19 |
| `runtime` | `registry_model` | usecase · 用例 → pure · 纯 | 19 |
| `work` | `permission` | usecase · 用例 → pure · 纯 | 18 |
| `runtime` | `turn_state` | usecase · 用例 → mechanism · 状态与机制 | 15 |
| `turn` | `catalog` | usecase · 用例 → mechanism · 状态与机制 | 15 |
| `work` | `workbench` | usecase · 用例 → mechanism · 状态与机制 | 15 |
| `turn` | `session_model` | usecase · 用例 → mechanism · 状态与机制 | 14 |
| `collab` | `prompt` | usecase · 用例 → mechanism · 状态与机制 | 12 |
| `collab` | `registry_model` | usecase · 用例 → pure · 纯 | 12 |
| `maintenance` | `catalog` | usecase · 用例 → mechanism · 状态与机制 | 12 |
| `runtime` | `agentloop` | usecase · 用例 → mechanism · 状态与机制 | 12 |
| `turn` | `sandbox` | usecase · 用例 → mechanism · 状态与机制 | 12 |
| `collab` | `tools` | usecase · 用例 → mechanism · 状态与机制 | 11 |
| `runtime` | `tools` | usecase · 用例 → mechanism · 状态与机制 | 11 |
| `system` | `layout` | usecase · 用例 → pure · 纯 | 11 |
| `work` | `session_model` | usecase · 用例 → mechanism · 状态与机制 | 10 |
| `turn` | `llm` | usecase · 用例 → mechanism · 状态与机制 | 9 |
| `work` | `vm` | usecase · 用例 → mechanism · 状态与机制 | 9 |
| `work` | `exec_model` | usecase · 用例 → pure · 纯 | 9 |
| `work` | `turn_state` | usecase · 用例 → mechanism · 状态与机制 | 9 |
| `conversation` | `registry_model` | usecase · 用例 → pure · 纯 | 8 |
| `maintenance` | `vmstore` | usecase · 用例 → mechanism · 状态与机制 | 8 |
| `runtime` | `llm` | usecase · 用例 → mechanism · 状态与机制 | 8 |
| `runtime` | `versions` | usecase · 用例 → mechanism · 状态与机制 | 8 |
| `turn` | `registry_model` | usecase · 用例 → pure · 纯 | 8 |
| `work` | `versions` | usecase · 用例 → mechanism · 状态与机制 | 8 |
| `runtime` | `session_model` | usecase · 用例 → mechanism · 状态与机制 | 7 |
| `runtime` | `workbench` | usecase · 用例 → mechanism · 状态与机制 | 7 |
| `turn` | `workspace` | usecase · 用例 → mechanism · 状态与机制 | 7 |
| `work` | `registry_model` | usecase · 用例 → pure · 纯 | 7 |
| `collab` | `catalog` | usecase · 用例 → mechanism · 状态与机制 | 6 |
| `conversation` | `session_model` | usecase · 用例 → mechanism · 状态与机制 | 6 |
| `runtime` | `sandbox` | usecase · 用例 → mechanism · 状态与机制 | 6 |
| `system` | `vm` | usecase · 用例 → mechanism · 状态与机制 | 6 |
| `collab` | `turn_state` | usecase · 用例 → mechanism · 状态与机制 | 5 |
| `collab` | `context` | usecase · 用例 → mechanism · 状态与机制 | 5 |
| `collab` | `session_model` | usecase · 用例 → mechanism · 状态与机制 | 5 |
| `lifecycle` | `vm` | usecase · 用例 → mechanism · 状态与机制 | 5 |
| `runtime` | `residents` | usecase · 用例 → mechanism · 状态与机制 | 5 |
| `runtime` | `exec_model` | usecase · 用例 → pure · 纯 | 5 |
| `runtime` | `transcript` | usecase · 用例 → mechanism · 状态与机制 | 5 |
| `system` | `catalog` | usecase · 用例 → mechanism · 状态与机制 | 5 |
| `collab` | `workspace` | usecase · 用例 → mechanism · 状态与机制 | 4 |
| `conversation` | `transcript` | usecase · 用例 → mechanism · 状态与机制 | 4 |
| `proxy` | `registry_model` | usecase · 用例 → pure · 纯 | 4 |
| `runtime` | `permission` | usecase · 用例 → pure · 纯 | 4 |
| `turn` | `tools` | usecase · 用例 → mechanism · 状态与机制 | 4 |
| `work` | `transcript` | usecase · 用例 → mechanism · 状态与机制 | 4 |
| `work` | `agentloop` | usecase · 用例 → mechanism · 状态与机制 | 4 |
| `collab` | `workbench` | usecase · 用例 → mechanism · 状态与机制 | 3 |
| `conversation` | `agentloop` | usecase · 用例 → mechanism · 状态与机制 | 3 |
| `conversation` | `catalog` | usecase · 用例 → mechanism · 状态与机制 | 3 |
| `lifecycle` | `workspace` | usecase · 用例 → mechanism · 状态与机制 | 3 |
| `lifecycle` | `workbench` | usecase · 用例 → mechanism · 状态与机制 | 3 |
| `lifecycle` | `versions` | usecase · 用例 → mechanism · 状态与机制 | 3 |
| `maintenance` | `sandbox` | usecase · 用例 → mechanism · 状态与机制 | 3 |
| `maintenance` | `vm` | usecase · 用例 → mechanism · 状态与机制 | 3 |
| `maintenance` | `exec_model` | usecase · 用例 → pure · 纯 | 3 |
| `maintenance` | `layout` | usecase · 用例 → pure · 纯 | 3 |
| `runtime` | `i18n` | usecase · 用例 → mechanism · 状态与机制 | 3 |
| `runtime` | `workspace` | usecase · 用例 → mechanism · 状态与机制 | 3 |
| `system` | `versions` | usecase · 用例 → mechanism · 状态与机制 | 3 |
| `system` | `workbench` | usecase · 用例 → mechanism · 状态与机制 | 3 |
| `turn` | `workbench` | usecase · 用例 → mechanism · 状态与机制 | 3 |
| `turn` | `permission` | usecase · 用例 → pure · 纯 | 3 |
| `work` | `provision` | usecase · 用例 → mechanism · 状态与机制 | 3 |
| `conversation` | `tools` | usecase · 用例 → mechanism · 状态与机制 | 2 |
| `conversation` | `turn_state` | usecase · 用例 → mechanism · 状态与机制 | 2 |
| `conversation` | `llm` | usecase · 用例 → mechanism · 状态与机制 | 2 |
| `conversation` | `prompt` | usecase · 用例 → mechanism · 状态与机制 | 2 |
| `lifecycle` | `turn_state` | usecase · 用例 → mechanism · 状态与机制 | 2 |
| `maintenance` | `provision` | usecase · 用例 → mechanism · 状态与机制 | 2 |
| `maintenance` | `registry_model` | usecase · 用例 → pure · 纯 | 2 |
| `proxy` | `transcript` | usecase · 用例 → mechanism · 状态与机制 | 2 |
| `proxy` | `exec_model` | usecase · 用例 → pure · 纯 | 2 |
| `runtime` | `prompt` | usecase · 用例 → mechanism · 状态与机制 | 2 |
| `system` | `exec_model` | usecase · 用例 → pure · 纯 | 2 |
| `turn` | `exec_model` | usecase · 用例 → pure · 纯 | 2 |
| `turn` | `prompt` | usecase · 用例 → mechanism · 状态与机制 | 2 |
| `work` | `llm` | usecase · 用例 → mechanism · 状态与机制 | 2 |
| `collab` | `i18n` | usecase · 用例 → mechanism · 状态与机制 | 1 |
| `collab` | `receipt` | usecase · 用例 → pure · 纯 | 1 |
| `lifecycle` | `catalog` | usecase · 用例 → mechanism · 状态与机制 | 1 |
| `lifecycle` | `transcript` | usecase · 用例 → mechanism · 状态与机制 | 1 |
| `lifecycle` | `agentloop` | usecase · 用例 → mechanism · 状态与机制 | 1 |
| `lifecycle` | `residents` | usecase · 用例 → mechanism · 状态与机制 | 1 |
| `lifecycle` | `session_model` | usecase · 用例 → mechanism · 状态与机制 | 1 |
| `lifecycle` | `tools` | usecase · 用例 → mechanism · 状态与机制 | 1 |
| `proxy` | `session_model` | usecase · 用例 → mechanism · 状态与机制 | 1 |
| `proxy` | `sandbox` | usecase · 用例 → mechanism · 状态与机制 | 1 |
| `proxy` | `permission` | usecase · 用例 → pure · 纯 | 1 |
| `proxy` | `tools` | usecase · 用例 → mechanism · 状态与机制 | 1 |
| `runtime` | `context` | usecase · 用例 → mechanism · 状态与机制 | 1 |
| `runtime` | `provision` | usecase · 用例 → mechanism · 状态与机制 | 1 |
| `runtime` | `vm` | usecase · 用例 → mechanism · 状态与机制 | 1 |
| `system` | `provision` | usecase · 用例 → mechanism · 状态与机制 | 1 |
| `system` | `sessions` | usecase · 用例 → mechanism · 状态与机制 | 1 |
| `system` | `workspace` | usecase · 用例 → mechanism · 状态与机制 | 1 |
| `turn` | `tool_names` | usecase · 用例 → pure · 纯 | 1 |
| `work` | `vmstore` | usecase · 用例 → mechanism · 状态与机制 | 1 |
| `work` | `content` | usecase · 用例 → mechanism · 状态与机制 | 1 |
| `work` | `prompt` | usecase · 用例 → mechanism · 状态与机制 | 1 |
| `work` | `tools` | usecase · 用例 → mechanism · 状态与机制 | 1 |
| `agentloop` | `tool_names` | mechanism · 状态与机制 → pure · 纯 | 30 |
| `agentloop` | `registry_model` | mechanism · 状态与机制 → pure · 纯 | 23 |
| `catalog` | `registry_model` | mechanism · 状态与机制 → pure · 纯 | 17 |
| `sandbox` | `exec_model` | mechanism · 状态与机制 → pure · 纯 | 7 |
| `catalog` | `exec_model` | mechanism · 状态与机制 → pure · 纯 | 5 |
| `tools` | `exec_model` | mechanism · 状态与机制 → pure · 纯 | 5 |
| `viewdrive` | `layout` | mechanism · 状态与机制 → pure · 纯 | 5 |
| `agentloop` | `exec_model` | mechanism · 状态与机制 → pure · 纯 | 4 |
| `provision` | `exec_model` | mechanism · 状态与机制 → pure · 纯 | 4 |
| `provision` | `layout` | mechanism · 状态与机制 → pure · 纯 | 4 |
| `tools` | `tool_names` | mechanism · 状态与机制 → pure · 纯 | 4 |
| `tools` | `receipt` | mechanism · 状态与机制 → pure · 纯 | 4 |
| `agentloop` | `receipt` | mechanism · 状态与机制 → pure · 纯 | 3 |
| `tools` | `registry_model` | mechanism · 状态与机制 → pure · 纯 | 3 |
| `turn_state` | `registry_model` | mechanism · 状态与机制 → pure · 纯 | 3 |
| `vm` | `exec_model` | mechanism · 状态与机制 → pure · 纯 | 3 |
| `sandbox` | `permission` | mechanism · 状态与机制 → pure · 纯 | 2 |
| `session_model` | `permission` | mechanism · 状态与机制 → pure · 纯 | 2 |
| `versions` | `exec_model` | mechanism · 状态与机制 → pure · 纯 | 2 |
| `workspace` | `exec_model` | mechanism · 状态与机制 → pure · 纯 | 2 |
| `workspace` | `permission` | mechanism · 状态与机制 → pure · 纯 | 2 |
| `assets` | `layout` | mechanism · 状态与机制 → pure · 纯 | 1 |
| `catalog` | `layout` | mechanism · 状态与机制 → pure · 纯 | 1 |
| `content` | `layout` | mechanism · 状态与机制 → pure · 纯 | 1 |
| `i18n` | `receipt` | mechanism · 状态与机制 → pure · 纯 | 1 |
| `llm` | `registry_model` | mechanism · 状态与机制 → pure · 纯 | 1 |
| `residents` | `exec_model` | mechanism · 状态与机制 → pure · 纯 | 1 |
| `sandbox` | `registry_model` | mechanism · 状态与机制 → pure · 纯 | 1 |
| `sandbox` | `layout` | mechanism · 状态与机制 → pure · 纯 | 1 |
| `session_model` | `registry_model` | mechanism · 状态与机制 → pure · 纯 | 1 |
| `session_model` | `exec_model` | mechanism · 状态与机制 → pure · 纯 | 1 |
| `tools` | `permission` | mechanism · 状态与机制 → pure · 纯 | 1 |
| `versions` | `tool_names` | mechanism · 状态与机制 → pure · 纯 | 1 |
| `versions` | `permission` | mechanism · 状态与机制 → pure · 纯 | 1 |
| `vm` | `receipt` | mechanism · 状态与机制 → pure · 纯 | 1 |
| `vm` | `registry_model` | mechanism · 状态与机制 → pure · 纯 | 1 |
| `vm` | `permission` | mechanism · 状态与机制 → pure · 纯 | 1 |
| `vmstore` | `layout` | mechanism · 状态与机制 → pure · 纯 | 1 |
| `workbench` | `permission` | mechanism · 状态与机制 → pure · 纯 | 1 |
| `workbench` | `exec_model` | mechanism · 状态与机制 → pure · 纯 | 1 |
| `workspace` | `layout` | mechanism · 状态与机制 → pure · 纯 | 1 |

> 154 对跨种类边；方向一律向内（用例 → 机制 → 纯），成环与反向由 `tests/gates/structure/units.js` 与 `structure/dependency` 判红，本表只记现状。
<!-- END:dependency-cross -->

## 检查
- 边与种类、闭包 B/C → `node run-tests.js --only=structure/units`（`tests/gates/structure/units.js`）。
- 单元图无环 → `node run-tests.js --only=structure/dependency`（`tests/gates/structure/dependency.js` 的强连通分量）。
- 本文三段生成段是否与代码一致（漂移即失败）→ `node tests/docs-sync.mjs`（`--write` 重写；闸门 `node run-tests.js --audit=docs`）。
- 图形版（点节点下钻到文件、点文件看四槽）→ `node tests/gates/structure/graph.js` 生成的仓库根 `Structure.html`，与本文同一次计算。
- kernel 内部的机制边不在这张表里（机制不是单元）→ `docs/kernel/mechanisms.yaml` 与 `tests/gates/structure/kernel-mechanisms.js`。

## 路由
- 单元种类、闭包 B/C、`pure` 的内容判据：[direction.md](direction.md)
- 业务边界判据与 T0 判据清单：[boundaries.md](boundaries.md)
- IO 原语与盘面归属：[io.md](io.md)
