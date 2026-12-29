//! 目的：模块配置表单的纯契约——分组、字段、类型、默认值、校验与取值合并。
//! 管：\`ConfigDecl\` / \`ConfigGroup\` / \`ConfigField\` / \`ConfigType\` / \`ShowIf\`，声明校验、默认值、
//!   值校验与合并；秘密字段的标识（env）也在这里声明。
//! 不管：落盘与读写（在 \`catalog::modules\` 的配置存储端口）、秘密值注入（在 \`catalog::secrets\`）、
//!   呈现（Web / CLI）。
//! 联动：\`module.rs\` 的 \`ModuleManifest.config\`；\`catalog::modules\` 的 service 与 api；
//!   契约文档见 rules/specs/module.md 的「配置」。
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

/// 目的：配置声明的版本。GREEN FIELD：只认当前版本；对不上就拒收，不做迁移。
pub const CONFIG_VERSION: u32 = 1;

/// 目的：模块的配置声明（\`module.yaml\` 的 \`config:\` 段）。
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct ConfigDecl {
    /// 目的：声明版本；缺省 1。
    #[serde(default = "default_version")]
    pub version: u32,
    /// 目的：分组（保序）。分组只是布局，不改变配置值的扁平形状。
    #[serde(default)]
    pub groups: Vec<ConfigGroup>,
}

/// 目的：一个配置分组（表单里的一段）。
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct ConfigGroup {
    /// 目的：稳定标识（可选；同一模块内唯一）。只给呈现与测试定位用。
    #[serde(default)]
    pub key: String,
    /// 目的：给人看的分组标题。
    pub label: String,
    /// 目的：分组说明（可选）。
    #[serde(default)]
    pub desc: String,
    /// 目的：组内字段（保序）。
    #[serde(default)]
    pub fields: Vec<ConfigField>,
}

/// 目的：一个配置字段：标识、展示文本、类型与约束。
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct ConfigField {
    /// 目的：稳定字段名（\`config.json\` 的键、秘密存储的字段名）。ASCII 小写标识符。
    pub key: String,
    /// 目的：给人看的短标签（可翻译由模块作者决定；核心只负责原样呈现）。
    pub label: String,
    /// 目的：字段说明（可选）。
    #[serde(default)]
    pub desc: String,
    /// 目的：值类型。
    #[serde(rename = "type")]
    pub ty: ConfigType,
    /// 目的：必填（保存时不拦；模块调用时据此报缺）。
    #[serde(default)]
    pub required: bool,
    /// 目的：缺省值（秘密字段禁止；必须是该类型的合法值）。
    #[serde(default)]
    pub default: Option<Value>,
    /// 目的：隐蔽字段：值落 \`.home/secrets.yaml\`，按 \`env\` 注入；不进 \`config.json\`、不回显。
    #[serde(default)]
    pub secret: bool,
    /// 目的：秘密字段注入的环境变量名（\`secret: true\` 时必填）。
    #[serde(default)]
    pub env: String,
    /// 目的：数值下界（含；只对 integer / number）。
    #[serde(default)]
    pub min: Option<f64>,
    /// 目的：数值上界（含；只对 integer / number）。
    #[serde(default)]
    pub max: Option<f64>,
    /// 目的：数组上限（只对 list 与多选 enum）。
    #[serde(default)]
    pub max_items: Option<usize>,
    /// 目的：值校验器（v1 只认 \`url\`；只对 string）。
    #[serde(default)]
    pub validate: Option<String>,
    /// 目的：枚举候选（\`type: enum\` 必填；非空、去重）。
    #[serde(default)]
    pub values: Option<Vec<String>>,
    /// 目的：枚举多选（\`type: enum\` 专用）。
    #[serde(default)]
    pub multiple: bool,
    /// 目的：数组元素类型（\`type: list\` 必填；v1 只认 \`string\`）。
    #[serde(default)]
    pub items: Option<ConfigType>,
    /// 目的：条件显示：引用的字段等于 \`equals\` 时才显示（只影响呈现；值照样保存）。
    #[serde(default)]
    pub show_if: Option<ShowIf>,
}

