# 单元地图 · viewdrive

> 定位：viewdrive（视图盘）逐文件职责的唯一权威；由 T0 结构审查与磁盘双向比对。
> 效力：契约｜核对：2026-12-12｜依据：`src/units/business/viewdrive/api.rs`

> 本文是 **viewdrive** 逐文件职责的唯一权威；由 `node run-tests.js` 的 T0 结构审查与磁盘**双向比对**
> （表里每个路径必须存在；`src/` 下每个 `.rs` 都必须出现在某一张单元地图里）。
> 分层与依赖方向见 [direction.md](../../rules/architecture/direction.md)，业务边界判据见 [boundaries.md](../../rules/architecture/boundaries.md)。

| 文件 | 职责 |
| --- | --- |
| `src/units/business/viewdrive/domain.rs` | `ViewLetterChange`：定下的字母、被换掉的旧字母与已标成待重建的容器内环境目录 |
| `src/units/business/viewdrive/detail/lifecycle.rs` | 生命周期门面：按平台把 begin / sweep / release / 字母预留交给后端；非 Windows 恒为不可用 |
| `src/units/business/viewdrive/detail/lifecycle/windows.rs` | Windows 生命周期后端：分配视图盘、清扫残留、释放并清当前值、预留字母 |
| `src/units/business/viewdrive/detail/lifecycle/unix.rs` | 非 Windows 的恒等后端：不分配、不清扫、不产生换字母结果 |
| `src/units/business/viewdrive/detail/view_drive/windows.rs` | 盘符映射与记录：`DefineDosDeviceW` / `QueryDosDeviceW`、记录事务锁、多实例复用、active 视图、换字母产物改名与 `PathCodec` 实现 |
| `src/units/business/viewdrive/detail/view_drive/windows/tests.rs` | 视图盘用例：映射往返、记录清扫、字母预留、换字母与归属回收（真机 ACL 前置时跳过） |
