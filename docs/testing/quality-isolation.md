# 隔离、清理与质量门禁

> 定位：测试资源边界、质量门禁判定口径与仓库卫生的唯一权威。
> 效力：规范｜核对：2026-11-21｜依据：`run-tests.js`

## 适用与判据
- 声明测试资源边界、判质量失败、做仓库卫生审查时以本文为准（`docs/testing/quality-isolation.md`）。
- 违反由 `node run-tests.js` 的 T0 与 `node run-hygiene.js` 判定。

## 一、隔离、清理与副作用

- 每个测试必须声明其资源边界（`run-tests.js`）：

- 文件：使用临时根或测试专属目录；结束后清理；
- 网络：只绑定本地环回，测试后关闭监听；
- 进程：记录子进程，超时和失败路径也要杀整棵树；
- 权限：默认不写真实 ACL、profile 或系统策略；真机探针只能在显式 `--fence-live` 下执行（`run-tests.js`）；
- 写了就必须撤回：真机测试收尾要按台账撤掉自己写下的 ACE、还原根内路径的原始安全描述符、删掉自己建过的容器 profile（`crates/kernel/src/kernel/detail/confine/`）（端到端收尾调 `--fence-clean`，它走全量的 `confine::clean_all`；单测 / 探针的夹具调 `--fence-clean-local`，它只按**这个产品根**的台账收尾、不扫全机 profile；`confine` 的 ACL 契约测试调 `confine::clean`）。**单测 teardown 不得调 `--fence-clean`**：它按 `Solomni.Agent.` 前缀删全机 profile，会误伤并行探针；作用域由 `tests/windows/probes/container.rs` 的 `local_cleanup_only_releases_its_own_fixture` 钉住。并把回收结果如实打印——不许留下没人管的痕迹。例外只有机器级（`scope=machine`）授权：它是跨会话复用的产品级只读状态，`clean` 默认保留、测试之间复用，避免每次重写祖先 ACE（真机实测约 138 秒/次）；需要连它一起收干净时用 `--fence-clean` / `clean_all`。Windows 的视图盘同属本条：核心在 e2e 收尾总被硬杀，`--fence-clean` 虽也清扫视图盘登记与孤儿映射，编排收尾仍先按「映射目标 == 夹具根」自行撤盘符映射并清登记（`tests/cross-platform/e2e/orchestrator.js` 的 `reclaimFixtureViewDrive`），收不干净同样改判失败。
- 写 ACL 前先把记录落盘，写后核对（我们的 ACE 在不在、原有 ACE 集合有没有变少），失败就回滚；**不许用 `let _ =` 吞掉清理失败**，清不掉就返回错误；
- 临时目录：ACL 测试与探针不在共享临时根上授父目录 ACE——在自有 base 下再套一层 `target/`，父目录就是自有 base，home 也落在 base 内，收尾删整个 base；
- 配置：不得读取真实 `data/.home/`，不得覆盖用户设置；
- 日志和报告：写入 `target/` 下的测试目录，不把产物写进源码目录；
- 项目外写：借用系统工具链可以，但**缓存与临时一律在项目内**——`CARGO_HOME` 钉 `platform/<os>/`、`TMPDIR/TMP/TEMP` 钉 `target/tmp`（借用的构建探测也只写 `target/tmp/env-probe-<pid>/`，探完即删）；入口与终端直敲的环境契约见 [execution-ci.md](execution-ci.md) 的「本机开发回路」；
- 启动时清理系统临时目录里上次崩溃残留的 `solomni-*`，结束时快照 `~/.cargo` / `~/.rustup` 等缓存根，**新增即硬失败（零豁免）**；
- 并发：测试不得共享可变全局状态，除非明确验证并发语义（`run-tests.js`）；
- 时间和随机数：需要确定性时注入 Stub 或固定种子。

- 测试成功、失败、panic、取消和超时都必须走清理路径。不能只在 happy path 清理资源（`run-tests.js`）。

## 二、质量、冗余和静态检查

- 代码冗余检查不是一个"再写几个测试"的业务测试，而是质量门禁。

### 2.1 必查项目

- 检查项、命令与层级判定只有一份：见 [levels.md](levels.md) 的 T0。本节只补一条不进 lint 计数的人工判断：
- 未使用代码、死代码、无效分支和不必要包装层。

- 重复测试、重复 Fixture、重复 Fake 与跨层无理由重复断言也归这条人工判断；项目外写的判据见「一、隔离、清理与副作用」。

### 2.2 判定规则

- 质量检查失败按步骤记 `quality-fail` 或 `fail`（映射见 [levels.md](levels.md) 的 T0），不能折算成 `pass`；
- 工具缺失或环境不允许运行记录为 `env-skip`，不能静默跳过；
- 工具获取：开发工具链统一项目内、CI 与本机同一口径（`env.js setup` + `setup-dev.js`，见 [execution-ci.md](execution-ci.md) 的「CI」节）；CI 专用工具（突变测试的 `cargo-mutants`、工作流审查的 zizmor）用 `taiki-e/install-action` 预编译装，cargo-mutants 落项目内 `CARGO_HOME/bin`；**本地开发不引第三方**，用 `node setup-dev.js` 把清单（[dev-tools.js](../../dev-tools.js)）里的东西装进**项目内**（`cargo install --locked --root .tools`）；
- 前端工具链是**项目内 npm 依赖**：TypeScript 与 Playwright 固定在根 `package.json` + `package-lock.json`，用 `npm ci --ignore-scripts` 装进 `node_modules`；不装全局、不写用户目录，`node_modules` 不入库。浏览器优先用系统 Edge / Chrome，缺失时由 Playwright 下载到 `target/playwright/`（同样不入库）；CI 缓存这个目录，失败产物 `target/e2e-browser/` 随 job 上传；
- 尚未建立检查记录为 `gap`；
- 依赖重复不一定是错误，但必须有解释与治理记录：重复项只能写进 `tests/dependency-policy.json` 的 `allow`（crate、理由、复核条件三样齐全），未记录的重复即 `quality-fail`（`tests/gates/steps.js` 的 `duplicates` 步骤）；
- 重复代码检查不得诱导新增抽象。先判断重复是否属于同一职责，再决定合并、保留或记录原因（`run-tests.js`）。

- 当前 `node run-tests.js` 已执行 [levels.md](levels.md) 的 T0 全部九项：**步骤、可行状态（含报告里的 `fail` / `quality-fail` / `env-skip`）与环境跳过口径以该文 T0 生成段为准**；`env-skip` 不算通过，没有容差基线（注释契约的存量快照只减不增，见「五、门禁之外」，`run-tests.js`）。

- 三平台各自跑同一套检查（`.github/workflows/test.yml`）：clippy 只编译当前平台的 `#[cfg]` 代码（Windows 的容器围栏在 unix 上不存在，反之亦然），依赖上 Windows 走 native-tls、unix 走 rustls——所以**任一项都必须在三平台 CI 上分别成立**（`.github/workflows/test.yml`）。
- 格式偏差与平台无关，但路径先做**词法归一**（收掉 `.` 与 `..` 段）：同一个文件被多个测试目标用 `#[path]` 引用时（rustfmt 在 unix 上会报成 `tests/<目标>/../helpers/probe.rs`）不会被算成两个。

## 三、设计取舍的窄 allow 清单

- 有些 lint 指出的是**有意的设计取舍**，不是没修。这些一律**就近窄 allow + 写清理由**，不允许宽范围放行（`src/units/business/collab/service/collab.rs`）。下表只列设计取舍类 allow；测试装配用的空实现、字段级 `dead_code` 等不在此列：

| lint | 位置 | 为什么是取舍而不是缺陷 |
| --- | --- | --- |
| `too_many_arguments` | `src/units/business/collab/service/collab.rs` 的 `start`、`src/units/business/collab/service/slate.rs` 的 `restore`、`src/units/business/agentloop/domain/session.rs` 的 `new` / `restore`、`src/units/business/runtime/service/core.rs` 的 `Core::new`、`src/units/business/session_ops/service/guest_job.rs` 的 `new` | 全是**组合根注入的构造函数**：参数天然多，收口成参数对象只是把参数挪个地方、并让装配更难读 |
| `too_many_arguments` | `src/units/business/agentloop/engine/core_op.rs` 的 `core_operation`、`src/units/business/agentloop/engine/round.rs` 的 `converse_with`、`src/units/business/collab/service/discussion.rs` 的 `turn_with`、`src/units/business/collab/service/synthesis.rs` 的 `Execution::review`、`src/units/business/agentloop/engine/driver.rs` 的 `discussion_turn`、`src/units/business/collab/service/collab.rs` 的 `judge_clear` / `review_nodes` | 同一组参数（身份 / 工具面 / 通道 / 消息 / 出口 / 对照表 / 重填说明）：它们必须一路透传，收口成参数对象只是把参数挪个地方（`turn_with` 只服务内存测试通道） |
| `dead_code` | `src/units/business/runtime/api.rs` 的 `SessionOps::create_work` / `exists` 与 `TurnOps::is_running` 与 `LogOps::warn` | **入站契约是发布给前端的接口面**：二进制 crate 里暂时没有生产调用点的接口方法会被 `dead_code` 误报（`is_running` 是运行态的**权威查询**——`SessionView.running` 只是事件台对账副本，最终一致；`warn` 供呈现层降级提示） |
| `dead_code` | `src/units/business/transcript/domain/events.rs` 的 `enum SessionEvent` | 事件词汇里的字段**不全在 bin 的生产路径被读**（例如 `Push` 的 `kind` / `payload`、`Usage` 的用量与 `Rewound` 的行只被呈现层与状态派生读）；词汇就是线格式，字段随契约保留，删掉会让呈现侧拿不到事实 |
| `dead_code` | `crates/kernel/src/kernel/ports.rs` 的 `FenceCase` / `FenceVerdict` / `FenceGate::decide`，`src/units/business/tools/service/fence.rs` 的 `ToolFenceGate::decide` / `strict_refusal` / `unfenced_note` | 围栏裁决只在 Windows 生效；非 Windows 保留同一执行端口形状（`ProcessRunner::run` 的 `gate` 参数），调用方才不用处处按平台分叉。这些项在 Windows 生产路径使用，只在非 Windows 的 bin 目标没有调用点，`dead_code` 是误报 |
| `too_many_arguments` | `src/presentation/cli.rs` 的 `run`、`src/units/business/session_ops/service/create.rs` 的 `guest_boot` | 转录中心入口与 guest 起停打包：会话 / 默认 / 计划 / 沙箱 / 网络是同一段语义的一组输入，收口成参数对象只是把参数挪个位置，反而让入口与线程交接更难读 |
| `too_many_arguments` | `src/units/business/turn_state/domain/turn.rs` 的 `Turn::new`、`src/units/business/turn/turn/service/facts.rs` 的 `build_single` | 会话装配把"这一角色位的工具面 / 这一场单 agent 会话"一次说全（模块 / 沙箱 / 缺包 / 网络 / 形态 / 角色 / 档位）：`Turn::new` 是组合根注入的构造函数，`facts.rs` 取完事实后转交 `agentloop` 的装配机；收口成参数对象只是把参数挪个地方 |
| `too_many_arguments` | `src/units/business/turn/turn/service/turn.rs` 的 `single_say` | **测试用同步入口**（`#[cfg(test)]`）：会话 / 文本 / 回合 IO / 取消 / 短暂事件出口 / 登记处 / 探针是同一段语义的同一批输入，收口成参数对象只是把它们挪个位置（同 `continue_flow` 的取舍） |
| `too_many_arguments` | `src/tests/doubles/` 的 `core_with_pkgs_probe` | 测试装配要逐项控制端口（模块 / 通道 / 执行器 / 目录 / 历史 / IO / 包库 / 宿主探测）；收口成参数对象只会把同一批替身挪个位置，读起来更绕 |
| `large_enum_variant` | `src/units/business/turn_state/domain/live.rs` 的 `enum Session` | 两变体大小差得远，但装箱只换来一次间接寻址，却把"会话本体可直接移动"这个形状改掉 |
| `module_inception` | `src/units/business/turn.rs` 的 `pub mod turn` | 单元与子业务是**两级结构**（`src/units/business/turn/turn/`）：单元是登记种类的单位、子业务是切分单位，同名不是重复嵌套；改子业务名要连带动 `docs/turn/README.md` 与全仓 66 处 `turn::turn` 路径，只改名不减语义 |
| `unused_imports` | `src/units/business/catalog/registry/api.rs` 的 `pub use …domain::providers::ModelThinkingView` | 视图 DTO 的字段类型：生产在 domain 内构造，`api` 面是给呈现侧与装配替身（`src/tests/routes.rs`）命名的发布面；二进制 crate 没有外部消费者，rustc 把它误报成未用导入，删掉就得让用例绕过 `api` 去碰 `domain` |

