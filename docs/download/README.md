# download（下载）

> 定位：产品下载的唯一入口：候选源、测速排序、通用下载引擎的装配和逐行回执。
> 效力：规范｜核对：2026-12-28｜依据：`src/units/business/download/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [TESTING.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：把上游 URL 派生成候选源（GitHub 资产的 `SOLOMNI_GH_MIRROR` 前缀镜像）、多源时各探 2 MB 并按速度排先后、把整组候选交给 `solomni-download` crate、报告续传/完成行。
- 不管：下载状态机与分片状态（在 [`crates/download`](../../crates/download/README.md)）、`.part` / `.part.json`、重试与范围校验、解包与安装、磁盘落点策略、`env.js` 启动期与 guest chroot 里的 curl。
- 来源排序只决定先试谁：测速全部不可用时仍按原顺序交给下载引擎，由它判错、退避和切换候选；这里不截断重试。
- 下载中回执节流：总长已知每 5% 一行（不提前报 100%，摘要验证通过后才报完成）；总长未知每 16 MB 一行。回调来自 `solomni-download::Progress`，由 `service.rs` 变成 `on_line` 文本。

## 入站契约与状态归属

- 入站面：`api::Download::download(url, destination, expected_sha256, on_line) -> Result<Downloaded, String>`；`Downloaded` 直接重导出 crate 的事实形状（路径、字节数、sha256、复用的断点字节、是否本来就在场）。
- 出站端口：`ports::Engine`（`probe` / `fetch`）只由 `service.rs` 持有；真实实现 `detail::HttpEngine` 只由组合根构造。真实传输每次尝试经 `kernel::api::admit` 取后台出站名额，整次响应读完才释放，重试等待期间不占名额。
- 状态归属：本单元无内存状态。已落盘分片、续传验证器与断点归 `solomni-download`，以目标路径旁的伴随文件表达；运行包下载的稳定目标在 [content](../content/README.md) 的 `.staging/downloads`。
- 接口依赖：入站与端口引用 `solomni-download` 的公开事实类型；产品策略只留在本单元，crate 不知道 Solomni 的镜像、路径或文案。

## 依赖图位置（由源码的 `::api` 引用推导）

- 经 `::api` 用到：`kernel`（后台出站准入）、`solomni-download`（下载状态机）。
- 谁在用我：`provision`（`detail::fetch::HttpFetch` 把 `Fetcher::download` 委派过来）、`content`（运行包 URL 安装）、`entry`（组合根装配）。

## 改动本单元时必须同步

- 改 `api::Download` 或 `ports::Engine` → [docs/architecture/ports.md](../architecture/ports.md) 与 [rules/testing/doubles.md](../../rules/testing/doubles.md) 的端口矩阵。
- 改来源顺序或镜像写法 → [docs/provision/README.md](../provision/README.md) 与 `src/tests/detail/download.rs` 的候选源用例。
- 改 `.staging/downloads` 或失败清理规则 → [docs/content/README.md](../content/README.md) 的落点表与 `src/tests/detail/download.rs` 的稳定暂存用例。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |
