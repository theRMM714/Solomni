# solomni-work

> 目的：Solomni 的一级版本控制资源 `work`：一个分支实例（工作树 + `.work` 实例目录 + 可选上游），可脱离产品独立使用。  
> 管：公开 API（`WorkService` / DTO / `Backend` 契约）、内置本地后端、`solomni work` 独立 CLI。  
> 不管：Solomni 产品的工作区、会话、工具、权限、服务与启动流程；本 crate 不依赖产品单元。

## 模型

- 一个 work 就是**本分支的一个实例**：有自己的工作根目录、自己的 `.work` 实例目录和至多一个上游地址。
- 没有仓库级分支表，也没有特殊的 `main`。工作区的分支叫 `main` 只是产品命名。
- 子分支是独立 work：新建 work 并把上游指向父分支；父分支不保存子分支清单。
- `.work` 可以在任意位置，配置里的 `root` 指向真正的本分支根目录：

```yaml
version: 1
id: "…"
root: "C:/prj1"
upstream: "C:/workspace/.work"   # 可选；本地后端为上游 .work 目录
```

默认 `solomni work init` 在当前目录建 `.work`、根为当前目录；也可用 `--home` / `--root` 分离。  
同一可写根只允许一个 work 实例占用（根登记目录可由 `SOLOMNI_WORK_STATE` 或 `LocalBackend::with_state_root` 指定；产品用后者把登记收在项目内）。

## 独立 CLI

```sh
solomni work init --home <实例目录> --root <本分支根目录>
solomni work set-upstream <上游 .work 地址>
solomni work status
solomni work add <路径…>
solomni work commit -m <说明>
solomni work push
solomni work pull
solomni work history squash (--all | --last N | --range BASE..TIP) --message <说明>
solomni work log [--limit N]
solomni work show <提交号> [路径]
solomni work diff [working|staged|branch|commit]
solomni work restore <路径…>
solomni work ignore [list|add|remove] [规则…]
solomni work sync [路径…]
solomni work clone [--label <名>] [--paths <路径>…] [--clean]
```

`solomni work` 在产品启动前分派，不解析产品根、不读设置、不装配核心、不启服务；`--json` 输出机器可读回执；`--schema` 只输出对应子命令或命令索引的结构化契约（JSON，不执行），`--help` 仍是文本帮助。
在 Solomni 沙箱里（`$HOME/.work/endpoint.json` 存在且没有显式 `--home`）它自动改走产品受控端点：
命令连同沙箱 token 经本地 IPC（Unix socket / Windows 命名管道）或共享目录邮箱交给宿主，由宿主按会话工作与权限执行；
本地 IPC 连不上时自动退回邮箱。没有端点配置或带 `--home` 时仍是本地 work 行为。
回执里的提交号一律是十进制字符串（内部仍是 `u64`），输入也只收十进制字符串；这是为了避免 JavaScript 在 2^53 以上丢精度。

虚拟机 guest 用按 commands 声明选编的 `solomni-mini`（`src/bin/solomni-mini.rs`），不是 work 专用客户端：filetools 本地执行、work 仍经同一端点；
`node build-guest-cli.js` 会构建它的 Linux release 产物并放到 `data/.vm/guest-cli/solomni`，由宿主端点复制进沙箱；
`node start.js` 发现已装 VM guest 且缺该产物时会自动构建一次。

## 后端与存储

- `Backend` 是语义契约；当前内置实现 `LocalBackend` 落在 `.work/`：
  `config.yaml`（实例配置）、`objects/`（SHA-256 内容对象）、`commits/`（提交记录）、`head`（本分支头）、
  `stage.json`（暂存）、`sync-base`（上次同步的上游提交号）、`.workignore`（过滤名单）与 `lock`。
