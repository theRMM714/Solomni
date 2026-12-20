//! 目的：会话类型表——一个会话类型坐一段静止段；装配期的规则校验在这里。
//! 管：`Profiles` / `Profile` / `ServiceSpec` 的形状与校验（段在册、agent 能建哪些）；
//!   会话创建时把选中的类型**解析成** `ServiceSpec` 落进 meta，装配只看那份声明。
//! 不管：yaml 解析（在 `detail/yaml_decls.rs`）；段与角色的声明（在 `domain/mechanism.rs`）；跨表聚合（在 `domain/decls.rs`）；会话装配（在 `turn` 的重建里）。
//! 联动：组合根装载并在装配期调用 `validate`；创建期按类型表校验名单。

use serde::{Deserialize, Serialize};

use crate::units::business::session_model::domain::mechanism::Loops;

/// 目的：产品自带的单机类型 id（一个 agent、没有流程）。
/// 约束：只有产品自带的会话类型表与测试知道它——代码按声明分支，不按 id 分支。
#[cfg(test)]
pub const SINGLE: &str = "single";
/// 目的：产品自带的代理类型 id（核心代理在该会话里工作，可以建子会话）。
/// 约束：只有产品自带的会话类型表与测试知道它——代码按声明分支，不按 id 分支。
#[cfg(test)]
pub const PROXY: &str = "proxy";
/// 目的：核心代理会话坐的段（代理式会话没有流程，坐它唯一的角色 proxy）。
/// 约束：产品自带类型表里的代理项声明它；代码按声明里的 `auto` 判定，不认这个名字。
#[cfg(test)]
pub const PROXY_LOOP: &str = "proxy";
/// 目的：一条会话落盘的**解析后声明**：哪一类会话、这一回合坐在哪一段的哪个角色。
/// 约束：装配只看这份声明（不按类型名分岔）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceSpec {
    /// 目的：会话类型 id（命令与落盘用；表里的预设 id，如 single / proxy）。
    pub kind: String,
    /// 目的：会话类型的显示名（界面渲染用，如 单机 / 代理）。
    #[serde(default)]
    pub name: String,
    /// 目的：这一回合所在段的 id（会话按类型声明的静止段）。
    #[serde(default)]
    pub loop_id: String,
    /// 目的：这一回合坐的**角色** id（由段的参与者位解析出来，如 solo / proxy）。
    #[serde(default)]
    pub role: String,
    /// 目的：整块交给核心代理（没有名单、没有本次需求，核心在该会话里工作并自己决定做什么）。
    /// 约束：由会话类型声明，不按类型 id 或机制名判定。
    #[serde(default)]
    pub auto: bool,
    /// 目的：这条会话的模式固定工具组（创建时从 Profile.tools 快照）。
    /// 约束：整场不变；不因回合、角色或就绪状态增删。
    #[serde(default)]
    pub tools: Vec<String>,
    /// 目的：创建者（例如 multi-node 编排工具）在创建这条会话时注入的协议工具。
    /// 约束：创建时定稿；与模式固定工具组一起进工具面，整场不变。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub injected_tools: Vec<String>,
}

impl ServiceSpec {
    /// 目的：造一条没有流程的声明（单 agent 会话；子会话也用它）。
    #[cfg(test)]
    pub fn plain(kind: &str, name: &str, role_id: &str) -> ServiceSpec {
        ServiceSpec {
            kind: kind.to_string(),
            name: name.to_string(),
            loop_id: String::new(),
            role: role_id.to_string(),
            auto: false,
            tools: Vec::new(),
            injected_tools: Vec::new(),
        }
    }

    /// 目的：这条会话是不是代理式（整块交给核心：没有流程、没有名单）。
    pub fn is_proxy_spec(&self) -> bool {
        self.auto
    }
}

