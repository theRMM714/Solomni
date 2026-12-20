//! 目的：会话形状的声明聚合——段表与会话类型表放在一处，跨表不变量只在这里。
//! 管：`SessionDecls`（两张表 + 装配期校验 + 按类型解析规格 / 标签 / 已知判定）。
//! 不管：单张表自己的形状与规则（`mechanism.rs` / `profile.rs`）；装载（`detail/yaml_decls.rs`）。
//! 联动：组合根装载它、装配期调 `validate`；`turn` / `session_ops` 经 `SessionDecls` 读它。

use super::mechanism::Loops;
use super::profile::{Profiles, ServiceSpec};

/// 目的：一份会话形状声明的全量：段与角色（`loops.yaml`）+ 会话类型（`profiles.yaml`）。
/// 约束：跨表的引用（类型的 loop 指向段）只在 `validate` 里判；单表规则留在各自的类型上。
#[derive(Debug, Clone)]
pub struct SessionDecls {
    /// 目的：段与角色表。
    loops: Loops,
    /// 目的：会话类型表。
    profiles: Profiles,
}

impl SessionDecls {
    /// 目的：把两张表合成一份声明（组合根的装载器造它）。
    pub fn new(loops: Loops, profiles: Profiles) -> SessionDecls {
        SessionDecls { loops, profiles }
    }

    /// 目的：段与角色表（授权策略按它取段的抑制与点头规则；不决定工具面）。
    pub fn loops(&self) -> &Loops {
        &self.loops
    }

    /// 目的：会话类型表（创建期查类型、视图里列类型）。
    pub fn profiles(&self) -> &Profiles {
        &self.profiles
    }

    /// 目的：装配期校验：两张表各自的规则加上跨表的引用。
    /// 返回：`Ok(())` 表示这份声明可以拿去装配。
    /// 错误：文案点名出问题的那一项与文件位置。
    pub fn validate(&self) -> Result<(), String> {
        self.loops.validate()?;
        self.profiles.validate(&self.loops)
    }

    /// 目的：把一个会话类型解析成落盘声明；没有这个类型返回 `None`。
    pub fn spec_of(&self, kind: &str) -> Option<ServiceSpec> {
        self.profiles.spec_of(kind, &self.loops)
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
    use crate::units::business::session_model::domain::mechanism::{Cast, Loop};
    use crate::units::business::session_model::domain::profile::Profile;

    fn loops() -> Loops {
        Loops {
            roles: vec!["member".to_string()],
            loops: vec![Loop {
                id: "work".to_string(),
                cast: vec![Cast {
                    role: "member".to_string(),
                    tools: Vec::new(),
                }],
                deny: Vec::new(),
                ask: Vec::new(),
            }],
        }
    }

    fn profiles() -> Profiles {
        Profiles {
            profiles: vec![Profile {
                id: "team".to_string(),
                name: "组队".to_string(),
                hint: String::new(),
                loop_id: "work".to_string(),
                auto: false,
                agent_visible: true,
                tools: Vec::new(),
            }],
        }
    }

    #[test]
    fn the_aggregate_checks_both_tables() {
        let d = SessionDecls::new(loops(), profiles());
        assert_eq!(d.validate(), Ok(()), "基准声明必须合法");
        assert_eq!(d.profiles().label_of("team"), "组队");
        assert!(d.known("team"));
        let spec = d.spec_of("team").expect("声明的类型");
        assert_eq!(spec.loop_id, "work");
        assert_eq!(spec.role, "member");
    }

    #[test]
    fn a_type_pointing_at_an_unknown_segment_is_refused() {
        let mut p = profiles();
        p.profiles[0].loop_id = "ghost".to_string();
        let err = SessionDecls::new(loops(), p).validate().unwrap_err();
        assert!(err.contains("静止段没声明：ghost"), "{}", err);
    }
}
