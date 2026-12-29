//! 目的：模块打包契约（`module.yaml`）与清单的纯逻辑。
//! 管：契约类型（`ModuleManifest` / `ToolDecl` / `ServiceDecl` / `SecretDecl`）、校验、`listing`。
//! 不管：参数声明的形状（在 `registry_model`）；目录遍历（在 `detail/`）；身份块渲染（归 `session`）；模型/供应商偏好（会话级决定）。
//! 联动：契约文档见 rules/specs/module.md；由 `detail/fs_modules.rs` 调校验、`api.rs` 对外重导出。

use crate::units::pure::registry_model::api::Param;
use serde::Deserialize;

use super::config::{ConfigDecl, ConfigField};

use std::collections::BTreeMap;
use std::path::PathBuf;

/// 目的：module.yaml —— 打包契约。模块对世界的全部自我介绍。
#[derive(Debug, Clone, Deserialize)]
pub struct ModuleManifest {
    pub id: String,
    /// 目的：模块版本（作者声明）：只做展示与 `--version`，**不参与**加载、依赖或兼容判定。
    ///   写法：字符串；不带引号的 `0.1.0` 与数字形的 `1.0` 都按字面收下（见 `de_version`）。
    ///   缺字段收成空串，由 `check_version` 报「没写 version」——「解析失败」与「内容不合规」各有稳定文案。
    #[serde(default, deserialize_with = "de_version")]
    pub version: String,
    pub brief: String,
    pub system: String,
    /// 目的：模块声明的**构建方法**（可选）：系统在**目标环境**里照它把产物编出来（见 MODULE_SPEC 的「构建」）。
    /// 约束：有这一段时 `command` 必填；构建是**系统动作**，不进 agent 的工具围栏。
    #[serde(default)]
    pub build: Option<BuildDecl>,
    /// 目的：作者默认的模块启用状态（缺省 true；用户覆盖落 `.home/modules.yaml`）。
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// 目的：运行能力声明：本模块的工具需要哪些运行包能力（如 python / node / bash / cc / gcc；能力名只允许小写字母、数字与 `- _ .`）。
    ///   只声明能力名，不写版本——版本由用户在会话的执行档位里定（见 units/business/workspace/domain/exec.rs 与 rules/specs/runtime.md）。
    #[serde(default)]
    pub runtimes: Vec<String>,
    /// 目的：外部工具表：工具名 → 该工具的声明（启动命令 + 可选的参数契约）。
    ///   内置工具名（read / write / grep）为保留名，模块不得占用（见 check_tools）。
    #[serde(default)]
    pub tools: BTreeMap<String, ToolDecl>,
    /// 目的：常驻服务表：服务名 → 该服务的声明（用哪个适配器 + 启动命令 + 是否默认启用）。
    ///   适配器名只在组合根注册表里匹配；核心不解释它的含义（见 check_services）。
    #[serde(default)]
    pub services: BTreeMap<String, ServiceDecl>,
    /// 目的：配置表单声明（可选）：分组、字段、类型、默认值与秘密字段标识。**只声明形状，永不声明值**
    ///   （见 check_config 与 MODULE_SPEC 的「配置」）。
    #[serde(default)]
    pub config: Option<ConfigDecl>,
    /// 目的：模块**要求**的权限面（可选）：它要在什么执行档里跑、要读哪些路径域、网络要不要断。
    ///   缺省 = 围栏档、只读自己的模块目录与私有沙箱、网络随会话；声明只会**如实说明要求**，
    ///   不会收窄基线（见 check_permissions 与 MODULE_SPEC 的「权限」）。
    #[serde(default)]
    pub permissions: Option<Permissions>,
}