/// 目的：一个会话类型：它坐的静止段、显示名、能不能由 agent 建与固定工具组。
#[derive(Debug, Clone, Deserialize)]
pub struct Profile {
    /// 目的：会话类型 id（命令与落盘用，如 single / proxy）。
    pub id: String,
    /// 目的：显示名（界面渲染用，如 单机 / 代理）。
    #[serde(default)]
    pub name: String,
    /// 目的：给界面的一句说明（选类型时显示这句差别；空 = 不额外解释）。
    #[serde(default)]
    pub hint: String,
    /// 目的：静止段 id（yaml 键 `loop`）。
    #[serde(default, rename = "loop")]
    pub loop_id: String,
    /// 目的：整块交给核心代理的类型（没有名单、没有需求；核心在该会话里自己决定做什么）。
    #[serde(default)]
    pub auto: bool,
    /// 目的：这个类型能不能由 **agent** 建（`create_session` 的 kind 可选它）。
    /// 约束：默认 false——没标 = 只有人经呈现层能建；人的入口不受它限制。
    #[serde(default)]
    pub agent_visible: bool,
    /// 目的：这个会话模式固定的核心工具组（单机 / 代理各自不同）。
    /// 约束：只列命令目录里的工具 id；创建时快照进 ServiceSpec.tools，改这里不影响已建会话。
    #[serde(default)]
    pub tools: Vec<String>,
}

/// 目的：会话类型总表（`systools/profiles.yaml` 的顶层形状）。
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Profiles {
    /// 目的：全部会话类型。
    pub profiles: Vec<Profile>,
}

impl Profiles {
    /// 目的：把一个类型解析成落盘声明；没有这个类型返回 `None`。
    pub fn spec_of(&self, kind: &str, loops: &Loops) -> Option<ServiceSpec> {
        self.profiles
            .iter()
            .find(|p| p.id == kind)
            .map(|p| ServiceSpec {
                kind: p.id.clone(),
                name: self.label_of(&p.id),
                role: loops
                    .of(&p.loop_id)
                    .and_then(|l| l.cast.first())
                    .map(|c| c.role.clone())
                    .unwrap_or_default(),
                loop_id: p.loop_id.clone(),
                auto: p.auto,
                tools: p.tools.clone(),
                injected_tools: Vec::new(),
            })
    }

    /// 目的：显示名（界面要按预设名字渲染；找不到这个类型就退回 id）。
    pub fn label_of(&self, kind: &str) -> String {
        self.profiles
            .iter()
            .find(|p| p.id == kind)
            .map(|p| {
                if p.name.trim().is_empty() {
                    p.id.clone()
                } else {
                    p.name.clone()
                }
            })
            .unwrap_or_else(|| kind.to_string())
    }

    /// 目的：这个类型是不是表里的一个预设。
    #[cfg(test)]
    pub fn known(&self, kind: &str) -> bool {
        self.profiles.iter().any(|p| p.id == kind)
    }