- **资产引用**是提交树里的值，分两种：`b:<sha256>` 是单个内容对象（≤ `CHUNK_THRESHOLD_BYTES`，默认 64 MiB）；
  `m:<sha256>` 是分块清单对象（同一 `objects/` 内容寻址）。清单 JSON 的 `format` 为 `solomni-chunked-v1`，
  记总大小 `size`、块大小 `chunk_bytes`（`CHUNK_BYTES`，8 MiB）与各块的 `hash` / `size`；
  每个块仍是 SHA-256 内容对象，物化时逐块核验指纹与大小。
- 读写按资产类型走：`add` / `commit` / `push` / `pull` / `import` / `sync` 都识别两种引用并复制清单与全部块；
  `commit_file` 只读预览窗口（`VERSION_TEXT_LIMIT`），`diff` 只读 `MAX_DIFF_TEXT_BYTES` 窗口；
  超过文本窗口的冲突按二进制处理：只把 mine 侧流式铺回工作树，再由 `work add` 声明解决。
  单文件总上限 `MAX_ASSET_BYTES` = 16 GiB，超限整次拒绝。
- 提交 id 由父提交、树摘要、作者、时间与说明确定性派生，因此两个 work 实例在同步后共享同一提交号。
- **同步基线**是会话 work 相对上游的“上次对齐”提交号；没有它时视基线树为空。`push` / `pull` 从本地 HEAD 沿父链走到基线（不含基线）取本地提交，不再依赖上游当前祖先链找共同祖先。所以上游重建历史后，会话仍知道自己的本地改动，下一次同步自动接到新的上游头上。`push_squash` 成功后把两边都落到同一个提交并更新基线。
- 推送把同步基线之后的本地提交按文件级三方合并逐条重放到上游当前头；拉取把上游当前头作为基线重放本地提交。
  推送/拉取前要求受管文件没有未提交改动；上游在冲突解决期间发生变化会被拒绝。
- 冲突时暂停：当前合并结果与 `<<<<<<< local` / `=======` / `>>>>>>> upstream` 标记写入本分支工作根，
  `.work/replay.json` 保存剩余提交与冲突树，上游与本分支头都不动；`work status` 显示进行中的冲突。
  人工解决后对冲突路径执行 `work add`（删除文件即解决为删除），再重新执行 `work push` 或 `work pull` 完成重放。
  冲突期间 `commit` / `sync` / `restore` / `import` 拒绝执行。
- `snapshot` 拍当前工作树为不移动分支头的提交（消息锚点）；`fork_from` 把某个提交复制进新 work 并检出，
  不设置上游，调用方再按“子分支 = 上游指向父分支”的规则绑定。
- **用户重建历史** `history squash` 把当前 HEAD 的连续范围折叠成一个新提交，`--range` 按 Git 语义排除 base、包含 tip，且 tip 必须是当前 HEAD。新提交沿用 tip 的树，父提交是范围前一个提交；会清理不再可达的旧提交记录。选择的提交若已进入上游祖先链就拒绝。它是用户用例，受控 agent 端点明确不提供。
- **会话 squash 推送** `push_squash` 把会话相对基线的净改动做一次三方合并，在当前上游 HEAD 之上新增一个提交（不改写上游旧历史），随后把会话 HEAD、工作树、基线和可见历史对齐到该提交并清理旧本地提交；冲突时只返回路径，不动上游。它是 `work_push_squash` agent 工具的后端用例。
- `clone` 是从 upstream 当前工作树拷出的测试用文件系统快照（不是 Git 克隆）：源是 `WorkMeta.upstream` 指向的 work 的当前根，目标 = 当前 work 根的 `.clone/<label>`；含点文件与未跟踪依赖，不应用 `.workignore`，不跟符号链接；`--paths` 可重复只拷这些子路径，未命中写进回执的 `missing`；按全量上界估算后要求目标卷余量 ≥15%，守卫通过才清旧副本；`--clean` 永久删该副本且不需要 upstream；全程不写提交 / refs，没设 upstream 时 `clone` 报错。
- 本轮不提供 Git 后端；以后实现同一 `Backend` 契约即可替换。
