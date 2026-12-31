# 执行入口、报告与 CI

> 定位：测试执行入口、报告状态、成功标记与 CI 流程的唯一权威。
> 效力：规范｜核对：2026-12-24｜依据：`run-tests.js`

## 适用与判据
- 跑入口、读报告、认成功标记、发布 CI 报告时以本文为准（`rules/testing/execution-ci.md`）。
- 违反由 `node run-tests.js` 与 `.github/workflows/test.yml` 的 gate 判定。

## 一、执行入口与报告

### 本机开发回路

- 改一层、验一层用 [dev.js](../../dev.js)：固定子命令映射到 `cargo`，并注入 [env.js](../../env.js) 解析出的环境（工具链、缓存与临时目录全钉在项目内）：

```text
node dev.js test      # 单元测试（--bin solomni；完整 L1（两个 bin + 全部 workspace crate）见 node run-tests.js --only=unit）
node dev.js fmt       # T0 格式（cargo fmt --all -- --check）
node dev.js clippy    # T0 静态检查（cargo clippy --workspace --all-targets --all-features --keep-going -- -D warnings）
node dev.js run -- <命令…>   # 透传：任意命令用同一份项目内环境执行
```

- **命令只经入口跑**：`node dev.js …` / `node run-tests.js` / `node start.js` 都注入同一份环境解析；`node dev.js run -- <命令…>` 是唯一透传口（任意命令——cargo、rustfmt、clippy、node、cc——环境、缓存与临时目录不变）。**宿主环境必须显式**：`node dev.js --ambient run -- <命令…>` 才改用宿主工具链与环境，并在 stderr 说明缓存与临时目录可能落到项目外；它只给对照排查用，验收不认。
- **入口 node 也统一项目内**：`run-tests.js` / `dev.js` / `start.js` / `setup-dev.js` / `tests/ci-e2e.mjs` / `tests/coverage.mjs` 启动时项目内 node（active.json 解析出的 `nodeBin`）在场即 re-exec 到它（`SOLOMNI_NODE_REEXEC` 守卫防循环），下游所有 `process.execPath` 随之统一；宿主 node 只点火（与 cargo 同构）。项目内 node 缺失或起不来：如实回退宿主继续。CI e2e 入口的环境与门禁同源（`tests/lib/proc.js` 的 `buildEnv`：env.js 解析 + 项目内工具链与 `.tools/bin` 前置 + 临时钉项目内 + 围栏开关）。
- **要在终端直接敲 `cargo`，先按 `env.js` 注入环境**：`CARGO_HOME=platform/<os>/cargo`、`RUSTUP_HOME=platform/<os>/rustup`（借用 PATH 上的 rustup proxy 时保留系统的 `RUSTUP_HOME`——它靠这个找 toolchain）、`TMPDIR` / `TMP` / `TEMP`=`target/tmp`、`PATH` 前置 `platform/<os>/cargo/bin`、`.tools/toolchains/active.json` 登记的项目内工具链 bin（python / node / cc，判据与产品侧 `src/entry/toolchains.rs` 的 compose 同一套：target 相符、bin 只认相对普通组件且目录在场、工具 env 非空键值导出）、Windows GNU 的 `.tools/mingw64/bin` 与 POSIX 项目内 Zig cc 的 `.tools/toolchains/<target>/cc/<version>/bin`（门禁另外前置 `.tools/bin`，`setup-dev.js` 预编译装的开发工具在那里）；宿主 PATH 垫底如实回退。具体值以 `node env.js` 的解析结果为准（机器可读：`node env.js --print-env`，含 `nodeBin` 与工具链在场事实）；IDE / rust-analyzer 同配置。
- **未注入就不要敲**：裸 shell 的 `cargo build/test/fmt/clippy/install` 会用 PATH 上的系统工具链（Windows 多为 msvc，缺 `link.exe`；门禁与 CI 用项目内 GNU），缓存与临时目录也会落到项目外（项目外写零容忍，见 [quality-isolation.md](quality-isolation.md) 的「项目外写」）；只把 `platform/<os>/cargo/bin` 加进系统 PATH 却不给 `RUSTUP_HOME`、用 ambient cargo 装东西，同样不成立。
- **原因**：①工具链一致性——不注入就用 PATH 上的系统工具链（Windows 多为 msvc）；②项目外写零容忍——`CARGO_HOME`、临时目录必须钉在项目内（[quality-isolation.md](quality-isolation.md) 的「项目外写」）；③门禁解析器与 CI 用同一份环境（[env.js](../../env.js)），手工绕开会让本地结论与 CI 对不上。

- 纯**叙述型文档**改动用审查模式（不跑 cargo、单元、平台目标与 L4，不改源码/受版本管理文件并写本次报告；`structure/graph` 按设计覆盖被忽略的仓库根 `Structure.html`）：

```text
node run-tests.js --docs             # 文档审查 + 结构审查（本地纯文档任务）
node run-tests.js --audit=docs       # 只跑文档审查（CI docs job）
node run-tests.js --audit=structure  # 只跑结构审查（CI structure job）
```

- `--docs` 同时跑文档审查（门户存在 / 链接、根文档路由、模板、生成段）与结构审查（代码↔文档结构：unit-map、提示词键表、systools、links.yaml、注释契约、依赖方向、术语口径、文件面与进程面、测试目标 / 孤儿 / `#[ignore]` 等；不编译），报告标 `mode: "docs"`。CI 把两者拆成独立的 `docs` / `structure` job，`--audit=docs|structure` 只跑其中一路（structure 报告 `mode: "structure"`）。
- `docs/presentation/contracts.md` 是机器契约文档（ROUTES 表由 Rust 测试消费），改它仍要走全量；同时它是文档，文档审查也会查它的链接。
- 多个模式同时出现时 `--coverage` 优先于审查模式，`--docs` 优先于 `--audit`；`--skip-audit` 只作用于全量模式。`--list` / `--only` / `--changed` 在模式判定之前处理（查询或子集，不写报告）。纯文档任务不要为了凑流程跑全量。

- 迭代到一定段落、要按门禁判一次时用完整入口的**质量 job 模式**（T0 全套 + L1 单元 + 四个平台目标 + 前端冒烟 + 开发回路 / 依赖哈希 / 变更分流 / 环境引导 / 突变工作流自检，只省 L4）：

```text
node run-tests.js --skip-e2e
```

- 注意：`node dev.js test` 与 `node dev.js fmt`、`node dev.js clippy` **都预期全绿**——T0 九项的步骤、可行状态与环境跳过口径见 [levels.md](levels.md) 的 T0 生成段；`env-skip` 不算通过，没有容差基线。
- `--strict-env`：必装工具（rustfmt / clippy / cargo-audit / cargo-deny）缺失或取不到 advisory 数据时，这几步记失败而不是 `env-skip`；交叉 target 属可选项，不受影响。CI 的 `quality` job 固定带它，本地开发默认不带（离线机器仍能跑其余项，缺项如实体现在报告里）。
- 用例默认**并行**跑；排查并发 / 隔离问题时用 `node run-tests.js --serial`。覆盖率是独立的报告步骤：`node run-tests.js --coverage`（见下文「覆盖率报告（Linux）」，只报不拦——不达标出回执，`--strict` 才判失败）。

### 完整本地入口

```text
node run-tests.js
```

- 当前入口的实际顺序是：

1. `cargo build`（并打印安全模式 / 真机围栏模式说明）；
2. 运行 `solomni --doctor`，记录当前平台和围栏能力；
3. `T0 编译（--all-targets）`（硬失败）；
4. `T0 结构审查`（文档审查 + 结构审查；硬失败；判据实现在 `tests/gates/structure/` 与 `tests/gates/docs/`，逐条清单以 `node run-tests.js --list` 为准，判定口径见 [levels.md](levels.md) 的 T0）；
5. `T0 格式（fmt --check）`（硬失败）；
6. `T0 静态检查（clippy）`（硬失败）；
7. `T0 编译告警`（硬失败）；
8. `T0 交叉静态检查`（本宿主登记的各 target）（**开发机专属**：有交叉 C 编译器时跑 `cargo clippy --target … --all-targets -- -D warnings`，没有就退回 `cargo check --target … --all-targets`——前者与原生门禁同口径，兜平台专属 `#[cfg]`（含测试）的告警与类型错误；target 与交叉 C 编译器都来自 `dev-tools.js` 的 `targets` / `zig` 两段，target 未装或工具链起不来 = `env-skip`；**CI 上记 `skip-platform` 直接跳过**，因为 PR 的 Windows / Linux 原生矩阵各自 `--all-targets` 已覆盖；macOS 由手动工作流按需跑同一份）；
9. `T0 依赖重复（cargo tree）`（硬失败；重复项必须写进 `tests/dependency-policy.json` 的 `allow`——crate、理由、复核条件三样齐全，未记录即失败）；
10. `T0 供应链（audit/deny）`（工具缺失或取不到 advisory 数据 = env-skip）；
11. `L1 单元（主程序 + 全部 workspace crate）`（默认并行；`--serial` 改为串行，仅诊断用）；
12. 逐个运行四个测试目标 `cross-platform` / `windows` / `linux` / `macos`（同样默认并行；非本平台、整目标按平台门控跳过（用例全被 `cfg_attr(not(target_os = "…"), ignore = "…")` 挡下）的记 `skip-platform`，本平台目标 `ignored > 0` 即失败）；
13. 前端冒烟；
14. 开发回路自检（`tests/dev-loop.mjs`：`dev.js` 的子命令表与"环境没就绪就如实拒绝"）；
15. 依赖哈希工具自检（`tests/pins-tool.mjs`：`pins.js` 的台账解析 / 来源推导 / 原地重写；不碰网络）；
16. 变更分流自检（`tests/ci-changes.mjs --self-test`：`code_changed` / `docs_changed` 两个谓词、`include_str!/include_bytes!` 文档消费、失败兜底）；
17. 环境引导自检（`tests/env-bootstrap.mjs`：`env.js` 的下载 / 续传 / 结构判定 / sha256 闸、**借用门槛**、**Zig cc 自举**与**开发工具预编译安装链**，见下文；MinGW 仅 Windows 真跑，Zig 仅 Linux / macOS 真跑，时限 5 分钟）；
18. 突变工作流自检（`tests/mutation-workflow.mjs`：plan 落盘的 `matrix` 是对象且被 workflow 消费、分片 0 起（k<n）、数变异体的管道缓冲、**没有分片报告必须失败**、**缺片必须判红**、发布 job 先确认报告再重建分支）；
19. 存在编排器时运行 `L4 端到端`（编排器会**现场构建 indexer**：编译器版本进日志，构建失败即失败；`--skip-e2e` 时这一步整步不出现）；
20. `T0 项目外写`（快照项目外缓存根，新增 / 变化即硬失败；顺带清理系统临时目录里上次崩溃残留的 `solomni-*`）；
21. 写入 `target/` 下的 `test-report.json` 并打印 `TEST-REPORT-OK` 或 `TEST-REPORT-FAIL`；平台缺口账为空时再打印 `TEST-REPORT-ACCEPTED`。

- `--docs` / `--audit=docs|structure` 是**独立模式**：只跑上面的第 4 步对应的审查（`--docs` 两者都跑），报告 `mode: "docs"` / `"structure"`，不打印 `TEST-REPORT-ACCEPTED`。

### 选择性执行（`--list` / `--only` / `--changed`）

