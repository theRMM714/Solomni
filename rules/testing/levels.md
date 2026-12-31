# 测试层级与判定（T0-T5）

> 定位：测试层级的唯一权威：每一层验证什么、放在哪、允许与禁止什么、怎么判定。
> 效力：规范｜核对：2026-12-28｜依据：`run-tests.js`、`tests/gates/`

## 适用与判据
- 判断一个测试属于哪层、放哪、允许与禁止什么时以本文为准（`rules/testing/levels.md`）。
- 违反由 T0 结构审查与 `node run-tests.js` 判定。

## 一、测试分类（T0-T5）

### T0：静态质量、结构和冗余检查

- T0 不验证业务运行结果，而验证代码和测试系统自身是否保持健康。

- 检查项：

```text
cargo fmt --all -- --check
cargo check --workspace --all-targets
cargo clippy --workspace --all-targets --all-features --keep-going -- -D warnings
cargo tree --duplicates
cargo audit
cargo deny check
```

- `--keep-going` 不是可选项：`-D warnings` 会让**首个失败的单元中断调度**，而 lint 计数取决于哪些单元真的被编译过，于是同一个提交连跑两次可能得到不同计数。
- 加上它，所有目标单元都编译完，测量才可复现——门禁读的是计数，不是退出码。

- 同时需要检查：

- `Cargo.toml` 是否登记所有应运行的集成测试目标；
- 新增测试文件是否确实被入口执行；
- 测试标记是否存在、稳定且没有被重复伪造；
- 报告 JSON 是否符合约定；
- `gaps.yaml` 是否可解析、字段完整；
- **依赖方向是否仍然成立**：跨种类只向内（`usecase` → `mechanism` → `pure`）、`presentation` 只经入站面驱动、单元图无环（`structure/dependency` 的强连通分量）。
- 依赖方向门禁零豁免：闭包越界、`presentation` 越界、单元图成环任一命中即失败——规则与口径见 [../architecture/boundaries.md](../architecture/boundaries.md) 的「T0 判据与零豁免」。
- **单元内部**同样机器判定（`service` 不引本单元 `detail` / `kernel::detail`、`service` 不直接做 IO、同单元方法族不成环），零豁免，实际命中即失败。
- **文件粒度按角色分档**：软线只回执（实现 800 行、用例 1500 行、支撑 800 行、内联测试 200 行）；硬线是实现文件生产超 1200 或总行超 1500、用例超 2000、支撑超 1200、内联测试超 400 即失败（`tests/gates/structure/size.js`）。
- 测试是否写入项目外绝对路径或真实用户目录；
- 测试结束后是否遗留子进程、端口、临时目录、权限或句柄；
- 是否存在重复测试、重复 Fixture、重复测试替身或无理由的跨层重复断言；
- **"某份文档列出另一处清单"的段落是否还与盘上一致**：提示词键表 ↔ `prompts/**`（每份 yaml 的顶层键双向比对）、`systools/**` 是否被门户或细则提到、根目录 `*.md` 是否都进了 `AGENTS.md` 的路由表（根路由与文档之间的 md 链接同属**文档审查**）。
- **外部连接台账（`links.yaml`）是否与消费点一一对应**：值必须是 `https://`、域在白名单内、键不重复；
- 代码里 `link(...)` 引用的键都在台账里，台账里也没有没人用的键（新增外链要连同消费点一起进）；
- **校验值与它守护的那条链接成对**：键写 `<链接键>.sha256`、值必须是 64 位十六进制、对应的链接键必须存在（`links.yaml`）（pin 与 URL 分居两处会腐烂：升级链接时漏改另一处，下载会反复判“不符 → 删文件 → 重跑”）；哈希由 `node pins.js update` 生成，结构审查只做离线的格式与配对检查，联网比对在 `pins-check` workflow。
- **依赖清单（`dependencies.yaml`）的校验值格式**：写了 `sha256:` 就必须是 64 位十六进制；不写 = 没 pin（上游 `latest` 这种会滚动的源只能这样，如实不校验，不假装验过）（`dependencies.yaml`）。
- **回执码是否有生产者**：两张码表的每个码至少有一个生产调用方（`structure/receipt-codes`）；无生产者即死码，删码、`ALL`、locale 文案与只测试它的断言。
- **工具用法是否仍只有一份**：提示词、locale 与工具文档不复述内置工具的旗标、格式或调用示例（`structure/tool-usage` 与 `src/tests/detail/prompt.rs`）；用法只在各单元 `commands.yaml`，模块工具只在各自 `module.yaml`。
- **门禁自己是否可信**：由结构车道里带 `selftest` 的 gate 判（清单以 `node run-tests.js --list` 为准）——解析器、项目外写、根用法、清单、步骤表、注释卫生、缺口路径、单元方向、回执码生产者、工具用法各有自测。它们都标了 `selftest`，所以 `--only=selftest` 跑的是同一批，不是另一套判据。解析器坏掉就是静默全绿——`cargo tree --duplicates` 退出码恒为 0。
- **是否存在 `#[ignore]` 或未授权的跳过**：跳过只有一种合法写法——平台门控 `#[cfg_attr(not(target_os = "…"), ignore = "理由")]`（rustfmt 折成多行也认同一形态；平台测试目标在别的宿主上照常编译，好让 `cargo clippy --all-targets` 看得见，但不跑）；裸 `#[ignore]` 与其它写法由 `tests/gates/structure/platform.js` 的 `ignoreBan` 判失败，本平台目标 `ignored > 0` 仍判失败（`tests/gates/steps.js`）。

