# web（本地网页）

> 定位：本地 HTTP + WebSocket（附长轮询替代通道）；路由目录是机器比对的锚点。
> 效力：规范｜核对：2026-12-29｜依据：`src/presentation/web/routes.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../../rules/architecture/boundaries.md)，测试规范见 [rules/testing.md](../../../rules/testing.md)。

## 管什么 / 不管什么

- 管：本地 HTTP（tiny_http，**只绑 `127.0.0.1`**）+ 长轮询增量推送 + HTTP 路由目录 + 浏览器端资源与冒烟（`assets/` 下递归发现的 `*.smoke.cjs` / `*.smoke.mjs`）。
- 管：浏览器端的建工作向导与会话视图：根 agent 由登记处视图（`agents/presets.yaml` 内置预设 + 用户 agent）驱动，向导只有一个 agent 选择区——可新建人类临时 agent（任意模块 + 从 `/api/state` 的 `agent_tools` 选完整系统工具清单），或从登记处加入已存/内置 agent（`src/presentation/web/assets/app/features/wizard/wizard.js`）；选内置 `proxy` 预设即带会话工具，会话说明与侧栏标出「已停止 / 已归档」（持久运行态）。
- 管：转录里的**内容类系统提示**是 `notice` 行（有会话内 id、可折叠）；过程性提示、工具层确认与基础设施故障仍是瞬时事件——前端两种都按同一种消息行画，只有前者带 id（见 [session-model.md](../../session/session-model.md) 的「系统消息」）。
- **转录行只有一种形状**：消息 / 用户 / 系统 / 提示 / 轮次 / 压缩行都是「谁 + 正文」的同一列（同宽、同一左缘、不居中不缩小），不画行首色条：普通行留在纸面，无署名提示、带署名记录、核心提问、失败分别用警示色 / 强调色 / 强调色 / 错误色的弱底整块标识，轮次与压缩行弱化为次文；正文一律走 Markdown（`md.js`），同一份事实不因行种类换渲染路径（`src/presentation/web/assets/app/features/transcript/parts.js` 的 `appendBody`）。会话内的裁决事实是带 id 的 `notice` 行，前端按同一渲染路径呈现（`src/presentation/web/assets/app/features/transcript/events.js`）。
- **连接状态与自动恢复**：右上角连接指示三态——绿灯「已连接」（WS 已收 `hello` 并发出订阅）、黄灯「重连中」（宽限期内）/「连接中」，红灯「已断连」（超过宽限期或浏览器离线，后台仍按退避自动重试）。点击可看原因、后端代次、重试安排并「立即重试」。后端重启后 `boot_id` 变化触发全量重同步：清掉旧进程的运行态与在途标记，重拉 `/api/state` 与打开会话历史，再按新代次从 0 订阅；同一进程内断线按旧游标续传。判据：`core.smoke.cjs` 的发现 / 退避 / 同代次续传 / 新代次重置 / 离线恢复用例与 `app.smoke.cjs` 的初始化状态检查。
- **会话域轻量读取**：高频事件（`usage`、shell `tool_call`、流式期间的 3 秒兜底）只调 `GET /api/session-state`，按 `sid` 只组装/只投影受影响的会话；返回值只带 `history_version`，目录未变时省略历史载荷，运行态（running / pending / 用量 / shell）每次都按当前状态重算。`/api/state` 留给初连、`boot_id` 变化、裁剪跳号与重连重建。页面可见时每 30 秒同时做一次无 sid 的会话域与非会话域（`/api/domain-state`）兜底（隐藏跳过、恢复可见立即一次），外部改盘无事件也能收敛；不做 304/ETag（运行态没有可靠的全输入版本），由客户端按作用域 / 实体版本合并响应：同一会话合并同读、切会话 / 关闭 / 水位变化拒绝旧响应，旧 scoped 不覆盖较新的无 sid 列表实体，旧无 sid 列表也不会因某条会话的较新响应被整体丢弃。
- **非会话域轻量读取与写冲突**：`/api/domain-state` 按 `since_workspace` / `since_registry` / `since_modules` 省略未变区段，版本与 `workspace_error` / `registry_error` / `modules_error` 始终下发，并带 `admission` 与模块配置同源版本；字段名与 `/api/state` 同形。前端 `projectDomainState` 按域版本拒绝低版本段（数据、版本与错误态同快照更新），并分别通知登记处 / 模块订阅者；30 秒兜底与非会话域响应可纠正迟到的全量快照（已应用更新的域/会话不被旧全量盖回）。工作区记录损坏时保留 last-good 展示、顶部横幅报 `workspace_error` 并阻断工作区写入口，其他域照常可用。登记处 / 模块写动作（含快捷设置与 `control_resident` 的 enable / disable）在表单、卡片或弹层**打开时**保存基线版本并提交 `expected_version`，不从提交时的全局最新值现取；基线必须绑定当前显示控件的数据版本：外部更新到达时，无改动表单必须先用新数据完整重填控件再推进基线，有输入或预填旧数据则保留旧基线并在保存时按冲突拒绝，绝不单独前移版本号。冲突错误只认稳定 `code:"version_conflict"`；后端冲突与校验错误分开呈现，提供「重新读取最新数据」重新加载并完整重填控件，不保存旧 body、不自动重提 / 合并 / 覆盖。模块配置弹层读取 `/api/modules/{id}/config` 的快照 `version` 作为基线，保存/重置成功后重新拉取整份表单再更新基线。`workspace_error` / `registry_error` / `modules_error` 期间顶部横幅与对应页明确报错并停用写入口（`c.mutate` 拦截 + 按钮禁用），修复后域刷新自动清错并推进版本。判据：`stores.smoke.cjs`、`shell.smoke.cjs`、`modals.smoke.cjs`、`config.smoke.mjs` 与 `app.smoke.cjs`。
- **两级的「轮」**：**一轮 = 一条回复**，**一回合 = 一次触发到收尾**。同 `reply` 的正文 / 思维链 / 工具行合成一个气泡（身份 / 思维链 / 正文 / 工具组，整轮可折叠）；从一次触发（用户发言、核心派发的任务行）到下一次触发之间的全部回复合成一个**回合**（`section.loop`，含回合头与回合体）。回合整块可折叠，且**每个回合自己的最后一条助手正文始终留在折叠外面**——末条是工具卡等中间产物时整回合折进去（判据：`transcript.smoke.cjs` 的回合切分用例）。折叠状态按回合键（起行 id）记在会话上：没写过时只有最新回合展开，新回合开始时上一个回自动收起，打开历史会话只剩各回合的头与末条。定稿渲染只**追加**新行，同一回复的后续工具行只重建最后那一轮；流式块也按同一轮容器渲染（消息 + 随后的工具调用）。**工具卡只有「参数 / 结果」**，卡片按 `severity` 三色（`info` 绿勾 / `warning` 黄叹号 / `error` 红叉），结果区把 `notes` 按当前语言词表渲染后接在正文后（`src/presentation/web/assets/app/core/i18n.js`）；助手原文是回复级事实，整轮气泡里只显示一次（原生模式下与可见正文相同则不重复）。
- **转录双滚动，回合头吸顶**：外层滚回合，展开回合的正文限高内滚、到顶 / 底后链式滚动交给外层；折叠回合按自然高度显示末条、不内滚。回合头吸在外层顶，展开的思维链自身限高内滚，滚动位置按链 key 存入会话并在重建时恢复，键盘聚焦有可见焦点。回合之间靠留白分组，不画分界线。流式跟随是**一根全局锁存**，语义是「外层在底 && 最新回合内层在底」：用户把内层或外层滚离底部立即解除，回到底部才恢复（边界、内容高度与恢复纯函数在 `src/presentation/web/assets/app/features/transcript/scroll.js`）。不跟随期间新内容照常追加、视口不动，右下角「回到底部」浮标出现，有新内容就点亮「新消息」；点它把外层与最新回合内层滚到底并恢复跟随。切会话 / 首次打开从最新处看起；同会话整帧重建恢复按回合 key 的滚动位置。判据：`transcript.smoke.cjs` 的距底、组合跟随、内容高度与恢复策略用例，`app.smoke.cjs` 的双滚动、重建恢复与增量追加用例。
- **输入区上方是会话状态栏**：按会话与运行情况出现状态 chip（图标 + 简要信息 + 末尾下箭头，点击展开锚定小卡片）——网络档位（所选执行环境声明了网络能力才出现）、思考强度、`shell` 回执、上下文用量、工具、共享区 head；内容超出内容列时可横向滚动（左右按钮、鼠标拖拽、方向键），触屏原生横滑；状态栏自身不铺宽底色，内容列与输入卡同宽。「上下文」显示最近一次调用的 token 数与窗口百分比，K/M 短写（供应商没回 usage 时标「≈ 估算」；模型窗口登记为 0 时按兜底窗口算，与自动压缩同一口径），「共享区」显示当前 head 与相对时间。点开上下文卡片：已用 / 窗口 / 占用之后是 **meta 里的累计花费**（累计输入 / 输出、缓存读与命中率、有缓存写才加「写」、共几次模型调用）；自动压缩 / 压缩保留 / 总结模型三项收成一行可点小字，点了进设置中心「生成与上下文」。历史回放的会话从 `/api/history` 的 meta 回填同一份累计。「工具」菜单里还有「查看请求记录」：看最近实际发给供应商的请求结构（转录历史折成 `{{session_history}}`，不保存正文）。状态栏按会话**原地更新**槽位：同一会话刷新只改 chip 的文案 / `data-tip` / 配色（节点与横向 `scrollLeft` 保留，不整栏重建），切会话才重建；打开中的上下文卡随 `context` / `usage_totals` 刷新重绘（与 shell 卡共用状态刷新入口）。每次 `/api/state` 或 `/api/session-state` 的会话投影完成后立即同步当前会话状态栏，网络档位快速切换后 chip 直接显示后端新档；权限字段按快照显式覆盖，空值也落下、不拿旧值兜底。卡片外的滚动会收起卡片，但 `#stream` 的滚动不移动状态栏锚点、不关状态栏卡片（锚点本身在 `#stream` 内时才关）。判据：`status-bar.smoke.cjs` 的原地更新 / 切会话 / 重绘 / 滚动用例。
- 「shell」在跑过 shell 后出现：运行中显示耗时，结束后按 `ShellLive.status` 分四种 chip 文案：`shell 退出码 N · 耗时` / `shell 超时 · 耗时` / `shell 停止 · 耗时` / `shell 中止（信号）· 耗时`；点开看命令、cwd、状态、退出码、耗时与回执预览，卡片「状态」行同样区分成功 / 超时 / 用户停止 / 被信号结束（完整回执在转录的 shell 工具行）。
- 历史回放 / 重建的会话按转录派生同一份快照（chip 加「（历史）」，cwd 与耗时取自工具行里的结构化事实，cwd 是本环境写法：虚拟机档是 guest 内路径）；运行中打开的卡片随状态刷新重画，不用重开。
- 「全部提交」打开提交历史：弹层先列**当前会话树可选的工作树**（主线 + 各 agent work，带当前 head 与最后提交；没有提交的也列出）；点选一棵才进入它的提交页，顶部有“← 切换工作树”。每棵 work 独立按页读取，写明“第 x / y 页 · 共 n 条”，显示页码窗口、上一页 / 下一页、页码输入跳转与刷新；main 与 s01 的页绝不混在一起。同一打开中的 work 历史视图固定，新提交或历史重建后刷新才看到新页集合；每页只请求当前一页。提交行带 `on_head` 标记，点开详情看改动清单与文本文件预览。工作区操作菜单的“重建历史…”只由用户点击并填写提交说明，成功后刷新主线头部、让旧历史页视图失效、让主线只剩新的一条；不改当前文件树。判据：`work-history.smoke.cjs` 与 `sidebar.smoke.cjs`。
- 另外管**依赖补齐的界面入口**：虚拟机档不可用、或选中的虚拟根未装齐时，配置面板与创建向导给出「补齐虚拟机依赖」（看清单与体积 → 确认 → 按 `seq` 长轮询进度 → 如实说清生效范围）；要装哪些条目由后端 `/api/setup/status` 的 `pending` 决定，界面不自己挑。
- **执行环境不可选时必须给出拒因**：创建会话向导对 `available=false` 的策略一律显示后端 `refusal`，即使 `needs` 全部满足（例如共享区在外部目录、独立工作树要求文件围栏）；不可选的选项同时呈禁用外观，所有拒因合并在一张中性提示卡里，不再逐条铺红色正文。切换独立工作树会重取 `/api/tiers`，选项可用性、选中档位与拒因同步重画；拒因和当前档的虚拟根参数紧跟执行环境选项，不藏在表单末尾。判据：`app.smoke.cjs` 的向导执行环境拒因用例。
- **请求记录**（`/prompt_history`）：详情按后端返回的有序 `parts` 逐块渲染（`tools` / `message` 等 `kind`），块的存在与先后全由后端决定；未知 `kind` 用原始 JSON 折叠块兜底，顶部消息数 / 工具数也从同一份 parts 计。
- 「资源与进程」页还列**进程运行中**（`GET /api/processes`：产品起的 QEMU / 共享进程 / 常驻服务守门进程与它们的归属；在线标「在线」，`alive=false` 如实标成「已退出，等对账清」，`orphanRisk` 标出父死子亡没挂上、核心被强杀会留下的那条），以及「并发准入」组：五项配额（出站 / 后台出站 / 进程 / 单 owner 进程 / 回环）与 `/api/state` 的 `admission` 快照（在飞 / 排队 / 峰值 / 拒绝与最近几条拒绝）。
- 「存储空间」页给可回收缓存的大小、上限、自动回收策略、整卷 / 按模块清理、压缩、清空下载缓存 / 可写层 / 日志，以及虚拟根「还原到初始状态」（红字警告 + 二次确认；不备份）。
- **侧栏是会话树**：左栏顶部是品牌头「Solomni 转录中心」（桌面可收成图标栏，窄屏变成抽屉）；根会话可展开子会话，活跃路径自动展开；条目是按钮（`role=button`，Enter / 空格可开），点条目直接打开会话；窄屏由中间顶栏的抽屉按钮打开、点条目即收起，抽屉自带关闭按钮；行尾铅笔打开「打开 /（子会话）打开父会话 / 编辑配置 /（未停止的）停止会话 / 归档 / 删除」（子会话不给删除，编辑配置在生成中或已归档时不可用；已停止的会话不给铅笔恢复入口——解冻只有只读条上的「启用会话」一处）。归档的会话从主树收起，列表底部是可折叠的「已归档（n）」段，里面的子会话按主会话名归类，那一行的铅笔只给「打开 / 恢复归档 / 删除」。条目行首是**状态灯**（圆点，`title` 与 `aria-label` 是同一句话）：绿色呼吸=进行中、琥珀=等你裁决、空心=已停止、灰白=闲置、更暗=已归档；「进行中」只在这一刻确实在跑时亮（`running` 快照或事件里的运行集），重启前没结束的会话不计为在跑，行内文字只留类型与档位提示。桌面用品牌头右侧的收起按钮把侧栏收成图标栏（偏好记 `localStorage` 的 `solomni.ui.sidebar`），移动端仍是抽屉。记录损坏的会话两档都列在「记录损坏（n）」组，不给打开动作，点击看错误与相对路径；工作区有树但无记录时给出提示。
- **标签是梯级**：第 1 行工作（中间顶栏的根行），第 2 行是当前工作的子会话，第 3 行是当前子会话的孩子……只沿活跃路径展开，有子会话时就在顶栏下面逐层扩行；未打开的孩子弱化显示（点开才加载），裁决角标向上聚合；关闭根标签连同它的子标签视图一起关（只关视图，不删数据）。
- **节点是执行进度，不在转录里占行**：状态栏上方是**流程视图**（`#flow`）——头部给总状态、完成数与验收结论，展开后把任务链的节点一次列全，每行是状态字形（等待 / 进行中 / 完成 / 返工）+ 标题 + 节点 id + 执行人 + 徽标，有子会话的行能点进去；头部可展开收起（状态记在会话视图上，切回来仍是用户上次的选法）。单机 / 代理会话没有链就整块不占高度。事实全来自事件（`plan_review` 的链 + `node_started` / `report` / `review` / `delivery`），刷新与回放按同一批事件重建（`src/presentation/web/assets/app/features/flow/flow.js`）。
- **设置中心**在侧栏底部：左侧 8 页（生成与上下文 / 沙箱围栏 / 资源与进程 / 存储空间 / 供应商 / 模型与核心默认 / agent 管理 / 模块与服务），前 4 页共用一份保存（界面一次提交这些页的当前值；`set_settings` 本身是部分更新，未提交字段保留现值；「生成与上下文」里还有请求记录保留条数，0 = 关闭并清空），后 4 页是即时操作（`src/presentation/web/assets/app/features/settings/pages.js` 的 `SETTINGS_PAGES`、`hub.js` 的 `settingsIds`）。
- **模型表单的工具调用选择**：`standard`（缺省）与 `shell-only` 都保存前实测原生能力；`envelope` 是显式选择，不测试直接保存。标准实测不通过时只如实报原因。
- 模块/工具的机器入口统一走 CLI `solomni tool run <id>` 与 `solomni tool list`，Web 不设测试用动作页。
- **模块与服务页是卡片**：一个模块一张卡（名字 + 版本 + 一句话 + 左右滑动开关，开关本身表达启停），有配置声明的模块在卡片头给带文字的「配置」按钮；点它叠加一层弹层（不关设置中心），表单仍按后端声明渲染，保存 / 重置在弹层底部完成，关掉不发请求。待信任的第三方模块也用同一卡片外形（警示描边）。常驻服务子行显示批准状态并带「操作定义」入口：按需读 `GET /api/residents/{module}/{name}` 展示完整定义 / 差异，确认新定义 / 保留旧清单走 `control_resident` 的 `approve` / `keep_old`（human-only；`/api/state` 只给状态摘要）。卡片与开关见 `src/presentation/web/assets/app/features/modules/modules.js`，配置弹层见同目录 `config.js`，操作定义弹层在同一文件，长说明在 `copy.js`，样式类 `.mod-*` 在 `assets/style.css`。
- **agent 登记与向导共用一套卡片和弹层**：设置页 agent 管理是「列表 + 新建按钮」，新建 / 编辑在弹层里；名字、人设（`chara`）、模块、系统工具、默认模型、说明都在同一份表单里。模块与系统工具各自是「已选 chips + 添加」→ 弹层里上方「已加入」始终可见、不参与搜索（点卡片移除），下方「可选」可搜索（只匹配名字与简介，点卡片加入）→ 确定应用；系统工具目录来自 `GET /api/state` 的 `agent_tools`（`commands.yaml` 的 `agent: true` 派生），每个用户 agent 保存完整清单、没有缺省继承。向导里的单 agent 也走同一套卡片，临时 agent 点加号新建、从登记处加入是另一个入口；agent 侧创建的临时 agent 不走这里，固定标准基座 + 自选模块。弹层是**叠层**的：向导 → agent 弹层 → 模块 / 系统工具选择器逐层打开 / 关闭，下层已填内容不丢；Esc 或点遮罩只关最上面一层。弹层覆盖整个视口（含侧栏），操作区固定在弹层底部（`.modal-foot`），正文再长也不把「创建并开始」推出首屏。
- **弹层关闭判据**：按下与松开**都在遮罩上**才关（面板内拖选到外面松手不误关）；Esc 只关最上面一层（`ui.bindDismiss` 的弹层栈）。
- **统一悬停**：带非空 `data-tip` 的节点悬停 / 聚焦开锚定 tip 小卡片（`overlays` 与点击卡片共用视口夹取与关闭判据，挂 `#menu-root` 不被滚动容器裁）；tip 与点击打开的 pinned 卡片分层——pinned / 菜单打开期间不弹 tip、悬停也不会把 pinned 顶掉，`hideTip` 只收 tip；pinned 卡片内部的 `data-tip` 不触发悬停提示（卡片里的链接仍可点），菜单打开先收 tip、不与 tip 并存；空 `data-tip` 忽略；禁用态节点保留原生 title（浏览器对 disabled 控件不派发指针事件）。判据：`ui.smoke.cjs` 的悬停 / tip-pinned 分层用例、`status-bar.smoke.cjs` 的状态 chip 交互用例。
- **行内动作**（撤回）是图标按钮，hover 或键盘聚焦浮现、触屏常显，说明走原生 title（长说明不会被滚动容器裁掉）；一次性结果（已停止 / 已 fork / 已上传 / 设置已保存 / 已启用 / 已改需求）用 toast 反馈。
- **统一提示卡（Callout）**：`src/presentation/web/assets/app/ui/callout.js` 是表单、设置、弹层与顶部状态带共用的唯一提示组件，按 `info / ok / warn / error` 四态统一图标、标题、正文、列表、说明与操作区；提示卡在内容列中水平居中、内部左对齐（宽度走 `--w-callout`）。四态默认都落在中性 `--color-surface` 上，状态色只进入图标、标题与描边；阻塞性模态提示才使用弱底。新建向导的虚拟根运行能力缺口、表单和设置页的警告 / 错误、顶部围栏 / 工具链 / 更新状态带都走它；普通说明仍进帮助图标，一次性模态提示与瞬时 toast 维持各自语义。陈列见 `src/presentation/web/assets/dev/gallery.js`，判据是 `ui.smoke.cjs`、`tokens.smoke.cjs`、`app.smoke.cjs`。
- **围栏状态带**：`/api/state` 的 `fence` 给 `fs/net/tree`、`effective_fs/net`、`write_allowed` 与 `phase/error`；每次请求按运行期授权重算，不读启动快照。前端只在缺文件系统或网络围栏时用 `ui.callout` 的 banner 密度显示（说明带围栏的执行环境不可选、可以改用「无沙箱」），机器能力齐全时不显示。首次授权与运行中开关都不重启，状态带随新状态显示或消失；恢复走控制台、`--setup=fence` 或 `SOLOMNI_FENCE_WRITE=1`。
- 不管：不做业务判断、不持状态、不落盘；**永不接触端口对象，也拿不到 `Core` 本身**。

