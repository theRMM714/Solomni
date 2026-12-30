# Solomni

> **English:** [README_EN.md](README_EN.md) —— the same overview in English.

Solomni 是一个**跑在自己机器上的 agent 运行环境（AgentOS）**：一个可执行程序 + 一个 `modules/` 文件夹
就是整个产品。没有安装程序、没有服务端、没有账号。

## 为什么需要它

- **工具与工作流按契约接入。** 一个文件夹 + 一份 `module.yaml`（能力摘要 + 工具用法 + 工具声明）就是模块，启动命令由模块自己声明。
  适配只落在模块自己那边，不引 SDK、不动本仓代码结构。**契约之外双方互不依赖**：拿掉本产品，模块照原样跑；移走模块，产品照常运行。
  同一个能力，人走界面用、agent 走契约用，共用同一份声明（契约见 [rules/specs/module.md](rules/specs/module.md)）。
- **多个 agent 一起干一件活。** 每个 agent 有自己的沙箱（工作区盘 `trees/<树>/<agent>/`）；独立工作树会话的沙箱同时是共享区的**工作副本**；
  共享区 `work/` 是**主副本**。独立工作树会话首次 `work_add` 从 `main` 检出进沙箱，改动经 `work_add` 暂存、`work_commit` 记进会话分支、`work_push` 发布到共享区；共享工作树会话直接写共享树，工具写入自动提交 `main`。
  推送按**文件级三方比较**逐提交重放：冲突整次暂停并逐条点名，不会静默覆盖；工作副本写入冲突标记并保留三方原始副本，手动合并后 `work_add` 冲突路径再续推，不做自动合并。
  文本、图片、视频与其它二进制都按字节处理；提交记录与内容对象只增不删，任一提交点都能查看。
  跨 agent 流动只有共享区与进入上下文的转录两条明路；"谁只写哪一块"由**会话权限**落实（见 [docs/permission/README.md](docs/permission/README.md)）。
- **过程可审计。** 转录**只追加**，行 id 单调、永不复用；回放可复现，**重建与实时逐条一致**。任意一行可 **fork** 出新会话：
  复制到此行为止的转录前缀，有工作树时从消息锚点建新分支 / 检出并复制暂存区，原会话与 main 不动
  （见 [docs/session/session-model.md](docs/session/session-model.md)）。

## 由什么组成

| 东西 | 是什么 |
| --- | --- |
| **核心** | 产品里唯一的程序（Rust）。提供机制：会话与转录、任务编排与验收、工具执行与围栏、登记处与上下文压缩 |
| **模块** | 一个文件夹 `modules/<id>/`：一份 `module.yaml`（能力摘要 + 工具用法 + 工具声明，可声明常驻服务与隐秘字段）+ 工具本体。任何语言、任何能跑起来的东西 |
| **agent** | 名字 + 它具备的模块（可以为空：只用 shell，文件读写用文件工具）+ 模型 + 自己的沙箱。模块被装进哪个 agent，就以那个 agent 的名义说话 |
| **使用者** | 人与 agent。人走界面（终端 / 本机网页），agent 走模块契约——同一批模块，两个门 |

## 当前能力

- **两种会话类型**：单 agent / 代理（决定权整块交给核心）；单 agent 可调用 `multi_node` 工具派带依赖的节点子会话。会话语义与用户旅程见 [docs/product.md](docs/product.md)。
- **模块即插即用**：`modules/` 里放一个带合法 `module.yaml` 的文件夹就出现，移走就消失——不注册、不编译、不重启（契约见 [rules/specs/module.md](rules/specs/module.md)）。
- **会话与历史**：一个会话一个目录 `data/session/<会话>/`；转录只追加与回放、上下文压缩、消息锚点与 fork、共享区版本化（独立 `solomni work` 与产品内 `work_*` 工具），以及用户侧的提交历史查看。
- **文件工具**：内置文件工具提供读写、搜索、差异比较与多文件改动，也可经命令行调用；多文件改动全有或全无，行级差异引擎独立为产品无关的 `solomni-diff`。命令与参数以 `src/units/business/filetools/commands.yaml` 为唯一声明（帮助与 schema 由它派生），说明见 [docs/filetools/README.md](docs/filetools/README.md)。
- **两层隔离**：文件读写与 shell 都在守门进程里跑（环境白名单 / 进程树 / 超时或取消杀整棵树）→ 平台围栏（Windows AppContainer、Linux Landlock、macOS seatbelt）；虚拟机档另由 guest 边界约束；装不上就如实报告能力等级。
- **两档执行**：本机档（默认）与虚拟机档（模块工具在 guest 里跑）。虚拟机档按宿主 × 引擎 × guest × 通道 × 共享五轴可插。
- 组合、前提与缺口细节见 [docs/vm/README.md](docs/vm/README.md)：Windows 缺 `smbd` 时虚拟机档不可用（先补齐，不降级），copy 只是开发/应急通道、不参与用户档；虚拟机档在 Linux / Windows 上不可用时，网页与命令行按同一份清单补齐依赖（见下）；运行包契约见 [rules/specs/runtime.md](rules/specs/runtime.md)。

