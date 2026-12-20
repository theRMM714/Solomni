//! 目的：工作内 agent 实例名的去重（重名尾号）。
//! 管：unique_instance_name（重名尾号）。
//! 不管：被取名的形状（在 `pure` 的 registry_model）；登记处的写用例（在 service.rs）。
//! 联动：registry/api.rs 对外重导出这个函数。

/// 目的：同一工作内 agent 名去重：重名时依次追加 -2、-3（用户不改名时的兜底）。
///   后缀探测是内核的名字契约（`kernel::api::name::dedup_suffix`），这里只把 `taken` 变成本次已占集合。
pub fn unique_instance_name(base: &str, taken: &[String]) -> String {
    crate::kernel::api::name::dedup_suffix(base, |c| taken.iter().any(|t| t == c))
}