## 入站契约与状态归属

- 入站面：`src/presentation/web/routes.rs` 的 `ROUTES` 是 HTTP 入站契约的**唯一定义**，与 [contracts.md](../contracts.md) 的路由表机器比对（`src/tests/routes.rs`）。
- 入口：`src/main.rs` 调 `presentation::web::serve(faces, port, fence)`；默认端口是 `presentation::web::DEFAULT_PORT`（`web` 与启动参数共用这一个来源）。
- 状态归属：不持状态、不落盘；页面偏好只记浏览器 `localStorage`（如侧栏的 `solomni.ui.sidebar`）。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`runtime`、`session_ops`、`turn`（`Faces` 字段里带 `provision` / `storage` 面）
- 谁在用我：（无）

## 一、前端分层

- 入口只有一个：`src/presentation/web/assets/index.html` 只放挂载点，加载 `src/presentation/web/assets/app/main.js`（`type="module"`）与 `src/presentation/web/assets/md.js`；`src/presentation/web/assets/app/main.js` 是唯一的组装点（建共享上下文、按顺序 `mount`、启动接线），页面没有全局业务函数。
- 目录即依赖方向：`src/presentation/web/assets/app/core/` 不依赖其它层；`src/presentation/web/assets/app/stores/` 与 `src/presentation/web/assets/app/ui/` 只依赖 `core/`；`src/presentation/web/assets/app/features/` 下的每个功能只依赖 `core/`、`stores/`、`ui/` 与自己的目录，功能之间互不 import——跨功能调用经装配点注入的晚绑定入口。
- 判定：`tests/gates/structure/webLayers.js`（T0 结构审查的 `structure/web-layers`）扫描 `src/presentation/web/assets/app/**/*.js` 的 import 方向与 `src/presentation/web/assets/index.html` 的入口脚本；文件行数只是回执软线，超线不判失败。