/// 目的：一个常驻服务：模块作者声明「用哪个适配器拉起它、怎么启动、默认开不开」。
///   协议语义全在适配器里（units/business/residents）；这里只有文本声明，没有执行。
#[derive(Debug, Clone, Deserialize)]
#[allow(dead_code)] // 字段由 residents / 呈现层 / 适配器读取；本单元只做声明形态与语法校验
pub struct ServiceDecl {
    /// 目的：组合根注册的适配器名（核心只做注册表匹配，未知 = 拒收并列出可用名）。
    pub adapter: String,
    /// 目的：启动命令（相对模块根写；工作目录 = 该模块的根目录）。
    pub command: String,
    /// 目的：给模型/用户看的一句话说明（可选）。
    #[serde(default)]
    pub desc: String,
    /// 目的：是否默认启用（缺省 false：没经用户同意不起外部常驻进程）。
    #[serde(default)]
    pub enabled: bool,
    /// 目的：只给该适配器读的私有配置（核心不解释、不校验；键值都是字符串）。
    #[serde(default)]
    pub options: BTreeMap<String, String>,
    /// 目的：服务的静态操作声明（服务名下的操作名 → 说明 / 参数）：未就绪也进工具面。
    /// 约束：就绪后以适配器发现的真实操作为准；声明与实装的差异由实际回执说明。
    #[serde(default)]
    pub operations: BTreeMap<String, OperationDecl>,
}

/// 目的：一个常驻服务预先声明的操作（名字即所在映射的键）：说明与可选参数契约。
/// 约束：未启动的服务也用它进工具面——工具面只表示有这样一个工具，调用是否成功由回执说明。
#[derive(Debug, Clone, Deserialize, Default)]
pub struct OperationDecl {
    /// 目的：给模型看的一句操作说明。
    #[serde(default)]
    pub desc: String,
    /// 目的：参数契约（JSON Schema 原样）；省略 = 不声明参数形状。
    #[serde(default)]
    pub parameters: Option<serde_json::Value>,
}

/// 目的：一个模块工具：模块作者声明「怎么启动它」以及「它吃什么参数」。
///   参数契约**可选**：不写就照旧不校验、也不写进提示词；写了就由核心按它校验，并把说明写进系统提示。
#[derive(Debug, Clone, Deserialize)]
pub struct ToolDecl {
    /// 目的：启动命令（相对模块根写，例如 python tools/x.py）；工作目录 = 该模块的根目录。
    pub command: String,
    /// 目的：给模型看的一句话说明（可选）。
    #[serde(default)]
    pub desc: String,
    /// 目的：参数契约（可选）：参数名 → 声明。
    #[serde(default)]
    pub params: Option<BTreeMap<String, Param>>,
    /// 目的：这个工具**可并发执行**（缺省 false = 独占串行）：只读、无副作用的工具才该声明 true，
    ///   同一回复里的多个可并发调用会真的并发跑（结果仍按调用顺序回填）。
    #[serde(default)]
    pub parallel: bool,
}

/// 目的：版本号既收字符串也收 YAML 的数字标量（`1.0` 会被 YAML 解析成浮点）：统一成字面文本。
/// 约束：这里只归一化写法，不做语义判断——版本策略由作者自己定（见 check_version）。
fn de_version<'de, D>(d: D) -> Result<String, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct Text;
    impl serde::de::Visitor<'_> for Text {
        type Value = String;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("字符串或数字形式的版本号")
        }
        fn visit_str<E: serde::de::Error>(self, v: &str) -> Result<String, E> {
            Ok(v.to_string())
        }
        fn visit_string<E: serde::de::Error>(self, v: String) -> Result<String, E> {
            Ok(v)
        }
        fn visit_i64<E: serde::de::Error>(self, v: i64) -> Result<String, E> {
            Ok(v.to_string())
        }
        fn visit_u64<E: serde::de::Error>(self, v: u64) -> Result<String, E> {
            Ok(v.to_string())
        }
        fn visit_f64<E: serde::de::Error>(self, v: f64) -> Result<String, E> {
            Ok(format!("{}", v))
        }
    }
    d.deserialize_any(Text)
}

/// 目的：模块 id 的保留名校验：模块 id 是动作 id 的前缀（`module.<模块>.<工具>`），
///    不能与产品命令词或名字表 `modules` 块的占位词同形。大小写不敏感（Windows 文件系统如此）。
pub fn check_module_id(id: &str, reserved: &[String]) -> Result<(), String> {
    if reserved.iter().any(|r| r.eq_ignore_ascii_case(id)) {
        return Err(format!(
            "模块 id '{}' 是保留名（它已经是产品命令词或动作 id 前缀）：换一个名字",
            id
        ));
    }
    Ok(())
}