- `node run-tests.js --list [--json]` 是模式 / 车道 / gate / 步骤 / 标记的**唯一清单**（数量随常量变化，不在这里写死）；同一份数据由 `tests/gates/registry.js`、`tests/gates/steps.js` 与 `tests/lib/markers.js` 提供，`--only` / `--changed` 的取值也从这里读。
- 车道没有第二份顺序表：一条 gate 属于哪条车道由它的 `lane` 字段决定，报告里问题的次序由 `GATES` 的声明顺序决定。自测车道 `--only=selftest` 同样不是手工表——它 = 标了 `selftest` 的 gate，而这些 gate 本就在结构车道里跑，所以门禁自检是验收必经而不是旁路诊断。新增 gate 只在 `GATES` 登记一处即进道；登记了却没进车道的情形不存在。
- `--only=<gate|lane|step>`：只跑需要的那几项（步骤依赖自动补齐；`--only=full|docs|structure|selftest` 是车道别名）。
- `--changed [--run]`：按工作树与 HEAD 的差异反查受影响的 gate、步骤与建议车道（默认只打印，`--run` 才执行；门禁引擎自身改动按全量处理）。
- **报告只由车道级运行产出**：`full` / `docs` / `structure` / `--only=<车道>` 才写 `target/test-report.json`、才打 `TEST-REPORT-*`；任意 gate 或步骤子集不写报告、不能当验收。

### 测试计划（`--plan` / `--unit` / `--tier` / `--journey`）

- 测试清单的唯一声明处是 `tests/specs/<单元>.yaml`（一条用例一行：`id` / `tier` / `note`，可选 `platforms` 限定平台）；`node run-tests.js --plan` 打印按声明解析出的计划（单元、层级、派发的 cargo 模块 / 平台目标 / 旅程段），与下面三个过滤器叠加就是"看子集会跑什么"。
- `--unit=<单元>[,…]` / `--tier=<T1..T5>[,…]` / `--journey=<id>[,…]` 是**子集执行**：维度间"与"、维度内"或"；旅程自动带上前置段（`tests/journeys/index.js` 的 `deps`）。cargo 用例按模块路径前缀成组跑，平台目标按 `--test <name>`，旅程经 `E2E_JOURNEY` 传给编排器。
- 过滤器命中 0 个用例判失败：cargo 对匹配不到的过滤器同样退 0，那种绿是假绿（`run-tests.js` 的 `plan.lib` 派发检查 `passed > 0`）。
- 子集不写 `target/test-report.json`、不打 `TEST-REPORT-*`，因此不能当验收；验收仍是车道级整跑。
- `platforms` 不含本平台的用例不派发，`--plan` 与子集运行逐条打印「本平台不适用（platforms 里没有 <平台>）」：这条用例在本平台没有合同，不是「本机缺能力」——后者走 `[探针]` / `env-skip`，CI 的 `--fence-live` 不容忍。
- 子集里的 `[探针]` 跳过逐条打成 `[env-skip] <模块>：<原因>`（与整跑报告 `envSkips` 同源，`tests/adapters/inproc.js`）：`env-skip` 不算通过，这条绿只说明本机验不了；跳过不可见就是假绿。
- 声明与实现对不上（模块文件被搬走、旅程没登记进清单、`tier` 写错、有 `#[test]` 的模块没声明）由门禁 `structure/specs` 判红，不会静默少跑。
- 派发形态收在 `tests/adapters/`（`inproc` = cargo 测试模块、`cli` = 独立测试二进制、`http` = 经 HTTP 驱动真二进制的旅程）；新增或替换一种形态只加一个适配器，并在 `tests/lib/plan.js` 的 `ADAPTER_OF` 登记，编排器与 spec 声明都不用改。

- 每一步都有墙钟上限（默认 8 分钟；L4 20 分钟，环境引导自检 5 分钟；VM live 3 小时）：超时即硬失败，证据记进报告的 `timeouts`，不会把本地入口或 CI job 拖到外层超时。每步用时记在报告的 `ms`，超预算的标 `[slow]`（只报不拦）。

- 报告里的 `L1` / `L4` 是入口的步骤名：`L1` = T1 单元，`L4` = T5 端到端；四个测试目标按目标名逐步记录。

- T0 与业务测试在同一次运行里出结果，但结论分开记：质量失败不能被业务测试通过抵消，反之亦然。

> L4 端到端在 `tests/cross-platform/e2e/root/` 下**现场生成**夹具：`orchestrator.js` 把产品根的
> `prompts/`、`systools/` 与三个真模块（`harvest` / `render` / `indexer`）拷进去再启动产品；
> `root/runtimes/` 是**运行包夹具的源**（入库），每次复制进夹具的 `data/runtimes/`——产品从安装根的 `data/runtimes` 找运行包。
> 夹具的 `data/` 是运行期盘面（登记处、会话、日志、台账、运行包），每跑一次整块重建、不入库
> （`tests/cross-platform/e2e/.gitignore`）。这些副本是**运行时副本、不是文档面**——
> 不要手改、不要当文档审计；要改就改产品根的那一份，副本每次重跑都会覆盖。
> 安全模式（默认）不给真机围栏授权。Windows 上没有容器授权时「本机围栏」策略不可选，而没有围栏就没有版本控制工作台，
> L4 的旅程依赖「带围栏 + 版本控制」，因此这一步在 Windows 安全模式下如实记一条 `[探针]` 跳过、不判失败；
> Linux / macOS 的宿主围栏不写 ACL，照常跑完整旅程。真机围栏（`--fence-live` / CI 的 `e2e` job）才跑完整 L4。
> 不要用「无沙箱 + 无版本控制」冒充：那会改掉工作台的私有根语义，等于换了一条旅程。
> 真机围栏下的 `shell` 段除零模块 shell 外，还钉**本机回环中继的端到端判据**：把转录中心真在听的端口报进
> `local_ports`，容器内必须拿不到应答——宿主侧在拨号之前按进程归属拒（`crates/kernel/src/kernel/detail/container/relay.rs`），
> 签名是「连上就被关、收不到任何字节」（`ECONNREFUSED` 是端口没进清单的签名，两者都由同一次调用的
> **对照端口**分辨：对照端口必须真通，否则等于中继没起来也算通过）。能力按这台机器落不落得出中继声明
> （`src/units/business/sandbox/domain/host_exec.rs` 的 `net_local_ports`），未声明时这次调用必须被拒绝执行。
> 仓库有项目内工具链（`.tools/toolchains/active.json`）时，编排器把 `.tools/` 链进夹具根：产品按**产品根**找工具链，
> 夹具根没有就会回落宿主 PATH；宿主解释器装在用户目录（scoop / nvm）时容器围栏里跑不到。CI 与本机同样经 `env.js setup` 装齐项目内工具链；只有真没有（如本地未装置备）才保持宿主回退。

### 环境引导自检（`tests/env-bootstrap.mjs`）

- `env.js` 跑在门禁与产品**之前**（`start.bat` / `node env.js setup`）：它坏了等于用户装不上环境。这条自检用**真实子进程**（`<临时根>/env.js setup --yes`）+ **本地应答源**把 Windows 的 MinGW 引导链逐条钉住，并钉住**借用门槛**（借来的 cargo 能打印版本但构建不了、或低于根 Cargo.toml 的 `rust-version` 时必须拒绝借用）；POSIX 上把 Linux / macOS 的 Zig cc 引导链逐条钉住（宿主 cc 可用时零下载、缺失且同意后才装、无 TTY 不下载、sha256 闸、`--target=` 翻译、macOS 缺 CLT 的准确前置）；只写 `target/test-scratch/`、不碰外网、不装 Rust（假 cargo / rustc）。另跑一次只读的 `node env.js` 自诊断：状态里必须始终有 `build:` 结论，借用不可用时明说"不借用"；并钉住工具链注入判据（active.json → PATH 前置 / `nodeBin` / 在场事实：target 不符不注入、不安全或不在场的 bin 不进 PATH、未登记回退宿主）、python/node 安装链（同意闸、sha256 闸、探针闸、台账身份、active.json 登记、在场跳过）、跨语言安装身份钉住（与 Rust `install_identity` 共享常量）、入口 re-exec（项目内 node 接管 / 守卫防循环 / 未登记与起不来回退宿主）与开发工具预编译安装链（`ensureDevCrate`：sha256 闸、版本旁证、同意闸、未登记报缺、无预编译源退钉住版本源码编译）。原样跑它：`node tests/env-bootstrap.mjs`。

| 场景 | 判据 |
| --- | --- |
| 整份下载 | 过 sha256 闸、解出 `dlltool.exe`、归档与来源标记都删掉 |
| 半截 + 同源标记 | 打向**记录下来的那个源**、带 `Range: bytes=<分片末尾>-`、续完装好 |
| 半截但没标记 | 从头下（不带着未知来源续传） |
| 结构不对（能下完但不是归档） | 退出 1、明说结构不对、删掉归档、不装 |
| sha256 不符 | 退出 1、报台账值 / 实际值 / 来源、**保留文件**；只有 `SOLOMNI_ACCEPT_ASSET_CHANGE=1` 放行 |
| 源不认 Range / 传到一半断开 | 退出 1、明说下载没完成、分片与来源标记都留着 |
| 借用来的工具链构建不了 | 退出 1、明说"借用不成立"与借来的 host、不打印 `environment ready`（替身：node 冒充 cargo，`--version` 能过、构建探测不过） |
| 借用来的工具链低于 rust-version | 不借用、改装项目内工具链；比较器与根 Cargo.toml 的声明由自检钉住（`meetsRustVersion`） |
| 项目内工具链装了一半 | 退出 1、说明项目内工具链构建不了、给"先卸再装"的修复步骤（下载中断会留下这种半套） |
| POSIX 宿主 `cc` 可用 | 退出 0、零下载、不请求夹具源、不装项目内 cc |
| POSIX 宿主 `cc` 缺失 + `--yes` | 退出 0、过 sha256、装出 `cc/gcc/g++/clang…` 包装、`--target=x86_64-unknown-linux-gnu` 翻成 Zig 认的形态 |
| POSIX 半个 Zig cc（只有 gcc） | 退出 0、重新下载安装、补出 rustc 要用的 `cc` 包装；已有 python 条目保留、cc 合并登记进 `active.json` |
| POSIX 宿主 `cc` 缺失 + 无 TTY | 退出 1、明说无交互终端不下载、指向 C 工具链与 `node env.js setup --yes`，不请求源 |
| POSIX sha256 不符 | 退出 1、报不符、保留归档、不解包 |
| macOS 缺 CLT | 退出 1、报 Xcode Command Line Tools / `xcode-select --install`，不下载 Zig |
| 工具链注入（active.json） | 项目内 python/node bin 前置于宿主 PATH、`nodeBin` 指向项目内可执行、工具 env 非空键值导出、缺项如实报；target 不符整份不注入，相对逃逸 / 绝对路径 / 不在场的 bin 不进 PATH，未登记回退宿主 |
| python/node 全装（`--yes`） | 探针在场、台账身份与指纹函数一致、active.json 按清单登记 bin 与版本、各请求一次、装完删归档 |
| python/node 在场重跑 | 零请求（探针在场不重复下载，产品装过的也不动） |
| python/node 无 TTY 无 `--yes` | 不下载、如实报未安装并指路 `setup --yes` |
| python/node sha256 不符 | 退出 1、报台账值 / 实际值 / 来源、保留归档、不装 |
| python/node 归档缺探针 | 退出 1、报探针缺失、不替换安装目录、临时目录清掉 |
| 安装身份跨语言钉住 | 同一份合成清单与 Rust `install_identity` 算出同一指纹（常量与 `src/units/business/provision/domain.rs` 的 `install_identity_is_pinned_across_languages` 共享） |
| 入口 re-exec | 项目内 node 在场入口改由它跑；守卫在场不再 re-exec；未登记 / 项目内 node 起不来照宿主继续并如实报 |
| 开发工具首装 | 过 sha256 闸、二进制落 `.tools/bin`、版本旁证（`<二进制>.version`）记清单版本、装完删归档、只请求一次 |
| 开发工具版本一致 | 零请求直接可用 |
| 开发工具版本不符 | 旁证与清单不符即换装，旁证更新到新清单版本 |
| 开发工具 sha256 不符 | 退出 1、报台账值 / 实际值、保留归档 |
| 开发工具无同意 | 无 TTY 不下载，如实返回不可用 |
| 开发工具未登记 | 清单没有该工具：如实报缺，不猜、不下载 |
| 开发工具无预编译源 | 退路 `cargo install --locked --version <清单版本>`，同一落点与版本旁证，不走预编译下载源（POSIX 夹具验） |