/// 目的：配置字段的类型（只收机器能判定的最小集合）。
#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ConfigType {
    String,
    Integer,
    Number,
    Boolean,
    Enum,
    List,
}

/// 目的：条件显示的判据：\`field\` 的当前值等于 \`equals\`。
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq)]
pub struct ShowIf {
    /// 目的：被引用的字段 key（必须是本配置里、在它之前或之后的非秘密字段）。
    pub field: String,
    /// 目的：比较值（字符串 / 布尔 / 数字；按引用字段的类型判）。
    pub equals: Value,
}

fn default_version() -> u32 {
    CONFIG_VERSION
}

impl ConfigDecl {
    /// 目的：按声明顺序遍历全部字段。
    pub fn fields(&self) -> impl Iterator<Item = &ConfigField> {
        self.groups.iter().flat_map(|g| g.fields.iter())
    }

    /// 目的：按声明顺序遍历秘密字段。
    pub fn secret_fields(&self) -> impl Iterator<Item = &ConfigField> {
        self.fields().filter(|f| f.secret)
    }

    /// 目的：按字段名找声明。
    pub fn field(&self, key: &str) -> Option<&ConfigField> {
        self.fields().find(|f| f.key == key)
    }

    /// 目的：缺省值表（只含非秘密字段）。
    pub fn default_values(&self) -> BTreeMap<String, Value> {
        let mut out = BTreeMap::new();
        for f in self.fields() {
            if f.secret {
                continue;
            }
            if let Some(v) = &f.default {
                out.insert(f.key.clone(), v.clone());
            }
        }
        out
    }
}

