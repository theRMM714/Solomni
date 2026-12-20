//! 目的：会话类型声明的聚合——装载、校验与按类型解析规格只在这里。
//! 管：`SessionDecls`（会话类型表 + 装配期校验 + 按类型解析规格 / 标签 / 已知判定）。
//! 不管：表单自身的形状与规则（`profile.rs`）；装载（`detail/yaml_decls.rs`）。
//! 联动：组合根装载它、装配期调 `validate`；`turn` / `session_ops` 经 `SessionDecls` 读它。

use super::profile::{Profiles, ServiceSpec};

/// 目的：一份会话类型声明。
#[derive(Debug, Clone)]
pub struct SessionDecls {
    /// 目的：会话类型表。
    profiles: Profiles,
}

impl SessionDecls {
    /// 目的：把类型表装成声明（组合根的装载器造它）。
    pub fn new(profiles: Profiles) -> SessionDecls {
        SessionDecls { profiles }
    }

    /// 目的：会话类型表（创建期查类型、视图里列类型）。
    pub fn profiles(&self) -> &Profiles {
        &self.profiles
    }

    /// 目的：装配期校验会话类型表自身的规则。
    /// 返回：`Ok(())` 表示这份声明可以拿去装配。
    /// 错误：文案点名出问题的那一项与文件位置。
    pub fn validate(&self) -> Result<(), String> {
        self.profiles.validate()
    }

    /// 目的：把一个会话类型解析成落盘声明；没有这个类型返回 `None`。
    pub fn spec_of(&self, kind: &str) -> Option<ServiceSpec> {
        self.profiles.spec_of(kind)
    }

    /// 目的：这个类型是不是表里的一个预设。
    #[cfg(test)]
    pub fn known(&self, kind: &str) -> bool {
        self.profiles.known(kind)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::units::business::session_model::domain::profile::Profile;

    fn profiles() -> Profiles {
        Profiles {
            profiles: vec![Profile {
                id: "team".to_string(),
                name: "组队".to_string(),
                hint: String::new(),
                auto: false,
                agent_visible: true,
                tools: Vec::new(),
            }],
        }
    }

    #[test]
    fn the_aggregate_checks_the_table() {
        let d = SessionDecls::new(profiles());
        assert_eq!(d.validate(), Ok(()), "基准声明必须合法");
        assert_eq!(d.profiles().label_of("team"), "组队");
        assert!(d.known("team"));
        let spec = d.spec_of("team").expect("声明的类型");
        assert_eq!(spec.kind, "team");
    }
}
