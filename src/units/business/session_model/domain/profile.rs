//! 目的：会话类型表——每种会话类型的声明与解析后的 `ServiceSpec`。
//! 管：`Profiles` / `Profile` / `ServiceSpec` 的形状与校验（类型 id 与 agent 可见性）；
//!   会话创建时把选中的类型**解析成** `ServiceSpec` 落进 meta，装配只看那份声明。
//! 不管：yaml 解析（在 `detail/yaml_decls.rs`）；声明聚合（在 `domain/decls.rs`）；会话装配（在 `turn` 的重建里）。
//! 联动：组合根装载并在装配期调用 `validate`；创建期按类型表校验名单。

use serde::{Deserialize, Serialize};

/// 目的：产品自带的单机类型 id（一个 agent、没有流程）。
/// 约束：只有产品自带的会话类型表与测试知道它——代码按声明分支，不按 id 分支。
#[cfg(test)]
pub const SINGLE: &str = "single";
/// 目的：产品自带的代理类型 id（核心代理在该会话里工作，可以建子会话）。
/// 约束：只有产品自带的会话类型表与测试知道它——代码按声明分支，不按 id 分支。
#[cfg(test)]
pub const PROXY: &str = "proxy";
/// 目的：一条会话落盘的**解析后声明**：哪一类会话、整块是否交给核心代理。
/// 约束：装配只看这份声明（不按类型名分岔）。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceSpec {
    /// 目的：会话类型 id（命令与落盘用；表里的预设 id，如 single / proxy）。
    pub kind: String,
    /// 目的：会话类型的显示名（界面渲染用，如 单机 / 代理）。
    #[serde(default)]
    pub name: String,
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
    /// 目的：造一条普通会话声明（单 agent 会话；子会话也用它）。
    #[cfg(test)]
    pub fn plain(kind: &str, name: &str) -> ServiceSpec {
        ServiceSpec {
            kind: kind.to_string(),
            name: name.to_string(),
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

/// 目的：一个会话类型：显示名、能不能由 agent 建与固定工具组。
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
    pub fn spec_of(&self, kind: &str) -> Option<ServiceSpec> {
        self.profiles
            .iter()
            .find(|p| p.id == kind)
            .map(|p| ServiceSpec {
                kind: p.id.clone(),
                name: self.label_of(&p.id),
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

    /// 目的：装配期校验：类型 id 唯一且无空白。
    /// 返回：`Ok(())` 表示这张表可以拿去装配。
    /// 错误：文案点名 `systools/profiles.yaml` 与出问题的那一项。
    pub fn validate(&self) -> Result<(), String> {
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
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base() -> Profiles {
        Profiles {
            profiles: vec![
                Profile {
                    id: SINGLE.to_string(),
                    name: "单机".to_string(),
                    hint: "一个 agent 直接干活。".to_string(),
                    auto: false,
                    agent_visible: true,
                    tools: Vec::new(),
                },
                Profile {
                    id: PROXY.to_string(),
                    name: "代理".to_string(),
                    hint: "决定权交给核心。".to_string(),
                    auto: true,
                    agent_visible: false,
                    tools: Vec::new(),
                },
            ],
        }
    }

    #[test]
    fn the_shape_it_documents_validates() {
        let p = base();
        assert_eq!(p.validate(), Ok(()), "基准表必须合法");
        let ids: Vec<String> = p.profiles.iter().map(|x| x.id.clone()).collect();
        assert_eq!(ids, vec![SINGLE, PROXY]);
        let single = p.spec_of(SINGLE).expect("单机");
        assert!(!single.auto, "单机不交给核心");
        let proxy = p.spec_of(PROXY).expect("代理");
        assert!(proxy.auto, "代理整块交给核心");
        assert!(p.spec_of("临时").is_none(), "没声明的类型解析不出声明");
    }

    #[test]
    fn a_type_id_must_be_unique_and_not_empty() {
        let mut p = base();
        p.profiles[0].id = "  ".to_string();
        assert!(p.validate().unwrap_err().contains("会话类型的 id 是空的"));

        let mut p = base();
        p.profiles[0].id = "单 机".to_string();
        assert!(p.validate().unwrap_err().contains("不能含空白"));

        let mut p = base();
        p.profiles[1].id = SINGLE.to_string();
        assert!(p.validate().unwrap_err().contains("会话类型重复"));
    }

    #[test]
    fn only_the_types_marked_visible_are_open_to_agents() {
        let p = base();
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
        .validate()
        .unwrap_err();
        assert!(err.contains("会话类型表是空的"), "{}", err);
    }
}