- `cargo tree --duplicates` 只检查依赖树中的重复版本，`cargo deny` 的 `bans` 与它同口径但更全面（许可证、禁用、来源）；它们都不等于源码重复检查。`clippy` 也不能替代业务测试。这些检查的职责必须分开记录（`run-tests.js`）。

- 注释契约按格式硬判（结构审查里的一条），实际违规即失败；存量报告与内容 / 语义卫生见 [quality-isolation.md](quality-isolation.md) 的「门禁之外」。

- T0 的步骤清单、可行状态与环境跳过口径以生成段为准（来源 `tests/gates/steps.js` 的 `listModel()`，与 `node run-tests.js --list` 同源；改常量后跑 `node tests/docs-sync.mjs --write`）：

<!-- BEGIN:gate-steps -->
| 步骤（报告 `steps[].step`） | 可行状态（`status[]`） | 环境跳过（`envSkip`） |
| --- | --- | --- |
| `T0 编译（--all-targets）` | pass / fail | — |
| `T0 结构审查` | pass / quality-fail | — |
| `T0 格式（fmt --check）` | pass / quality-fail / env-skip | cargo-fmt 未安装（--strict-env 下算失败） |
| `T0 静态检查（clippy）` | pass / quality-fail / env-skip | cargo-clippy 未安装（--strict-env 下算失败） |
| `T0 编译告警` | pass / quality-fail | — |
| `T0 交叉静态检查` | pass / fail / env-skip / skip-platform | 可选：该 target 未安装，或本机缺该平台的 C 工具链 / SDK；CI 原生矩阵才是权威，--strict-env 不强制 |
| `T0 依赖重复（cargo tree）` | pass / quality-fail / env-skip | cargo-tree 不可用（--strict-env 下算失败） |
| `T0 供应链（audit/deny）` | pass / fail / env-skip | cargo-audit / cargo-deny 未安装或取不到 advisory 数据（取数 90s/次、网络类失败重试一次；--strict-env 下算失败） |
| `T0 项目外写` | pass / fail | — |

> 9 项：4 项没有环境跳过出口（不过即硬失败），5 项在工具 / 环境不具备时可记 `env-skip`（不算通过）。
<!-- END:gate-steps -->

