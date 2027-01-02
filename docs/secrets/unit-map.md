# 单元地图 · secrets

> 定位：secrets（隐秘字段与供应商密钥）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2027-01-02｜依据：`src/units/business/catalog/secrets/api.rs`

> 本文是 **secrets** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)；单元划分与文档路由见 [AGENTS.md](../../AGENTS.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/catalog/secrets/api.rs` | 统一管理 API（`SecretOps`，含 vault 版本 / 错误与显式 `reload`）与视图；未注入时的空实现 `NoSecrets` |
| `src/units/business/catalog/secrets/domain.rs` | 纯值：owner、条目键、vault 状态（含 `Stale`）与存储错误分类（含 `Stale` / `Missing`） |
| `src/units/business/catalog/secrets/ports.rs` | 存储端口（`SecretStore`：load / save / unlock / reload / recovery / fingerprint / invalidate） |
| `src/units/business/catalog/secrets/service.rs` | 状态、值缓存、首启 load 后摘要绑定、读 / 写前磁盘指纹核对与失效、显式 reload、同锁状态视图（`vault_state` / `module_secrets_view`）、只用于脱敏的旧值集合、按模块解析 / 脱敏、供应商 key（实现 `SecretOps`） |
| `src/units/business/catalog/secrets/detail.rs` | 机制实现入口（只有组合根能构造） |
| `src/units/business/catalog/secrets/detail/vault.rs` | 加密 vault 文件（`secrets.vault`）、keychain / 恢复口令、磁盘指纹新鲜度校验与拒绝旧信封覆盖、显式 reload、原子写 |