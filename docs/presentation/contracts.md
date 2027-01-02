# 呈现层入站契约（命令/事件 + 路由目录）

> 本文是**呈现层入站契约的唯一权威**：单元接口、事件台、命令/事件规则，以及机器可读的 HTTP 路由目录。
> 分层与端口见 [architecture/README.md](../architecture/README.md)，逐文件职责见 [cli/unit-map.md](cli/unit-map.md) 与 [web/unit-map.md](web/unit-map.md)。
> **下面的路由表由契约测试机器比对**（`src/tests/routes.rs` 直接读本文件）：表与
> `web/routes.rs` 的 `ROUTES` 对不上就是测试失败，不靠人记得改文档。

## 一、单元接口与事件台

**核心常驻自己的执行线程、独占全部状态**：呈现层拿不到 `Core`、也拿不到任何核心锁。两侧只通过两样东西来往：

| 东西 | 定义在 | 形态 |
| --- | --- | --- |
| 单元接口 | **各单元自己的 `api.rs`** | `Faces` 的字段：`session_ops`（`SessionOps`）在 `src/units/business/session_ops/api.rs`（工作用例与核心推荐）、`turn`（`TurnOps`）在 `src/units/business/turn/turn/api.rs`（回合推进）、`runtime`（`RuntimeOps` / `CommandOps` / `LogOps`）在 `src/units/business/runtime/api.rs`（启用 / 改需求 / 中断 / 停止、命令目录与分发、埋点门面），`registry`（`RegistryOps`）在 `src/units/business/catalog/registry/api.rs`，`history`（`HistoryOps`）在 `src/units/business/turn_state/api.rs`，`modules`（`ModulesOps`）在 `src/units/business/catalog/modules/api.rs`，`residents` / `secrets` / `provision` 各在 `src/units/<单元>/api.rs`。**入站面只出自己的用例，别处单元的形状一律从定义它的 `api` 直接 import**（`runtime/api.rs` 只转出内核词汇 `i18n` / `Note` / `Severity`）；**全 `&self`、可替换成假实现**；实现都是 `src/units/business/runtime/service/contracts.rs` 里 `Handle` 的队列代理（`impl` 在核心线程上执行）|
| 事件台 | `src/units/business/turn/turn/api.rs` | `EventBus`：核心独占生产，任意数量的消费者按序号增量取 |

规则：

- **命令**：呈现层调单元接口 → 核心在自己的线程上执行 → 同步回包（`Advance`：**事件台头部序号**）。
  命令**不携带事实**——事实只有一条来路（事件台）；回包里的 `head` 只是"我现在说到哪了"。
- **按屏幕取面**：`Faces`（`src/presentation/faces.rs`）是根装配出的面袋，每个字段是一个入站契约或一个根填的值（`provision` / `storage` / `toolchains`）；呈现层按屏幕取自己需要的面，不再有一个字段全塞的桶（现 14 个字段），也没有「会话中心」这种横跨三个单元的接口。**每屏到底许取哪几个单元**见 [inbound.yaml](inbound.yaml)（T0 双向比对）。
- **动作只有一条路**：`GET /api/commands` 是**命令目录**（这个调用者此刻能做什么，含可用性），`POST /api/commands/{id}` 是**唯一分发**；
  参数按唯一命令目录（`各单元的 commands.yaml`）校验 → 执行 → 审计，各只有一处；不按调用者身份拒绝，可见性由命令目录与开放配置决定。
  模型侧经 `ToolHandler` 走**同一份声明与同一处授权**——两个适配器，两种呈现，事实同源。