/// 目的：版本号的校验：必填、非空、不含空白与控制字符（不做 semver 判定）。
pub fn check_version(m: &ModuleManifest) -> Result<(), String> {
    if m.version.trim().is_empty() {
        return Err("module.yaml 没写 version（模块版本，如 0.1.0）".to_string());
    }
    if m.version
        .chars()
        .any(|c| c.is_whitespace() || c.is_control())
    {
        return Err(format!("version 里有空白或控制字符：{:?}", m.version));
    }
    Ok(())
}

/// 目的：运行能力声明的校验（纯逻辑；扫描模块时由适配层调用）：非法或重复 = 拒收并说明原因，不纠正。
pub fn check_runtimes(m: &ModuleManifest) -> Result<(), String> {
    let mut seen: Vec<&String> = Vec::new();
    for c in &m.runtimes {
        if !crate::units::pure::registry_model::api::valid_capability(c) {
            return Err(format!(
                "runtimes 里的能力名不合法：{}（只允许小写字母、数字、- _ .，且以字母或数字开头）",
                c
            ));
        }
        if seen.contains(&c) {
            return Err(format!("runtimes 里重复声明了：{}", c));
        }
        seen.push(c);
    }
    Ok(())
}

/// 目的：外部工具表的校验（纯逻辑；扫描模块时由适配层调用）：**保留名由调用方给**
///   （工具名空间归工具单元，清单主人不反向依赖它——见 rules/architecture/boundaries.md 的「三分法」）。
pub fn check_tools(m: &ModuleManifest, reserved: &[String]) -> Result<(), String> {
    for (name, decl) in &m.tools {
        if reserved.iter().any(|r| r == name) {
            return Err(format!(
                "tools 里的 {} 是内置工具名（保留名），模块不得占用",
                name
            ));
        }
        if decl.command.trim().is_empty() {
            return Err(format!("tools 里的 {} 没写 command（启动命令）", name));
        }
    }
    Ok(())
}

/// 目的：模块声明的权限面（`module.yaml` 的 `permissions:` 段）——作者如实说明"我要什么"。
/// 约束：这里只有文本声明，没有执行；解释与执行在 `tools`（围栏派生）与 `agentloop`（执行档）。
#[derive(Debug, Clone, Default, Deserialize, serde::Serialize, PartialEq, Eq)]
pub struct Permissions {
    /// 目的：执行档：`fenced`（缺省，经会话围栏）/ `full`（不受围栏限制、宿主同权限）。
    /// 约束：`full` 与 `fs` / `net` **互斥**——full 之下这两项没有意义（见 check_permissions）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run: Option<String>,
    /// 目的：文件路径域要求（`run: full` 时不得出现）。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fs: Option<FsPerms>,
    /// 目的：网络档：`session`（缺省，随会话）/ `off`（断网）：只能收窄，不能放开。
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub net: Option<String>,
}

/// 目的：模块声明的文件路径域要求——`read` / `write` 各是一组域名。
#[derive(Debug, Clone, Default, Deserialize, serde::Serialize, PartialEq, Eq)]
pub struct FsPerms {
    /// 目的：要读的域：`module`（自己的模块目录，基线）/ `agent`（自己的私有沙箱，基线）/
    ///   `workspace`（本工作共享区——只读；基线不可达，声明才授）。
    #[serde(default)]
    pub read: Vec<String>,
    /// 目的：要写的域：`agent`（私有沙箱，基线）/ `module`（自己的模块私有区，基线）。
    ///   约束：`workspace` 写一律拒收——共享区永不进围栏授予（提交走 work_commit）。
    #[serde(default)]
    pub write: Vec<String>,
}

/// 目的：允许的执行档（`permissions.run`）。
pub const RUN_MODES: [&str; 2] = ["fenced", "full"];
/// 目的：允许的读域（`permissions.fs.read`）。
pub const FS_READ_DOMAINS: [&str; 3] = ["module", "agent", "workspace"];
/// 目的：允许的写域（`permissions.fs.write`）；`workspace` 不在其中。
pub const FS_WRITE_DOMAINS: [&str; 2] = ["agent", "module"];
/// 目的：允许的网络档（`permissions.net`）。
pub const NET_MODES: [&str; 2] = ["session", "off"];

