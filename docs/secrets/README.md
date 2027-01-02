# secrets（隐秘字段与供应商密钥）

> 定位：模块配置里 `secret: true` 字段与 LLM 供应商 `api_key` 的统一存储——加密 vault `data/.home/secrets.vault`；模块字段按作用域注入，供应商密钥只在核心内存里用。
> 效力：规范｜核对：2027-01-02｜依据：`src/units/business/catalog/secrets/api.rs`
> 本目录是单元唯一细则入口：本页 → [`unit-map.md`](unit-map.md)（逐文件职责，机器比对）；分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)，测试规范见 [rules/testing.md](../../rules/testing.md)。

## 管什么 / 不管什么

- 管：vault 状态（Unlocked / Locked / Stale）、模块字段与供应商 `api_key` 的置值 / 清值、按模块解析注入项、按模块脱敏、恢复口令解锁、显式重新加载（`reload`）。
- 不管：模块声明的解析（在 `modules` 的 `config` 段）；供应商元数据与模型登记（在 `registry`）；加密算法与平台 keychain（在 `kernel`）。
- 不管：实际注入子进程（由工具 / 常驻服务在起进程时按 `resolve` 消费）。

## 入站契约与状态归属

- 入站面：`api`（`SecretOps` + `SecretOwner` / `SecretStatus` / `SecretView` + 空实现 `NoSecrets`）；`SecretOps` 暴露 `vault_version` / `vault_error` 与显式 `reload`。
- 出站端口：`SecretStore` **只由 `service.rs` 持有**（R12）；支持 `fingerprint`（磁盘内容摘要，不返回明文）、`invalidate`（清内存 DEK / 信封缓存）、`reload`（显式重读已存在文件，缺失不隐式初始化）。
- 状态归属：`service` 的内存状态（状态 + 条目 + 锁定原因 + 版本 + 磁盘指纹）；文件实现在 `src/units/business/catalog/secrets/detail/vault.rs`（加密信封、keychain / 恢复口令、原子写经 `Home`）。
- **失效安全（S7）**：不热重载、不自动解密、不更换 DEK。所有读路径先核对磁盘 vault 摘要；外部修改 / 删除 / 替换立即清掉内存密钥缓存进入 `Stale`（绝不再返回旧值），所有涉密写（供应商 key、模块秘密、连接 key、清密钥、恢复口令 / 初始化）写前核对摘要并在不一致时拒绝，绝不用旧信封覆盖外部 vault；错误文案不含密钥值或可推断细节。检测后不自动解密，必须用户显式 `reload` 或恢复口令 `unlock` / `init_with_passphrase` 才恢复；恢复成功后推进 `vault_version` 并清错。`/api/state` 与 `/api/domain-state` 始终下发 `vault` / `vault_version` / `vault_error`；前端错误 / 失效期间显示状态并阻断涉密写，提供显式「重新读取密钥库」/解锁入口。Web 读模型消费一次同锁不可变视图 `VaultStateView`（`vault_state` / `module_secrets_view`：状态 / 版本 / 错误 / 已配置连接集合一次外部摘要校验内同快照返回），响应内版本、错误与数据不跨版本。首启自动创建 vault 时在 `load` 之后重新取磁盘摘要，首次写前的外部修改 / 删除同样立即失效；失效后 `state.values` 清空，但另存一份只用于脱敏的已知旧值集合（不用于 env / 密钥返回 / 写盘，含轮换 / 失效前旧值），保证仍在运行的模块服务 / MCP 连接输出继续被掩码。

## 依赖图位置（由源码的 `::api` 引用推导）
- 所属单元：`catalog`（`mechanism`）；本页的子业务同单元的 `modules` / `registry` 子业务直接调用，不经 `api`。
- 本子业务经 `::api` 用到：`catalog`（`modules`）、`kernel`（crypto / keyring / fs）。
- 谁在用本子业务：`entry`、`presentation`（`Faces.secrets`）、`residents`（起服务时解析注入项）、`runtime`、`turn_state`、`registry`（`provider_key`）。

## 改动本单元时必须同步

- 值存储的字段或文件形态 → `rules/specs/registry.md` 的密钥边界；端口替身 → [rules/testing/doubles.md](../../rules/testing/doubles.md) 的端口矩阵。
- 模块的 `config.fields[].secret` 声明契约见 [rules/specs/module.md](../../rules/specs/module.md) 的「六、配置」。
- 加密原语 / 平台 keychain 的契约见 `kernel::api::crypto` / `kernel::api::keyring`；vault 只做编排。
- 消费点：`declared`（模块字段视图）、`resolve`（三条起进程路径）、`provider_key`（registry 通道）、`redact`（回执/日志）、`set` / `clear`（动作面与配置表单）。

## 本目录

| 文件 | 内容 |
| --- | --- |
| [`unit-map.md`](unit-map.md) | 逐文件职责（T0 与磁盘双向比对） |