- dlltool 只在 Windows、Zig 引导只在 POSIX：各自平台缺的另一条路如实 `[探针]` 跳过，不算通过。开发工具的源码编译退路只在 POSIX 夹具验（Windows 夹具执行不了假 cargo.exe，打探针）。
- **引导链分工**：`env.js` 做 Rust / MinGW / Zig cc / Python / Node（Windows 另含 PowerShell 7）引导（`node env.js setup`；Rust 走 minimal profile，rustfmt / clippy 等组件由 setup-dev 按清单补）——运行前提与 Rust 同等待遇：缺就征得同意装进项目内（无 TTY 无 `--yes` 不下载），装完写产品台账身份（`data/.vm/state/deps.json`，与 Rust `install_identity` 逐字节同口径，两侧各有钉住用例）并合并登记 `active.json`；同时把 `active.json` 登记的项目内 python / node / cc（Windows 另有 pwsh）bin 前置进门禁与启动器子进程的 PATH（判据同产品侧 compose）。产品 `node start.js --provision --ensure=toolchain --yes` 仍是运行期用户的补齐入口（`kind: toolchain` 组别名只补缺项，按探针 + 台账身份判已装，全齐时打印「没有缺项，无需补齐」且不联网）；两条路共用同一安装路径与清单，产品补齐时按磁盘在场项重写 `active.json`。

### 依赖哈希检查（`pins.js`）

- `pins.js` 是维护工具，不在产品运行期用：`update` 按上游校验源刷新 `links.yaml` / `dependencies.yaml` 的哈希，`check` 只读比对，`bump smbd <tag>` 把 smbd 的 URL 与哈希一起换。

- 普通 PR 的 `structure` 只做**离线**检查：键配对、64 位十六进制、无死数据；不联网。
- `pins-check` workflow 只在手动与每周一跑 `node pins.js check`，只读、不写文件、不开 PR；失败只说明当前 pin 与上游不一致（或上游取不到）。
- 它不判断“有没有新版本”：当前 pin 的 URL 仍自洽时 check 会通过；新版本靠发布通知 / 人工 `bump`。

### 真机入口（本地）

```text
node run-tests.js --fence-live
```

- 仅允许在一次性 runner、VM 或明确授权的环境使用：它会改本机状态（写目录 ACL、建容器 profile）并创建容器身份。
- 普通开发机上**不要**开；本地默认安全模式（见 [quality-isolation.md](quality-isolation.md)）。

- **本地门禁的前提：仓库树没有被 Windows 写沙箱留下完整性标签。** 标签有两条互不相同的失败路径，判据与处置也不同（见下）。
- DSH 的 Windows 写沙箱后端（`@deepseek-ai/dsh-sandbox-windows-acl`）在授写权时给授权根设置 `SYSTEM_MANDATORY_LABEL_ACE`（Low、no-write-up、`(OI)(CI)` 可继承）。标签按**映像文件**生效：Windows 的进程完整性 = min(令牌, 映像)。但标签只对**继承到它的对象**生效：根目录打标后新建的子项才继承，已存在的子目录（例如 `target/`）可能没有标签，里面的测试二进制仍以 Medium 运行——所以"仓库根里的 cargo / rustc / 链接器 / 测试二进制 / solomni.exe 全以 Low 运行"并不总成立。判据要按**具体路径**查，不要只看根。它不随会话结束自动撤销。

- **路径一：Low 标签落在映像文件上 → 宿主进程以 Low 运行。** 以下失败都是**假失败**，不是产品缺陷：

- 写 `%TEMP%`（中完整性）被拒：链接器报 `Cannot create temporary file in …\Temp\: Permission denied`，产品自检报 `建自检目录失败：拒绝访问`（`--doctor` 的 `fs=false`），真机探针只能 env-skip（`run-tests.js`）。
- 改目录 DACL 被拒（错误码 5）：容器围栏装不上；
- 读用户目录下的解释器被拒：doctor 报「没有 python」、L4 真工具场景报 python 不可达；
- 拉子进程 / 抓管道受会话沙箱限制（Node 管道 stdio 被 EPERM、`status` 为 null）：把 stdout 重定向到文件再读（`stdio: ["ignore", fd, "ignore"]`），不要用管道。这一条与完整性标签是两件事。

- **路径二：显式 Medium 及以上 + `NO_WRITE_UP` 落在容器的授写叶子上 → 容器写不进。** AppContainer 令牌恒为 Low，写 Medium 对象被完整性检查挡掉，Win32 给 `1314`（`0x80070522`，`A required privilege is not held by the client` / 「客户端没有所需的特权」）。**宿主进程是 Medium，所以产品自身的写盘照常**——只有容器里的 shell / 模块工具（含经 shell 调用的 `solomni filetools`）写不进，不是 DACL 授权坏了。产品侧由 `prepare_fence` 授权后读标签如实报「落点的完整性标签」这一环（`FencePart::IntegrityLabel`，`crates/kernel/src/kernel/detail/acl/windows/label.rs`），不再报成功。

- **判据（两条都要查）**：

1. 路径一：对**根和实际要跑的可执行文件**分别跑 `icacls <路径> | findstr Mandatory`；任一处打出 `Mandatory Label\Low Mandatory Level` 就按下面处置。不要只看 `whoami /groups`：shell 可能显示 Medium，决定进程完整性的是映像文件上的标签。
2. 路径二：对**容器要写的叶子**（会话私有沙箱、模块 `userdata/`）跑同一条命令；合格标准是**没有 `Mandatory` 行**（未打标签）。打出 `Low` 对容器够用但会触发路径一；打出 `Medium` 及以上且带 `(NW)` 就是挡写。未打标签的对象不做完整性检查——那才是容器能写的正常基线（本机真实 UWP 包目录即无 SACL）。

- **处置，按优先级：**

1. 以「完全权限」启动会话：没有文件写授权就不会打标签，也不留残留（首选）；受限会话里可仅为单次执行申请放宽，批准范围仅限该次，且不替代真机围栏验收。
2. 提权还原级别（只清路径一）：`icacls "<根>" /setintegritylevel "(OI)(CI)Medium" /T /C`（只能在管理员窗口做）。复查时 `Mandatory` 行**仍在**：这条命令给每个对象写上显式 `Medium` 标签（目录形如 `Mandatory Label\Medium Mandatory Level:(OI)(CI)(NW)`，文件形如 `(I)(NW)`）。对 Medium 宿主会话没有影响，**但它恰好制造路径二**——所以这条命令不是完整清理，容器授写叶子还要按第 3 条摘掉标签。它也只清已有对象：被写沙箱再次授写的根会重新打上 Low，其下新建的子项（例如 `cargo clean` 后重编的 `solomni.exe`）继续继承——要从源头避免见第 1 条。
3. 提权摘掉标签（清路径二）：`icacls` **只能设级别、删不掉标签**，`icacls <路径> /remove *S-1-16-8192` 是空操作（它只动 DACL，标签在 SACL）。要调 `SetNamedSecurityInfoW` 带 `LABEL_SECURITY_INFORMATION` 传一份空 SACL（`AclRevision=2, AclSize=8, AceCount=0`），先清产品根再清子树，否则子项会从根重新继承。清完按判据第 2 条复查到没有 `Mandatory` 行。
4. 把二进制复制到未打标记的目录再跑（临时绕过）：`TEMP` 不要指进被标记的树，探针落在系统临时目录。
5. 换一台不受限的机器或交给 CI：跨平台与真机结论以 CI 为准。

- 随 DSH 分发的 `diagnose-windows-sandbox-acl` 只修 **ACL 侧**（补 `WRITE_DAC` / `WRITE_OWNER`、删显式 AppContainer 包 ACE），不碰完整性标签；产品的快照 / 还原只带 `DACL_SECURITY_INFORMATION`（标签在 SACL）。标签残留按上面第 1/2/3 条处理。

> 带 Low 标签时的一切围栏 / L4 结论都不可信：doctor 报 `fs=false`、读写 DACL 都 Error 5、python 在工具进程里不可达。
> 清掉标签后同一条 `node run-tests.js --fence-live` 应全绿、doctor 报 `fs=true net=true tree=true`。
> 换普通或提权（`High`）的 shell 不解决路径一——映像是 Low，进程照样是 Low；也不解决路径二——挡写的是对象上的标签，与宿主 shell 的级别无关。

### 虚拟机档与真机行为（本地 opt-in）

- 口径：虚拟机档的行为只钉**可观察面**——T5 旅程、经 `::api` 的行为用例（`tests/gates/structure/tests-api.js` 机器判 `src/tests/**` 是否碰 `service|domain|detail`）与黑盒驱动二进制的平台探针（`tests/<平台>/`）；直接构造实现分区并断言内部回执的用例不收。
- 总闸是 `SOLOMNI_VM_LIVE=1`（旅程与探针都读它）；产品侧只认 `SOLOMNI_VM_SHARE=copy`（开发 / 应急共享档）。其余变量归**测试夹具**：`SOLOMNI_VM_QEMU` / `SOLOMNI_VM_VIRTIOFSD` 是被登记进夹具 `settings.yaml` 的**工具路径**（`tests/cross-platform/e2e/orchestrator.js`），登记与否决定旅程这一趟算哪一档；`SOLOMNI_VM_GUEST` 点名虚拟根，不设就用产品给的值域（`/api/tiers` 里 vm 策略 `guest` 参数的 `values` = 清单装齐的那些，名字不写死在测试里）；`SOLOMNI_UNC_ROOT` 给第二个外部根。Windows 的 smbd 没有环境变量入口，走清单补齐或登记的 `smbd_path`。
- T5 旅程（`tests/cross-platform/e2e/driver.js` 的 `vm` 段）验对外行为：guest 内工具与 shell、私沙写回宿主、`guest_diagnose` 列出 guest 里的后台进程、按「停止」后 guest 不留残留进程、删会话销毁 guest 与共享守护进程而不动外部根；Linux 侧两趟（KVM + 9p / virtiofs）与 Windows 侧（WHPX + SMB/cifs，共享档按 guest 挂载表判实际 fstype）均已跑通这些判据。外部工作区子场景按**当次允许集**判四条：`shell` 读外部根被拒（共享主副本不进 shell 的围栏，判据在 `src/tests/permission.rs` 的 `workspace_read_grant_follows_the_module_declaration`）、声明 `permissions.fs.read: workspace` 的夹具模块 `wsprobe` 读得到宿主写下的 marker（这条才是「外部根真挂进 guest」的正面证据）、写外部根被拒且宿主目录不出现该文件、写私沙落回宿主。Linux 两变体与 Windows + SMB（含 `SOLOMNI_UNC_ROOT` 给的 UNC 外部根）均已按这一组判据验过；拒绝回执带 EACCES（errno=13），能与没挂上的 ENOENT 分辨——**别拿一个平台的结论顶替另一个平台，也别为了让旅程绿而删断言**。
- 共享后端按**实际形状**判，不按"配了什么"判（判据落在 `tests/cross-platform/e2e/driver.js` 的 `vm` 段）：它读 `guest_diagnose` 挂载表的 `fstype`，登记了 `SOLOMNI_VM_VIRTIOFSD` 就必须真挂上 virtiofs，没登记就必须真走 9p，静默回退判失败；日志各打一行 `[虚拟机档] 本次共享档 = …`。两变体各跑一次：9p 那趟要本机确实拿不到 virtiofsd（登记为空**不等于**没有——产品会兜底用清单补齐的那份 `data/.vm/virtiofsd/virtiofsd`，所以要跑 9p 就得让那份真不在场：换没补齐它的机器，或在跑之前把它移开、跑完还原），virtiofs 那趟先补齐再登记路径。
- 统一 guest 虚拟根产物由两条 T4 探针判：`tests/linux/probes/guest_image.rs` 先经产品入口 `--provision --reset <虚拟根>` 从发布资产还原出同一份 `rootfs.ext4`，读超级块（块大小必须 4 KiB）与 debugfs 属性（`rdump` / `mke2fs -d` 拿不到的特权位与属主 / 属组按源镜像回填，setuid / setgid / sticky 三类各至少一条覆盖）；`tests/windows/probes/guest_image.rs` 验 Windows 同源消费的 ext4 超级块、`vmlinuz` / `initrd.img` 与 `guest.yaml` 的 `clients: [9p, virtiofs, cifs]` / `runtimes: [python, node, cc, gcc, bash, typescript]`。
- 这两条探针要联网下载统一产物（约 565 MiB），属**收口用**的真机档，不进 CI；缺 `SOLOMNI_VM_LIVE` / 缺 e2fsprogs / 没网络一律打 `[探针]`。开了它就把平台目标与 L4 的子进程预算放宽到 3 小时（`tests/gates/steps.js` 的 `vmLiveBudget`）。构建不再在用户机器上跑，构造工具（sfdisk / dd / debugfs / ar / unshare / mke2fs / chroot）只在 Linux 构建机上需要。
- 缺省宿主机跑不了虚拟机档：入口按 `env-skip` 记进报告（`node run-tests.js` 的口径：env-skip 不是通过）。真机证据只能在有 KVM / WHPX 的机器上手工产出——CI 的 runner 没有硬件加速，三个工作流都不设 `SOLOMNI_VM_*`。
- 统一 guest 虚拟根的构建与发布走 `.github/workflows/guest-image.yml` 的手动 `workflow_dispatch`（不是验收门禁）：固定 `links.yaml` 的 Debian 快照 → `solomni --build-guest-image` → 打包 `debian-13-amd64-<快照>.tar.xz` + `SHA256SUMS` → 发 `guest/debian-13-<快照>` release。Linux runner 要先放开 `kernel.apparmor_restrict_unprivileged_userns`（构造里的 `unshare -r` 需要非特权 userns，与 quality job 同一前置）；构建不需要 KVM。

### 宿主文件管理器真机档（本地 opt-in）

- 总闸是 `SOLOMNI_HOST_OPEN_LIVE=1`（只作用于 `tests/cross-platform/e2e/driver.js` 的 `reveal` 段）；不复用 `SOLOMNI_VM_LIVE` / `--fence-live`。未设时驱动打 `[探针]` 跳过本段、段内不做断言——`env-skip` 不算通过，CI 工作流都不设这个变量。
- 命令：`node run-tests.js --journey=reveal`（带 `SOLOMNI_HOST_OPEN_LIVE=1` 前缀或先导出环境变量）。前置条件：图形会话可用，且该平台 opener 可用（Windows `explorer.exe` / macOS `open` / Linux `xdg-open`）。本段只走工作区动作与宿主 opener，不依赖带围栏的版本控制工作台：只选中 `reveal` 时，Windows 安全模式（本机围栏不可用）不会触发 L4 的整段 `[探针]` 跳过（其它旅程仍按原口径）。外部根目录落在 `target/e2e-reveal-<pid>-ok|missing|file`（不写系统临时目录、不动仓库跟踪的夹具树），段末 best-effort 清理。
- 自动断言边界：只证明工作区根寻址正确且 opener 进程已拉起——内部 / 外部工作区正向 `reveal_workspace_root` 返回 200 且 `root` 非空（外部根与所绑目录同一落点），缺失外部根与同名普通文件回归 400 且 `error` 前缀如实（「工作区已不存在」/「工作区已不是目录」）；**不证明**窗口出现或定位成功——函数按设计不看退出码（explorer 成功也退 1），`xdg-open` / `open` 也可能拉起后异步失败。
- 人工判定：确认文件管理器窗口确实打开并定位到共享根（内部工作区为产品共享区根，外部工作区为所绑外部根）。三平台人工验收结论登记在 PR 说明；本机 / CI 未设开关时为 `env-skip`，不算通过；三平台未全通且未人工确认前，缺口 `workspace.reveal-host-launch-unverified` 保留在 `tests/cross-platform/gaps.yaml`。

### 覆盖率报告（Linux）

```text
node run-tests.js --coverage
# 等价于 node tests/coverage.mjs --collect
```

- 统计口径是 `tests/coverage-policy.json` 的三类风险区：产品 80%、平台/进程适配 60%、安全策略 100%；给了 `diff_base` 时另算变更行：新增 Rust 行 90%，安全桶变更行 100%。这些数字只用于报告回执，不是合并判据——覆盖率是风险下限，不是质量目标（[rules/testing.md](../testing.md) 一）。
- 只报不拦：`policy.reportOnly` 为 true 时，任一桶或变更行不达标只打印回执、退出码 0。它**不是验收闸门**：`gate` 不读 `coverage` 的结论（`tests/ci-gate.mjs` 的 lane 表里没有它），`continue-on-error` 让这份报告红了也不改变结论。**调度**：独立工作流 `.github/workflows/coverage.yml`（Linux；每周一 UTC 03:00 定时 + `workflow_dispatch`），不再随 PR 运行——只报不拦的观察指标不占 PR 的 critical path，也不再付每 PR 6.3 min 的 runner 成本。要卡线时本地加 `--strict`（`node tests/coverage.mjs --collect --strict` / `--report <txt> --check --strict`），那是一次性的本地判定，不改 CI 口径。
- 变更行用 `git diff <base>...HEAD -- "*.rs"` 的新侧新增行，只判报告里有执行面的行；测试文件、seam 与注释/空行不计。纯搬运（换文件、换路径限定、rustfmt 重排、统一改名）另作识别，不计入分母，三层判据依次是：整函数在抹掉注释与字符串、去掉路径限定后 token 相似度 ≥0.98；把 rustfmt 拆开的续行并成一条语句、成员链取末段、再按本次 diff 的等长增删块投票得出改名表（票数 ≥5 且占比 ≥80%）后逐字相同；最后才按「归一化后逐字相同、且本次 PR 触及文件的基线版本里出现过」兜底（每个基线键只抵一次）；回执打印不计的行数（`tests/coverage.mjs` 的 `movedLines`）。搬运行不是新逻辑，但新写的行照旧要覆盖——兜底只认基线里已有同形内容的行。`coverage.yml` 取全历史；手动 `workflow_dispatch` 可给 `diff_base`（例如 PR base sha）用于 `COVERAGE_DIFF_BASE` 做变更行统计，定时运行不给基线、只判风险桶。
- 统计前剔除 `src/tests/**`、`tests/**`、`*tests.rs` 与 `#[cfg(test)]` 到配对右花括号的整段；否则内联测试会把覆盖率抬高。`policy.excludes` 的显式 seam 豁免必须逐条写文件、行段与理由，评估时打印豁免行数。
- Linux 同时采集测试进程与产品子进程：先 `cargo llvm-cov --workspace --all-targets --no-report`，再用同一份插桩环境 `cargo build --bin solomni`，然后以 `E2E_COVERAGE=1` 跑 L4（优雅停止让子进程写 profile），最后合并 `*.profraw` 出报告。测试或 E2E 失败（坏跑）非零退出；桶与变更行不达标只打回执、退出 0。
- Windows 不判定行覆盖：Node 的 `SIGINT` 在 Windows 是 `TerminateProcess`，产品子进程来不及写 profile；只靠进程内报告会让产品桶假性不达标。macOS 不在本门禁内，避免为同一结论再付一份 runner。平台专有行为由各平台 `quality` 的真机探针与安全行为矩阵承担，不靠行覆盖替代。
- 工具缺失（`cargo-llvm-cov` 或 `llvm-tools-preview`）直接失败并打印安装命令，不再记 env-skip；`coverage.yml` 经 `env.js setup` + `setup-dev` 装进项目内（`cargo-llvm-cov` 落 `.tools/bin`、`llvm-tools-preview` 落项目内 rustup），与本机同一口径。
- 报告落 `target/coverage/`；未覆盖的生产路径在本次内补测或给出显式 seam，不留缺口条目。

### 突变测试工作流（手动 + 每周一）

- 范围**不在这里维护**：每个单元在自己的 `tests/specs/<unit>.yaml` 里用 `mutation` 块声明 `schedule`（`weekly` 进定时审计，`none` 只留给手动）与 `files`（精确到文件，不写 glob）。门禁 `structure/mutation` 判「路径存在、落在本单元目录、不重复声明」——搬文件漏改声明即判红，`cargo-mutants` 对不存在的 `-f` 静默跳过的问题就此关掉。
- 两种范围：`weekly`（定时审计集）与 `unit`（单单元抽查）；**刻意不做 `all`**——全量收益低（平台 `#[cfg]` 在别平台不编译、unviable/等价变异体多）、耗时长。
- 当前登记（生成段，不手写）：

<!-- BEGIN:mutation-scope -->
| 单元 | 文件 | 调度 |
| --- | --- | --- |
| `catalog` | `src/units/business/catalog/registry/detail/yaml_settings.rs` | weekly |
| `context` | `src/units/business/context/service.rs` | weekly |
| `kernel` | `crates/kernel/src/kernel/detail/launch.rs` | weekly |
| `kernel` | `crates/kernel/src/kernel/detail/ledger.rs` | weekly |
| `kernel` | `crates/kernel/src/kernel/detail/reveal.rs` | weekly |
| `kernel` | `crates/kernel/src/kernel/detail/unpack.rs` | weekly |
| `kernel` | `crates/kernel/src/kernel/domain/path.rs` | weekly |
| `llm` | `src/units/business/llm/detail/repair.rs` | weekly |
| `permission` | `src/units/pure/permission/domain/permission/base.rs` | weekly |
| `permission` | `src/units/pure/permission/domain/permission/profile.rs` | weekly |
| `permission` | `src/units/pure/permission/domain/shared_scope.rs` | weekly |
| `versions` | `src/units/business/versions/service.rs` | weekly |
| `versions` | `src/units/business/versions/domain/types.rs` | weekly |
| `vm` | `src/units/business/vm/domain/guest.rs` | weekly |
| `vm` | `src/units/business/vm/domain/exec.rs` | weekly |
| `vm` | `src/units/business/vm/service.rs` | weekly |
| `workspace` | `src/units/business/workspace/domain/scope.rs` | weekly |
| `workspace` | `src/units/business/workspace/domain/seats.rs` | weekly |
| `workspace` | `src/units/business/workspace/service/roots.rs` | weekly |

> 8 个单元、周检 19 个文件；本表由 `tests/specs/*.yaml` 的 `mutation` 块生成（`node tests/docs-sync.mjs --write`），不手写。
<!-- END:mutation-scope -->

