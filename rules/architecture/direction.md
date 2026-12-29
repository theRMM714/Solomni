<!-- docs-template: spec -->
# 依赖方向
> 定位：依赖方向的唯一权威：单元有三种种类、闭包规则怎么判、kernel 与适配器的方向由谁判，以及 kernel 机制与入口分段两张副表怎么算。
> 效力：规范｜核对：2026-12-28｜依据：`units.yaml`、`tests/gates/structure/units.js`、`dependency.js`、`docs/kernel/mechanisms.yaml`

## 适用与判据
- 改代码前先读本文；单元种类与依赖方向以本文为准，违规由 T0 结构审查判定（`tests/gates/structure/units.js`、`dependency.js`、`kernel-mechanisms.js`），零豁免。
- 本文只回答「能依赖谁」。成环由 `dependency.js` 的强连通分量判，端口归属见 [ports.md](../../docs/architecture/ports.md)，值形状见 [boundaries.md](boundaries.md)。

## 一、方向由三件事实组成

- 依赖方向不再是一张手写的层号表，而是三件各自有机器来源的事实：

| 事实 | 由谁判 | 判据 |
| --- | --- | --- |
| `kernel` 在单元之外 | Cargo | `crates/kernel` 不依赖 `solomni`，包之间不可能成环（`crates/kernel/Cargo.toml`） |
| `pure` 是哪种单元 | 路径 | `src/units/pure/` 的子目录必须正好是表里 `pure` 的单元（`units.js` 的 `shapeProblems`） |
| 机制 / 用例怎么选 | 人写在 `units.yaml` | 一行一个单元，只有这一个二值需要拍板（`units.js` 的 `parseUnits`） |

- 适配器（`presentation/`、`entry/`）不入表，方向由 `dependency.js` 的 reverse / presentation 判：单元不得反向依赖根与呈现层，呈现层只经各单元 `::api`。
- 箭头只有一种画法（外层指向内层）：

```text
适配器（entry/、presentation/）
  └──▶ usecase 用例 ──▶ mechanism 状态与机制 ──▶ pure 纯

kernel：crate，不在单元图里，只被依赖
```

- 静态图源在 [overview.json](overview.json)：拓扑与本表同源，改图只改它，再用 archify 导出（`archify export-svg architecture docs/architecture/overview.json <输出.svg> --theme light --quality showcase --repo-root .`，archify 是外部工具，不在本仓依赖内）。细到每个单元与每条边的矩阵、以及门禁问题清单在结构审查产物 `Structure.html`（`node tests/gates/structure/graph.js` 生成，不入库）。

- **种类是单元的事实，不是按依赖深度算出来的名次**：`pure` 的判据是内容（无 IO、无状态、无端口、可穷举测试），`mechanism` 与 `usecase` 的判据是有没有自己的流程（见下文第五节）。深度（`depthsOf`）只回执，不参与判据。
- 路径只编码**角色**，不编码种类：`pure` 的单元住 `src/units/pure/<单元>/`，盘主单元住 `src/units/resource/<单元>/`，其余业务单元住 `src/units/business/<单元>/`，顶层不再有平铺单元——`business` 同时住 `mechanism` 与 `usecase`，正是「桶不编码种类」的证据。三个桶各自双向判：`src/units/pure/` 下的目录必须正好是 `pure`（`units.js` 的 `shapeProblems`）；`src/units/resource/` 只收盘主，盘面归属由主人表判（`tests/gates/structure/disk-owners.js`，口径见 [io.md](../../docs/architecture/io.md)）；每个单元恰好住一个桶（`tests/gates/structure/unit-buckets.js`）。门禁认单元名一律走 `tests/gates/structure/unitpath.js`（`unitOfPath` / `unitOfModule` / `unitDir` / `BUCKETS`），禁止位次假设。
- **`pure` 的判据是「无 IO、无状态、无端口、可穷举测试」**，不是「没有业务语义」。权限判定、工具名这类有领域词但全部可穷举的规则就该是 `pure`；否则它们无家可归，只能被各切片复制一遍（违反 R13）。纯单元按**概念**切（registry-model、permission、tool_names），不按类型切；内容判据由 `tests/gates/structure/units.js` 的 `pureProblems` 机器判定。
- **`mechanism` 与 `usecase` 的区别是「有没有流水线」**：`mechanism` 持有状态或与外界打交道（存储、进程、通道、登记处）；`usecase` 是一个用例一条流程（session_ops、lifecycle、turn…），流程、事务、补偿留在用例，适配器只做翻译与一行调用。