impl Permissions {
    /// 目的：这个模块要求在宿主权限下跑（`run: full`）：不进围栏、不写容器 SID。
    /// 约束：只在 `check_permissions` 通过后才有意义；未声明视为 `fenced`。
    pub fn runs_full(&self) -> bool {
        self.run.as_deref() == Some("full")
    }

    /// 目的：这个模块要求读共享区（`fs.read` 含 `workspace`）：围栏据此多一条只读授予。
    /// 约束：`run: full` 与 `fs` 互斥，所以它为真时一定走在围栏档里。
    pub fn reads_workspace(&self) -> bool {
        self.fs
            .as_ref()
            .map(|f| f.read.iter().any(|d| d == "workspace"))
            .unwrap_or(false)
    }

    /// 目的：这个模块要求断网（`net: off`）：只能收窄会话的网络档。
    pub fn net_off(&self) -> bool {
        self.net.as_deref() == Some("off")
    }

    /// 目的：给界面与模型看的一句话：没声明任何超出基线的要求时给空串（不打扰）。
    pub fn brief(&self) -> String {
        let mut out: Vec<String> = Vec::new();
        if self.runs_full() {
            out.push("宿主权限（run: full，不经围栏）".to_string());
        }
        if let Some(f) = &self.fs
            && f.read.iter().any(|d| d == "workspace")
        {
            out.push("读共享区（只读）".to_string());
        }
        if self.net_off() {
            out.push("断网".to_string());
        }
        out.join("；")
    }
}

/// 目的：常驻服务表的校验（纯逻辑；扫描模块时由适配层调用）：**只校验语法**。
///   适配器名是否存在由 `residents` 在使用时按注册表判——模块子业务不认识适配器。
pub fn check_services(m: &ModuleManifest) -> Result<(), String> {
    for (name, decl) in &m.services {
        if name.trim().is_empty() {
            return Err("services 里的服务名为空".to_string());
        }
        if decl.adapter.trim().is_empty() {
            return Err(format!(
                "services 里的 {} 没写 adapter（用哪个适配器）",
                name
            ));
        }
        if decl.command.trim().is_empty() {
            return Err(format!("services 里的 {} 没写 command（启动命令）", name));
        }
        for (op, decl) in &decl.operations {
            if op.trim().is_empty() {
                return Err(format!("服务 {} 的 operations 里有空操作名", name));
            }
            if decl.desc.trim().is_empty() {
                return Err(format!(
                    "服务 {} 的操作 {} 没写 desc（给模型看的说明）",
                    name, op
                ));
            }
        }
    }
    Ok(())
}