- 新增 allow 必须同时更新本表；理由说不清的就不该 allow（`run-tests.js`）。

## 四、不变量断言账（生产代码里的 panic 面）

- 生产代码（不含 `src/tests/**` 与 `#[cfg(test)]` 之后）共 **31 处** `expect` / `panic!`：30 处是同一函数内可静态看出必然成立的不变量断言，1 处（进程启动线程失败）是进程级不可恢复错误。它们只允许出现在这种位置——`expect` 只是把「已判」写进代码（`run-tests.js`）。
- 互斥锁的 21 处 `.expect("锁")` 不计入：锁中毒说明进程状态已不可信，按既有约定直接失败。

| 位置 | 处数 | 为什么必然成立 |
| --- | --- | --- |
| `src/units/business/collab/service/{collab,pump,turn_io}.rs`、`src/units/business/agentloop/engine/round.rs` | 12 | 协作状态机的 `disc` / 任务链 / 工具上下文：进入这段之前刚判过存在，`expect("disc 已确认存在")` 与其后的 `expect("上臂已判存在")` 是同一判断的延续 |
| `src/units/business/prompt/{domain/prompt.rs,domain/refs.rs,service.rs}` | 4 | 模板变量缺失 = **装配错误**（`prompts/` 或调用方写错），不在用户输入路径上；启动即炸好过渲染出半截文案 |
| `crates/kernel/src/kernel/detail/process.rs` | 3 | `Command` 已声明 `Stdio::piped()`，`child.stdin` / `stdout` / `stderr` 的 `take()` 必为 `Some` |
| `crates/kernel/src/kernel/detail/confine/macos.rs` | 2 | `CString::new` 的两个入参是不含 NUL 的字面量与临时路径 |
| `src/units/business/tools/service/systool.rs` | 1 | `pending.get(path)` 的键由上一行同一函数算出 |
| `src/units/business/agentloop/engine/tools.rs` | 2 | 每个工具调用在上一行都被配对写入了执行结果 |
| `src/units/business/residents/service.rs` | 1 | `running.get_mut(&k)` 的键在同一函数内刚查过存在 |
| `src/units/business/provision/service.rs` | 3 | 三个待写路径都由同一函数 `join` 出来，必带父目录 |
| `src/units/business/turn_state/domain/decisions.rs` | 1 | `queue.pop_front()` 前刚取过队首 |
| `src/units/business/vm/detail/share_virtiofs.rs` | 1 | `children.last_mut()` 前刚 `push` 过 |
| `crates/kernel/src/kernel/detail/procs.rs` | 1 | 起进程启动线程失败即无法继续（进程级不可恢复错误） |

- 新增 panic 面必须同时更新本表；说不清「判据在哪一行」的，应返回 `Result`（`run-tests.js`）。

