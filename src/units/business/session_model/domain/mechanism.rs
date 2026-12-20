//! 目的：静止段与参与者的形状——段（loop）、参与者名单、按 id 取值，以及表自身的装配期规则。
//! 管：`Cast` / `Loop` / `Loops` 的形状与 `validate`（参与者 id 唯一、参与者位在册、抑制的能力组是认识的那四个）。
//! 不管：哪些段挂到哪个会话类型（在 `profile.rs`）；段与工具总表的比对（在 `conversation::session` 的 `loop_check`）；yaml 解析（在 `detail/yaml_decls.rs`）。
//! 联动：`systools/loops.yaml` 是唯一声明处；组合根装载进 `SessionDecls`，装配期调 `validate`。

use serde::Deserialize;

use super::tools::{EXEC, FS_READ, FS_WRITE, SHARED_WRITE};

/// 目的：一段里的一个参与者位：谁、这一段发它哪些机制动作。
#[derive(Debug, Clone, Deserialize)]
pub struct Cast {
    /// 目的：参与者 id（必须在 `roles` 里）。
    pub role: String,
    /// 目的：这一段发给它的机制动作 id（系统工具总表里的名字）。
    #[serde(default)]
    pub tools: Vec<String>,
}

/// 目的：一个静止身份（没有流程的会话坐在这里）：谁在里面、抑制哪些能力组、哪些动作要用户点头。
#[derive(Debug, Clone, Deserialize)]
pub struct Loop {
    /// 目的：段 id（会话类型表的 `loop` 引用它）。
    pub id: String,
    /// 目的：参与者位（顺序有意义：第一个是这一席的成员身份）。
    #[serde(default)]
    pub cast: Vec<Cast>,
    /// 目的：这一段抑制的能力组（`fs-read` / `fs-write` / `exec` / `shared-write`）。
    #[serde(default)]
    pub deny: Vec<String>,
    /// 目的：这一段里要用户点头的机制动作 id。
    #[serde(default)]
    pub ask: Vec<String>,
}

/// 目的：段与参与者的总表（`systools/loops.yaml` 的顶层形状）。
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Loops {
    /// 目的：全部参与者 id（只回答“谁在册”；提示词与工具不挂在这里）。
    #[serde(default)]
    pub roles: Vec<String>,
    /// 目的：全部段。
    #[serde(default)]
    pub loops: Vec<Loop>,
}

impl Loops {
    /// 目的：按 id 取一段（段表很小，线性查）。
    pub fn of(&self, id: &str) -> Option<&Loop> {
        self.loops.iter().find(|l| l.id == id)
    }

    /// 目的：按 id 取参与者（只回 id，不判它有没有提示词）。
    pub fn role(&self, id: &str) -> Option<&str> {
        self.roles
            .iter()
            .find(|r| r.as_str() == id)
            .map(|r| r.as_str())
    }

    /// 目的：这一段里某个参与者的参与者位。
    pub fn cast_of(&self, loop_id: &str, role: &str) -> Option<&Cast> {
        self.of(loop_id)
            .and_then(|l| l.cast.iter().find(|c| c.role == role))
    }

    /// 目的：装配期校验：参与者 id 非空且唯一；段 id 非空且唯一、参与者位非空且都引用在册参与者、抑制的能力组是认识的那四个。
    /// 返回：`Ok(())` 表示这张表可以拿去装配。
    /// 错误：文案点名 `systools/loops.yaml` 与出问题的那一项。
    pub fn validate(&self) -> Result<(), String> {
        let mut seen: Vec<&str> = Vec::new();
        for r in &self.roles {
            if r.trim().is_empty() {
                return Err("参与者的 id 是空的（systools/loops.yaml）".to_string());
            }
            if seen.contains(&r.as_str()) {
                return Err(format!("参与者 id 重复：{}（systools/loops.yaml）", r));
            }
            seen.push(r);
        }
        let mut lids: Vec<&str> = Vec::new();
        for l in &self.loops {
            if l.id.trim().is_empty() {
                return Err("段 id 是空的（systools/loops.yaml）".to_string());
            }
            if lids.contains(&l.id.as_str()) {
                return Err(format!("段 id 重复：{}（systools/loops.yaml）", l.id));
            }
            lids.push(&l.id);
            if l.cast.is_empty() {
                return Err(format!(
                    "段 {} 一个参与者位都没声明（systools/loops.yaml）",
                    l.id
                ));
            }
            for c in &l.cast {
                if self.role(&c.role).is_none() {
                    return Err(format!(
                        "段 {} 引用了不在册的参与者：{}（systools/loops.yaml）",
                        l.id, c.role
                    ));
                }
            }
            for ability in &l.deny {
                if !matches!(ability.as_str(), FS_READ | FS_WRITE | EXEC | SHARED_WRITE) {
                    return Err(format!(
                        "段 {} 抑制了一个不认识的能力组：{}（systools/loops.yaml）",
                        l.id, ability
                    ));
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cast(role: &str) -> Cast {
        Cast {
            role: role.to_string(),
            tools: Vec::new(),
        }
    }

    fn table(loops: Vec<Loop>) -> Loops {
        Loops {
            roles: vec!["member".to_string()],
            loops,
        }
    }

    fn seg(id: &str, cast: Vec<Cast>) -> Loop {
        Loop {
            id: id.to_string(),
            cast,
            deny: Vec::new(),
            ask: Vec::new(),
        }
    }

    #[test]
    fn a_segment_needs_at_least_one_participant() {
        let bad = table(vec![seg("stand", Vec::new())]);
        assert!(bad.validate().unwrap_err().contains("一个参与者位都没声明"));
        assert_eq!(
            table(vec![seg("stand", vec![cast("member")])]).validate(),
            Ok(())
        );
    }

    #[test]
    fn an_unknown_ability_group_is_refused() {
        let mut bad = table(vec![seg("stand", vec![cast("member")])]);
        bad.loops[0].deny.push("fs-everything".to_string());
        assert!(bad.validate().unwrap_err().contains("不认识的能力组"));
    }

    #[test]
    fn a_cast_must_name_a_listed_participant() {
        let bad = table(vec![seg("stand", vec![cast("ghost")])]);
        assert!(bad.validate().unwrap_err().contains("不在册的参与者"));
    }
}