- **事件**：生成过程中的短暂事件与最终事件都进事件台；Web 长轮询按 `since` 取，客户端按 `seq` 增量取。
- **写冲突错误信封**：写动作的 `expected_version` 与权威盘面不一致时返回 HTTP 400 `{error, code:"version_conflict"}`；`error` 是可读说明，`code` 是唯一机器判据，前端不解析中文文案。常驻服务信任写（approve / keep_old / 撤销模块信任清理）与 MCP 连接增删改 / 启停 / 确认使用 `residents_version`；外部修改先发布新定义快照再返回冲突，不静默覆盖。密钥 vault 外部修改 / 删除 / 替换后状态变为 `stale`（或显式重载失败后 `locked`），涉密写（供应商 key、模块秘密字段、连接 key、清密钥、恢复口令 / 初始化）一律拒绝；只有 `reload_secrets`（或显式 unlock）能恢复，绝不自动解密或更换 DEK。
- **重置快照是事件台的一等事实**：改需求 / fork 成功后，核心为受影响的
  会话各推一条瞬时 `snapshot`（携带重置后的**活动视图**），并在事件台记录该会话的**重置水印**；
  `GET /api/history/{name}` 的 `live` 只取水印之后的批次。前端收到 `snapshot` 时清空并按 `events` 重建——
  刷新/多端因此不会把重置前的旧事实当成实时尾巴再拼回来。
- **fork 按键在转录行渲染**：转录最终行带「从此消息 fork」按钮，调用 user-only `fork_session`；只对当前锚点行可完成。
- **事件按会话分开**：一条会话在自己那一回合里产生的东西进**它自己的事件流**（`sid` 就是那条流）——
  流式增量、核实行、**定稿的转录行**、运行态都是。主会话只拿"谁说了什么"的投影；
  子会话拿完整的一份（含定稿行）。客户端打开哪个标签页读哪条流，不靠"从别人的流里猜自己"。
- **连接状态只看事件流的取用**：客户端把"取事件失败"（服务没起来 / 连接断了）与"事件应用/渲染出错"分开——
  后者不是断线，如实报错并留在日志里；两类都要落到日志，不能只亮状态点
   （传输层 `src/presentation/web/assets/app/core/ws.js` 把两类分别交给 `onStatus` / `onError`）。
- **客户端请求有界**：`api()` 的一次调用可以带 `timeoutMs`（`src/presentation/web/assets/app/core/http.js`）——
  到点用 `AbortSignal` 中止并抛带 `timeout: true` / `status: 0` 的 `Error`；不带就不设上限
  （建会话、补编、上传都是长动作，按固定秒数掐会误杀）。**装饰性的状态读取必须给上限**
  （`STATE_TIMEOUT_MS = 10000`，`src/presentation/web/assets/app/features/shell/shell.js`），
  会话域轻量读取同样有界（`SESSION_STATE_TIMEOUT_MS = 10000`，失败不清已加载的主区，下一次触发/兜底重试）；
  且**不许拿它当某个动作的完成门槛**：关弹层、收卡片只看它自己那条命令的回包，
  状态刷新慢或失败只让侧栏晚一点刷出来（`src/presentation/web/assets/app/features/wizard/wizard.js`）。
  理由：请求排在浏览器队列里时既不回也不报错，界面就永远停在「正在创建」，用户既等不到结果也看不到失败。
- **并发归核心**：`stop` 直接置位核心内部的取消标志，**不进命令队列**，所以生成期间照样立刻生效；
  呈现层不需要知道「生成时核心状态被占用」这类内部事实。
- **生成不占命令队列**（单 agent、节点与代理的长步骤都是）：命令队列只做**状态变更**与**派发**——生成时先把会话对象
  **取出来**交给工作线程独占（核心表里留"生成中"这一态，读接口照常列出它），跑完再**交回**核心
  重新插入并落盘。于是生成期间读接口（历史 / 状态）与其它会话的命令都照常返回，
  而**所有状态变更仍只发生在核心线程上**（工作线程只跑生成，不碰核心状态）。
  取出的窗口内，改配置 / 删除一律如实拒绝（文案见 `Core::running_refusal`）。
  线程崩溃时只解除"生成中"：转录在盘上，下次访问按它重建，绝不把会话卡死。
  节点与代理的长步骤也走同一条路，且事件**边产边送**事件台——能看着节点逐轮推进，而不是等整段结束才一次性出现。
- **「停止」同样立刻生效**：取消标志由派发时登记，**每次模型调用前**与**调用中途**（分片回调返回 false）都看它；单 agent 已经写出来的那半句留在转录里、标「（已中断）」，但不进模型上下文（不算这一轮的回答）。
  中断后会话保持 `active`，输入区照常可写，想让被打断的那轮接着走再点「继续」（重开一轮、不续写半句，也**不替用户发一句"继续"**）；
  「停止会话」是另一件事：会话落成历史态、输入区收起（见下）。停止与失败用**两句不同的话**如实告知。