/// 目的：权限面声明的校验（纯逻辑；扫描模块时由适配层调用）：词表、互斥与"服务必须如实声明宿主权限"。
/// 约束：这里只判声明自洽；能不能满足由执行侧按声明解释——虚拟机档给不了宿主权限时拒收那次调用，
///   不会静默按围栏跑（见 agentloop 的模块工具派发）。
pub fn check_permissions(m: &ModuleManifest) -> Result<(), String> {
    let Some(p) = &m.permissions else {
        if !m.services.is_empty() {
            return Err(format!(
                "模块 {} 声明了常驻服务，必须在 permissions.run 写 full：服务进程以宿主权限运行，不能靠缺省蒙过去（见 MODULE_SPEC 的「权限」）",
                m.id
            ));
        }
        return Ok(());
    };
    if let Some(run) = &p.run
        && !RUN_MODES.contains(&run.as_str())
    {
        return Err(format!(
            "permissions.run 只认 fenced / full（fenced = 经会话围栏，full = 宿主同权限），收到：{}",
            run
        ));
    }
    // run: full 之下 fs / net 没有意义：宿主权限不受围栏授予约束，网络也没有机制可收。
    if p.runs_full() {
        if p.fs.is_some() {
            return Err(
                "permissions.run: full 之下不能声明 fs：宿主权限不受路径域约束；要路径域就留在 fenced"
                    .to_string(),
            );
        }
        if p.net.is_some() {
            return Err(
                "permissions.run: full 之下不能声明 net：宿主权限的进程没有可收的网络边界；要断网就留在 fenced"
                    .to_string(),
            );
        }
    } else {
        if let Some(fs) = &p.fs {
            check_domains(
                &fs.read,
                &FS_READ_DOMAINS,
                "permissions.fs.read",
                &[
                    "module = 自己的模块目录（基线）",
                    "agent = 自己的私有沙箱（基线）",
                    "workspace = 本工作共享区（只读；声明才授）",
                ],
            )?;
            // 写共享区要先单独判：它不在词表里，但值得给出"为什么不行、该怎么办"，而不是一条干巴巴的"不合法"。
            if fs.write.iter().any(|d| d == "workspace") {
                return Err(
                    "permissions.fs.write 不能写 workspace：共享区永不进围栏授予，写共享区走 work_commit；请改成 agent 或 module"
                        .to_string(),
                );
            }
            check_domains(
                &fs.write,
                &FS_WRITE_DOMAINS,
                "permissions.fs.write",
                &[
                    "agent = 自己的私有沙箱（基线）",
                    "module = 自己的模块私有区（基线）",
                ],
            )?;
        }
        if let Some(net) = &p.net
            && !NET_MODES.contains(&net.as_str())
        {
            return Err(format!(
                "permissions.net 只认 session / off（session = 随会话，off = 断网，只能收窄），收到：{}",
                net
            ));
        }
    }
    // 常驻服务本来就是宿主权限（residents 固定 unfenced）：声明必须如实写出来，界面与信任卡片才有东西可显示。
    if !m.services.is_empty() && !p.runs_full() {
        return Err(format!(
            "模块 {} 声明了常驻服务，permissions.run 必须是 full：服务进程以宿主权限运行，写成 fenced 会让声明与事实不符（见 MODULE_SPEC 的「权限」）",
            m.id
        ));
    }
    Ok(())
}

/// 目的：一组域名的校验：每个都必须在词表里、且不重复；报错时把允许值与各自含义列全。
fn check_domains(
    got: &[String],
    allowed: &[&str],
    field: &str,
    meanings: &[&str],
) -> Result<(), String> {
    let mut seen: Vec<&String> = Vec::new();
    for d in got {
        if !allowed.contains(&d.as_str()) {
            return Err(format!(
                "{} 里的 {} 不合法；只认：{}",
                field,
                d,
                meanings.join("、")
            ));
        }
        if seen.contains(&d) {
            return Err(format!("{} 里重复声明了：{}", field, d));
        }
        seen.push(d);
    }
    Ok(())
}

/// 目的：配置声明的校验（纯逻辑；扫描模块时由适配层调用）：没有 config 段就是没有配置。
pub fn check_config(m: &ModuleManifest) -> Result<(), String> {
    match &m.config {
        Some(decl) => super::config::check_config(decl),
        None => Ok(()),
    }
}

impl ModuleManifest {
    /// 目的：按声明顺序遍历配置字段（没有 config 段 = 空）。
    pub fn config_fields(&self) -> impl Iterator<Item = &ConfigField> {
        self.config.iter().flat_map(|c| c.fields())
    }

    /// 目的：按声明顺序遍历秘密字段（值由 `secrets` 单元按模块注入）。
    pub fn secret_fields(&self) -> impl Iterator<Item = &ConfigField> {
        self.config.iter().flat_map(|c| c.secret_fields())
    }
}

/// 目的：一个已发现的模块 = 源码文件夹 + 清单 + 私有区。
#[derive(Debug, Clone)]
pub struct Module {
    pub manifest: ModuleManifest,
    /// 目的：源码根（`modules/<id>`，随包只读内容）。
    pub root: PathBuf,
    /// 目的：私有区（`data/modules/<id>/userdata`，模块进程的 HOME）。
    /// 约束：`Some` = 现在可用；`None` = 建不出来（只读挂载、权限不足），策略层据此不派它；形状归 `content` 的 `area`。
    pub private: Option<PathBuf>,
    /// 目的：是否随产品包发布（编译期名单，见 `domain/trust.rs`）。
    /// 约束：随包模块不需要用户确认；第三方模块要按版本确认后才进入可用的 `modules`。
    pub bundled: bool,
}

/// 目的：工具命令的首个 token 若是**模块内的产物入口**（相对路径）就给出它；裸名与绝对路径给 None。
/// 参数：command = 模块声明的启动命令（工作目录 = 模块根）。
/// 约束：约定"模块内的产物用相对路径写"（如 `build/indexer`）——裸名走 PATH / 运行能力，绝对路径不在模块目录里找。
pub fn local_entry(command: &str) -> Option<&str> {
    let first = command.split_whitespace().next()?;
    let looks_like_path = first.contains('/') || first.contains('\\');
    let absolute = first.starts_with('/') || first.starts_with('\\') || first.contains(":\\");
    if looks_like_path && !absolute {
        Some(first)
    } else {
        None
    }
}

/// 目的：一个**相对路径入口**在目标系统上可能落成的文件名——按"壳怎么解析它"给候选。
/// 参数：entry = 清单里声明的相对入口（如 `build/indexer`）；os = 目标系统（`std::env::consts::OS`）。
/// 返回：按顺序的候选：先字面那个；Windows 的 cmd 会按 PATHEXT 补 `.exe` / `.cmd` / `.bat` / `.com`。
/// 约束：这里只给"可能的名字"，能不能跑仍由调用方拿文件系统事实去验；unix 没有扩展名解析，只有字面一个。
pub fn entry_candidates(entry: &str, os: &str) -> Vec<String> {
    let mut out = vec![entry.to_string()];
    if os == "windows" {
        for ext in [".exe", ".cmd", ".bat", ".com"] {
            out.push(format!("{}{}", entry, ext));
        }
    }
    out
}

/// 目的：模块声明的构建方法（`build:` 段）——系统在目标环境里跑 `command`，把产物编进模块目录。
#[derive(Debug, Clone, Deserialize, serde::Serialize, PartialEq, Eq)]
pub struct BuildDecl {
    /// 目的：构建命令（cwd = 模块根；产物应落在模块目录里，例如 `build/indexer`）。
    pub command: String,
    /// 目的：构建期要的能力名（工具链，如 `cc` / `rustc`；同一套能力词汇，格式同 `runtimes`）。
    #[serde(default)]
    pub needs: Vec<String>,
    /// 目的：构建期要不要出站网络（缺省 false；要下载依赖的构建显式声明）。
    #[serde(default)]
    pub net: bool,
}

/// 目的：构建声明的校验（纯逻辑；扫描模块时由适配层调用）：命令必填、能力名合法且不重复。
pub fn check_build(m: &ModuleManifest) -> Result<(), String> {
    let Some(b) = &m.build else {
        return Ok(());
    };
    if b.command.trim().is_empty() {
        return Err("build 段没写 command（构建命令）".to_string());
    }
    let mut seen: Vec<&String> = Vec::new();
    for c in &b.needs {
        if !crate::units::pure::registry_model::api::valid_capability(c) {
            return Err(format!(
                "build.needs 里的能力名不合法：{}（只允许小写字母、数字、- _ .，且以字母或数字开头）",
                c
            ));
        }
        if seen.contains(&c) {
            return Err(format!("build.needs 里重复声明了：{}", c));
        }
        seen.push(c);
    }
    Ok(())
}

/// 目的：扫描结果：合法模块 + 拒收原因（校验，不是挑选——如实呈现）。
pub struct Roster {
    /// 目的：可以使用（随包，或第三方且这一版已被用户信任）的模块。
    pub modules: Vec<Module>,
    /// 目的：发现了、契约也合法，但用户还没确认信任这一版的第三方模块；不给 agent 与工具面看见。
    pub pending: Vec<Module>,
    pub rejected: Vec<String>,
}

/// 目的：布尔字段的作者默认（缺省 true）。
fn default_true() -> bool {
    true
}