    /// 目的：装配期校验：类型 id 唯一且无空白、每类都声明了在册的段。
    /// 返回：`Ok(())` 表示这张表可以拿去装配。
    /// 错误：文案点名 `systools/profiles.yaml` 与出问题的那一项。
    pub fn validate(&self, loops: &Loops) -> Result<(), String> {
        if self.profiles.is_empty() {
            return Err("会话类型表是空的（systools/profiles.yaml）".to_string());
        }
        let mut seen: Vec<&str> = Vec::new();
        for p in &self.profiles {
            if seen.contains(&p.id.as_str()) {
                return Err(format!("会话类型重复：{}（systools/profiles.yaml）", p.id));
            }
            if p.id.trim().is_empty() {
                return Err("会话类型的 id 是空的（systools/profiles.yaml）".to_string());
            }
            if p.id.chars().any(|c| c.is_whitespace()) {
                return Err(format!(
                    "会话类型 id 不能含空白：{}（systools/profiles.yaml）",
                    p.id
                ));
            }
            seen.push(&p.id);
            if p.loop_id.trim().is_empty() {
                return Err(format!(
                    "会话类型 {} 没有声明静止段（systools/profiles.yaml）",
                    p.id
                ));
            }
            if loops.of(&p.loop_id).is_none() {
                return Err(format!(
                    "会话类型 {} 的静止段没声明：{}（systools/profiles.yaml）",
                    p.id, p.loop_id
                ));
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::business::session_model::domain::mechanism::{Cast, Loop};

    fn cast(role_id: &str) -> Cast {
        Cast {
            role: role_id.to_string(),
            tools: Vec::new(),
        }
    }

    fn loops() -> Loops {
        Loops {
            roles: vec!["proxy".to_string(), "solo".to_string()],
            loops: vec![
                Loop {
                    id: "standard".to_string(),
                    cast: vec![cast("solo")],
                    deny: Vec::new(),
                    ask: Vec::new(),
                },
                Loop {
                    id: "proxy".to_string(),
                    cast: vec![cast("proxy")],
                    deny: Vec::new(),
                    ask: Vec::new(),
                },
            ],
        }
    }

    fn base() -> (Loops, Profiles) {
        let profiles = Profiles {
            profiles: vec![
                Profile {
                    id: SINGLE.to_string(),
                    name: "单机".to_string(),
                    hint: "一个 agent 直接干活。".to_string(),
                    loop_id: "standard".to_string(),
                    auto: false,
                    agent_visible: true,
                    tools: Vec::new(),
                },
                Profile {
                    id: PROXY.to_string(),
                    name: "代理".to_string(),
                    hint: "决定权交给核心。".to_string(),
                    loop_id: PROXY_LOOP.to_string(),
                    auto: true,
                    agent_visible: false,
                    tools: Vec::new(),
                },
            ],
        };
        (loops(), profiles)
    }

    #[test]
    fn the_shape_it_documents_validates() {
        let (loops, p) = base();
        assert_eq!(p.validate(&loops), Ok(()), "基准表必须合法");
        let ids: Vec<String> = p.profiles.iter().map(|x| x.id.clone()).collect();
        assert_eq!(ids, vec![SINGLE, PROXY]);
        let single = p.spec_of(SINGLE, &loops).expect("单机");
        assert_eq!(single.loop_id, "standard");
        assert_eq!(single.role, "solo");
        let proxy = p.spec_of(PROXY, &loops).expect("代理");
        assert_eq!(proxy.loop_id, "proxy");
        assert_eq!(proxy.role, "proxy");
        assert!(
            p.spec_of("临时", &loops).is_none(),
            "没声明的类型解析不出声明"
        );
    }

    #[test]
    fn a_type_id_must_be_unique_and_not_empty() {
        let (loops, mut p) = base();
        p.profiles[0].id = "  ".to_string();
        assert!(
            p.validate(&loops)
                .unwrap_err()
                .contains("会话类型的 id 是空的")
        );

        let (loops, mut p) = base();
        p.profiles[0].id = "单 机".to_string();
        assert!(p.validate(&loops).unwrap_err().contains("不能含空白"));

        let (loops, mut p) = base();
        p.profiles[1].id = SINGLE.to_string();
        assert!(p.validate(&loops).unwrap_err().contains("会话类型重复"));
    }

    #[test]
    fn a_type_needs_a_declared_standing_loop() {
        let (loops, mut p) = base();
        p.profiles[0].loop_id.clear();
        assert!(p.validate(&loops).unwrap_err().contains("没有声明静止段"));

        let (loops, mut p) = base();
        p.profiles[0].loop_id = "ghost".to_string();
        assert!(
            p.validate(&loops)
                .unwrap_err()
                .contains("静止段没声明：ghost")
        );
    }

    #[test]
    fn only_the_types_marked_visible_are_open_to_agents() {
        let (_, p) = base();
        let ids: Vec<&str> = p
            .profiles
            .iter()
            .filter(|x| x.agent_visible)
            .map(|x| x.id.as_str())
            .collect();
        assert_eq!(ids, vec![SINGLE]);
        assert!(p.known(PROXY), "不可见不等于不存在");
    }

    #[test]
    fn an_empty_table_is_an_assembly_error() {
        let err = Profiles {
            profiles: Vec::new(),
        }
        .validate(&loops())
        .unwrap_err();
        assert!(err.contains("会话类型表是空的"), "{}", err);
    }
}