<!-- BEGIN:platform-status -->
> 已真机验收：Linux、Windows；未验：macOS（缺口见 `tests/macos/gaps.yaml`）。
<!-- END:platform-status -->
- **登记处**：供应商 / 模型 / agent / 设置四份 YAML，全在 `data/.home/`，由界面管理；通道密钥只在本机登记处与核心的出站调用里（边界见 [rules/specs/registry.md](rules/specs/registry.md)）。
- **两种交互面**：终端转录中心（默认）与本地网页（`--web`，只绑 `127.0.0.1`，默认 3081）；网页会话页的状态栏显示上下文用量与共享区提交。
- **一条裁决通道**：核心关卡、工具级确认与工具执行层的问题都用同一张「消息 + 选项」卡；必须阻塞，选项 id 是契约，卡片与回答随会话落盘。行为见 [docs/product.md](docs/product.md) 与 [docs/session/session-model.md](docs/session/session-model.md)。

## 安装与运行

前置：**Node**（跑启动器）。Rust 由启动器按需装进项目内；Linux 上宿主没有可用 C 链接器时，启动器也会把项目内 Zig cc 装进 `.tools/`（下载前征求同意）。macOS 链接系统框架仍需 Xcode Command Line Tools / SDK。环境分两层：**运行环境**（只想跑产品）与**开发环境**（改代码 / 跑门禁）。

### 运行环境

```bash
node start.js            # 任意平台；Windows 也可双击 start.bat，macOS / Linux 也可 ./start.sh
node start.js --web      # 直接进本地网页（127.0.0.1:3081）
node start.js --provision --ensure=toolchain --yes # 构建后补运行前提（Python / Node / C-C++；Windows 另含 PowerShell 7）：kind 组别名只补缺项，一条不缺时打印「没有缺项，无需补齐」且不联网
node start.js --provision                # 可选：虚拟机档只读状态（JSON：QEMU / guest 镜像 / agent 与运行包）
node start.js --provision --ensure --yes # 可选（Linux / Windows）：把 QEMU 与 Debian guest 装进项目内 .vm/（下载前要 --yes）
# 网页里也能直接补（Linux / Windows）：虚拟机档不可用、或选中的虚拟根未装齐时，配置面板 / 创建向导给的「补齐虚拟机依赖」就是这条（不必开终端）
```

> 下文虚拟机 / 存储示例里的 `solomni` 指构建出的 `target/<profile>/solomni`；源码树里等价入口是 `node start.js ...`。

- **首次启动**：没有 `data/.home/settings.yaml` 时，Windows 会先问一次是否授权容器围栏（写目录 ACL）；
  选是就写盘并立即生效（机器级预授在后台补齐）；选否不写设置、照常启动，只是「本机围栏」这个执行环境随后显示为不可用（可以选「无沙箱」，或在设置里补授权）。启动本身不设围栏闸门。运行前提（Python / Node / C-C++；Windows 另含 PowerShell 7）不在启动器里装：由产品
  `node start.js --provision --ensure=toolchain --yes` 按清单补（组别名只补缺项），`start.js` 只指路。