- 环境跳过不算通过；没装工具要写明怎么装（`node setup-dev.js`，条目清单 [dev-tools.js](../../dev-tools.js)）。交叉静态检查是**开发机专属**（CI 由 PR 的 Windows / Linux 原生矩阵各自 `--all-targets` 覆盖，macOS 由手动 `macos.yml` 按需跑同一份，记 `skip-platform`）；有交叉 C 编译器就按原生口径跑 clippy，没有只做 `cargo check`。target 与交叉 C 编译器清单都与开发环境同源。
- 设计取舍类 lint 要**带理由窄 allow**，清单见 [quality-isolation.md](quality-isolation.md)。每步都有墙钟上限（超时 = 硬失败，证据进报告 `timeouts`），每步用时超预算只标 `[slow]`、不改变成败。

### T1：单元测试

- 位置：`src/tests/` 下**按业务分文件**的用例（一个子业务一个文件，用例多的按域分子目录，见 [gaps-acceptance.md](gaps-acceptance.md) 的目录与命名），以及实现文件内部的 `#[cfg(test)] mod tests`。用例清单声明在 `tests/specs/<单元>.yaml`（一个测试模块 / 一段旅程一行：`id` / `tier` / `note`，可选 `platforms` 限定平台——例如 `src/tests/fence_reach.rs` 只在 unix 成立，Windows 的可达范围由真机探针 `tests/windows/probes/reach.rs` 钉住；跨单元共享的文件在每处标 `shared: true`），`src/tests` 下每个带 `#[test]` 的文件都必须被**精确模块 id**声明（父模块前缀不算）、声明的模块自身必须有测试，`unit` 必须属于 `units.yaml`（或 `kernel` / `_contracts` / `_platforms`）（门禁 `structure/specs`）——搬运文件只改这一行，删掉整个测试文件会立刻失配；单条用例在模块内部的增删由用例本身的行为断言兜底。同一目录里还有真实适配器契约（`src/tests/detail/`，含 `src/tests/detail/mcp.rs`）与入口 / 围栏契约用例（`diagnostics.rs` / `fence_reach.rs`）：前者按 T2 判定，后者按真实进程边界判定。

- **只测入站面与内核**：T1 的被测对象是入站面对象（`units/<单元>/<子业务>/api.rs`）、端口契约与内核真实实例。`service` / `domain` / `detail` 的自由函数、内部结构与状态机不单独写用例——实现会频繁搬迁，钉住它的用例最先腐烂；这些行为经入站面用例或 T5 旅程覆盖（判据见 [../../rules/testing.md](../testing.md) 的「测试只钉可观察行为」与「不做内部实现测试」）。机器判据：`src/tests/**` 出现 `crate::units::…` 而不经 `::api` / `::ports` 即失败（门禁 `structure/tests-api`，豁免只有替身与装配层）；入口契约可直测 `crate::entry::*`，真实内核 / 适配器契约可使用 `crate::kernel::detail`。

- **L1 执行面**：`node run-tests.js` 的 `L1 单元（主程序 + 全部 workspace crate）` 运行根包的两个 bin（`solomni` / `solomni-mini`）与 `crates/` 下全部 workspace 包的 lib / bin / integration 测试；平台目标（T3/T4）与 L4 由各自步骤运行。

- 内联测试的准入（判据 `tests/gates/structure/size.js`）：只钉**纯函数与状态转换**，只做**全内存断言**，不碰真实进程 / 文件系统 / 网络；单块 ≤ 200 行（软）/ 400 行（硬）。例外：`crates/kernel/src/kernel/**` 的内核测试用**真实实例**（临时目录、真实进程、真文件系统），且不得引用 `crate::tests` 的业务替身（门禁 `structure/kernel-tests`）——内核稳定，替身会把"替身的行为"当成内核的事实。碰真实边界的用例：根包代码写进 `src/tests/`（适配器契约放 `src/tests/detail/`），crate 内联则迁到该 crate 的 `tests/` 集成测试（`crates/fs`、`crates/work` 已如此）；否则实现文件会长成第二个测试文件、而门禁数不到它。实现文件的实现按生产行计数，正是为了让"测试搬出去"成为首选解法。