## 二、种类表

- 表的唯一权威是 `units.yaml`；下面这张由它生成，文档里不手写单元清单：

<!-- BEGIN:unit-table -->
| 种类 | 单元 | 依赖闭包可及 |
| --- | --- | --- |
| pure（纯） | `boot`、`exec_model`、`layout`、`permission`、`receipt`、`registry_model`、`tool_names` | `pure` |
| mechanism（状态与机制） | `agentloop`、`assets`、`catalog`、`content`、`context`、`download`、`filetools`、`home`、`i18n`、`llm`、`prompt`、`provision`、`residents`、`sandbox`、`session_model`、`sessions`、`terminal`、`tools`、`transcript`、`turn_state`、`versions`、`viewdrive`、`vm`、`vmstore`、`workbench`、`workspace` | `pure`、`mechanism` |
| usecase（用例） | `conversation`、`lifecycle`、`maintenance`、`proxy`、`runtime`、`session_ops`、`system`、`turn` | `pure`、`mechanism`、`usecase` |

> 3 种种类、41 个单元：本表由 `units.yaml` 生成（`node tests/docs-sync.mjs --write`），不手写；`kernel` 是 crate 不是单元（方向由 Cargo 强制），适配器（`presentation/`、`entry/`）不入表。
<!-- END:unit-table -->

- **闭包 B（硬判）**：`pure` 单元的依赖闭包只含 `pure` 单元。纯净不是一次引用就够——A 引用 B、B 引用带 IO 的单元，A 一样脏（`tests/gates/structure/units.js` 的 `directionProblems`）。
- **闭包 C（硬判）**：`mechanism` 单元的依赖闭包不含 `usecase` 单元。机制被用例编排，不允许反过来把某条用例拉进自己的依赖闭包（同一判据）。
- **同种类之间没有先后**：同种类边只受「不成环」约束，由 `tests/gates/structure/dependency.js` 的强连通分量判（R2）；不再有 rank 序这类二阶顺序，也不设预算。
- **形状（硬判）**：三种种类都不许空；盘上每个单元都要登记种类，表里的单元都要有目录；`kernel` 不入本表。
- **改种类 = 改架构地位**：写进 PR 说明理由即可，没有 `--write`，也不存在「声明不等于重算就失败」——种类是人拍的架构决定，不按依赖深度自动推导。
- 只回执不判红的两类：高度（按全图现算的深度）、扇出（不设预算，数字说明这个单元在替多少个单元装配）、纯转发边（只 `pub use` 再导出，不算真依赖）。
- **同种类互用只有两种正当处置**：合并成一个单元，或把被引的形状下沉到更内的种类。跨种类仍然先问端口反转（消费方声明、实现方在组合根装配，见 [ports.md](../../docs/architecture/ports.md)）。

## 三、`pure` 的内容判据

- `pure` 单元不得出现 `std::fs/net/process/env/thread`、`tokio`、`reqwest`、`sqlx`，不得有 `ports/` 目录，不得有可变全局（`static mut`、`Mutex`、`RwLock`、`OnceLock`、`lazy_static`）。
- 对 `kernel` 只准依赖**纯契约值**（`crate::kernel::contracts` 与 `crate::kernel::api::{types,note}`），禁 `kernel::ports`、`kernel::detail` 与函数式访问器：`Note` / `Severity` 这类出站词汇若不许 `pure` 用，就会被各切片复制一份（违反 R15）。
- 判据 `tests/gates/structure/units.js` 的 `pureProblems`。

## 四、开放架构五条
> 依赖只写一个方向：越往内越稳定、编排越少、越靠近基础设施；单元之间只经对方 `api` 通话，只传值。五条各有一处机器判据，判红即失败。