- 工具链与缓存收敛在**项目内**：检测到**真能构建**的 Rust 才**只读借用**（借用前编译一个空程序探测：Windows 上 msvc host 缺 `link.exe`、例如没装 VS C++ 时不算可用），缓存与产物仍落 `platform/<os>/`；没有或有问题的才先征求同意装进项目内（Windows 装 GNU，自带链接器，不需要 Visual Studio），不动系统；Linux / macOS 的 C 工具链同口径：宿主 `cc` 能构建就直接用，缺了才征得同意把 Zig cc 装进 `.tools/toolchains`（macOS 缺 CLT 时直接给前置，不假装 Zig 能替代 SDK）。**无交互终端时不做安装**，打印手动步骤后退出。`node env.js` 给出 host、构建结论、C 工具链来源与借不借用。
- 模块工具/构建的**基础工具链**（Python / Node / C-C++；Windows 另含 PowerShell 7）是运行前提，装进 `.tools/toolchains/`，启动时前置 PATH。安装者有两条路，共用同一份清单：开发环境由 `env.js` 统一引导（`node env.js setup --yes`，与 Rust 同等待遇），运行期用户由产品 `--provision`（`kind: toolchain`，组别名只补缺项，按探针 + 台账身份判已装）；装完把在场项写进 `.tools/toolchains/active.json`（`profile` / `target` / 每项的 `id` / `version` / `bin` / `env`），启动期只读这一份。宿主回退只在 Windows 围栏能授权时可用（按**真身安装根**判：已有足够权限项、目录属主是当前用户、或当前用户对该目录有 WRITE_DAC；命令名经链接进来时链接本身不授）；否则如实报原因并要求先装项目内。C# 等额外能力可由用户把适用于本机目标的包放进 `data/runtimes/`（包 `bin/` 进本次执行的 PATH；缺包如实报告）。
  C/C++ 在 Windows 用 MinGW-w64、Linux / macOS 用 Zig；构建期复用同一条 Zig 安装（`env.js` 在宿主 `cc` 不可用时先装好），macOS 链接原生框架仍需要系统的 Xcode Command Line Tools / SDK。
  Windows 的 PowerShell 7 工具链（`pwsh`）是官方 ZIP 便携包，用于围栏 shell；未安装或用户拒绝下载时，shell 回退宿主（真身优先，只有 MSIX 应用执行别名时回退 Windows PowerShell 5.1）。
  借用系统工具链时不读系统 `~/.cargo/config.toml`（镜像 / 凭据），依赖会重新下到项目内——这是「不写项目外」的取舍；门禁还会快照项目外缓存根，写出去即失败。

### 开发环境

```bash
node setup-dev.js        # 装齐开发环境：开发统一用**项目内**工具链，产物只落 platform/<os>/ 与 .tools/
node setup-dev.js --check  # 只读校验：缺什么列什么，缺则非零退出
node run-tests.js        # 质量门禁 + 全量测试（见 rules/testing.md）
node run-tests.js --skip-e2e  # 迭代时按门禁判一次（质量 job 模式，只省 L4）
node dev.js test|fmt|clippy   # 本机开发回路：改一层验一层；cargo 只经入口跑，终端直敲先注入 env.js 环境（见 rules/testing/execution-ci.md 的「本机开发回路」）
```

- 开发环境的**条目清单**是 [dev-tools.js](dev-tools.js)（唯一真相）：`setup-dev.js` 按它装，`run-tests.js` 按它查 / `env-skip`。
  必装：rustfmt / clippy / cargo-audit / cargo-deny / typescript（T0 判据本身）；可选：交叉 target 与交叉 C 编译器（装好后别的平台的 `#[cfg]` 在本机也能 clippy；权威验收仍是 CI 的 Windows / Linux 原生矩阵，macOS 由手动工作流按需验证）、llvm-tools-preview / cargo-llvm-cov（覆盖率发现模式）与 playwright（L4 浏览器腿）。
  交叉 target 只装**本机能验证**的那些（清单的 `targets[].hosts` 声明宿主），Apple 目标只在 macOS 宿主装；前端依赖由一次 `npm ci` 装齐，版本只由 `package.json` + `package-lock.json` 钉。
- 与运行环境分开的理由：只想跑产品的人不需要这些；门禁在只有运行环境的机器上仍能跑，可选项目缺失如实 `env-skip`。
- `node setup-dev.js --check` 只校验必装项（`--strict` 才要求清单全齐）；`node run-tests.js --strict-env` 把必装工具缺失记为失败，CI 的 `quality` job 用它，缺工具不许冒充通过。
- 环境是独立一层（[env.js](env.js)）：路径约定、**Rust / MinGW / Zig cc / Python / Node** 工具链的探测、环境拼装与安装都在这里（运行前提与 Rust 同等待遇：缺就征得同意装进项目内，装完写产品台账身份并合并登记 active.json）；`node env.js` 看解析结果，`node env.js --print-env` 给出机器可读的解析结果与完整变量表（`env`：`PATH` / `CARGO_HOME` / `RUSTUP_HOME` / `TMP` / `TMPDIR` / `TEMP`，含项目内 `nodeBin` 与工具链在场事实）。`setup-dev.js` 装齐开发环境（Rust 组件 / target / crates / 前端 node 依赖；运行前提与缺宿主 `cc` 时的 Zig cc 由 `env.js` 一并引导）。
  Windows **且构建目标是 GNU** 时，首次运行会征得同意后把可携 MinGW（`dlltool.exe`，`windows-sys` 的 raw-dylib 需要）装进项目内 `.tools/`（借到能链接的 msvc 工具链时不需要它）；
  已有完整 binutils 的机器用 `SOLOMNI_MINGW_BIN=<bin 目录>` 指过去即可，不必再下 260 MB。