- 内联测试块超 400 行时不要机械挪动：改成 `#[cfg(test)] mod tests;` 指向同目录的 `tests.rs`（模块体直接写进该文件，不包 `mod tests { }`），用例名与数量保持不变。

- 验证：

- 纯函数和状态转换（内核侧用真实实例，见上）；
- 入站面对象对外表现出的派生结果：提示词渲染、路径寻址（`src/tests/workspace/bench.rs`）；
- 工具调用形态：三种模式各自只走一套协议——原生通道（`standard` 声明核心工具与工具卡里的模块工具；`shell-only` 只声明 `shell`）或手写信封（`envelope`）；一次回复多个调用各成一条工具行、结果按序回填、**正文里的信封不执行**但如实记失败行。
- 形态改动在**下一次生成前**重新解析并就地刷新（没改则什么都不做）；
- 两个通道的**批量调用**：原生由供应商给数组、手写信封写在同一个信封的 `calls` 数组里（两种信封形态互斥，混用 = 一条失败工具行且一个都不执行）；
- 回放一致性（**实时与重建逐条相同**）：一次回复里的多个原生调用在上下文里是「一条带 `tool_calls` 的助手消息 + 每条调用一条 `role:"tool"` 的结果」；重启重建出来的消息与实时推的逐条一致（key 相等，含原生调用与它的回应 id）；助手原文 `LineView.raw` 每条回复只落一份（多调用不重复），工具行只含参数与回执。
- fork 只复制到目标消息为止的转录前缀，原会话不变；
- 重置快照成功后事件台推 `snapshot` 并推进重置水印；`history.open` 的 live 不取水印前批次（刷新/多端不会把旧消息拼回）；
- 旧留档 / 历史删除 / 恢复入口与运行时编排已移除，转录只追加；
- 工具并发**按声明**调度（`parallel`：系统工具在册子、模块工具在 `module.yaml`）：连续的可并发调用真的并发（记录型替身断言"同时在跑"的峰值），未声明的一律串行、写入类是批次之间的屏障（`src/tests/builders/`）。
- 工具行与结果**一律按原始调用顺序**回填（并发批次与串行结果相同）（`src/units/business/agentloop/domain/session.rs`）；
- 系统工具的行为与边界：`shell` 的参数 / 超时 / 取消与 `submit_report` 的参数校验；文件工具（`crates/filetools`）的功能契约由 `crates/filetools/src/tests/` 经类型化 API 覆盖（读取窗口与整文件版本、grep 过滤与退出码、diff 版本 / 上下文 / 无末尾换行、edit 与 patch 的写前预览校验与零写盘、edit 锚点、patch 语法与多文件事务、write / delete / move 的版本前置条件），命令声明到 CLI / help / schema / toolbook 的投影由 `src/tests/commands.rs` 覆盖；纯差异算法另有 `crates/diff` 的单测。
- 入站面对象在边界与错误路径上的行为；
- 使用内存测试替身装配、经入站面驱动的协调业务行为。

- 硬规矩：

- 默认不碰真实网络、真实用户文件、特权权限或常驻服务；真实进程只出现在 T2 的适配器契约与入口 / 围栏契约用例里；
- IO、网络、进程、时间、随机数等可替换点必须注入替身（`src/tests/doubles/`）；
- 每个重要失败分支必须有明确断言（`src/tests/ports.rs`）；
- 不用"返回非空""没有 panic"代替对行为的断言；
- 需要观察交互时，断言记录型 Spy/Fake 的可观察记录，不暴露生产实现内部状态。

### T2：端口与适配器契约测试