- **历史态不渲染输入区**：只读历史与已停止都收起输入区（`syncComposer` 看 `readonly || run === 'stopped'`），按状态给唯一入口——`archived` 给「恢复归档」，`stopped` 与其余给「启用会话」；两者都不跑模型。
  `SessionView.continue` 由后端给（单 agent 上一轮被打断），前端只按它渲染上下文「继续」，不自己判断；`stopped` / `archived` / 正在跑 / 代理一律不给（`SessionOpsService::continue_action`）。
- **恢复入口 = f(这条视图自己的 run, 在跑)**：正在跑时**一个按钮都不给**（那一轮跑完条子自己换回「启用会话」），
  判据取视图自己的 run 与运行态，**不取历史列表里那份打开时的快照**——快照会一直停在「已停止」。
  理由：会话被解冻的那一刻 `run` 就变了，任何按快照渲染的入口都会在生成期间变成假入口（`app/features/transcript/page.js`）。
- **「继续」不等回包**：`control_session{action:continue}` 在服务端是**同步跑完整轮**才返回（`TurnOps::continue_flow`，
  `src/units/business/turn/turn/api.rs`），所以界面发出去就立刻对账并启用视图，进度与失败都从事件与转录看；
  等回包再启用会让整轮回答都停在只读条后面，用户既看不到回答也点不到「中断」（`app/features/actions/actions.js`，
  同一个理由也适用于输入区的「启用会话」：它只解冻、不跑模型，回包即真相）。
- **一次命令 panic 不带垮核心**：接住并继续服务（回包通道断开，调用方得到「无回应」）。
- **传输的线格式归呈现层**：请求形状、路由、错误码在 `src/presentation/web/routes.rs`；**事实**的线格式（`SessionEvent`、`*View`）
  仍在协调业务：通用事件在 `session`，机制自己的事件走 `SessionEvent::Push`、词汇归各自单元。两者不混——混在一起就是「到处内联 JSON 拼装」的成因。
- **工具卡成败看 `ok`、注意事项看 `severity`，说明书由词表渲染**：工具行带 `ok`、`severity`（`info` / `warning` / `error`）与 `notes`（稳定码 + 类型化参数）。
  失败一律红叉（即使 `severity=warning`）；成功且 `severity=warning` 才用黄叹号（截断等注意项）；成功且 `info` 是绿勾。卡片按这个判据三色并把 `notes` 逐行接在正文后（`src/presentation/web/assets/app/features/transcript/parts.js` 的 `toolTone`；CLI `print_tool` 同判据）；
  实时 `tool_call` 与权威工具行带同一组 `ok / severity / notes`，流式卡片不再先按 `ok` 绿红、定稿再翻黄。
  **呈现层不解析回执正文**——结束状态、退出码、落点、耗时都是工具行里的结构化字段。
  词表来自 `/api/state` 的 `i18n.messages`（后端给模板源文本，前端只做 `{ $arg }` 替换；
  目录缺失的码按 `[code]` 原样显示，不编造文案）（`src/presentation/web/assets/app/core/i18n.js`）。

### 传输选择：WebSocket（事件台契约不变）

事件台是**服务端单向推送**（命令走普通 HTTP POST）。实时传输用 **WebSocket**：内核入站回环 WS 适配器
（`kernel::api::net::serve_ws`，隔离的 async 适配器，独占一个回环端口）承载。连接地址与进程代次 `boot_id` 由轻量发现接口
`GET /api/ws` 下发，`/api/state` 也带同一份 `ws_url` / `boot_id`；每次连接或重连前先取当前地址。一条连接
**多路复用**事件推送与托管终端 I/O（`web/ws.rs`）：服务端连上先发 `hello{boot_id,head,oldest}`，客户端据此决定续传或重同步，
随后发 `subscribe{since}`；服务端把事件批 `{type:"events",lines,head,oldest}` 推下来，终端开/写/resize/关/订阅与输出走同一连接。
`boot_id` 变了表示后端进程已重启：客户端先重置游标、重拉 `/api/state` 与打开会话历史并把水位对齐，再按新代次订阅；同一 `boot_id`
的临时断线保留游标续传。连接监督器按指数退避（1s 起、15s 封顶、±20% 抖动）重试，`online` / 页面重新可见时立即重试；
浏览器离线直接标为已断连且不空转建连，恢复联网后继续自动重连。
`oldest` 是事件台里**还留着的最老序号**：事件台会裁剪（`BUS_MAX`/`BUS_KEEP`），`since` 之后那段
可能已永久丢失——客户端据此**重新对齐**（拉一次历史重放），而不是按 `seq` 干等
（干等会让后续批次全部滞留，只有刷新页面才恢复）。