- **外部连接台账**：`links.yaml` 是项目自用、可能变的外部 URL 的唯一真相（当前：工具链引导源、winlibs 上游发布包的钉死 URL、自托管依赖的 Release 下载根、guest 镜像源与 SMB helper 资产）；
  改一处全仓生效。**下载源的校验值与那条链接成对**写在同一份台账里（`<链接键>.sha256`），自托管 release 资产的校验值写在 `dependencies.yaml` 的条目里。
  校验值由 `node pins.js update` 按上游校验源生成（不手抄）；`node pins.js check` 只读比对，CI 的 `pins-check` 每周检查一次，不写文件、不开 PR。
  用户覆盖走 `data/.home/settings.yaml` 与环境变量，不改仓库里的台账。
- **没有可用模型就不建会话**：先登记供应商与模型并设定核心默认；缺了如实拒绝并指明缺什么，不回落假模型。
- 常用参数：`--root <目录>`（换产品根）、`--web`（直接进 Web 界面）、`--port <端口>`、`--plain`（无色纯文本）、`--no-anim`（生成态不刷帧）、`--verbose`（终端也显示 info/debug 诊断）、`--release`；`--help` 看旗语与命令手册（`--help --all` 展开隐藏项）。
- 终端提示符下的命令：输入 `help`（或 `/help`）得到全量清单与旗语规范（`src/presentation/cli/catalog.rs` 的命令表；非交互模式启动时也会打印）；回档走 `rewind`，供应商 / 模型 / 核心默认模型分别走 `provider` / `model` / `core`。

### 配供应商与模型

在界面里加供应商（端点 + 密钥）与模型，并给核心选一个默认模型；密钥只写进 `data/.home/providers.yaml`，不回显。

## 模块契约

模块 = 一个文件夹 + 一份 `module.yaml`，**不依赖本项目的任何代码**；核心也不依赖模块的实现——双方只依赖这份契约（完整字段与规则见 [rules/specs/module.md](rules/specs/module.md)）：

```yaml
id: research                 # 全局唯一，= 文件夹名
brief: 调研与对比选型。        # 能力简述：给核心选人看
system: 用法：scan 必填 root 与 out……  # 工具用法：参数 / 路径 / 输入输出 / 错误（能力写在 brief）
tools:                       # 可选：模块工具表
  read_txt:
    command: python tools/read_txt.py   # 工作目录 = 本模块根目录
```

- 模块工具只有一条调用约定：**启动命令 + 参数 + stdin/stdout 回执**；长驻 MCP 服务写进 `services`。
- 模块可在 `config:` 声明用户配置（分组、类型、枚举 / 数组、条件显示、秘密字段）：非秘密值由核心存模块私有区，秘密值只落 `.home/` 并按 `env` 注入；表单在模块页与 `config` 命令里。
- 工具进程可达该 agent 的私有沙箱与它使用的模块目录；独立工作树会话改动共享区主副本经 `work_add` / `work_commit` / `work_push` 发布（冲突按回执手动解决）。模块目录（含 `userdata/`）对 agent 的 shell / 文件命令只读（围栏只给只读）：agent 只有模块使用权，模块数据由模块自己的工具 / 服务进程维护。
- `shell` 授予固定：私有沙箱读写，模块目录 / 基础 / 项目工具链只读，网络按会话档位（离线不放行）；参数里没有 scope。独立工作树会话的主副本不进容器（改动经 `work_*` 发布）；共享工作树会话的共享树就是可写工作树。模块 userdata 不可写，不注入模块 secrets。
- 能跑通就是合法模块；跑不通时核心如实报错，不猜、不兜底。

### 跑一遍演示

演示是**真机测试**：走真实模型，会真的投喂资料、调工具、核产物。所以脚本开工前先核对条件——
前两个演示要三个模块在清单里、登记处有供应商与一个可用的模型（用 `SOLOMNI_DEMO_MODEL` 指定，或用核心默认）；indexer 的产物在创建会话前自动补编（也可先手动 `solomni --build=indexer`）；
**MCP 演示**要 `mcp-toolbox` 在清单里、登记处有供应商与可用模型（它自带 `services` 声明，不需要预先构建）；
**代理演示**要登记处有供应商、模型与**核心默认模型**（挑人是核心的事，它可以临时组装零模块的 agent）。
**虚拟机档演示**要 `harvest` 在清单里、登记处有可用模型，且选定的虚拟根在本机装齐、画像里声明有 python / node / cc / gcc（`guest.yaml` 的 `runtimes`——Linux / Windows 都由 `solomni --provision --ensure --yes` 的运行期编排起一次 guest 自证后写入；缺包时核心会在创建那一刻拒绝）。
**条件不齐就打印 `DEMO-SKIPPED` 与怎么补、以退出码 2 收场：不跑，也不用内置演示通道凑一遍。**