- T2 验证同一个端口的不同实现是否遵守同一份契约；端口 × 替身 × 真实适配器的现状见 [doubles.md](doubles.md) 的「端口测试矩阵」。
- 端口契约的声明处是 `tests/specs/_contracts.yaml`（T2 条目）。
- 位置：`src/tests/` 的 `ports.rs`（替身语义）、`fakes.rs`（`FakeChat` / `DemoGateway` 契约），与 `src/tests/detail/`（真实适配器契约：文件系统与环回 HTTP、模块与包、提示词与设置、MCP 服务适配器 `src/tests/detail/mcp.rs`、便携维护 `src/tests/detail/setup.rs`、补齐管线 `src/tests/detail/provision/`）。`diagnostics.rs` / `fence_reach.rs` 不是端口契约：它们是入口与围栏的真实进程用例，只是同样跑在 L1 目标里。

- 每个端口至少需要明确：

1. 输入和输出；
2. 成功行为；
3. 错误传播；
4. 空结果和边界输入；
5. 取消与超时（如果端口支持）；
6. 重复调用和幂等性（如果端口有此语义）；
7. 资源清理；
8. Fake/Stub/Spy 的注入方式；
9. 真实适配器的验证方式。

- 适配层里的**诊断探针**（`http_probe`：工具调用支持探测、发送形状探测）按同一份契约测：
- 在环回假供应商上逐项验"供应商收了没有 / 模型真的读到了没有"，并断言**发出去的形状就是线上会发的形状**（请求体的组装只有一处，探针与真实会话共用）；通道不通时如实报"测不了"，不把失败归因到形状上。

- T2 不替代：

- 协调业务的纯逻辑单元测试；
- 真实文件系统、真实进程或真实权限的跨平台集成测试；
- 平台专属围栏探针。

### T3：跨平台集成测试

- 位置：`tests/cross-platform/`。

- 验证所有目标平台都应成立的真实边界：

- 真实进程协议；
- 隔离文件系统与共享区；
- 本地环回 HTTP；
- 配置和历史落盘、恢复与损坏处理；
- 工具 stdin/stdout、退出码和错误传播；
- 进程树回收、超时和取消；
- 日志、报告和路径编码；
- 前端冒烟（由 `src/presentation/web/assets/smoke.cjs` 自动发现同目录 `*.smoke.cjs`）。

- 禁止依赖：外网、真实隐秘字段、用户目录、已有常驻服务、平台特权或本机偶然配置（`tests/cross-platform/`）。

### T4：平台探针

- 位置：`tests/windows/`、`tests/linux/`、`tests/macos/`（四个目标在 `tests/specs/_platforms.yaml` 里声明为 T4 条目）。

- 只验证平台机制本身，例如：

- 文件系统围栏；
- 断网；
- 进程树和杀树；
- ACL、容器 profile、Landlock、seatbelt；
- 平台解释器或系统能力；
- **HTTPS/TLS**：走产品自己的出站链路打一次公网端点（`--https-check`），验这条构建的 TLS 后端（Windows = native-tls、unix = rustls）真能连外网；连不上外网 = env-skip（附命令行原话），**本进程取不到系统 TLS 凭证**（稳定错误码 `0x8009030E` / `-2146893042`，例如沙箱挡住工作区外的用户凭证存储）= env-skip 并附原话；其余 TLS/HTTP 坏了 = 失败——绝不把"我们链路坏了"说成"环境不允许"。
- 判据只认错误码、不认文案（错误消息是本地化的），且 TLS 家族的两个变体（`Tls` 与 Windows 的 `NativeTls`）走同一份判据；其余一切照旧算失败。