选 WebSocket 而不是长轮询 / SSE / MQTT 的理由（针对本项目的形态：**本机、单客户端、直连无代理**）：

- 终端需要**全双工低延迟**（keystroke 进、输出回）；长轮询单向且每批一次请求开销，WS 一条连接双向推。
- 事件推送并入 WS，去掉长轮询的节拍与重 poll 间隙；事件台通知化（Condvar）保证有新事实即时推。
- MQTT 是 pub/sub broker 协议（为 IoT/弱网），本机单客户端用要多养一个 broker，场景错配；SSE 单向，终端输入仍要另走 POST。
- **传输可替换**：契约在**事件台**（一个可重读的日志）——换传输只换"怎么把批次送到前端"，不改事实词汇与命令形状。
- HTTP `GET /api/events?since=N` 保留为**通知化长轮询**替代通道（最多挂 20s，有新事件由 Condvar 立即唤醒回包），供非 WS 客户端。
- **跨站防护**：WS 握手校验 `Origin`——非回环 Origin（`http://127.0.0.1:` / `http://localhost:` / `http://[::1]:` 之外）拒 403，防浏览器跨站 WebSocket 劫持；无 Origin 的非浏览器客户端放行。终端以用户权限执行命令，这一层是必需边界。

**顺序与去重（客户端硬约束）**：事实只有**一条来路**（事件台）。命令回包只给 `head`，
客户端因此只需维护一个单调游标 `appliedSeq`：取到的批次按 `seq` 排序后应用；
`oldest` 已经越过游标说明那段被裁剪了，就拉一次历史重放**重新对齐**。
**会话表也只由服务端给**：客户端的会话来自 `/api/state` 或 `/api/session-state` 的 `sessions`，只把事件应用到它已有的会话；
收到**不认识的 sid**（典型是系统会话，见 [session-model.md](../session/session-model.md) 的推/落表）不改本地表，只置一次无 sid 的会话域列表对账——系统会话不会被凭空建出条目，别的客户端建的真会话由服务端列表带进来。

**整份快照与会话域轻量读取（频率与版本边界）**：

- `/api/state` 是**整份概览**，只用于初连、重连、`boot_id` 变化、裁剪/版本水位跳号后的重新同步，以及确实需要整份对齐的显式用户动作（登记处 / 设置 / 模块 / 工作区，及 fork / 归档 / 会话配置等低频动作）。一次请求只取一份 `HistorySnapshot`，`history_version`、`sessions`、`history`、`history_damaged` 由同一份派生，并发写也保持同版本。
- `history_version` 是**历史目录版本**（`catalog_version`）：只跟踪 `list` 与 `damaged` 的公共输出，内部转录追加或只改用量等不进 `HistoryView` 的 meta 不提升它。它不覆盖运行态，不能拿来判断 `sessions` 没变。
- `GET /api/session-state` 是**会话域轻量读取**：每次先取同一份 `HistorySnapshot` 对账（不能因 `since` 相等绕过），`sessions` 按当前运行态（running / pending / usage / shell / 上下文等）与同一快照重算；`since` 只决定是否省略未变化的 `history` / `history_damaged`。带 `sid` 只组装该会话，并回报 `found`（在当前会话视图里）与 `known`（历史记录或损坏条目里）；未知时客户端再拉无 sid 的会话域列表，不回退整份状态。
- 高频路径（流式期间的 `usage`、shell 工具 `tool_call`、事件触发的 3 秒兜底）只走 `/api/session-state`，不重建登记处 / 模块 / i18n / 设置 / 工作区；命令回包仍只用于动作自身，不携带事实也不触发整份状态刷新，`act` 收尾只置会话域对账位，由下一批事件/可见兜底走轻量端点，不会变成高频整份刷新触发器。
- **不做 `ETag` / `If-None-Match` / 304**：session view 还依赖 running / pending / 用量 / shell / 工作区与执行环境就绪等运行态输入，目前没有覆盖全部输入的可靠版本；只用 `history_version` 做 304 会漏掉运行态变化，而把整份响应序列化后再比较只是省传输、仍重复组装。因此端点保持轻量（未变目录不带历史载荷、带 `sid` 只组装一条），并由客户端按 `sid` / `since` / 代次合并并发同读、按请求序号丢弃乱序旧响应；切换会话、关闭会话、版本水位变化、断线重同步时旧响应都不得写回当前状态。
- **外部修改兜底**：页面可见时客户端每 30 秒做一次无 sid 的 `/api/session-state` 低频对账（页面隐藏跳过，恢复可见立即一次），使进程外改 meta / 目录 / 转录在没有事件推送时也能收敛到侧栏与当前会话视图；兜底绝不拉整份状态。初连 / `boot_id` 变化 / 裁剪跳号仍走整份快照与历史重放。