| 原则 | 依赖准则 | 机器判据 |
| --- | --- | --- |
| **SDP·单边向内** | 依赖边只有一个方向：外层编排、内层稳定；越往内编排越少、越靠近基础设施 | `tests/gates/structure/units.js` |
| **只走 api** | 单元之间的调用只经对方 `api` 的 trait 与值；不摸 `service` / `domain` / `detail`，也不反向依赖根与呈现层 | `tests/gates/structure/dependency.js` |
| **DIP·跨单元** | 需要对方替它做事的点声明成端口，由实现方实现；声明方只经自己的 `api` 交出去 | `tests/gates/structure/dependency.js` |
| **DIP·单元内部** | `service` 只认 `ports` / `api` 的抽象；具体实现只在组合根 `new` | `tests/gates/structure/capability.js` |
| **DTO·只传值** | 跨边界只传不可变值（或无状态端口）；锁、原子、可变借用、闭包这类活对象不出境 | `tests/gates/structure/values.js` |

- 出站依赖由**各单元定义端口**、**各单元的 `detail` 实现**；入站依赖由**各单元定义 `api`**；`Faces`（`src/presentation/faces.rs`）只把它们**装配**给呈现层。
- **单元不定义「前端接口让别人实现」**；呈现层拿到的是 `Faces`（各单元自己的窄 trait 对象 + 事件台 + 根填的值），不是 `Core`，也不是任何锁；`Faces` 只做装配，不得长判定（`src/presentation/faces.rs`）。
- **根不是业务层**：它只做启动、装配、探针与守门；业务用例不得写进 `main.rs` / `entry/`。
- **机制不升格为业务**：日志、路径、进程、围栏、平台差异归一化没有领域词、没有用户可见后果，留在 `kernel` 或所属单元的 `detail/`；调用方多不等于业务（判据见 [boundaries.md](boundaries.md)）。
- 「用哪个供应商 / 模型」是**策略**（`registry` 的解析链决定）；「怎么建通道」是**机制**（llm 的 `detail`）。两者不互换。

## 五、单元与子业务的分工
- 单元是**登记种类与门禁的单位**（`units.yaml` 一行一个，扇出与高度按它算，`src/units/<桶>/<单元>/` 与 `src/units/<桶>/<单元>.rs` 成对出现；`pure` 必须住 `pure`、盘主必须住 `resource`、其余住 `business`，见上文与 [io.md](../../docs/architecture/io.md)）。
- 子业务是**业务功能的垂直切分**：`<单元>/<子业务>/`、`docs/<子业务>/`、`src/tests/<子业务>.rs` 都按它走（R10）。
- 合并单元只搬目录、不改子业务内部的分区与 `super::` 语义；单元不写实现，只声明子业务。
- **状态不参与种类**：种类只回答「能依赖谁」，状态归谁见 [state.md](../../docs/architecture/state.md)。

## 六、kernel 内部的机制分层（第二张表）
- 地基库内部也是依赖图，不是一坨平的文件：内部按**机制**切，一个机制管一种机制——`contracts/<名>`（共享形状）、`domain/<名>`（纯逻辑）、`detail/<名>`（实现）、`ports`（全项目共享的出站面）。机制对机制**只许严格向下**，同层互依赖一律判红（`docs/kernel/mechanisms.yaml`、`tests/gates/structure/kernel-mechanisms.js`）。
- 两张表粒度不同，别混：`units.yaml` 一行一个**单元**（判据是有自己的业务用例 + ≥2 调用方）；`mechanisms.yaml` 一行一个**机制**（没有业务词、没有用户可见后果）。机制不因调用方多就升格成单元（判据见 [boundaries.md](boundaries.md)）。
- 判据五条与单元种类同口径，但层要显式报出：① 盘上每个机制都要在表里归层，表里的机制也要在盘上；② 依赖边只许从高层指向低层；③ 声明层号 == 按现有依赖重算的层号；④ 机制之间不许成环——成环时只报环路径，不拿层号糊过去；⑤ 内核内部只走机制路径，`crates/kernel/src/kernel` 下（除 `api/` 面自身）出现 `kernel::api` 判红（面是给外面的，绕道面会让机制边隐形）。
- 机制表与单元种类表的一处刻意差别：机制层号是**事实缓存**，动过一条边就 `node tests/gates/structure/kernel-mechanisms.js --write` 重算全表；单元种类是**架构决定**，只许人改。
- 跨机制的常设例外只有 `ports`（R12）：全项目共享的出站端口面，由各机制实现，不参与「谁依赖谁」的业务推导；它自己只依赖共享形状。
- 机制表只说机制与层号，不替代逐文件职责：[unit-map.md](../../docs/kernel/unit-map.md) 仍由 `tests/gates/structure/map.js` 双向比对。