## 二、视觉、文案与开发陈列

- **左右两栏与中间顶栏**：当前按左右两栏落地（独立右侧面板尚未设计）：左栏顶部是品牌头，下面才是工作区 / 会话树；右侧主区自上而下是横幅、中间顶栏（根标签、连接状态、手机抽屉按钮）与主区。围栏 / 工具链 / 更新横幅都只在中间列、且位于中间顶栏之上。根标签是顶栏第 1 行；子会话、子会话的孩子在 `#tabs` 里逐层向下扩行（每行自身横向滚动），有子标签时顶栏增高，连接状态与手机抽屉按钮留在第 1 行。中间顶栏外壳与左栏共用 `--color-surface-shell`，但 `#tabs` 铺自己的 `--color-surface` 台面（与输入卡同表面、和转录的 `--color-bg` 分色），桌面单行至少 44px 高；每层当前标签用 `--color-surface-2` 轻抬起与冰青文字，未激活的 hover 只铺 `--color-surface`；切换或重建后活跃标签自动滚入视野。窄屏时左栏变成抽屉（品牌和关闭按钮一起进抽屉），中间顶栏显示抽屉按钮。待确认的小圆点在标签内同时带读屏可读的「待你确认」。侧栏、输入区与终端的所有拖拽分隔条统一成同一控件：视觉占位（宽 / 高）为 0、不留缝，静止和悬停都不画线；鼠标进入只改 `col-resize` / `row-resize` 光标，16px 命中带盖在边界两侧；只有键盘聚焦时才在命中带上显示焦点底。输入区是一张居中的 `--color-surface` 输入卡（`--color-border-strong` 只作控件边界，`--r-3` 圆角），编辑区在卡内去掉独立边框，上传在左下，改需求 / 继续 / 发送在右下；外层 `.composer` 不铺底，会话状态栏也只保留同宽内容列。判据：`composer.smoke.cjs` 的 `markup` 用例、`app.smoke.cjs` 的待确认标签用例与 `src/presentation/web/assets/layout.smoke.cjs`。
- **终端按需加载**：`xterm.css`、`xterm.js` 与 `addon-fit.js` 不在首屏 HTML 中，首次打开终端才注入并复用同一个加载结果；样式注入、脚本注入顺序与重复打开去重由 `src/presentation/web/assets/app/features/terminal/terminal.smoke.cjs` 钉住。
- **输入区高度**：默认自动增高，上下限走 `--h-composer`；可手动拖拽并跨刷新持久化，双击复位回自动增高；手动高度是固定高度、内容在框内滚动，输入 / @ 插入 / 发送清空都不改它；只读 / 已停止时输入区与分隔条一起隐藏。判据：`composer.smoke.cjs`、`splitter.smoke.cjs`。
- **没有打开会话时主区是空态**：一句说明 + 「新建工作」主按钮，输入区收起（没有会话可发消息，摆着只会让人误点）。
- **首屏加载态与失败态**：`index.html` 的 `#composer` 与 `#composer-splitter` 默认带 `hidden`，快照到达前不先露出输入区。主区四态（loading / error / empty / session）由 `src/presentation/web/assets/app/features/shell/shell.js` 的 `renderMain()` 单一收口（`renderAll` 经晚绑定的 `app.renderMain()` 走同一入口），统一决定 `#stream` 占位与 composer / 分隔条 / `#readonly-bar` / `#session-status` 的显隐：首次 `/api/state` 到达前 `#stream` 显示中性加载占位（复用 `.empty`）；首次拉取失败写 `state.loadError`，主区用 `ui.callout` 的错误态说明原因并给「重试」按钮（点击重新 `refreshState`，成功后按正常流程启动事件流与长轮询且不重复启动）；成功后 `state.loaded=true` 清除错误并回到空态或会话。判据：`composer.smoke.cjs` 的 `markup` 用例与 `app.smoke.cjs` 的四态用例。
- **只做深色**：`ui.css` 的 `:root` 声明 `color-scheme: dark`（原生下拉展开层与滚动条跟随深色）；勾选 / 单选保留原生 `input`，视觉层由 `.chk-box` 自绘，焦点环与禁用态同步落在装饰层上；触屏（`hover: none`）把按钮、图标按钮、状态 chip、勾选行与标签抬到 `--h-touch`。色板与语义层都在 `src/presentation/web/assets/tokens.css`（四档同系表面 + 5 档字号 + 4/8 间距 + 3 档阴影 + 动效时长）；四档是外壳 `--color-surface-shell` → 纸面 `--color-bg` → 抬起 `--color-surface` → 浮层 `--color-surface-3`，`--color-surface-2` 只做抬起层上的交互面。表面按固定角色分配、同一色系逐档变亮；结构分区靠表面与留白，不画描边（输入卡自身的边框只作控件边界），冰青只标当前与操作，绿 / 黄 / 红只标执行语义。`src/presentation/web/assets/ui.css` 与 `src/presentation/web/assets/style.css` 只用 `var(--…)`，不得出现字面量颜色、时长，也不得写字面量 `font-size` / `line-height` / `font-family`。判据是 `src/presentation/web/assets/tokens.smoke.cjs`。
- **表单几何统一**：字段是「左标签列 + 右控件列」的两列网格，列宽、控件宽度上限与控件高度走令牌（`--w-label` / `--w-field` / `--w-num` / `--w-select` / `--h-control` / `--h-control-sm` / `--h-touch`），全站同一左缘；控件与按钮统一 36px 高、6px 圆角、14px 界面字号，按钮按主 / 次 / 三级操作分层。帮助图标在标签文字之前；单位跟在输入框后（`.wf-unit-suffix`），不写进标签括号；字段的说明类文案（lead / detail）只进标签前的帮助图标，常显区只留 safety 与当前问题；输入框只留 placeholder 提示；分组标题由 `ui.sectionTitle` 统一（整行抬起表面块、左对齐、字号大一档、帮助图标在前），状态 / 报告类整块走整宽而不是塞进控件列（`src/presentation/web/assets/app/ui/forms.js`、`assets/style.css`）。
- **只读枚举用 chip 组**：`ui.chipGroup` 统一呈现 agent 的模块 / 模型 / 系统工具、模型行的属性、待信任模块卡的运行能力 / 工具 / 服务；每项默认最多 6 枚 chip（含省略 chip，超过时保留头尾），悬停列出未显示项，省略 chip 内另有读屏文本。模型行只在显示名 / 接口模型与 id 不同时才各占一枚 chip，不再重复三遍同一个 id。可编辑的模块 / 工具 / 名单仍用各自的 chips 编辑件；组件陈列见 `src/presentation/web/assets/dev/gallery.js`，判据是 `src/presentation/web/assets/app/ui/ui.smoke.cjs`。
- **对比度是门禁**：同一脚本对前景 / 背景配对按 WCAG 复算，正文 ≥ 4.5:1、控件边界与焦点 ≥ 3:1；色值或配对改了没重算，`frontend-smoke` 直接失败。它还守住五档表面的逐档变亮，以及顶层结构、回合、设置分组和浮层不得重新长出描边。`--color-bg` 这个名字被 `src/tests/routes.rs` 钉住，改名要同改测试。
- **图标只有一处来源**：`src/presentation/web/assets/app/ui/icons.js` 的 `ICONS`（内联 SVG、`stroke="currentColor"`、`aria-hidden="true"`）；字符字形不当图标用，图标按钮必须有 `aria-label` 或 `title`。
- **文案事实不删、只换位置**：字段的 `lead`、`detail` 与逐项差别都放进标签前的 ⓘ 帮助弹层，不铺在字段下（多子项按「本项说明；子项名：说明」列全），常显区只留 `safety` 和当前问题（缺项 / 冲突 / 禁用拒因）；只描述本项的短提示才放输入框 placeholder。安全、不可逆、生效范围类文案用 `safety` 常显、不折叠、不截断。每个有说明文案的功能一份 `copy.js`（纯数据，不是组件），`src/presentation/web/assets/copy.smoke.cjs` 禁止 `copy.js` 之外出现 ≥ 40 汉字的内联中文。
- **动效只表示「正在工作」**：生成 / 工具执行时展示流式光标，流程节点和运行状态灯呼吸；完成后不留中性状态轨。`prefers-reduced-motion: reduce` 下 `tokens.css` 把全部时长归零，`ui.css` 同时停止全部动画并保留按钮文案与静态指示；上下文占用条用 `transform: scaleX()` 更新，不用 width 过渡。
- **组件陈列页是开发工具**：`src/presentation/web/assets/dev/gallery.html` 经 `/assets/dev/gallery.html` 访问，只在 debug 构建嵌入（`build.rs` 的 `DEV_ONLY_DIRS` + `PROFILE`；`src/tests/routes.rs` 的 `dev_assets_follow_build_profile` 双向断言），发行版不带；`src/presentation/web/assets/dev/gallery.smoke.cjs` 校验它引用的是真实组件工厂、不写死颜色、不引外网。

