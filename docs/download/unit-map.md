# 单元地图 · download

> 定位：download（产品下载接线）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/business/download/api.rs`

> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；通用状态机与独立测试在 [`crates/download`](../../crates/download/README.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/download.rs` | 单元根：声明 api / ports / service / detail，界定管什么与不管什么 |
| `src/units/business/download/api.rs` | 入站面：`Download` trait（url、目标、可选期望摘要、逐行回调）与 `Downloaded` 重导出 |
| `src/units/business/download/ports.rs` | 出站端口：`Engine`（probe / fetch）与 `Probe` 纯值 |
| `src/units/business/download/service.rs` | 用例：候选源与镜像派生、2 MB 测速、最快源排首其余依次兜底、完成/续传回执 |
| `src/units/business/download/detail.rs` | 机制入口：只声明并重导出 HTTP 引擎适配器 |
| `src/units/business/download/detail/http.rs` | 真实传输适配器：ureq Agent 上做 2 MB 测速、每次尝试取后台准入守卫、委派 `solomni-download` 并翻译错误 |