## 七、入口内部的段（第三张表）
- 入口也按依赖排段，不止「最外层、什么都不许依赖我」这一条：`docs/entry/layers.yaml` 一行一个**模块**（`src/entry` 下的文件名/目录名，编排根单列成 `main`；`src/entry.rs` 只放 mod 声明，不参与分层），四段——值层（`root` / `toolchains` / `probes`）→ 判定层（`startup` / `portable`）→ 装配层（`assembly` / `web` / `args`）→ 编排层（`main`）（`tests/gates/structure/entry-tiers.js`）。
- 规则与上面两张表同一条：**同段不许互相依赖，只能向下**，因此不可能成环（成环也显式报环路径）。另外声明段号必须压住它的全部依赖——两条都由 `tests/gates/structure/entry-tiers.js` 判，权威表 `docs/entry/layers.yaml`。
- 与前两张表的一个刻意差别：段号表达**启动阶段职责**，不是按依赖重算的最小层。`startup` 在入口内没有依赖，声明第 1 段是为了让它排在值层之后、装配之前；这类「比依赖深度松」的声明不算错（只有压不住依赖才失败）。

## 检查
- 依赖方向 → T0 结构审查的 apiOnly / foreignImpl / coreCycles / reverse / presentation / units / internal 判据（`tests/gates/structure/dependency.js`、`tests/gates/structure/capability.js`、`tests/gates/structure/units.js`；清单 `node run-tests.js --list`）。
- 呈现层「每屏许取哪几个单元的 ::api」→ `structure/presentation-inbound`（`tests/gates/structure/presentation-inbound.js`，权威清单 `docs/presentation/inbound.yaml`）：清单外的取用报外溢、清单里没用到的报过期，呈现层内部只许取根、兄弟文件不得互相引用。
- 种类、闭包 B/C、`pure` 内容、表形状与目录全覆盖 → `node tests/gates/structure/units.js`。
- 契约唯一家与适配层镜像 DTO（H4）→ `node tests/gates/structure/values.js`。
- kernel 机制：登记双向对账、同层互依赖、声明层号 == 重算层号、机制成环、内核内部绕道 `api` 面 → `node tests/gates/structure/kernel-mechanisms.js`。
- 入口分段：登记双向对账、同段互依赖、向上依赖、压不住依赖、成环、`src/entry.rs` 只放 mod 声明 → `node tests/gates/structure/entry-tiers.js`。
- 结构图与单元表渲染 → `node tests/gates/structure/graph.js`：每次跑门禁把四张登记表画成仓库根 `Structure.html`（全景 + 单元种类 / kernel 机制 / 入口 / 屏面四视图；点节点下钻到文件、点文件看四槽，左上「返回」或 Esc 逐级回退；永远 pass 只回执），以及 `node tests/docs-sync.mjs`。

## 路由
- 业务边界判据、硬要求 R1–R20 与 T0 判据清单：[boundaries.md](boundaries.md)
- 端口画在哪：[ports.md](../../docs/architecture/ports.md)
- 状态与落盘契约、日志、提示词册：[state.md](../../docs/architecture/state.md)
- 注释契约：[comments.md](comments.md)
- Rust 源码布局、格式、静态检查与跨平台机制：[rust-dev.md](rust-dev.md)
- 单元清单与职责：[docs/README.md](../../docs/README.md) 的单元表