- 探针**必须在与运行期同一个入参下**驱动守门进程：围栏 JSON 走 `job_json`（`prepared` 说明外层有没有做完（`crates/kernel/src/kernel/detail/confine/`）本机授权：验容器机制传 `true`，验协议与降级路径传 `false`），环境问产品自己要（`--print-fence-env <job> -- <命令>`：
- 白名单随命令而变——`node <文件>` 的命令会多带解释器基线，探针必须按同一条命令问）（`crates/kernel/src/kernel/detail/confine/`）。
- 探针的环境与运行期不一致就会漏掉只有真实环境才暴露的问题。

- **环境不允许那一路要确定性地覆盖，不靠真机偶然**：`EnvUnavailable`（内核不支持 / 私有 ABI 失效 / 环境拒绝建容器）在正常 runner 上碰不到，只靠真机偶然就是没验收。所以 `--fence-verify` 认一个**测试专用注入开关** `SOLOMNI_FENCE_SELFCHECK_FAIL`（`confine::SELFCHECK_FAIL_FLAG`）：打开它 =自检按"本机不允许"处理。三平台各有一条探针用它断言两件事——结论是 `env-unavailable`（不是 `broken`），且守门进程**照常执行命令**（如实降级，不是拒绝执行）。开关只在探针里给守门进程带，运行期永不设置它。
- 它不改本机状态（不写 ACL、不建 profile），因此不归 `--fence-live` 管。

- **注入验证必须在子进程里做**（守门进程 / `--fence-verify`）：unix 上 Landlock / seccomp 与 seatbelt 是**进程级且不可逆**的（`tests/windows/`），在测试进程内调真实后端会把围栏装到测试进程自身，连 `target/` 都写不了，后续用例会整片挂在「建契约测试隔离根：Operation not permitted」。所以单元层只钉注入开关的语义，真实后端的行为由平台探针验收。

- **真机用例统一 opt-in**：会写本机围栏状态的探针用 `--fence-live`；Windows 安全模式下没有围栏就没有版本控制工作台，L4 整步按 `[探针]` 跳过，完整旅程只在 `--fence-live` 或 CI 的 `e2e` job 里跑；虚拟机档真机用例用 `SOLOMNI_VM_LIVE=1`（T5 的 `vm` 旅程段与 T4 的 `tests/linux/probes/guest_image.rs`）；宿主文件管理器真机档（T5 的 `reveal` 旅程段：在文件夹显示的寻址、拒绝与人工窗口定位）用 `SOLOMNI_HOST_OPEN_LIVE=1`、命令 `node run-tests.js --journey=reveal`，未设时 `[探针]` 跳过（env-skip 不算通过）。约定见 [execution-ci.md](execution-ci.md) 的「真机入口（本地）」「虚拟机档与真机行为（本地 opt-in）」与「宿主文件管理器真机档（本地 opt-in）」。

- 每条探针必须区分（`tests/windows/`）：

- 代码失败：`fail`（报告里没有 `test-fail` 这个状态）；
- 环境不允许：`env-skip`，必须有事实原因（`tests/windows/`）；
- 尚未实现：`gap`；
- 机制不存在：记录能力事实，不伪装成通过。

- 探针不得用"本机无法运行"吞掉实现错误。探针具体缺口继续记录在 `tests/<平台>/gaps.yaml`。

### T5：端到端测试

- 位置：`tests/cross-platform/e2e/`。

- 旅程清单声明在 `tests/journeys/index.js`（id、前置段 `deps`；环境档由驱动自己判并记 `[探针]`，清单不声明无人消费的环境字段），T5 条目在对应单元的 `tests/specs/<单元>.yaml`；驱动里 `await journey('<id>'` 的段必须与清单一致，否则门禁 `structure/specs` 判红。只跑其中几段：`node run-tests.js --journey=<id>[,<id>]`（自动带上前置段）。

- 使用本地假供应商、隔离根和可重复夹具，验证完整用户旅程：