- 安全纯逻辑必须在 `weekly` 里（`src/units/pure/permission/domain/permission/base.rs`、`src/units/pure/permission/domain/permission/profile.rs`、`src/units/pure/permission/domain/shared_scope.rs`、`crates/kernel/src/kernel/detail/launch.rs`）；安全面的突变存活率目标 **≥90%**，在阶段出口人工审计，不接 CI 门禁。
- 定时：`.github/workflows/mutants.yml` 的 `schedule: cron "0 4 * * 1"`（UTC 04:00 = 北京时间周一 12:00）。GitHub 只在**默认分支最新提交**上跑定时；同一提交若已有 `weekly` 结论（`all-caught` 或 `missed`），preflight 读 ci-mutation 分支上一次 weekly 的 meta.json 后跳过；`404`、坏 JSON、`timeout`、`baseline-failed`、`error` 都照常重跑。手动派发永远执行。
- 分片并行：`plan` job 先跑 `node tests/mutation-plan.mjs`（`cargo mutants --list --json --workspace` 数变异体，约 135 个/片、实测单个约 67s（构建 39.7s + 测试 27.4s）→ 每片约 2.5h；单个变异体测试时限 180s（`ci-mutation.mjs` 默认；宽泛变异会让串行 suite 大量失败变慢，60s 会把已杀误报 timeout）；weekly 现约 672 个 → 5 片），把 n 现算后喂给 `mutation` 的矩阵（`matrix: ${{ fromJSON(needs.plan.outputs.matrix) }}`），每片 `timeout-minutes: 300`（平台 job 上限 6h，留约 49% 余量）、`fail-fast: false` 各自给结论。手动与定时共用 `ci-mutation-run` 并发组且 `cancel-in-progress: true`：新的派发或定时会直接取消上一轮，旧提交不占 runner、新结论不被排队拖延；发布用的 `ci-mutation-publish` 组仍 `cancel-in-progress: false`，不让新 run 打断发布。
- 矩阵形状是**对象**：plan 落盘的 `matrix` 必须是 `{"include":[{"shard":"0/4"},…]}`（`tests/lib/mutation.js` 的 `matrixOf` 统一出对象）。喂裸数组时 GitHub 在求值阶段就报 `A sequence was not expected`，分片 job 根本不创建——工作流里两处（产出 / 消费）由 `tests/mutation-workflow.mjs` 钉住。分片号 **0 起**：`0/n…(n-1)/n`，cargo-mutants 的 `--shard` 要求 `k<n`（`n/n` 会被拒，是 run 46444428688 末片失败的根因）。
- 数不出来时退回固定 4 片并在日志告警；`cargo mutants --list` 的输出受 `maxBuffer`（`LIST_MAX_BUFFER`，64 MiB）约束——默认 1 MiB 会让它 `ENOBUFS` 并永远走回退，日志里 `PLAN-MUTANTS=0` 就是这条信号。
- `--list --workspace` 之后还按文件核对：声明在 `mutation.files` 却 0 个变异体的文件（重导出壳 / 没被 `--workspace` 选中的 package）直接让 `plan` 失败，不许静默缩水——旧列表把 `permission.rs` 与 kernel 五份文件 0 产出当了全捕获（12-06 的假绿）。
- 多 package：`ci-mutation` 用 `cargo metadata` 的 `manifest_path` 把文件归到所属 package，逐包调 `cargo mutants --package <name> ... --output mutants.out/<package>`（同一 `--shard k/n`；`--output <dir>` 会在 `<dir>/mutants.out/` 下落盘，所以先重建仓库根 `mutants.out/` 父目录再逐包跑，cargo-mutants 只建末级目录）；根 package 的测试目标是 `--bin solomni`，kernel crate 是 `--lib`，各包分别 `--test-threads=1`，总状态取最坏、退出码折回同一张表。
- 分片报告由 `tests/ci-mutation-merge.mjs`（逻辑在 `tests/lib/mutation-merge.js`）合并成一份（最坏状态优先：`baseline-failed` > `error` > `missed` > `timeout` > `all-caught`），跑在独立的 `merge` job。**缺片**（某片超时被取消没写报告，实收片数 < 期望 `body.shards`）与**一片报告都没有**（矩阵求值失败 / 全被跳过）都让合并 `::error` 非零退出（分别 `突变分片不齐` / `突变分片缺失`）——没有完整结论可发，`publish` 因 `needs.merge.result == 'success'` 不成立而不启动，`ci-mutation` 上保留上一次 weekly 结论，杜绝拿剩余片冒充完整结论的假绿。
- `publish` job 的顺序是硬约束：先取回 `mutation-report` 产物 → 确认 `target/mutation-report.json` 存在且非空 → 才把 `ci-mutation` 重建为空分支 → 写报告。反过来（先清空再查）会让「产物缺失」变成「分支被清空 + 只打一条 warning」。

```text
（本地，需自己装 cargo-mutants）
node tests/ci-mutation.mjs                        # weekly（从 spec 收集）
node tests/ci-mutation.mjs --scope=unit --unit=permission
node tests/mutation-plan.mjs                      # 只看这次会切几片（--json 打纯 JSON）
MUTATION_SHARD=1/4 node tests/ci-mutation.mjs     # 只跑第 2 片（k 从 0 起，1/4 即第 2 片）
（CI 用 .github/workflows/mutants.yml：手动派发，或每周一 12:00 北京时间自动跑 weekly）
```

- 入口与门禁共用同一份环境解析（[env.js](../../env.js)）：借用系统 `cargo` 可以，但 `CARGO_HOME` 与临时目录仍钉在项目内。
- 借用的门槛是**能构建且满足根 Cargo.toml 的 `rust-version`**：借用前编译并链接一个空程序，链接不了就当没有可用工具链（Windows 上 msvc host 缺 `link.exe` 是常见原因）；`cargo -vV` 的 `release:` 低于 `rust-version` 同样不借用——不拿旧 Rust 硬顶新 MSRV，改装项目内工具链。两种拒绝都如实报出原因（host / 借来的版本与要求），再走项目内安装。

- **开发环境同步**：换机器 / 换人开发时跑 `node setup-dev.js`（`--check` 只读校验）。它统一用**项目内**工具链（`platform/<os>/rustup`、`platform/<os>/cargo`），组件、交叉 target、项目内工具与前端 node 依赖（`npm ci` 装 `node_modules`）都装那里——**不写系统 `~/.rustup`、`~/.cargo`**；运行前提工具链（Python / Node）经 `env.js` 统一引导一并装进项目内（与 Rust 同等待遇），node/python 探测走注入后的 PATH；条目清单见 [dev-tools.js](../../dev-tools.js)。
- 交叉 target 按宿主登记（`dev-tools.js` 的 `targets[].hosts`）：只装本机能验证的目标——Windows 宿主装 Linux 目标、Linux / macOS 宿主装 Windows 目标、只有 macOS 宿主装两个 Apple 目标；注定 `env-skip` 的目标不排队。装机侧（`setup-dev.js`）与门禁侧（`run-tests.js` 的 `CROSS_TARGETS`）按同一份 `hosts` 过滤，宿主 key 只在 `env.js` 的 `osKey` 推导一次。
- 交叉 C 编译器是 `targets[].zig` 指名、`dev-tools.js` 的 `zig` 段给版本（与产品运行期的 cc 同源，下载源与校验值在 `links.yaml`）的那份 Zig，装到 `.tools/zig/<版本>`：`env.js` 的 `crossCC()` 把它包成 cc-rs 认得的 `CC_<target>` / `CXX_<target>` / `AR_<target>`（命令是「项目内 node + 包装器」，Windows 没有 POSIX sh 也同一个形态）。没有它时交叉静态检查只做类型检查，不起 C 依赖。它落 `.tools/zig`（进 CI 工具链缓存）；解包在 Windows 上用 System32 的 `bsdtar` 全路径（Git Bash 的 GNU tar 读不了 zip，还把 `-C D:\…` 的盘符当远程主机）；装不上只记建议项缺失、不中断环境准备。
- 清单分**必装**（rustfmt / clippy / cargo-audit / cargo-deny / typescript：T0 判据本身）与**可选**（交叉 target、交叉 C 编译器、llvm-tools-preview / cargo-llvm-cov、playwright）：`--check` 只对必装项非零，`--strict` 才要求全齐；缺可选项目不阻断开发，但报告里会如实记 `env-skip`。
- 前端依赖的版本只写在 `package.json` 与 `package-lock.json`，`dev-tools.js` 的 `npm` 组只登记「门禁要用哪个包、为什么」——装机方式是一次 `npm ci --ignore-scripts --no-audit --no-fund`（在 `setup-dev.js` 一处），清单不重复登记版本，免得锁文件一改就漂。CI 的 quality / e2e 各自仍跑 `npm ci`（与本入口幂等，重复执行无害）。
- 系统前置（`git` / `curl` / `tar`）只探测、不代装：项目不伸手系统包管理，缺了如实提示（`curl` / `tar` 缺时 `env.js` 的下载本来就会 die 指路；`git` 缺时影响面反查与覆盖率按全量降级）。
- **前端类型检查依赖**：根 `package.json` / `package-lock.json` 固定 TypeScript 7.1.2（原生编译器按平台装 optional dependency；升级前先在 Windows 上跑 `npm run typecheck`；7.1.2 要求 `src/presentation/web/assets/app/core/ws.js` 的 Promise resolve 显式传值以过 TS2810）；首次或换机后跑 `npm ci --ignore-scripts`（项目内 `node_modules`，不入库）。`frontend-typecheck` 步骤以 `tsconfig.json` 为工程文件运行项目内 TypeScript；缺 `node_modules` 时记 `env-skip`，CI 的 `--strict-env` 下算失败。

- 突变测试的测试目标**按 package** 选：根 package 固定只跑 `--bin solomni`，kernel crate 用 `--lib`；都串行（逐条变异单独复现，与门禁的默认并行无关）。只给根 package 的 bin 过滤参数会让别的 workspace crate 的变异体没有测试看见——kernel 抽成 `crates/kernel` 后的 151 个变异体就这样静默消失过。`cargo-mutants` 按「工具获取」策略在 CI 预编译装（见 [quality-isolation.md](quality-isolation.md)；一次性临时环境，不改本机）。已知**等价变异体**在仓库根的 `.cargo/mutants.toml` 的 `exclude_re` 里排除（每条都要写明为什么等价，当前 23 条）。

- 退出码语义（cargo-mutants）：`0` 全捕获、`2` 有未捕获、`3` 有超时、`4` 基线就挂。
- 只要不是 `0`，工作流变红并打印 `MUTATION-FOUND`（全捕获打印 `MUTATION-OK`）——**这是给人看的调查结果，不参与 `TEST-REPORT-ACCEPTED`，也不写 `ci-report`**。

- 结果分两处，**各推各的**（`ci-report` 由 `test.yml` 独占，突变不碰它）：

- **`ci-mutation` 滚动分支**（小文本，可 `git show`，无凭据也能读）：
- `git fetch origin && git show origin/ci-mutation:weekly/missed.txt`；键是 `weekly` 或 `unit-<单元名>`（规则只在 `tests/lib/mutation.js` 的 `reportKey`），**同一键每次覆盖、只留最近一次**，内容为 `report.json` / `meta.json` / `missed.txt` / `caught.txt` / `timeout.txt` / `unviable.txt` / `outcomes.json`。
- **Actions 产物 `mutation-report`**（完整现场，合并后的那一份）：`target/` 下的 `mutation-report.json`（含 `shardReports`）、`target/logs/mutation-*.log`（文件名带 `-shard-<i>-of-<n>` 与 package 名，i 从 0 起）、`mutants.out/<package>/mutants.out/`；各片的原始产物名为 `mutation-shard-<job-index>`。分支只留最近一次，历史看这里。

- 两个范围都只作调查：全捕获 = `MUTATION-OK`，否则 `MUTATION-FOUND`；`weekly` 由定时触发，`unit` 按需派发（`--scope unit --unit <单元名>`）。棘轮基线只在出现「已知容忍」的未捕获时再建。

### CI（GitHub Actions）：跨平台与真机的参考事实来源