**历史与实时只有一条流（客户端不合并两个来源）**：`GET /api/history/{name}` 一次给全——
盘上转录 `events` + 事件台上**它之外**的尾巴 `live` + 合流时的头部序号 `head`。
重置快照后的会话从**最近一次 `snapshot` 之后**取尾巴（重置水印）；水印之前的批次已被盘上转录取代。
判据是**规范化到转录条目后的结构化相等**：先按同一套序列化器比较，`transcript` 的 `lines` 拆成单行条目（盘上相邻行合成一条、事件台一行一条不影响判定），**不是按行 id 猜**：
`node_started`/`report` 与瞬时提示本来就没有 id；内容类系统提示已经是 `transcript` 里的 `notice` 行。
按 id 去重正是"刷新后整段重复"的来源。
客户端把 `head` 记成这条会话的**水位**，此后 `seq ≤ 水位` 的批次一律丢掉（合流里已经给过），
只按序 append 水位之上的实时批次。
`live` 只取「转录在事件台里的最后一个位置之后」——转录之前的短暂事件（流式增量、开跑那条运行态）
已被盘上定稿行取代，跟下去只会画出一个填不上的空块。
## 二、HTTP 路由目录（机器可读）

`src/presentation/web/routes.rs` 的 `ROUTES` 是路由的**唯一定义**：`src/presentation/web.rs` 的匹配与分发都由它驱动
（匹配由目录做、分支按 `id`），所以「代码里有路由但目录里没有」在结构上不可能发生。
`solomni --print-routes` 输出它的 JSON（含能力、请求/响应形状、状态码与说明）。

下面这张表由契约测试与 `ROUTES` 机器比对——对不上就是测试失败，不是靠人记得改文档：

静态资源只有两条路由：`/` 给 `index.html`，`/assets/{*path}` 给其余文件。文件来自编译期嵌入表（`build.rs` 扫描 `src/presentation/web/assets/`，`.cjs` / `.mjs` 开发脚本不进表；未知扩展名让构建失败），
请求只查这张表、不读文件系统，表外路径一律 404（`src/presentation/web/assets.rs`）。增删前端文件**不改路由**。
静态资源一律 `Cache-Control: no-store`：改了前端**刷新即生效**，不需要硬刷新（`src/presentation/web.rs` 的 `static_head`）。