- 单 agent 会话；
- 多节点 `multi_node` 工具：DAG 节点子会话、`submit_report` 注入、依赖解锁、失败传播与完成通知（`src/tests/tools/multi_node.rs`）。
- **三种语言的模块在真进程里真的能用**：真模块（harvest=python / render=node / indexer=C++）按需复制进夹具，CI 里**现场编译 indexer**（编译器版本进日志；构建失败是**硬失败**，不 env-skip），再真跑 harvest.scan → render.report → indexer.build → indexer.query，断言报告按语料逐条列出目录、检索有命中。
- **MCP 常驻服务**：夹具声明一个 `mcp-toolbox` 服务，先 `control_resident` enable + start 并由用户显式确认首次操作定义（未确认前调用按待确认拒绝；`/api/state` 只给状态摘要、完整定义按需读），再建只装这一个模块的单 agent 会话——服务操作进模型工具面、经真进程被调用，回执与本地算出的摘要对账；夹具服务端运行中改定义并通知，覆盖差异卡拒绝（`keep_old`）与批准（`accept` / 管理面确认）两条路径、未受影响操作继续可用、既有会话工具面不变（同名工具批准后可用）与批准后新建会话看到新定义（真机演示见 `demo/run-demo-mcp.mjs`）。
- **父死子亡**：核心被强杀后，常驻服务的进程跟着消失（服务启动时把自己的 pid 记进模块私有区 `data/modules/<id>/userdata`，SIGKILL 核心后按 pid 断言它已没了）——放在最后一步，核心一死就没有后续场景。
- **真实浏览器旅程**（`tests/cross-platform/e2e/browser.cjs`）：优先系统 Edge / Chrome，缺失时把 Chromium 下载到 `target/playwright/`；覆盖首页就绪与 `/api/state`、建工作区与会话向导、发送消息并收到最终回复（假供应商不让模型调工具）、设置保存、存储按策略回收、文件上传、窄屏输入卡布局与控制台无错误。工具裁决卡提交与流式回复的中途增量没有浏览器断言（缺口 `e2e.browser-decision-and-streaming`）。就绪信号是应用自己发出的 `GET /api/state`（defer 子资源会拖住 DOMContentLoaded）；整页打开后它一直不回（浏览器的子资源队列偶发排队数十秒，服务端没收到）时整页重载重试一次，仍不回才判失败——只重试一次、只认这一种现象，其它失败不被掩盖。失败留 `target/e2e-browser/<时间戳>/` 的截图、HTML、控制台与 trace；控制台错误即失败。T5 不设行覆盖率，但旅程清单必须全过。
- fork 和会话编辑；
- **原生工具调用**：先在真二进制上探测（结论写回登记处），再跑一次"一次回复两个调用"，并让假供应商核对**发回去的历史就是协议形状**（一条助手消息带 `tool_calls` + 每条结果一条 `role:"tool"`）。
- 夹具的 `data/.home/` 每次清空，免得上次跑出来的形态漏进这次；
- 文件读写、搜索和共享区隔离；
- 工具正常、失败、超时、拒绝和异常退出；
- 模型通道失败、回落和非法响应；
- 历史恢复、损坏和重复启动；
- 删除会话后的权限回收和资源清理。

- T5 验证的是跨模块行为，不把所有内部函数重复断言一遍。


- **为什么真工具链路要跑真进程**：假供应商能验协议形状，但验不了"三种语言在真进程里跑得起来"——编译器、解释器、stdin 编码、cwd、围栏可达范围，这些只有真进程才暴露。

## 检查
- T0 → `node run-tests.js` 的质量 job。
- T1-T5 → 四个测试目标与 `tests/cross-platform/e2e/`。

## 路由
- 测试门户：[../../rules/testing.md](../testing.md)
- 替身语义：[doubles.md](doubles.md)
- 质量与隔离：[quality-isolation.md](quality-isolation.md)
- 入口与 CI：[execution-ci.md](execution-ci.md)
- 缺口账与验收：[gaps-acceptance.md](gaps-acceptance.md)
- 模块交付：[module-delivery.md](module-delivery.md)
