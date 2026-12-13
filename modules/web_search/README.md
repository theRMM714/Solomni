# web_search

把一次查询发给**用户自己的检索 API**，返回结构化结果；只调官方检索 API，**不抓搜索引擎**。

实现：单个 Node 脚本 `tools/search.mjs`，只用 node 内置模块（`fetch` / `fs`），没有第三方依赖。

## 工具

    web_search.search    command: node tools/search.mjs
    stdin: {"query":"…","limit":5,"content":false,"out":"…"}

- `query` 必填。
- `limit` 1..10；省略 = 模块配置里的默认条数。
- `content` 是否带回正文；省略 = 模块配置里的默认值。服务商不一定返回正文（Brave 不返回）。
- `out` 可选：把完整结果（含正文）写到这个文件；stdout 只给截断后的摘要。

stdout 是一个 JSON 对象：

```json
{"provider":"deepseek","query":"…","limit":5,"content":false,"results":[{"title":"…","url":"…","snippet":"…"}],"notes":[]}
```

失败走 stderr + 非零退出码：参数错是 2，配置 / 网络 / 服务商错误是 1。

## 配置

模块页的「配置」表单（核心存到模块私有区 `config.json`，key 存 `.home/` 并按 `env` 注入）：

| 字段 | 说明 |
| --- | --- |
| `provider` | `deepseek` / `firecrawl` / `brave` / `tavily` / `exa` / `custom` |
| `base_url` | 可选：服务商根地址（可含路径前缀）；留空用官方地址（测试 / 镜像用它覆盖） |
| `endpoint` | 仅 `custom`：完整请求 URL（含路径） |
| `limit` | 默认条数，1..10 |
| `content` | 默认是否带回正文 |
| `<服务商>_key` | 当前服务商的 key；只填选中的那个 |

| 服务商 | 默认根地址 | search 路径 | 鉴权 | 正文 |
| --- | --- | --- | --- | --- |
| DeepSeek | `https://api.deepseek.com` | `/v1/tools/search` | `DEEPSEEK_API_KEY` | 支持 |
| Firecrawl | `https://api.firecrawl.dev` | `/v2/search` | `FIRECRAWL_API_KEY`（可空，匿名按 IP 限流） | 支持 |
| Brave | `https://api.search.brave.com` | `/res/v1/web/search` | `BRAVE_API_KEY` | 无 |
| Tavily | `https://api.tavily.com` | `/search` | `TAVILY_API_KEY` | 支持 |
| Exa | `https://api.exa.ai` | `/search` | `EXA_API_KEY` | 支持 |
| 自定义 | 配置里的 `endpoint` | — | `WEB_SEARCH_API_KEY` | 按响应 |

自定义服务商按 **DeepSeek 兼容**的请求 / 响应形状：`POST {endpoint}`，body `{query, count, need_content}`，响应 `{results:[…]}`。

本模块只实现 Search。DeepSeek 的 Fetch（`POST /v1/tools/fetch`）是另一个 operation（输入 URL、返回标题与 Markdown 正文），没有接进来；需要正文时用 Search 的 `need_content`。

## 规则

- 一次调用只查一次；批量或多轮由调用方决定。
- 请求超时 15 秒；HTTP 401/403 提示 key，429 提示额度 / 频率，5xx 提示服务商临时故障。
- key 只从环境变量读，不写进参数、不打印；错误里只出现服务商名与状态码。
- 服务商返回 0 条不是错误，如实给空数组并说明；响应缺结果数组是错误，不静默当空结果。
- 会话需要联网档；网络失败时提示“会话可能没开联网”。
- 查询会发给配置里选定的服务商；key 只注入本模块的工具进程，不进提示词 / 转录 / 日志。

## 手工验证

在模块目录下：

```bash
printf '%s' '{"query":"solomni agent runtime","limit":2}' | node tools/search.mjs
```

（Windows PowerShell 用 `'{"query":"…"}' | node tools/search.mjs`。）

要指向本地 / 镜像端点，在模块配置里把 `base_url` 设成根地址（可含路径前缀），适配器会补 search 路径；没有约定路径的端点用 `provider: custom` + `endpoint` 填完整 URL。