```bash
node start.js --web
node demo/run-demo.mjs         # 组合式：一个 agent 装三个模块（python / node / C++）
node demo/run-demo-mcp.mjs     # MCP：单 agent 只装 mcp-toolbox，拉起常驻服务并真调它的操作
node demo/run-demo-proxy.mjs   # 代理：只跟核心说话；三场拼装（只执行 / 只讨论 / 会议）由它挑人、建子工作、代答关卡
node demo/run-demo-vm.mjs      # 虚拟机档：单 agent 在 guest 里跑 harvest，产物经实时共享直接落宿主
```

C++ 模块的产物不入库：创建会话前会按 `module.yaml` 的 `build:` 段在目标环境自动补编一次（失败则创建被拒，理由见 [modules/indexer/README.md](modules/indexer/README.md)）；也可以手动 `solomni --build=indexer`。

## 还没接入

未完成项、怎么补与验收标准只有一处权威：全局看 [tests/gaps.yaml](tests/gaps.yaml)，平台专属看 [tests/macos/gaps.yaml](tests/macos/gaps.yaml)；核心代理的系统工具规划在 [systool_gaps.yaml](systool_gaps.yaml)。

## 它不是什么

- 不是模型或供应商：通道与密钥是产品资源，模型可以任意替换。
- 不是模块调度器：`tools` 每次任务起一次性进程、跑完即走；`services` 声明的常驻服务由核心按用户授权拉起，随会话租约回收。
- 不是服务端：只绑 `127.0.0.1`，没有账号。

**质量**：`node run-tests.js` 是唯一入口——T0 九项（步骤与 `env-skip` 口径见 [rules/testing.md](rules/testing.md) 与 [rules/testing/levels.md](rules/testing/levels.md) 的 T0 生成段；查清单用 `--list`）+ 单元 +
跨平台集成 + 前端冒烟 + 端到端；平台围栏的真机探针由 PR 的 Windows / Linux CI 跑，macOS 由手动工作流按需跑（见 [rules/testing.md](rules/testing.md)）。

## 文档指引

| 我想… | 读这一份 |
| --- | --- |
| 看项目概括与快速开始 | 本文（English: [README_EN.md](README_EN.md)） |
| 看这个项目要做成什么（方向与承诺） | [docs/philosophy.md](docs/philosophy.md) |
| 用产品 / 看用户旅程与交互面 | [docs/product.md](docs/product.md) |
| 写一个模块（YAML 契约与模块工具） | [rules/specs/module.md](rules/specs/module.md) |
| 系统工具、角色与路径模型（回报与验收也在工具里） | [docs/systool.md](docs/systool.md) |
| 看未完成项、怎么补与验收标准 | [tests/gaps.yaml](tests/gaps.yaml)（全局）与 [tests/macos/gaps.yaml](tests/macos/gaps.yaml)（平台） |
| 核心代理的待实现系统工具清单与方案 | [systool_gaps.yaml](systool_gaps.yaml)（规划，不代表当前能力） |
| 做运行包（`package.yaml`） | [rules/specs/runtime.md](rules/specs/runtime.md) |
| 管理供应商 / 模型 / agent / 设置（含密钥边界） | [rules/specs/registry.md](rules/specs/registry.md) |
| 改代码（分层、端口、日志、提示词、落盘契约） | [docs/architecture.md](docs/architecture.md) |
| 写测试与验收（层级、替身、门禁、缺口账、CI） | [rules/testing.md](rules/testing.md) |
| 看任务受理、开工、PR 与闸门（单 / 多 agent） | [rules/change.md](rules/change.md) |
| 看文档分层、术语与引用约定 | [rules/conventions.md](rules/conventions.md) |
| 看全部单元与横向细则 | [docs/README.md](docs/README.md) |
| 仓库协作规则与文档路由 | [AGENTS.md](AGENTS.md) |

> **两层结构**：仓库根是**门户**（定位 + 引用；`AGENTS.md` 另承载始终生效的规则与任务受理流程），`docs/` 是**细则**——同一事实只有一份权威。
> 完整路由见 [AGENTS.md](AGENTS.md) 的「文档路由」。

Apache License 2.0 · 见 [LICENSE](LICENSE)