## 改动本单元时必须同步

- 增删路由 → 五处同改：`src/presentation/web/routes.rs` 的 `ROUTES`、前端调用点、`docs/presentation/contracts.md` 的 ROUTES 段、`src/tests/routes.rs`（机器比对）、`demo/*.mjs` 的调用点；前端资源改动跑冒烟。
- 增删前端文件 → **不改路由**：`build.rs` 编译期扫描 `assets/` 自动进嵌入表（经 `/assets/{*path}` 提供）；新扩展名要先加进 `build.rs` 的 `SERVED`，否则构建失败。
- 改令牌、字号阶梯、间距或对比度配对 → 同改 `tokens.smoke.cjs`（5 档字号严格递增且 `--fs-base: 16px`、`--sp-*` 是 4 的倍数、颜色令牌为不透明 hex、未引用令牌失败、对比度配对、表面阶梯与结构描边守卫）；改组件外观 → 同步 `src/presentation/web/assets/dev/gallery.js` 的对应分区并跑 `src/presentation/web/assets/dev/gallery.smoke.cjs`。
- 改说明文案 → 落进该功能的 `copy.js`（`lead` / `detail` / `safety` 三段），跑 `copy.smoke.cjs`；说明只进 ⓘ 帮助弹层，不要贴回字段下面常显。
- 增删或移动前端模块 → 依赖方向由 `tests/gates/structure/webLayers.js` 判定（`structure/web-layers`），并跑 `node run-tests.js` 的 `frontend-smoke`；分区职责改完同步本页与 [`unit-map.md`](unit-map.md)。
- 测试缺口：本单元是适配器、不是业务单元，没有独立的缺口账；缺口记在 `tests/gaps.yaml`；格式见 [rules/testing/gaps-acceptance.md](../../../rules/testing/gaps-acceptance.md) 的「缺口账」。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