<!-- ROUTES:BEGIN -->
| 方法 | 路径 | 能力 | 请求 | 响应 | 状态码 |
| --- | --- | --- | --- | --- | --- |
| GET | `/` | 静态资源 | — | `index.html` | 200 |
| GET | `/assets/{*path}` | 静态资源 | — | 编译期嵌入表里的文件 | 200, 404 |
| GET | `/api/events` | 事件台（`EventBus`） | 查询 `sid` / `since` | `{lines:[{seq,sid,events}],head,oldest}` | 200 |
| GET | `/api/state` | `ModulesOps::state` + `ResidentOps` 定义快照 + `SecretOps` vault 状态 + `SessionOps::session_views` + `RegistryOps::state` + `HistoryOps::snapshot` + `SessionOps::workspace_state`（一次取齐列表与损坏条目） | — | `{modules,modules_version,modules_error,pending,services,residents_version,residents_error,mcp_connections,rejected,fence,toolchains,vm_tools,providers,models,core,agents,agent_tools,settings,registry_version,registry_error,vault,vault_version,vault_error,admission,i18n,workspace_version,workspace_error,workspaces,history_version,sessions,history,history_damaged,ws_url,boot_id}`（`vault` 是 `unlocked` / `locked` / `stale`，`vault_version` / `vault_error` 与状态同源，错误不含密钥值；`residents_version` / `residents_error` 是常驻服务信任与 MCP 连接登记定义快照的版本与稳定窗口后的错误态；`services` / `mcp_connections` 是该快照的 last-good 摘要，外部合法变化只推进定义版本、不自动启停运行实例；`workspaces` 是工作区清单；`history_damaged` 是 meta 读取 / 解析失败而列表跳过的会话记录 `[{name,path,error}]`，`path` 为相对历史根的 `meta.yaml` 路径、`error` 为原始错误文案）（`agents` 是登记处合并内置预设与用户 agent 的视图 `{name,modules,connections,model,note,chara,tools,builtin}`，其中用户 agent 的 `tools` 是保存的完整系统工具清单、内置预设是固定清单；`agent_tools` 是用户可自由组合的系统工具目录 `[{id,group,brief}]`，来自 `commands.yaml` 的 `agent: true`；向导与侧栏按 agent 名展示；`sessions[].worktree` 表示这条会话是否使用独立工作树（新建向导按它选择，创建后只读），`/api/tiers` 按 `workspace` 与 `worktree` 判执行环境可用性；`sessions[].sandbox_capabilities` 是所选执行环境策略声明的能力 id 清单（与 `/api/tiers` 的 `decl.capabilities` 同源；空 = 没声明任何能力），界面据此隐藏策略不具备的控件（如无网络能力时不显示网络档位）；`sessions[].agent` 是根 agent 名；`modules[].runtimes` 是模块声明的运行能力，创建向导据此预判虚拟根够不够；`modules[].version` 是模块自己的版本、`modules[].system` 是给 agent 的说明（模块页直接显示），`modules[].enabled` 与 `modules[].services[].enabled` 是**有效启停**；`services` 是常驻服务的**状态摘要** `{module,name,adapter,state,reason,sandbox,approval,approval_code,pending,refresh_problem}`（`sandbox` 按清单真实权限面：`fenced` = 模块作用域围栏运行，`none` = 显式 `permissions.run: full` 宿主权限；`approval` 是批准状态的人读名，`approval_code` 是 `unconfirmed` / `confirmed` / `pending` / `kept_old`，`pending` 表示操作定义还没由用户做主，`refresh_problem` 非空表示操作定义刷新验证失败、该服务调用已冻结；**完整操作定义 / 差异不在这里**，按需读 `GET /api/residents/{module}/{name}` 的 `{service:{approved,discovered,declared,changes,candidate_digest,rejected,…}}`；`mcp_connections` 是核心级 MCP 连接的**状态摘要** `{id,definition_changed,transport,target,enabled,key_configured,auth,header,timeout_secs,state,reason,approval,approval_code,pending,refresh_problem,operations}`（密钥永不回显，`operations` 只列已批准基线的工具名；完整定义 / 差异按需读 `GET /api/mcp-connections/{id}`；Web 新增 / 编辑保存启用连接后自动启动并打开确认弹窗，关闭弹窗保持 `unconfirmed` / `pending`，绝不自动 `approve`；确认 / 保留成功提示已建立会话不会补入工具、需新建 / 重建会话且不自动重建；列表与 agent 配置的连接 chips / 选择弹层按 `approval_code` / `pending` 显著标记待确认并提示未确认前模型看不到工具）；`modules[].permissions` 是同一份声明原文）；`sessions[].pending` 是**当前那张裁决卡**的快照，与推的 `decision_card` 同一份；`sessions[].context` 是最近一次模型调用的上下文用量，对普通 agent 会话与节点子会话存在，生成中省略（由 `usage` 事件逐次更新）；`sessions[].usage_totals` 是 meta 里累计的模型花费（calls / pr... (line truncated to 2000 chars)
| GET | `/api/session-state` | `HistoryOps::snapshot + SessionOps::session_views`（同一快照；会话域轻量读取） | 查询 `since` / `sid`（均可选） | `{history_version,sessions,history?,history_damaged?,sid?,found?,known?}`（每次都先取同一份历史快照对账；`history` / `history_damaged` 仅在未带 `since` 或 `since` 不等于 `history_version` 时下发；`sessions` 按当前运行态与同一快照重算；带 `sid` 只组装该会话并回报 `found` / `known`） | 200, 400 |
| GET | `/api/domain-state` | `RegistryOps::state` + `ModulesOps::state` + `ResidentOps` 定义快照 + `SecretOps` vault 状态 + `SessionOps::workspace_state`（各自同一快照版本） | 查询 `since_workspace` / `since_registry` / `since_modules`（均可选） | `{workspace_version,workspace_error,registry_version,registry_error,modules_version,modules_error,residents_version,residents_error,workspaces?,providers?,models?,core?,agents?,agent_tools?,settings?,i18n?,modules?,pending?,rejected?,services,mcp_connections,vault,vault_version,vault_error,admission}`（非会话域轻量读取；工作区 / 登记处 / 模块对应 since 等于该域版本时省略未变区段，版本与错误态始终下发；services / mcp_connections 依赖运行态、模块与 vault，不能按 residents_version 省略，每次下发；vault 状态 / 版本 / 错误始终下发；不做 ETag / 304；字段名与 /api/state 同形） | 200, 400 |
| GET | `/api/ws` | 传输元数据 | — | `{ws_url,boot_id}` | 200 |
| GET | `/api/modules/{id}/config` | `ModulesOps::state`（同一快照的配置值、声明与版本）+ `SecretOps::module_secrets_view`（单次同锁读取同一 vault 状态与模块声明字段） | — | `{module,version,groups,values,secrets,vault}`（声明含分组 / 字段类型 / 条件显示；`values` 是非秘密有效值；`secrets` 每项给 `configured` / `label` / `desc`，秘密值永不回显；`vault` 是 `unlocked` / `locked` / `stale`） | 200, 400 |
| GET | `/api/residents/{module}/{name}` | `ResidentOps::service_detail` | — | `{service:{module,name,adapter,definition_changed,state,reason,approval,approval_code,pending,refresh_problem,approved,discovered,declared,changes,candidate_digest,rejected}}` | 200, 400 |
| GET | `/api/mcp-connections/{id}` | `ResidentOps::connection_detail` | — | `{connection:{id,definition_changed,transport,target,enabled,key_configured,auth,header,timeout_secs,state,reason,approval,approval_code,pending,refresh_problem,approved,discovered,changes,candidate_digest,rejected}}` | 200, 400 |
| GET | `/api/commands` | `CommandOps::list` | 查询 `sid` | `{commands:[{id,desc,params,available,reason}]}` | 200, 400 |
| POST | `/api/commands/{id}` | `CommandOps::execute` | `{…按动作声明}` | `{head}` / `{events}`（重放快照） / `{ok,…}` | 200, 400 |
| GET | `/api/sessions/{sid}/config` | `SessionOps::config` | — | `{config}` | 200, 400 |
| GET | `/api/sessions/{sid}/files` | `SessionOps::files` | — | `{work,agents,roots,usage}` | 200, 404 |
| GET | `/api/dirs` | 宿主目录浏览 | 查询 `path`（可选；省略 = 用户主目录） | `{path,parent,roots:[盘符],dirs:[{name,path}]}` | 200, 400 |
| GET | `/api/settings` | `RegistryOps::settings` | — | `{settings}` | 200, 400 |
| GET | `/api/guest-tools` | `Provision::guest_tools_status` | — | `{installed,candidate,available,generation,guest,solomni_mini,check_updates}`（设置 → 安装与更新页与产品启动的 Web update banner；`guest`/`solomni_mini` 各含本机 sha256、频道候选与 `available`，只查不装） | 200, 400 |
| POST | `/api/guest-tools/install` | `Provision::guest_tools_install` | `{confirm:bool}` | `{ok,result:{ok,version,changed},lines}`（confirm=true 才下载，校验后切 current） | 200, 400 |
| POST | `/api/solomni-mini/install` | `Provision::solomni_mini_install` | `{confirm:bool}` | `{ok,result:{ok,version,changed},lines}`（confirm=true 才从频道下载，校验归档 sha256/size 与可执行文件 sha256 后替换本地 guest CLI） | 200, 400 |
| GET | `/api/history` | `HistoryOps::list` | — | `{sessions}` | 200, 400 |
| GET | `/api/history/{name}` | `HistoryOps::open` | — | `{meta,events,live,head,shell}`（`shell` 从转录派生：回放/重建后的状态栏快照；读工具行的结构化事实 `tool.shell`，不解析回执正文） | 200, 404 |
| POST | `/api/history/{name}/delete` | `HistoryOps::delete` | — | `{ok}` | 200, 400 |
| GET | `/api/tiers` | `SessionOps::sandbox_choices` | `?workspace=<id>`、`?worktree=1`（可选） | `{tiers:{default,policies:[{decl:{id,name,hint,params,choices},needs:[{id,label,met,detail,fix}],available,refusal,fixable}],guests,capabilities}}`（`?workspace=<id>` 时按该工作区的根判可用性；`?worktree=1` 时按独立工作树的围栏需求判：`sandbox_choices(root, worktree)` 把机器就绪 × 外部根 × 围栏需求匹配收敛到后端一处，每条自带可用性、逐项前置与能不能补；呈现层照抄、不在前端复算匹配，不写死策略名） | 200, 400 |
| GET | `/api/processes` | `Provision::processes` | — | `{procs:[{pid,alive,purpose,owner,since,orphanRisk,guardNote}]}` | 200, 400 |
| GET | `/api/setup/status` | `Provision::status + job` | 查询 `since` / `wait` | `{deps:[{id,guest,present,install,probe,source,url,size_mb,note}],job:{running,seq,lines,error},missing,pending:[id]}` | 200, 400 |
| GET | `/api/setup/plan` | `SessionOps::fix_plan` | 查询 `policy` | `{steps:[{id,label,url,size_mb,note}]}`（不缺 = 空表） | 200, 400 |
| POST | `/api/setup/ensure` | `SessionOps::fix_plan + fix_start` | `{policy,deps?:[id],confirm?:bool}`（不点名 = 这个策略现在缺的） | `{steps:[{id,label,url,size_mb,note}],note}` / `{ok,deps}`（不缺 → `{ok,deps:[]}`） | 200, 400 |
| DELETE | `/api/setup/job` | `Provision::cancel` | — | `{ok}` | 200 |
| GET | `/api/storage` | `Storage::report` | — | `{report:{generatedAt,managedBytes,capBytes,categories,policy,job}}` | 200, 400 |
| POST | `/api/storage/gc` | `Storage::gc` | `{apply?:bool}` | `{ok,report:{actions,skipped,freedBytes,overCap}}` | 200, 400 |
| POST | `/api/storage/clean` | `Storage::clean` | `{kind,id?,module?,confirm:bool}` | `{ok,result}`（report 或 started 作业） | 200, 400 |
| GET | `/api/runtimes` | `RuntimePackageOps::runtime_package_list` | — | `{dir,packages:[{id,version,bytes,files,installedAt,source,sha256,sourceSha256,manual,declarers,usedBy,pinnedBy}],rejected}` | 200, 400 |
| POST | `/api/runtimes/install` | `RuntimePackageOps::runtime_install` | `{source,sha256?,yes?:bool}` | `{status,id,version,kind,prefix,bytes,files,sha256,sourceSha256,alreadyInstalled,problems,warnings,declarers}` | 200, 400 |
| POST | `/api/runtimes/remove` | `RuntimePackageOps::runtime_remove` | `{id,version,yes?:bool}` | `{status,id,version,bytes,files,blockers,removable,warnings} / {status,id,version,freedBytes,warnings}` | 200, 400 |
<!-- ROUTES:END -->
