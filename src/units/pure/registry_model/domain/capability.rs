//! 目的：**能力名**的合法写法——模块 `runtimes` 与运行包 `id` 两侧共享同一份文法。
//! 管：`valid_capability`（小写字母或数字开头，其余小写字母、数字、`-` `_` `.`；长度 1..=64）。
//! 不管：能力清单从哪读、谁在用（catalog 的模块与运行包清单）。
//! 联动：registry_model::api 重导出；两份清单的校验共用这一份，不各自复制。

/// 目的：这个能力名是否合法。
pub fn valid_capability(name: &str) -> bool {
    let mut it = name.chars();
    match it.next() {
        Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit() => {}
        _ => return false,
    }
    if name.len() > 64 {
        return false;
    }
    name.chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '-' | '_' | '.'))
}
