# mcp-toolbox

一个**用 MCP（Model Context Protocol）声明的常驻服务**模块：给 agent 提供本机小工具，并顺带当仓里 MCP 链路的演示与回归载体。

它不是模块工具（`tools`），而是**常驻服务**（`services`）：核心经 `residents` 能力按声明拉起 `tools/server.py`，
握手后发现操作，再用长驻 stdio 会话转发每一次调用。操作**能不能进模型工具面**看暴露面：未就绪或没有用户批准基线时是 `module.yaml` 的静态声明；就绪且已有批准基线后是**已批准的操作定义**（适配器发现但未获批准的新定义不进面）。服务停掉后新的会话仍按静态声明列出这些工具，但调用会因未启动 / 未获准被拒（由回执说明）。

## 声明

```yaml
services:
  toolbox:
    adapter: mcp
    command: python tools/server.py
    desc: 本机小工具箱：时间 / UUID / SHA-256 / 进程内便签
    enabled: false
```

`enabled: false` 是缺省：没经用户同意不起外部常驻进程。要用先启用、再启动。

## 操作

| 操作 | 入参 | 回执 |
| --- | --- | --- |
| `now` | — | `{"iso","epoch_ms"}` 当前 UTC 时间 |
| `uuid` | — | `{"uuid"}` 随机 UUIDv4 |
| `sha256` | `{"text"}` | `{"sha256","bytes"}` 十六进制摘要 |
| `remember` | `{"key","value"}` | `{"ok","key","count"}`；value 只存服务进程内存（最多 256 条，超出按写入先后淘汰最旧的） |
| `recall` | `{"key"}` | `{"key","found","value"}` |

服务**只用标准库**、不联网、不写盘；便签状态只活在服务进程里，重启即清空。

协议是按行的 JSON-RPC：一次只收一个 JSON 对象；批量数组会回 `-32600` 并说明不支持，不静默丢弃。

## 启用与启动

CLI：

```
resident enable mcp-toolbox toolbox
resident start  mcp-toolbox toolbox
resident view   mcp-toolbox toolbox     # 看完整操作定义与差异
resident approve mcp-toolbox toolbox    # 首次确认 / 确认新定义（写入基线）
```

网页：在「模块与服务」的 `mcp-toolbox` 卡片上打开开关，服务子行也各有开关；点服务行的「操作定义」查看完整定义 / 差异，并按需「确认新定义」或「保留旧清单」。服务清单与状态也由 `resident list` 查看。

**顺序很重要**：单 agent 会话的工具面在**建工作时**装配一次，所以要先启动服务并**由用户显式确认操作定义**、再建工作；
首次启动 / 启用只发现操作，不建立基线（开机自动拉起 `start_enabled` 也不会）；没有基线时调用一律按待确认拒绝。
反过来建的会话看不到新批准的说明与新操作（重建该会话才会补上）——已建立会话里已有的同名工具在批准后即可调用，不要求重建，但说明 / 参数仍是创建时快照。

## 操作定义变化

服务的工具定义是模型输入，运行中变化不会静默生效：服务报告 `notifications/tools/list_changed` 后核心刷新清单并与已批准基线比较，受影响操作默认拒绝并经统一裁决通道弹差异卡（`accept` 确认新定义 / `keep_old` 保留旧清单）；没有可回答前端时 fail-closed。保留旧清单会记住该候选摘要，同一候选不再重复弹卡，之后仍可手动 `resident approve`。刷新失败或非法候选（重复操作名）会冻结该服务的全部调用，直到一次成功验证。

## 演示与回归

- 真机演示（真实模型）：`node demo/run-demo-mcp.mjs`（先起 `node start.js --web`）。
- 确定性回归：`tests/cross-platform/e2e/` 的 `mcp` 场景用脚本模型 + 真进程跑同一条链路，进 CI（含首次显式确认、运行中改定义、差异卡拒绝与批准两条路径，以及批准后新建会话看到新定义）。

## 手工验证

不经过核心也能单独跑这个服务（按行 JSON-RPC）：

```bash
printf '%s\n' '{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}' '{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{}}' '{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{"name":"sha256","arguments":{"text":"solomni"}}}' | python tools/server.py
```