- 跨平台验收工作流是 `.github/workflows/test.yml`，**两种触发：PR（目标 `main`，且已 Ready for review）与手动 `workflow_dispatch`**。合并 PR 的 `push` 不再触发本工作流（main 不重跑门禁、不碰 `ci-report`）；缓存播种在独立的 `.github/workflows/cache-seed.yml`（push 到 `main` 的清单路径过滤 + 手动派发）。Draft PR 的 `opened` / `synchronize` 仍会创建 run，但所有 job 跳过（不耗 runner，也不发布 `ci-report`）；标 Ready（`ready_for_review`）才跑验收，之后的推送同样重跑。
- **PR 验收只覆盖 Windows / Linux**：`quality` / `e2e` 的矩阵只有 `windows-latest` / `ubuntu-latest`。macOS 已移出 PR 矩阵与 `验收闸门`（GitHub macOS runner 池不足会把必填检查拖到数小时），改由独立的手动 `.github/workflows/macos.yml`（仅 `workflow_dispatch`）按需验证：不设 `验收闸门`、不写 `ci-report`，失败不会把同 sha 的必填检查刷红。平台步骤收在组合动作 `.github/actions/quality` / `.github/actions/e2e`（可复用工作流 `.github/workflows/quality.yml` / `e2e.yml` 只做 checkout / setup-node 与调用），PR 与 macOS 两条入口共用同一份实现；macOS 手动入口把质量与端到端合并在一个 `macos-latest` job 里顺序执行（只占一个 runner，避免 runner 池容量不足时排两次队），质量阶段失败时端到端不再执行。
- **同一 sha 已全绿时不重跑（仅 PR 事件）**：`acceptance-reuse` job 先查同一 `head_sha` 上本工作流的历史运行，要求那次 `验收闸门` 与本次分类要求的每条 lane 都 success；命中就只跑 `changes` / `acceptance-reuse` / `gate` 三条轻量 job，其余 lane 与 `publish-report` 全跳过，`gate` 的结论里带来源运行号。判据与 fail-closed 在 `tests/ci-reuse.mjs`（`--self-test` 13 例，与 `tests/ci-gate.mjs` 的自测同在 `acceptance-reuse` job 里先跑）；取不到数据、结论不是 success、sha 不符、事件是 `push`、或本次要求的 lane 那次没跑绿——一律照常全跑。`workflow_dispatch` 自身永不复用：它就是去拿他平台真机结论的入口。
- PR 验收 PR head 提交（`SOURCE_SHA`），报告的 `sha` 因此等于 PR 头；手动派发验收 `github.sha`。
- **并发取消**：同一 PR ref 的 `test-${{ github.ref }}` 组、以及独立覆盖率工作流的 `coverage` 组都是 `cancel-in-progress: true`：同一 ref / 组的新运行（新 push 或手动派发）直接取消上一轮，旧提交不继续占 runner。发布侧 `ci-report-publish` / `ci-mutation-publish` job 级并发仍串行等待，不能同时在写同一份报告分支。
- 矩阵 `windows-latest / ubuntu-latest`（`fail-fast: false`，一个平台失败不影响另一个出结论）；macOS 只在 `macos.yml` 手动跑。
- 来自 fork 的 PR 照跑测试，但不发布 `ci-report`（token 只读）。
- **Linux 分片的前置条件**：`quality` 在跑门禁前先记录 runner 的**原生状态**——`kernel.apparmor_restrict_unprivileged_userns` 的改前值与非特权 `unshare -Ur` 建不建得出（当前 `ubuntu-latest` 实测：开关 = 1、建不出），并就地核实「只给单个可执行文件授 `userns` 的 AppArmor profile」这条出路（在开关仍为 1 时装载后确实建得出，记为 notice；装载失败或不成立记为 warning，不判 job 成败），然后才把开关置 0（内核/发行版没这个开关或本来就是 0 就不动）。受影响面与出路因此每次运行都留机器凭证，不靠散文断言；步骤在 `.github/workflows/test.yml`。**这只改测试环境、不改判据**：产品在建不出命名空间的机器上仍按 `no-relay` 拒绝执行，并把原因与用户可执行的出路一并交出（`crates/kernel/src/kernel/detail/process.rs` 与 `src/entry/startup.rs`，文本在 `locales/zh-CN.ftl`）。两侧都有探针：正向 `tests/linux/probes/relay.rs`，受限现场 `tests/linux/probes/relay_restricted.rs`——后者在测试侧用只拦 `unshare(2)` 的 seccomp 过滤器造现场（同一个 syscall、同一个 `EPERM`），不需要 root、不改本机状态，所以不归 `--fence-live` 管。

- 平台相关的 job 是 `quality`、`e2e`；`changes` / `docs` / `structure` / `workflow` / `gate` / `publish-report` 是平台无关的 job。覆盖率报告（Linux，只报不拦、不进验收闸门）在独立的 `.github/workflows/coverage.yml`，缓存播种的 `seed` job 在独立的 `.github/workflows/cache-seed.yml`，都不是本工作流的 job：

| job | 跑什么 | 对应入口 |
| --- | --- | --- |
| `quality` | 平台门禁 + 供应链 + L1 单元 + 平台探针 + 前端冒烟 + 前端类型检查（tsc） + 开发回路 / 变更分流 / 环境引导 / 突变工作流自检（**跳过 L4 与结构审查**） | `node run-tests.js --fence-live --skip-e2e --skip-audit --strict-env` |
| `e2e` | L4 端到端 HTTP 与浏览器两条（自己构建产品，与 `quality` 并行） | `node tests/ci-e2e.mjs`（CI 专用；本地整跑用 `node run-tests.js --fence-live`） |
| `changes` | 判定 `code_changed` / `docs_changed`；从 base 取分类器副本，自测 + `include_str!/include_bytes!` 文档消费自检 | `node tests/ci-changes.mjs`（副本） |
| `acceptance-reuse` | 仅 PR 事件：取同 sha 的历史运行与 job 结论，判本次能否复用（命中则其余 lane job 全跳过） | `node tests/ci-reuse.mjs`（含 `node tests/ci-gate.mjs --self-test` 自检） |
| `docs` | 有文档变更：文档审查（门户 / 链接 / 根文档路由） | `node run-tests.js --audit=docs` |
| `structure` | 始终跑：结构审查（代码↔文档结构；文档与真相源比对 + 纯文本检查） | `node run-tests.js --audit=structure` |
| `workflow` | 始终跑：工作流静态检查（闸门 / 复用判定自测 + actionlint 阻断 + zizmor 固定 1.32.0 阻断，findings 即失败；只读 checkout 全部关凭据，发布 job 有行内豁免） | `node tests/ci-gate.mjs --self-test` + `node tests/ci-reuse.mjs --self-test` + `node tests/ci-publish.mjs --self-test`；`actionlint -no-color`（阻断；只吃 workflow）；`zizmor@1.32.0 --persona=regular --format=plain .github/workflows .github/actions`（findings 即失败；含组合动作） |
| `gate` | 汇总五个 lane 的结果（`changes` 的分类 + `docs` / `structure` / `workflow` / `quality` / `e2e`；`coverage` 不在其中），规则集里唯一代表代码/文档验收的必填检查；不产报告 | `node tests/ci-gate.mjs` |
| `publish-report` | 汇总三条 lane 的报告并发布 `ci-report` | `tests/ci-merge.mjs` + `tests/ci-publish.mjs` |

- **三路分流**：`changes` 输出两个谓词：

- `code_changed`：至少一个非叙述型文档路径（`docs/presentation/contracts.md` 也算代码——ROUTES 表由 `src/tests/routes.rs` 的 `include_str!` 消费）；
- `docs_changed`：至少一个文档路径（`*.md`、`docs/**`、`LICENSE`；contracts.md 同时算文档，文档审查也查它的链接）。

| PR | `docs` 文档审查 | `structure` 结构审查 | `workflow` 工作流静态检查 | `quality` / `e2e`（Windows / Linux） | `gate` |
| --- | --- | --- | --- | --- | --- |
| 纯文档 | 跑 | 跑 | 跑（恒跑） | 跳过（闸门判为合法） | 跑 |
| 纯代码 | 跳过（闸门判为合法） | 跑 | 跑（恒跑） | 跑 | 跑 |
| 混合 | 跑 | 跑 | 跑（恒跑） | 跑 | 跑 |
| 同 sha 已有全绿运行（Ready 复跑） | 跳过 | 跳过 | 跳过 | 跳过 | 跑（按复用证据判 skipped 合法，并标来源运行） |

- **结构审查始终跑**：代码变更会破坏代码↔文档结构（新增 `src/**/*.rs` 没进 unit-map），文档变更同样会（删 unit-map 一行、删提示词键表一个键、从 `docs/systool.md` 删表名）。所以它不是“纯文档检查”，而是两边都要对得上的门禁。
- 它平台无关，只跑一次，不放进平台的 `quality`。