/// 目的：字段 key / 分组 key 的写法：小写字母开头，其余小写字母、数字与下划线。
pub fn valid_key(key: &str) -> bool {
    let mut chars = key.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

/// 目的：环境变量名的写法：字母或下划线开头，其余字母、数字与下划线。
pub fn valid_env(env: &str) -> bool {
    let mut chars = env.chars();
    match chars.next() {
        Some(c) if c.is_ascii_alphabetic() || c == '_' => {}
        _ => return false,
    }
    chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// 目的：校验整份配置声明；任何不合规都拒不纠正，并说清是哪一项。
pub fn check_config(decl: &ConfigDecl) -> Result<(), String> {
    if decl.version != CONFIG_VERSION {
        return Err(format!(
            "config.version 只认 {}（当前契约版本），收到：{}",
            CONFIG_VERSION, decl.version
        ));
    }
    if decl.groups.is_empty() {
        return Err("config.groups 为空：声明了 config 就至少要有一个分组".to_string());
    }
    let mut keys: Vec<&str> = Vec::new();
    let mut group_keys: Vec<&str> = Vec::new();
    for group in &decl.groups {
        if group.label.trim().is_empty() {
            return Err("config 的分组缺 label".to_string());
        }
        if !group.key.is_empty() {
            if !valid_key(&group.key) {
                return Err(format!(
                    "config 的分组 key 不合法：{}（小写字母开头，只含小写字母、数字与下划线）",
                    group.key
                ));
            }
            if group_keys.contains(&group.key.as_str()) {
                return Err(format!("config 的分组 key 重复：{}", group.key));
            }
            group_keys.push(&group.key);
        }
        if group.fields.is_empty() {
            return Err(format!("config 的分组 {} 没有字段", group.label));
        }
        for field in &group.fields {
            check_field(field, &keys)?;
            keys.push(&field.key);
        }
    }
    // 秘密字段的 env 不能重复：同一模块两个字段写同一个环境变量会互相覆盖。
    let mut envs: Vec<&str> = Vec::new();
    for field in decl.secret_fields() {
        if envs.contains(&field.env.as_str()) {
            return Err(format!(
                "config 里的秘密字段 env 重复：{}（字段 {}）",
                field.env, field.key
            ));
        }
        envs.push(&field.env);
    }
    check_show_if(decl)?;
    Ok(())
}

fn check_field(field: &ConfigField, seen: &[&str]) -> Result<(), String> {
    if !valid_key(&field.key) {
        return Err(format!(
            "config 字段 key 不合法：{}（小写字母开头，只含小写字母、数字与下划线）",
            field.key
        ));
    }
    if seen.contains(&field.key.as_str()) {
        return Err(format!("config 字段 key 重复：{}", field.key));
    }
    if field.label.trim().is_empty() {
        return Err(format!("config 字段 {} 缺 label", field.key));
    }
    if field.secret {
        if !matches!(field.ty, ConfigType::String | ConfigType::List) {
            return Err(format!(
                "config 字段 {} 是秘密字段：只支持 string 或 list（不能是枚举/数值/布尔）",
                field.key
            ));
        }
        if !valid_env(&field.env) {
            return Err(format!(
                "config 秘密字段 {} 的 env 不合法：{:?}（字母或下划线开头，只含字母、数字与下划线）",
                field.key, field.env
            ));
        }
        if field.default.is_some() {
            return Err(format!(
                "config 秘密字段 {} 不能有 default：缺省值会写进随包源码，等于把秘密公开",
                field.key
            ));
        }
        if field.validate.is_some() || field.values.is_some() || field.multiple {
            return Err(format!(
                "config 秘密字段 {} 不能声明 validate / values / multiple",
                field.key
            ));
        }
    }
    match field.ty {
        ConfigType::String => {
            if field.values.is_some() || field.multiple || field.items.is_some() {
                return Err(format!(
                    "config 字段 {} 是 string：不能声明 values / multiple / items",
                    field.key
                ));
            }
            if field.min.is_some() || field.max.is_some() || field.max_items.is_some() {
                return Err(format!(
                    "config 字段 {} 是 string：不能声明 min / max / max_items",
                    field.key
                ));
            }
            if let Some(v) = &field.validate
                && v != "url"
            {
                return Err(format!(
                    "config 字段 {} 的 validate 只认 url，收到：{}",
                    field.key, v
                ));
            }
            if let Some(d) = &field.default
                && !d.is_string()
            {
                return Err(format!("config 字段 {} 的 default 不是字符串", field.key));
            }
        }
        ConfigType::Integer | ConfigType::Number => {
            if field.values.is_some() || field.multiple || field.items.is_some() {
                return Err(format!(
                    "config 字段 {} 是数值：不能声明 values / multiple / items",
                    field.key
                ));
            }
            if field.validate.is_some() || field.max_items.is_some() {
                return Err(format!(
                    "config 字段 {} 是数值：不能声明 validate / max_items",
                    field.key
                ));
            }
            if let (Some(lo), Some(hi)) = (field.min, field.max)
                && lo > hi
            {
                return Err(format!(
                    "config 字段 {} 的 min 大于 max：{} > {}",
                    field.key, lo, hi
                ));
            }
            if let Some(d) = &field.default {
                let ok = if field.ty == ConfigType::Integer {
                    d.as_i64().is_some()
                } else {
                    d.as_f64().is_some()
                };
                if !ok {
                    return Err(format!(
                        "config 字段 {} 的 default 不是合法{}",
                        field.key,
                        if field.ty == ConfigType::Integer {
                            "整数"
                        } else {
                            "数字"
                        }
                    ));
                }
                check_number_range(field, d)?;
            }
        }
        ConfigType::Boolean => {
            if field.values.is_some()
                || field.multiple
                || field.items.is_some()
                || field.validate.is_some()
                || field.min.is_some()
                || field.max.is_some()
                || field.max_items.is_some()
            {
                return Err(format!(
                    "config 字段 {} 是 boolean：只能声明 key / label / desc / required / default / secret / show_if",
                    field.key
                ));
            }
            if let Some(d) = &field.default
                && !d.is_boolean()
            {
                return Err(format!("config 字段 {} 的 default 不是布尔", field.key));
            }
        }
        ConfigType::Enum => {
            let Some(values) = &field.values else {
                return Err(format!("config 枚举字段 {} 缺 values", field.key));
            };
            if values.is_empty() {
                return Err(format!("config 枚举字段 {} 的 values 为空", field.key));
            }
            let mut seen_values: Vec<&str> = Vec::new();
            for v in values {
                if v.trim().is_empty() {
                    return Err(format!("config 枚举字段 {} 的 values 含空串", field.key));
                }
                if seen_values.contains(&v.as_str()) {
                    return Err(format!(
                        "config 枚举字段 {} 的 values 重复：{}",
                        field.key, v
                    ));
                }
                seen_values.push(v);
            }
            if field.items.is_some()
                || field.validate.is_some()
                || field.min.is_some()
                || field.max.is_some()
            {
                return Err(format!(
                    "config 枚举字段 {} 不能声明 items / validate / min / max",
                    field.key
                ));
            }
            if !field.multiple && field.max_items.is_some() {
                return Err(format!(
                    "config 枚举字段 {} 是单选：不能声明 max_items",
                    field.key
                ));
            }
            if let Some(d) = &field.default {
                if field.multiple {
                    let Some(arr) = d.as_array() else {
                        return Err(format!("config 枚举字段 {} 的 default 应是数组", field.key));
                    };
                    for item in arr {
                        let Some(s) = item.as_str() else {
                            return Err(format!(
                                "config 枚举字段 {} 的 default 含非字符串",
                                field.key
                            ));
                        };
                        if !values.iter().any(|v| v == s) {
                            return Err(format!(
                                "config 枚举字段 {} 的 default 含未声明值：{}",
                                field.key, s
                            ));
                        }
                    }
                } else {
                    let Some(s) = d.as_str() else {
                        return Err(format!(
                            "config 枚举字段 {} 的 default 不是字符串",
                            field.key
                        ));
                    };
                    if !values.iter().any(|v| v == s) {
                        return Err(format!(
                            "config 枚举字段 {} 的 default 不在 values 里：{}",
                            field.key, s
                        ));
                    }
                }
            }
        }
        ConfigType::List => {
            if field.items != Some(ConfigType::String) {
                return Err(format!(
                    "config 数组字段 {} 的 items 只认 string（v1）",
                    field.key
                ));
            }
            if field.values.is_some()
                || field.multiple
                || field.validate.is_some()
                || field.min.is_some()
                || field.max.is_some()
            {
                return Err(format!(
                    "config 数组字段 {} 不能声明 values / multiple / validate / min / max",
                    field.key
                ));
            }
            if let Some(d) = &field.default {
                let Some(arr) = d.as_array() else {
                    return Err(format!("config 数组字段 {} 的 default 应是数组", field.key));
                };
                for item in arr {
                    if !item.is_string() {
                        return Err(format!(
                            "config 数组字段 {} 的 default 含非字符串",
                            field.key
                        ));
                    }
                }
                if let Some(max) = field.max_items
                    && arr.len() > max
                {
                    return Err(format!(
                        "config 数组字段 {} 的 default 超过 max_items {}",
                        field.key, max
                    ));
                }
            }
        }
    }
    if let Some(max) = field.max_items
        && max == 0
    {
        return Err(format!("config 字段 {} 的 max_items 必须 >= 1", field.key));
    }
    Ok(())
}

/// 目的：条件显示的引用与比较值校验；顺带查环（A 依赖 B、B 依赖 A 会让两者都永远隐藏）。
fn check_show_if(decl: &ConfigDecl) -> Result<(), String> {
    for field in decl.fields() {
        let Some(cond) = &field.show_if else { continue };
        if cond.field == field.key {
            return Err(format!("config 字段 {} 的 show_if 不能引用自己", field.key));
        }
        let Some(target) = decl.field(&cond.field) else {
            return Err(format!(
                "config 字段 {} 的 show_if 引用了不存在的字段：{}",
                field.key, cond.field
            ));
        };
        if target.secret {
            return Err(format!(
                "config 字段 {} 的 show_if 不能引用秘密字段：{}（秘密值不回显，条件永远判不出来）",
                field.key, cond.field
            ));
        }
        match target.ty {
            ConfigType::Enum if !target.multiple => {
                let Some(s) = cond.equals.as_str() else {
                    return Err(format!(
                        "config 字段 {} 的 show_if.equals 应是字符串（引用枚举字段 {}）",
                        field.key, cond.field
                    ));
                };
                let values = target.values.as_deref().unwrap_or(&[]);
                if !values.iter().any(|v| v == s) {
                    return Err(format!(
                        "config 字段 {} 的 show_if.equals 不在 {} 的 values 里：{}",
                        field.key, cond.field, s
                    ));
                }
            }
            ConfigType::Boolean => {
                if !cond.equals.is_boolean() {
                    return Err(format!(
                        "config 字段 {} 的 show_if.equals 应是布尔（引用布尔字段 {}）",
                        field.key, cond.field
                    ));
                }
            }
            ConfigType::String => {
                if !cond.equals.is_string() {
                    return Err(format!(
                        "config 字段 {} 的 show_if.equals 应是字符串（引用字符串字段 {}）",
                        field.key, cond.field
                    ));
                }
            }
            _ => {
                return Err(format!(
                    "config 字段 {} 的 show_if 只能引用单选枚举 / 布尔 / 字符串字段（{} 不是）",
                    field.key, cond.field
                ));
            }
        }
    }
    // 环检测：沿 show_if 引用走，走回自己就是环。
    let mut by_key: BTreeMap<&str, &ConfigField> = BTreeMap::new();
    for field in decl.fields() {
        by_key.insert(field.key.as_str(), field);
    }
    for field in decl.fields() {
        let mut seen: Vec<&str> = Vec::new();
        let mut cur = field;
        while let Some(cond) = &cur.show_if {
            if cond.field == field.key {
                return Err(format!(
                    "config 的 show_if 成环：{} 间接引用了自己",
                    field.key
                ));
            }
            if seen.contains(&cur.key.as_str()) {
                return Err("config 的 show_if 成环".to_string());
            }
            seen.push(&cur.key);
            let Some(next) = by_key.get(cond.field.as_str()) else {
                break;
            };
            cur = next;
        }
    }
    Ok(())
}

/// 目的：一个值与字段声明是否相符；错误文案点名字段与实际值。
pub fn check_value(field: &ConfigField, value: &Value) -> Result<(), String> {
    if field.secret {
        return Err(format!(
            "config 字段 {} 是秘密字段：值不进 config.json，请走隐秘字段通道",
            field.key
        ));
    }
    match field.ty {
        ConfigType::String => {
            let Some(s) = value.as_str() else {
                return Err(format!("config 字段 {} 需要一个字符串", field.key));
            };
            // 空串 = 未设置：保存路径会清掉覆盖，读取路径由 merge_values 跳过；这里不再拿它去撞 URL 校验。
            if s.trim().is_empty() {
                return Ok(());
            }
            if field.validate.as_deref() == Some("url") {
                check_url(&field.key, s)?;
            }
        }
        ConfigType::Integer => {
            let Some(n) = value.as_i64() else {
                return Err(format!("config 字段 {} 需要一个整数", field.key));
            };
            let n = n as f64;
            check_bounds(field, n)?;
        }
        ConfigType::Number => {
            let Some(n) = value.as_f64() else {
                return Err(format!("config 字段 {} 需要一个数字", field.key));
            };
            check_bounds(field, n)?;
        }
        ConfigType::Boolean => {
            if !value.is_boolean() {
                return Err(format!("config 字段 {} 需要一个布尔值", field.key));
            }
        }
        ConfigType::Enum => {
            let values = field.values.as_deref().unwrap_or(&[]);
            if field.multiple {
                let Some(arr) = value.as_array() else {
                    return Err(format!("config 枚举字段 {} 需要一个字符串数组", field.key));
                };
                if let Some(max) = field.max_items
                    && arr.len() > max
                {
                    return Err(format!(
                        "config 枚举字段 {} 最多 {} 项，收到 {}",
                        field.key,
                        max,
                        arr.len()
                    ));
                }
                for item in arr {
                    let Some(s) = item.as_str() else {
                        return Err(format!("config 枚举字段 {} 的数组含非字符串", field.key));
                    };
                    if !values.iter().any(|v| v == s) {
                        return Err(format!("config 枚举字段 {} 含未声明值：{}", field.key, s));
                    }
                }
            } else {
                let Some(s) = value.as_str() else {
                    return Err(format!("config 枚举字段 {} 需要一个字符串", field.key));
                };
                if !values.iter().any(|v| v == s) {
                    return Err(format!(
                        "config 枚举字段 {} 不在 values 里：{}",
                        field.key, s
                    ));
                }
            }
        }
        ConfigType::List => {
            let Some(arr) = value.as_array() else {
                return Err(format!("config 数组字段 {} 需要一个字符串数组", field.key));
            };
            if let Some(max) = field.max_items
                && arr.len() > max
            {
                return Err(format!(
                    "config 数组字段 {} 最多 {} 项，收到 {}",
                    field.key,
                    max,
                    arr.len()
                ));
            }
            for item in arr {
                let Some(s) = item.as_str() else {
                    return Err(format!("config 数组字段 {} 含非字符串", field.key));
                };
                if s.trim().is_empty() {
                    return Err(format!("config 数组字段 {} 含空项", field.key));
                }
            }
        }
    }
    Ok(())
}

/// 目的：可选字段的“空”形态——全空白 string、空 list、空多选 enum。
/// 约束：空值 = 未设置；保存时清掉覆盖，读取时回落缺省。秘密字段由隐秘通道处理，不走这里。
pub(crate) fn is_unset(field: &ConfigField, value: &Value) -> bool {
    if field.secret {
        return false;
    }
    match field.ty {
        ConfigType::String => value.as_str().is_some_and(|s| s.trim().is_empty()),
        ConfigType::List => value.as_array().is_some_and(|a| a.is_empty()),
        ConfigType::Enum if field.multiple => value.as_array().is_some_and(|a| a.is_empty()),
        _ => false,
    }
}

fn check_bounds(field: &ConfigField, n: f64) -> Result<(), String> {
    if let Some(lo) = field.min
        && n < lo
    {
        return Err(format!("config 字段 {} 小于下界 {}：{}", field.key, lo, n));
    }
    if let Some(hi) = field.max
        && n > hi
    {
        return Err(format!("config 字段 {} 大于上界 {}：{}", field.key, hi, n));
    }
    Ok(())
}

fn check_number_range(field: &ConfigField, value: &Value) -> Result<(), String> {
    let Some(n) = value.as_f64() else {
        return Ok(());
    };
    check_bounds(field, n)
}

/// 目的：URL 的最小校验（v1）：http/https、有主机、无空白。不引第三方 URL 解析器。
fn check_url(key: &str, s: &str) -> Result<(), String> {
    if s.chars().any(|c| c.is_whitespace()) {
        return Err(format!("config 字段 {} 的 URL 含空白", key));
    }
    let rest = s
        .strip_prefix("https://")
        .or_else(|| s.strip_prefix("http://"))
        .ok_or_else(|| format!("config 字段 {} 的 URL 必须以 http:// 或 https:// 开头", key))?;
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() {
        return Err(format!("config 字段 {} 的 URL 缺主机", key));
    }
    if s.len() > 2048 {
        return Err(format!("config 字段 {} 的 URL 太长（> 2048）", key));
    }
    Ok(())
}

/// 目的：把一份覆盖值合并到缺省值上并校验；未知字段与秘密字段一律拒收（保存路径）。
/// 参数：\`overrides\` = 只含用户要改的字段（可部分）。
pub fn merge_values(
    decl: &ConfigDecl,
    overrides: &BTreeMap<String, Value>,
) -> Result<BTreeMap<String, Value>, String> {
    let mut values = decl.default_values();
    for (key, value) in overrides {
        let Some(field) = decl.field(key) else {
            return Err(format!("config 没有声明字段：{}", key));
        };
        if field.secret {
            return Err(format!(
                "config 字段 {} 是秘密字段：不能写进 config.json",
                key
            ));
        }
        if is_unset(field, value) {
            continue;
        }
        check_value(field, value)?;
        values.insert(key.clone(), value.clone());
    }
    // 缺省值本身已在声明期校验过；这里只复核合并结果，防止声明与保存路径分叉。
    for (key, value) in &values {
        if let Some(field) = decl.field(key) {
            check_value(field, value)?;
        }
    }
    Ok(values)
}

/// 目的：只保留与缺省值不同的项——配置升级后缺省值能继续生效。
pub fn strip_defaults(
    decl: &ConfigDecl,
    values: &BTreeMap<String, Value>,
) -> BTreeMap<String, Value> {
    let defaults = decl.default_values();
    values
        .iter()
        .filter(|(k, v)| defaults.get(*k) != Some(*v))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// 目的：读入文件值（可含未知字段）时只取声明过的非秘密字段；不在这里判必填。
pub fn declared_values(
    decl: &ConfigDecl,
    raw: &BTreeMap<String, Value>,
) -> BTreeMap<String, Value> {
    let mut out = BTreeMap::new();
    for (key, value) in raw {
        if let Some(field) = decl.field(key)
            && !field.secret
        {
            out.insert(key.clone(), value.clone());
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn field(key: &str, ty: ConfigType) -> ConfigField {
        ConfigField {
            key: key.to_string(),
            label: key.to_string(),
            desc: String::new(),
            ty,
            required: false,
            default: None,
            secret: false,
            env: String::new(),
            min: None,
            max: None,
            max_items: None,
            validate: None,
            values: None,
            multiple: false,
            items: None,
            show_if: None,
        }
    }

    fn decl(fields: Vec<ConfigField>) -> ConfigDecl {
        ConfigDecl {
            version: 1,
            groups: vec![ConfigGroup {
                key: "g".to_string(),
                label: "组".to_string(),
                desc: String::new(),
                fields,
            }],
        }
    }

    #[test]
    fn config_accepts_enum_and_multi_enum() {
        let mut single = field("mode", ConfigType::Enum);
        single.values = Some(vec!["a".to_string(), "b".to_string()]);
        single.default = Some(json!("a"));
        let mut multi = field("tags", ConfigType::Enum);
        multi.values = Some(vec!["x".to_string(), "y".to_string()]);
        multi.multiple = true;
        multi.max_items = Some(3);
        check_config(&decl(vec![single, multi])).expect("合法");
    }

    #[test]
    fn config_rejects_secret_enum() {
        let mut f = field("token", ConfigType::Enum);
        f.secret = true;
        f.env = "TOKEN".to_string();
        f.values = Some(vec!["a".to_string()]);
        let err = check_config(&decl(vec![f])).unwrap_err();
        assert!(err.contains("秘密字段"), "{}", err);
    }

    #[test]
    fn config_rejects_duplicate_env() {
        let mut a = field("a", ConfigType::String);
        a.secret = true;
        a.env = "TOKEN".to_string();
        let mut b = field("b", ConfigType::String);
        b.secret = true;
        b.env = "TOKEN".to_string();
        let err = check_config(&decl(vec![a, b])).unwrap_err();
        assert!(err.contains("env 重复"), "{}", err);
    }

    #[test]
    fn config_rejects_show_if_cycle() {
        let mut a = field("a", ConfigType::String);
        a.show_if = Some(ShowIf {
            field: "b".to_string(),
            equals: json!("x"),
        });
        let mut b = field("b", ConfigType::String);
        b.show_if = Some(ShowIf {
            field: "a".to_string(),
            equals: json!("y"),
        });
        let err = check_config(&decl(vec![a, b])).unwrap_err();
        assert!(err.contains("成环"), "{}", err);
    }

    #[test]
    fn config_merges_defaults_and_rejects_secret_in_file() {
        let mut mode = field("mode", ConfigType::Enum);
        mode.values = Some(vec!["a".to_string(), "b".to_string()]);
        mode.default = Some(json!("a"));
        let mut token = field("token", ConfigType::String);
        token.secret = true;
        token.env = "TOKEN".to_string();
        let d = decl(vec![mode, token]);
        let merged = merge_values(&d, &BTreeMap::new()).expect("空覆盖");
        assert_eq!(merged.get("mode"), Some(&json!("a")));
        let mut bad = BTreeMap::new();
        bad.insert("token".to_string(), json!("x"));
        assert!(merge_values(&d, &bad).unwrap_err().contains("秘密字段"));
    }
}
