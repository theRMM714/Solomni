# 单元地图 · secrets

> 定位：secrets（隐秘字段与供应商密钥）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-28｜依据：`src/units/business/catalog/secrets/api.rs`

> 本文是 **secrets** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/catalog/secrets/api.rs` | 统一管理 API（`SecretOps`）与视图；未注入时的空实现 `NoSecrets` |
| `src/units/business/catalog/secrets/domain.rs` | 纯值：owner、条目键、vault 状态与存储错误分类 |
| `src/units/business/catalog/secrets/ports.rs` | 存储端口（`SecretStore`：load / save / unlock / recovery） |
| `src/units/business/catalog/secrets/service.rs` | 状态、值缓存、按模块解析 / 脱敏、供应商 key（实现 `SecretOps`） |
| `src/units/business/catalog/secrets/detail.rs` | 机制实现入口（只有组合根能构造） |
| `src/units/business/catalog/secrets/detail/vault.rs` | 加密 vault 文件（`secrets.vault`）、keychain / 恢复口令、原子写 |