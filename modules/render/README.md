# render 模块

把 harvest 模块产出的 `corpus.jsonl` 渲染成一份**自包含、可离线打开**的 HTML 报告。
只消费语料、只写成品：不抓取网络、不改写语料、不补充语料之外的事实。

## 工具：report

```yaml
command: node tools/report.js
```

工具是独立可执行程序：参数从 **stdin** 收一个 JSON 对象，结果写 **stdout**，失败写 stderr 并以非零退出码结束。
进程的工作目录 = 本模块根目录，所以 `command` 里的脚本路径是相对模块根的；**参数里的路径由调用方给本环境的写法**（见【工作环境】），工具原样用。
只用 node 标准库（`fs` / `path` / `readline`），没有任何第三方依赖。

### 参数

| 参数 | 必填 | 说明 |
| --- | --- | --- |
| `corpus` | 是 | `corpus.jsonl` 的路径（按【工作环境】的写法给；相对写法按模块根解析） |
| `out` | 是 | HTML 产物路径（按【工作环境】的写法给；相对写法按模块根解析） |
| `index` | 否 | 同时写一份轻量 JSON 清单 |
| `title` | 否 | 报告标题，默认 `资料报告` |

### 用法

参数对象（`args.json`）从 stdin 喂进去：

```bash
node modules/render/tools/report.js < target/test-scratch/args.json
```

PowerShell 不支持 `<` 重定向，用管道：

```powershell
Get-Content target/test-scratch/args.json | node modules/render/tools/report.js
```

`args.json` 示例：

```json
{
  "corpus": "target/test-scratch/corpus.jsonl",
  "out": "target/test-scratch/report.html",
  "index": "target/test-scratch/index.json",
  "title": "资料报告"
}
```

## 模块根的 `package.json`

Node 会从入口脚本所在目录逐级向上找最近的 `package.json` 来判定 `.js` 是 CommonJS 还是 ESM、并解析 `require`。
围栏只让工具可达本模块目录，够不到的祖先会让 Node 在脚本执行前直接判死。
本模块自足：这份作用域锚在模块根（`"type": "commonjs"`，与 `report.js` 一致）。

## 输入：corpus.jsonl

每行一个 JSON 对象、UTF-8、非 ASCII 不转义，字段见 `rules/specs/module.md` 与 harvest 模块：

```json
{"rel":"相对共享区的路径","path":"绝对路径","kind":"md|txt|html|json","bytes":N,"chars":N,"lines":N,"headings":["..."],"links":["..."],"text":"抽出的纯文本（保留换行）"}
```

解析方式：`fs.createReadStream` + `readline` 逐行流式处理，正文只保留前 200 字用于摘要，不把整份语料驻留内存。

## 输出

### out（HTML 报告）

单文件、内联样式，包含：

- **概览**：文档数、总字数、相对链接数、坏链数、跳过的行数；按 `kind` 的计数表 + 一张**内联 SVG** 条形图
- **目录**：每份资料一张卡片，含 `rel`、`kind`、chars/lines/bytes、标题大纲、正文前 200 字摘要
- **链接检查**：逐条坏链列出「来源文档 / 链接 / 解析目标」
- **生成时间**：`new Date().toISOString()` 得到的 ISO 8601 时间

### index（可选轻量 JSON 清单）

一个 JSON 数组，每项 `{"rel","kind","chars","headings"}`，便于其它模块或脚本快速消费。

## 无外部资源的保证

HTML 产物满足以下不变量（可离线双击打开）：

- 没有任何 `script` 元素、没有 `link` 元素、没有 `img` 元素
- 没有任何指向 http/https 的 `src` / `href`；产物里出现的 http/https 只可能落在**被转义后的链接文字**里
- 样式全部写在 `<style>` 里；条形图是内联 `<svg>`（不写 `xmlns`，因此产物里不出现任何 SVG 命名空间 URL）
- 语料内容一律先 `& < > " '` 全转义再进文本节点，`&lt;script&gt;` 这类片段不会被当成标签执行

## 链接检查规则

- 检查对象：**相对引用**（RFC 3986）——不以 `#` 开头、不带 URI scheme（`http:` / `https:` / `mailto:` / `data:` …）、不以 `//` 开头
- 文档内的 `#锚点` 一律不判坏；`#fragment` 与 `?query` 在比对前剥离
- 相对链接先按「所在文档的目录」解析，也接受直接以 `rel` 为目标的写法；两种写法都没命中语料里的 `rel` 才算坏链
- 比对**区分大小写**（共享区按路径名精确建树）；若语料里只有大小写不同的同名路径，坏链说明会指出实际写法，但仍判为坏链
- 坏链只报告、不猜测、不修正

## 退出码与错误

| 情况 | 行为 |
| --- | --- |
| 缺必填参数 / 参数不是非空字符串 / stdin 不是 JSON 对象 | stderr 报错（附用法），退出码 2 |
| 语料打不开 / 读失败 | stderr 报错，退出码 1 |
| 产物写不进（目录不存在、无权限） | stderr 报错，退出码 1；`out` / `index` 各自先写临时文件再改名，不会留下半截文件（`index` 写失败时 `out` 已落盘并说明） |
| 单行 JSON 非法或缺少 `rel` | 跳过该行，计数并如实报「跳过了 N 行」，退出码仍为 0 |

stdout 是给模型看的紧凑摘要（不超过 20 行）：文档数、总字数、按 kind、跳过的行数、坏链数量与前几条、产物路径。

## 手工验证

`target/test-scratch/` 下放一份 4~6 行的小 `corpus.jsonl`（含中文、一条故意指向不存在目标的相对链接、一段需要转义的 HTML 片段），然后：

```bash
node modules/render/tools/report.js < target/test-scratch/args.json
```

（PowerShell 用 `Get-Content target/test-scratch/args.json | node modules/render/tools/report.js`。）

验证点：报告生成；坏链被揪出；HTML 里 http/https 只出现在链接文字里；`& < > " '` 被正确转义。
