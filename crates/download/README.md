# solomni-download

通用、同步、可续传的 HTTP 文件下载器。它只做一件事：把一个资源可靠地下到一个本地文件；不认产品、业务、缓存布局或安装格式。

## 它提供什么

- 流式写 `.part`，仅在整份完成且可选 SHA-256 校验通过后，原子换入目标文件。
- 断线/读体失败后的自动重试与指数退避；有新增字节就把“连续无进展”计数清零。
- 同进程重试与跨进程重启都可通过 `Range` + `If-Range` 续传；验证器优先用强 ETag / Last-Modified。
- 校验 `206` 的 `Content-Range` 起点、终点与总长；验证器变了、总长变了、服务端忽略 Range 返回 `200` 或 `416` 时安全从头重下，绝不拼接旧内容。
- 无验证器且没有期望 SHA-256 时，不把旧分片当作可续；有期望摘要但无验证器时，可按分片续后由整份摘要验收。
- 多个来源按优先级尝试，非重试状态直接换源；`408` / `425` / `429` / `5xx` 与传输错误按策略重试，遵守 `Retry-After`（秒数与 HTTP-date）。
- 每个 HTTP 尝试可接调用方守卫（如并发配额），返回前释放；重试等待期间不占。
- 取消旗在每次读取/重试等待期间检查；取消后保留分片和状态，下一次可继续。
- 单写者：同一目标旁的 `.part.lock` 文件锁，跨进程生效。
- 进度回调与结构化错误；错误能区分请求无效、锁冲突、IO、传输、HTTP 状态、无效范围、摘要不符与来源耗尽。

## 不做什么

- 不选择或格式化界面，不读取产品环境变量，不解析清单，不安装、不解包、不管理缓存目录。
- 不做并行分块、多文件队列、限速、上传或 BitTorrent。
- 不内置 TLS 特性，也不创建自己的 Agent。调用方把自己的 `ureq::Agent` 给 `Downloader`；TLS、代理、认证头、总超时由那个 Agent 决定。
- 不尝试兼容旧版 `.part` 格式；状态文件格式属于本 crate 的内部实现。

## 基本用法

```rust
use solomni_download::{Downloader, Request};

let agent: ureq::Agent = ureq::Agent::config_builder()
    .timeout_connect(Some(std::time::Duration::from_secs(15)))
    .timeout_global(Some(std::time::Duration::from_secs(7200)))
    .build()
    .into();
let downloaded = Downloader::new(agent).download(
    Request::new(["https://example.com/archive.tar.zst"], "archive.tar.zst")
        .expected_sha256("0000000000000000000000000000000000000000000000000000000000000000"),
)?;
println!("{} bytes, sha256 {}", downloaded.bytes, downloaded.sha256);
```

`Request` 还可选配 `.header("Authorization", "…")`、`.on_progress(&mut callback)`、`.cancel_when(&flag)` 与 `.guard(&mut acquire)`。`guard` 每次 HTTP 尝试前调用一次，返回任意 `Send + 'static` 值，尝试结束后自动释放；例如调用的并发准入许可。`Accept-Encoding` 由下载器固定为 `identity`，避免范围续传跨压缩表示出错；调用方给的 `Range`、`If-Range` 与 `Accept-Encoding` 会被忽略，偏移与条件只由状态机裁决。

`Downloader::with_policy(agent, policy)` 可调退避、读超时和锁等待。读取超时用 ureq 的 `timeout_per_read`（默认 30 秒），是每次传输读的等待上限；它不会给整份文件设一个“必须在这段时间下完”的死线。

## 文件与续传约定

给定目标 `path`，伴随文件是：

| 文件 | 含义 |
| --- | --- |
| `<path>.part` | 已落盘的分片；文件长度就是续传偏移 |
| `<path>.part.json` | 内容身份（期望摘要、来源、总长）与验证器（ETag、Last-Modified）；先写临时文件、落盘后改名 |
| `<path>.part.lock` | 跨进程单写者锁；成功后保留空锁文件（删除锁文件会破坏等待者之间的互斥） |

约束：

- 续传前必须至少有强 ETag / Last-Modified，或调用方给了整份期望 SHA-256；两者都没有时丢弃旧分片重下。
- `206` 只接受与本地偏移匹配的 `Content-Range`，并核对其总长与 `Content-Length`；不符合就丢弃分片并重下。
- 成功后发现摘要不符会清空分片、从头再试一次（只一次）；仍不符就返回 `Error::DigestMismatch`，不提交目标。
- 已经存在的目标若有期望摘要且匹配，直接返回 `Downloaded { already_present: true, .. }`，不再发请求。
- 所有路径只由调用方给的目标派生，不使用当前工作目录之外的全局目录。

## 测试

`cargo test -p solomni-download` 用本机临时 HTTP 服务覆盖：整份下载、流中断续传、跨调用续传、验证器变化、忽略 Range 的 `200`、错误 `Content-Range`、`416`、`Retry-After`、非重试状态换源、摘要不符、零字节、无 Content-Length、同名目标替换、单写者与取消。测试不需要外网。