## 五、门禁之外：仓库卫生审查

- 门禁回答「这次改动有没有把代码弄坏」——零容忍、每次必过；**仓库卫生**回答「仓库里还欠多少、挂在谁身上」（`node run-hygiene.js`）——它只报，不拦：

```text
node run-hygiene.js            # 报现状：注释契约 + 内容卫生 + 语义卫生摘要
node run-hygiene.js --semantic # 展开语义卫生的全部可疑项（高置信 + 需判断）
node run-hygiene.js --semantic-only # 只跑语义卫生
node run-hygiene.js --strict   # 契约 / 内容有发现即非零退出（语义项默认不算）
node run-hygiene.js --strict-semantic # 高置信语义项有发现即非零（可选自查）
```

- **注释契约**（见 `docs/architecture/comments.md`）：判定只有一处（在这个脚本里）；门禁拿同一份判定逐条硬失败，零豁免（`run-hygiene.js`）。
- **内容卫生**（只报）：悬挂的缺口 id（已删 id 从 git 历史取）、docs 与根文档里指向不存在的 `src/**.rs`、引用的根文档不存在；
- 取不到 git 历史时如实写「没跑」，不当作通过。
- **语义卫生**（只报）：按 `git ls-files` 扫受控文本文件——Markdown 正文（跳过代码围栏）与 Rust / JS / YAML / TOML / shell / 批处理注释里的历史或待办措辞。
- 强词（`曾经` / `旧实现` / `旧格式` / `旧会话` 等）默认展开，弱词（`改成` / `以前` / `不再有` 等）默认只给数量与样例；`--semantic` 展开全部。<!-- hygiene-ignore -->
- 它**不建基线、不进 T0、不影响 `--strict`**；确认是当前语义的行加 `hygiene-ignore` 显式跳过。`--strict-semantic` 只对强词生效，给想拿它当自查的人。
- 词表与 `docs/architecture/comments.md` 的「行内」契约词表分开：后者是门禁硬判据，前者是全仓报告。
- **语义卫生的仓库内容不进 T0、不进 `TEST-REPORT-*`**：混进门禁只有两种结局——门禁天天红，或者开始放行，两种都不诚实。
- 门禁复用它的注释契约判定做零容忍检查（结构审查里的一条），并跑它的词法 / 语义扫描自测（测工具，不测仓库内容），见 [levels.md](levels.md) 的 T0。

## 六、产物落点（临时诊断与运行日志）

- 非源码产物只许落在下面两处，**不许平铺在 `target/` 根**——它是最容易攒出垃圾的地方（`gate*.log` / `e2e-*.log` / `probe-*.txt` 平铺会拖慢编辑器与搜索）：

- `target/logs/` —— 运行日志、门禁与端到端的原始输出、一次性诊断的 `.txt`；
- `target/scratch/` —— 一次性脚本与探针（`.mjs` / `.js` / `.ps1` / `.sh`）。

- 门禁自己写的每步日志仍在 `target/test-logs/`（按步骤名覆盖、不累积），测试隔离根仍在 `target/test-scratch/`；
- `target/` 根只留工具自己读的那几份（`test-report.json`、`e2e-report.json`、`.rustc_info.json`、`CACHEDIR.TAG`、`.dep-graph.json`）。
- 平铺即视为没收尾。

## 检查
- 资源边界与清理 → `node run-tests.js` 的项目外写与清理检查。
- 质量门禁 → `node run-tests.js` 的 T0 全套。
- 仓库卫生 → `node run-hygiene.js`（只报不拦，收紧只能往下）。

## 路由
- 测试层级与 T0 清单：[levels.md](levels.md)
- 入口与 CI：[execution-ci.md](execution-ci.md)
- 注释契约：[../../ARCHITECTURE.md](../../ARCHITECTURE.md)
- 开发工具清单：[../../dev-tools.js](../../dev-tools.js)
- 围栏与内核细则：[../kernel/README.md](../kernel/README.md)