- `quality` / `e2e` / `docs` 用 **job 级 `if` 跳过**；`docs` 名字固定，跳过就上报一条同名的 skipped。`structure` / `workflow` 恒跑（除 Draft、取消与同 sha 复用外不跳过）：它们的 `skipped` 只允许来自复用证据——`tests/ci-gate.mjs` 对这两路的 `allowSkip` 只在 `REUSED_RUN` 与 lane 清单命中时为真，没有复用记录时仍是恒为 false。
- `quality` / `e2e` 是矩阵 job，而 `jobs.<job_id>.if` 在**矩阵展开之前**求值（[GitHub 文档](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax#jobsjob_idif)），被跳过时不会展开成 `（windows-latest）` 等名字，只报一条名字带字面量 `${{ matrix.os }}` 的 skipped。按平台名配置的required context 因此永远停在 pending——纯文档 PR 会卡在「检查全绿/跳过，但不能合并」。所以平台 job 不进规则集。
- **规则集只要求固定名字的 `gate` 一项**，`docs` / `structure` / `workflow` 也不是 required context，它们的结论经 `gate` 进入合并判定。
- **不要改成 workflow 级 `paths-ignore`**：workflow 不启动时 required context 根本不会上报，会永远停在 pending。

- `gate`（检查名 `验收闸门`）在非 Draft 的 run 里始终运行，汇总五个 lane（`docs` / `structure` / `workflow` / `quality` / `e2e`）的 `needs.*.result`，按 `changes` 的分类结果与 `acceptance-reuse` 的复用证据判「跳过是否合法」（判定逻辑在 `tests/ci-gate.mjs`，自测 13 个样例，含「coverage 失败不参与判定」与「复用清单缺一条时那路 skipped 仍判失败」；`changes` 只提供分类输入，失败只告警、不单独判失败）：
- `code_changed=false` 时 `quality` / `e2e` 可以 skipped，`docs_changed=false` 时 `docs` 可以 skipped；命中复用时 `REUSED_LANES` 里列出的 lane 才可 skipped，未列出的仍按恒跑判（`.github/workflows/test.yml`、`tests/ci-gate.mjs`、`tests/ci-reuse.mjs`）。其余任何 skipped / failure / cancelled 都判失败。`changes` 自身不参与判定（它只是路由；失败时下游已按全量兜底），所以分类器故障不会单独阻塞合并，但真跑挂了的 job 一定会被闸门拦下。`gate` 不写 `ci-report`，结论只在 PR 检查项里。macOS 不在 PR 矩阵里，也不进 `gate` 的核对；它的手动结果不产生必填检查。

- `changes` 先跑分类器自测；全量入口的「变更分流自检」步骤也会跑同一个 `--self-test`。分类器**从 base 取副本**（`git show base:tests/ci-changes.mjs`）再执行——PR 改自己的分类脚本不能把自己判成全文档；base 还没有该文件时两路都跑。取不到 diff、空 diff 或未知路径时同样落回全量。
- 新分类器写 `code_changed` / `docs_changed`；分类字段缺失（例如 base 的分类器还没有该键）时，下游条件按 `!= 'false'` 兜底为全量跑，不会出现启动期全跳过。

- `publish-report` 把三条 lane 的产物（`structure-report`、`docs-report`、`test-report-<os>` 与 `e2e-report-<os>`）汇总：
- 平台的 quality / e2e 两份先用 `tests/ci-merge.mjs` 合并成该平台唯一的 `test-report.json`，再由 `tests/ci-publish.mjs` 发布。
- 一次 `ci-publish.mjs` 调用的所有文件（`meta.json` / `test-report.json` / `logs/*`）走 Git Data API 一次提交：取 ref → parent commit → 建带 `base_tree` 的 tree（内联 UTF-8 content）→ 建 commit → PATCH ref，共 5 个请求。不再逐文件 `GET + PUT /contents`（一个平台二十多份日志原来要五十多个串行往返，实测 2.1–2.4 min）。自测随 `workflow` job 跑：`node tests/ci-publish.mjs --self-test`。
- **任一半缺报告都补一条 `fail` 步骤**——"没跑到"不能读成"通过"。
- 两份产物的上传根必须都是 `target/`（发布端把它们 `cp` 进 `target/` 再找 `target/` 下的 `e2e-report.json`）；e2e 的夹具日志先收进 `target/e2e-logs/` 再上传，否则上传根会被抬到仓库根，报告落成 `target/target/` 下的 `e2e-report.json` 而被判成"没产出"。发布步骤为此留了一条布局检查：落到嵌套路径就让发布红，不静默丢 L4。
- Draft 的 run 里依赖 job 都跳过，发布也跳过：不拿空产物发报告。

- **报告统一到 `ci-report`**：该分支每次运行都会被重建为空分支再写入，只留最近一次运行。目录按 lane 分键：
- `runs/structure/`、`runs/docs/`、`runs/<os>/`。文档审查 / 结构审查与 Windows / Linux 平台共用同一个分支；macOS 手动验证不写它。
- 纯代码 PR 没有 `runs/docs/`，纯文档 PR 没有平台目录；读的时候按存在的 key 比 `sha`。`gate` 不写报告，别在 `ci-report` 里找它。

> **规则集**：`main` 的唯一必填检查是 `验收闸门`（`gate`）。`文档审查` / `结构审查` / `工作流静态检查` / 平台 job 都不是 required context——
> 它们跑不跑、跳过是否合法，都由 `gate` 按 `changes` 的分类汇总判定（工作流静态检查恒跑，`skipped` 一律不合法）；合并判定只看这一个检查名。
> **不要**把平台 job 或 `变更分流` 设为 required：平台 job 是矩阵 job，纯文档 PR 跳过时不会产出 `（windows-latest）` 这类名字（永远 pending）；
> `变更分流` 只是路由 job，卡住不应阻塞合并。
> 规则集是仓库外的事实（GitHub 设置），本仓由用户在 GitHub 设置里改；核实用只读命令：
> `gh api repos/<owner>/<repo>/rulesets --jq '.[].id'`，再取对应 id 的 `required_status_checks`。

- `workflow_dispatch` 的 `clean` 输入（`true`）跳过缓存恢复，按干净机器跑；PR 触发没有这个输入，缓存照用。缓存覆盖**项目内**路径，分两份：**工具链缓存**（`platform/<os>/rustup`、`platform/<os>/cargo/bin`、`.tools/toolchains`、`.tools/mingw64`、`.tools/bin`；key = `tests/ci-toolchain-key.mjs` 按 rust-version（根 `Cargo.toml`）+ `dependencies.yaml` / `links.yaml` / `dev-tools.js` 内容算 sha256（`Cargo.toml` 其余部分不进身份：lints / profile / 注释改动不触发冷装），不给 restore-keys——半套工具链比全新安装更坏；`cargo/bin` 里的 rustup 代理与 `rustup/` 里的工具链同进同出，只恢复一半时项目内 `cargo` 能打印版本却选不出 toolchain）；由 `cache-seed.yml` 与 `quality` 在未命中时保存（quality 在各 ref 按当前 ref 的作用域保存；e2e / coverage / mutants 只恢复，免得空 `.tools/bin` 抢住同 key）；**依赖与编译产物缓存**（`platform/<os>/cargo/registry`、`platform/<os>/cargo/git`，以及 `target/debug`；primary key = `Cargo.lock` 哈希 + `github.sha`，restore-keys 先按同一 lock 找旧提交、再回退 `cargo-` 前缀；e2e 浏览器缓存同样用 `package-lock.json` 哈希 + `github.sha` + 同前缀回退）。**不缓存 `target/` 根**（报告与日志必须来自本次运行）。
- **恢复与保存拆开**：所有 ref 都用 `actions/cache/restore`（PR 也能恢复 main 的缓存）；`cache-hit` 为 false（primary 未命中，可能只是从 main / 旧提交前缀恢复了）时按当前 ref 的作用域 `actions/cache/save`，且用 `always() && !cancelled()`：测试失败后也把这次编出的缓存存到自己的提交 key 下，同一 PR 的同一提交重跑用 primary 命中；新提交则仍从同 lock 的旧提交 / main 前缀恢复。save 失败不挡验收。GitHub 的 ref 缓存只对同 ref 及子 ref 可见，不会成为 main 的恢复源；仍计入仓库 10 GB 配额，所以只在未命中时保存。main 的缓存由独立的 `.github/workflows/cache-seed.yml` 播种：只在 `push` 到 main 且缓存键输入变化时触发（`Cargo.toml`、`Cargo.lock`、`dependencies.yaml`、`links.yaml`、`dev-tools.js` 与本文件）或 `workflow_dispatch`。Windows / Linux 各自恢复工具链缓存（与 quality 同一 key/path），未命中才装并保存；cargo 依赖与编译产物缓存未命中时，用 quality 的编译步骤子集暖缓存（`node run-tests.js --only=build,check,clippy,warnings,unit,target/cross-platform,target/windows,target/linux`，安全模式、不写报告）再保存，命中就跳过。自动矩阵不含 macOS：macOS 不再自动播种；需要 macOS 缓存时对 `main` 手动派发 `macos.yml`，由同一份质量步骤（`.github/actions/quality`）的 save 条件写回缓存。播种是缓存维护、不是验收门禁：job 级 `continue-on-error`（失败不改变 main 的结论）。手动派发到 main 的 quality 的保存仍留作兜底。缓存身份包含 `path`，改路径即新缓存项，首次冷启动重下一次。旧项由 GitHub 的淘汰策略回收，分两层：没配 `restore-keys` 的（工具链）失联后 7 天未访问即删除；配了前缀回退的（`cargo` / `coverage-cargo` / `playwright`）会被回退命中、不断刷新最后访问时间，7 天规则不触发，只在仓库缓存总量触到 10 GB 上限时按最后访问时间从旧到新淘汰——要立刻回收只能用 `gh api -X DELETE /repos/<owner>/<repo>/actions/caches/<id>` 逐条删。
- **CI 开发工具链统一项目内（与本机同一口径）**：quality / e2e / coverage 跑 `node env.js setup --yes`（Rust 经 rustup minimal profile，rustfmt / clippy 由 setup-dev 按清单显式补；quality / cache-seed 再跑 `node setup-dev.js --yes --required-only` 只装必装项，coverage 与本地全量）装齐 Rust / cc / python / node / 组件 / 供应链工具（供应链与覆盖率工具按 `dev-tools.js` 钉住的版本预编译装，上游无本平台预编译才退源码编译），探针在场即跳过；`setup-node` 固定 26 只作点火，门禁入口 re-exec 到项目内 node。cargo-mutants（CI 专用，不在开发清单）仍用 `taiki-e/install-action` 预编译装，落项目内 `CARGO_HOME/bin`——不写项目外。
- 工具链预安装用时经 `SOLOMNI_CI_PREINSTALL_MS` 带进门禁报告，在 `steps` 里以「CI 前置：开发工具链安装」出现——安装不在 `run-tests.js` 内，只能这样进报告。

- **为什么必须有 CI**（`run-tests.js`）——下面这些结论本地拿不到：

| 场景 | 本地为什么不够 | CI 提供什么 |
| --- | --- | --- |
| 平台专属代码（`kernel/detail/confine/` 各平台文件、`tests/<平台>/`） | 平台目标的 `main.rs` 首行是 `#![cfg(target_os = …)]`：非本平台的目标整目标为空，代码根本不编译 | PR 的 Windows / Linux 各编译并各跑一次；macOS 按需手动 |
| 真机围栏（ACL / 容器 profile / Landlock / seatbelt） | 本地默认安全模式会跳过会改本机状态的探针 | 一次性 runner 上真跑，并验撤权与 profile 回收 |
| HTTPS/TLS 出站链路 | 受限环境可能取不到系统 TLS 凭证（判据见 [levels.md](levels.md) 的 T4），本地只能 env-skip | 干净 runner 上真连公网端点 |
| T0 九项（clippy 只编译当前平台的 `#[cfg]`；交叉静态检查在本机无目标或交叉 C 工具链时 env-skip；依赖图随平台变；供应链要联网装工具） | 本机只能代表本平台（判的是**平台差异**，不是「改了门禁就要派发」） | Windows / Linux 的 PR 各跑同一套平台相关门禁（结构审查由独立 `structure` job 跑一次）：硬失败项零容忍，环境项记 `env-skip`；macOS 按需手动跑同一份可复用 quality |
| 三种语言的模块（python / node / C++）在真进程里跑 | 本机只代表本平台的解释器与编译器 | Windows / Linux 的 PR 各跑一次真工具链路，indexer 现场编译；macOS 按需手动 |
| 发布前验收 | 本地通过 ≠ 平台通过 | Windows / Linux 报告 + `TEST-REPORT-ACCEPTED`；macOS 由 `macos.yml` 手动验证 |

- 文档审查与结构审查本身是本地可复现的确定性检查；CI 里跑它们是为了让 `gate` 能给出合并判定（它们不是 required context），不是补平台结论。工作流静态检查同理：闸门判定自测本地可跑（`node tests/ci-gate.mjs --self-test`），`actionlint` / `zizmor` 只在 CI 装。
- zizmor 是**阻断项**：版本固定 `1.32.0`，发现任何 finding（退出码 11–14）即 workflow job 失败、`gate` 红；`test.yml` 的只读 job 的 checkout 已全设 `persist-credentials: false`，2 个需要 `git push` 的发布 job 保留凭据并用行内 `zizmor: ignore[artipacked]` + 理由豁免。阻断依据：非 Draft run 的 workflow job 全绿，zizmor 摘要 `No findings to report. Good job!` 无漂移（ignored/suppressed 计数随工作流结构变，不写死）（其中两次整跑失败是 `quality` / `structure` 失败，与 zizmor 无关）。

- **什么时候手动派发**：Draft 阶段不自动跑 CI，需要他平台结论时手动派发；PR 标 Ready 后自动跑，不必再派发。
- 手动派发还用于「没有 PR 的分支」与「干净机器复验」。
- **macOS 手动验证**：macOS 不在 PR CI 与 `验收闸门` 里。要验证 macOS 时手动派发 `.github/workflows/macos.yml`（输入 `clean` 可选）：`gh workflow run macos.yml --ref <分支>`；它把质量与端到端合并为一个 `macos-latest` 单车道 job（只占一个 runner）顺序执行，步骤体是与 PR 相同的组合动作 `.github/actions/quality` / `.github/actions/e2e`（`e2e` 复用同 job 质量阶段已恢复的缓存与依赖），上传 `test-report-macos-latest` / `e2e-report-macos-latest`，不写 `ci-report`；质量阶段失败时端到端不再执行。
- 判据只有一条——这次改动的验收结论**是否依赖本机之外**（其它平台能不能编译通过、真机围栏与解释器链路、TLS 出站）：

- **依赖** → Draft 期手动派发一次（或直接 Ready 让 PR 跑），并按下面的读法比对 `sha`；
- **不依赖** → 本地入口就是验收结论；PR 标 Ready 时会照跑，但不把 CI 的 `env-skip` 当通过。
- **纯叙述型文档** → 不依赖本机之外：本地 `node run-tests.js --docs`（文档审查 + 结构审查）通过即可；PR 标 Ready 时走 `changes` + `docs` + `structure` + `workflow` + `gate`，不产生平台验收。
- 用户明确要求派发时例外。

- **触发**：PR 标 Ready（或对 Ready 的 PR 推送）即自动跑；Draft 不跑；`push` 到 `main` 不再触发本工作流（缓存播种走独立的 `.github/workflows/cache-seed.yml`，不跑验收）。需要单独验证某个分支或干净机器时手动派发 `test.yml`，用 `gh` 发起，`--ref` 指向要验证的分支（`main` 禁止直接 push，通常派发任务分支 `task/<简述>`，`AGENTS.md`）：

> **Draft 的 run 只证明工作流文件被接受**（YAML 解析通过）：所有 job 跳过、不产报告、不发布 `ci-report`，
> 不能当任何验收结论。要验证工作流本身（产物上传/下载、合并与发布链路），必须手动派发或等 Ready 后跑一次。

```text
gh workflow run test.yml --ref <分支>
```

- 按干净机器跑（跳过缓存）时加 `-f clean=true`。Ready 的 PR 不必另派发；触发后按下面的读法比对 `sha`。

- **报告怎么读（硬规矩）**：只用 `git` 或 git CLI 拉滚动分支，**禁止轮询网页**（报告只发布到 `ci-report` 滚动分支，发布逻辑在 `tests/ci-publish.mjs`）；时机无法确认时委托用户拉取。
- **macOS 手动结果**不在 `ci-report`：`gh run view <run-id>` 看单车道 job 结论，`gh run download <run-id> -n test-report-macos-latest` / `-n e2e-report-macos-latest` 取报告与日志；它不产生 `验收闸门`，不改变 main 的必填检查。
- 代码 / 文档 / 结构验收都读 `ci-report`：

```text
git fetch origin
# 结构审查（始终有）
git show origin/ci-report:runs/structure/meta.json
git show origin/ci-report:runs/structure/test-report.json
# 文档审查（有文档变更时才有）
git show origin/ci-report:runs/docs/meta.json
git show origin/ci-report:runs/docs/test-report.json
# Windows / Linux 两平台（有代码变更时才有）
git show origin/ci-report:runs/windows/meta.json        # run / sha / mode / failed / qualityFailed
git show origin/ci-report:runs/windows/test-report.json  # 与本地 target/test-report.json 同构
git show origin/ci-report:runs/windows/logs/<某一步>.log  # 失败证据原文
```

- `runs/<key>/` 的 key 取 `structure` / `docs` / `windows` / `linux`；纯文档 PR 只有前两个，纯代码 PR 只有 `structure` + 两个平台。macOS 手动结果不写 `ci-report`，看 `macos.yml` 的 Actions 产物与日志。判定顺序：

1. **先比 `sha`**：`meta.json` 的 `sha` 必须等于要验收的那个提交；不等 = 这次 CI 还没覆盖它，别拿旧结论当新证据。
2. 再看 `failed` 与 `qualityFailed`（都为假才算通过）。
3. 再读 `test-report.json` 的 `steps` 与 `envSkips`：**CI 上的 env-skip 同样不算通过**，它只说明那条围栏没被验收。
4. 失败时从 `data/logs/` 取断言原文，不在摘要里找感觉。

> `envSkips` 的来源是探针级 `[探针]` 标记：`run-tests.js` 只认行首（`skipsIn`），`tests/ci-e2e.mjs` 按包含匹配。
> 诊断输出一律用 `[诊断]`，别用 `[探针]`，否则会被算成"跳过"。
>
> 判「环境降级」只看**被测试进程**的令牌与行为：`whoami /groups` 里找包 SID 组在现代 Windows 上是**假阴性**
> （包 SID 在令牌的 `TokenAppContainerSid` 字段里，不在组列表里），按它判会把生效的容器记成降级。
> 容器是否生效用**行为对照**（授权落点写得进、父目录按名可用、父目录内容不可见），见 [levels.md](levels.md) 的 T4。

- **等多久再拉（推荐节奏）**：触发之后（PR 标 Ready 或手动派发）**先等 5 分钟**再拉 `ci-report`；若本次跑了的 lane 的 `meta.json` 的 `sha` 还对不上（这次 run 没结束），**每次再等 2 分钟**重拉一次，直到对应 key 的 `sha` 都对得上（纯文档看 `runs/structure` + `runs/docs`；有代码看 `runs/structure` + Windows / Linux），或确认 run 已失败/取消。
- 等的是 git 拉取，不是网页轮询——报告只在 `ci-report`（发布逻辑在 `tests/ci-publish.mjs`）；时间上拿不准（比如 runner 排队很久）就委托用户拉取。

- **发布通道**（由 `tests/ci-publish.mjs` 在 CI 里自助发布，成败都发）：

- Actions 注释：失败逐条 `::error::`（带断言原文），通过一条 `::notice::` 概览——匿名可读，不需要凭据；`ci-report` 滚动分支（三路共用）：同一路径每次覆盖，**只留最近一次**；结构审查在 `runs/structure/`，文档审查在 `runs/docs/`，Windows / Linux 在 `runs/<os>/`（要历史看 Actions 产物 `test-report-<os>`）；**Ready 的 PR 与 `test.yml` 的手动派发都发布** `ci-report`（`macos.yml` 不写；`push` 不触发；Draft 的 run 全部跳过，不发布）；PR 报告的 `sha` 是 PR head（fork PR 不发布，见上）；报告发布失败（例如 token 权限不对）只是 `::warning::`，**不影响**测试本身的成败——所以"没读到报告"不等于"测试没过"。

- **本地与 CI 的关系**：本地入口是快速反馈；CI 在 Ready 的 PR 上自动跑（Draft 期按需手动派发），给出**跨平台与真机**的最终判据。
- 本次改动若结论依赖本机之外，则本地 + CI 两边都跑通、且 CI 的 `sha` 对得上才算验收完成；否则本地入口通过即验收完成（PR 的 CI 结果照读，`env-skip` 不算通过；判据见 [gaps-acceptance.md](gaps-acceptance.md)）。

### 当前报告状态

- 当前实现实际会输出：

- `pass`：步骤完成；
- `fail`：断言或命令失败（硬失败，含编译、交叉静态检查、供应链、项目外写与业务用例）；
- `quality-fail`：结构审查 / 格式 / clippy / 编译告警 / 依赖重复不过；
- `env-skip`：工具缺失等环境性跳过（步骤级），与 `envSkips`（探针级的 `[探针]` 行）并列；带 `--strict-env` 时必装项不产生 `env-skip`（记失败）；
- `skip-platform`：当前平台不适用的平台测试目标（整目标按平台门控跳过）与开发机专属的交叉检查；
- `gap`：入口没有找到应运行的部分。

- 本地 `target/` 下的 `test-report.json` 的字段：`mode`（`full` / `docs` / `structure`；`--docs` 是文档审查 + 结构审查，`--audit=docs` / `--audit=structure` 只跑其中一路）、`platform` / `arch` / `osKey` / `profile` / `fenceLive` / `doctor`（本次运行的环境事实）、`toolchain`（`rustc` / `cargo` / `git` 的版本事实；取不到记 `null`，不猜）、`steps`（逐步骤状态、用时 `ms` 与超预算标记 `slow`——"哪一步慢"要看它，不看感觉）、`envSkips`（探针级跳过）、`timeouts`（被墙钟超时终止的命令）、`quality`（`failed` / `steps`）、`gaps`（平台缺口账）、`globalGaps`（`tests/gaps.yaml` 的长期目标）、`failed`（状态为 `fail` 的步骤数；`quality-fail` 另由 `quality.failed` 计）。
- CI 合并后的平台报告由 `tests/ci-merge.mjs` 生成：`mode` 固定为 `full`，保留上述环境字段与 `steps` / `envSkips` / `quality` / `globalGaps` / `gaps` / `failed`，不保留 `timeouts` 与 `steps[].slow`。
- `toolchain`（`rustc` / `cargo` / `git` 版本）由 **quality 半份**带入（`base.toolchain`）；缺 quality 半份（只有 e2e 的合并）时为 `null`——不猜、不回填。
- `mode: "docs"` / `mode: "structure"` 的报告不走 `ci-merge.mjs`（没有 e2e 半份），由 `tests/ci-publish.mjs` 直接发布到 `ci-report` 的 `runs/docs/` / `runs/structure/`；它们的 `gaps` / `globalGaps` 为空，`steps` 只有 `T0 文档审查` / `T0 结构审查`（本地 `--docs` 是 `T0 文档门禁`），不代表平台缺口验收。
- `runs/<key>/meta.json` 的 key 是 `structure` / `docs` / `windows` / `linux`；macOS 手动验证只留 Actions 产物，不写 `ci-report`。它带 `mode`（`full` / `docs` / `structure` / `none`），读报告时先比 `sha`，再认 `mode`。
- 报告没有 `test-fail` / `blocked` 这两个状态：失败只有 `fail`，缺口只有 `gap`。

## 二、成功标记

- 固定标记的唯一声明在 `tests/lib/markers.js`（只增不删；改含义必须同步测试设计）。下表由生成段维护，含义以常量与 `node run-tests.js --list` 为准：

<!-- BEGIN:success-markers -->
| 标记 | 含义（`tests/lib/markers.js`） | 产生处 |
| --- | --- | --- |
| `TEST-REPORT-OK` | 本次车道的步骤没有失败；--docs / --audit 模式下只代表对应审查通过，不代表代码 / 平台 / L4 已验收 | `run-tests.js` |
| `TEST-REPORT-FAIL` | 本次车道有硬失败步骤或 T0 任一项不过（同时以非零退出码暴露） | `run-tests.js` |
| `TEST-REPORT-ACCEPTED` | 本平台与跨平台缺口账为空；只在整跑模式打印，审查模式不打印 | `run-tests.js` |
| `FRONTEND-SMOKE-OK` | 前端冒烟全部通过（steps.js 据此判通过） | `src/presentation/web/assets/smoke.cjs` |
| `DEV-LOOP-OK` | dev.js 的固定子命令表、run -- 透传口、--ambient 宿主开关与拒绝出口自检通过 | `tests/dev-loop.mjs` |
| `PINS-TOOL-OK` | pins.js 的台账解析 / 来源推导 / 原地重写自检通过（不碰网络） | `tests/pins-tool.mjs` |
| `ENV-BOOTSTRAP-OK` | env.js 的下载 / 续传 / 结构判定 / sha256 闸自检通过；非 Windows 那部分记 [探针] | `tests/env-bootstrap.mjs` |
| `MUTATION-WORKFLOW-OK` | 突变工作流的矩阵形状 / 计划落盘 / 分片0起(k<n) / 计数缓冲 / 空分片失败 / 分片合并 / 缺片判红 / 发布顺序契约自检通过 | `tests/mutation-workflow.mjs` |
| `E2E-OK` | L4 端到端编排通过（整跑与 ci-e2e 都按它判） | `tests/cross-platform/e2e/orchestrator.js` |
| `E2E-FAILED` | L4 端到端编排失败（失败证据在 e2e 日志） | `tests/cross-platform/e2e/orchestrator.js` |
| `E2E-SKIP` | L4 端到端整段被环境跳过（驱动退出码 20；不算通过，步骤记 env-skip） | `tests/cross-platform/e2e/orchestrator.js` |
| `MUTATION-OK` | 突变测试全捕获（手动 / 每周工作流，不参与验收） | `tests/ci-mutation.mjs` |
| `MUTATION-FOUND` | 突变测试有漏网（手动 / 每周工作流，不参与验收） | `tests/ci-mutation.mjs` |
| `GATE-OK` | CI 验收闸门按变更分类核对五个 lane（docs / structure / workflow / quality / e2e）；覆盖率报告不在判定内 | `tests/ci-gate.mjs` |
<!-- END:success-markers -->

- 固定标记不能替代质量门禁，也不能覆盖 `env-skip`、`gap` 或 `quality-fail`。测试入口必须以非零退出码暴露失败（`run-tests.js`）。

## 检查
- 入口与报告 → `node run-tests.js`；模式 / 车道 / gate / 步骤 / 标记清单 → `node run-tests.js --list`。
- CI → `.github/workflows/test.yml` 与 `ci-report` 的 `sha` 比对；macOS 手动 → `.github/workflows/macos.yml` 的 Actions 产物与日志。
- 成功标记 → `node run-tests.js` 的输出与 `target/` 下的 `test-report.json`。

## 路由
- 质量与隔离：[quality-isolation.md](quality-isolation.md)
- 缺口账与验收：[gaps-acceptance.md](gaps-acceptance.md)
- 测试层级与判定：[levels.md](levels.md)
- 测试门户：[../../rules/testing.md](../testing.md)
- 开发回路入口：[../../dev.js](../../dev.js)
- 环境引导：[../../env.js](../../env.js)
