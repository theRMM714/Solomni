//! 目的：流程段与参与者的形状——段（loop）、参与者名单、按 id 取值，以及表自身的装配期规则；参与者只登记 id（提示词按顶层键进册子 `prompts/`，核心操作由需求方自带提示词，不占参与者）。
//! 管：`Cast` / `Loop` / `Loops` 的形状与 `validate`（参与者 id 唯一、参与者位在册、流程段至少一个参与者位、静止段恰好一个、抑制的能力组是认识的那四个）。
//! 不管：哪些段串进哪个会话类型（在 `profile.rs`）；段与工具总表的比对（在 `conversation::session` 的 `loop_check`）；yaml 解析（在 `detail/yaml_decls.rs`）。
//! 联动：`systools/loops.yaml` 是唯一声明处；组合根装载进 `SessionDecls`，装配期调 `validate`。

use serde::Deserialize;

use super::artifact::Kind;
use super::tools::{EXEC, FS_READ, FS_WRITE, SHARED_WRITE};

/// 目的：一段里的一个参与者位：谁、至少几个、这一段发它哪些机制动作。
#[derive(Debug, Clone, Deserialize)]
pub struct Cast {
    /// 目的：参与者 id（必须在 `roles` 里）。
    pub role: String,
    /// 目的：这一段要几个这样的人（成员角色按它算最少人数）。
    #[serde(default)]
    pub min: usize,
    /// 目的：这一段发给它的机制动作 id（系统工具总表里的名字）。
    #[serde(default)]
    pub tools: Vec<String>,
}

/// 目的：一段流程或一个静止身份：谁在里面、跑在哪个实现上、认哪类产物、抑制哪些能力组。
#[derive(Debug, Clone, Deserialize)]
pub struct Loop {
    /// 目的：段 id（会话类型表的 `flows` / `loop` 引用它）。
    pub id: String,
    /// 目的：流程实现名；`None` = 静止段（没有流程的会话坐它）。
    #[serde(default)]
    pub builder: Option<String>,
    /// 目的：参与者位（顺序有意义：第一个是派节点时的成员身份）。
    #[serde(default)]
    pub cast: Vec<Cast>,
    /// 目的：这一段抑制的能力组（`fs-read` / `fs-write` / `exec` / `shared-write`）。
    #[serde(default)]
    pub deny: Vec<String>,
    /// 目的：这一段里要用户点头的机制动作 id。
    #[serde(default)]
    pub ask: Vec<String>,
    /// 目的：这一段吃哪类上游产物。
    #[serde(default)]
    pub accepts: Vec<Kind>,
    /// 目的：这一段产出哪类产物；`None` = 不产出（交付由流程自己收尾）。
    #[serde(default)]
    pub produces: Option<Kind>,
}

/// 目的：流程段与参与者的总表（`systools/loops.yaml` 的顶层形状）。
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

    /// 目的：全部**流程段**的 id（按声明顺序）：报错文案里列"已注册的流程"用。
    pub fn flow_ids(&self) -> Vec<&str> {
        self.loops
            .iter()
            .filter(|l| l.builder.is_some())
            .map(|l| l.id.as_str())
            .collect()
    }

    /// 目的：段声明的流程实现名是否都在组合根登记过（"声明写得出、跑不起来"的装配期检查）。
    /// 参数：builders = 组合根登记的实现名。
    /// 返回：每个对不上的段一条说明（空 = 都对得上）。
    pub fn builder_problems(&self, builders: &[&str]) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for l in &self.loops {
            let Some(b) = l.builder.as_deref() else {
                continue;
            };
            if !builders.contains(&b) {
                out.push(format!(
                    "流程段 {} 声明的实现没注册：{}（systools/loops.yaml）",
                    l.id, b
                ));
            }
        }
        out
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

    /// 目的：全部参与者位交过的机制动作**并集**（按段序、位序、位内顺序去重）——声明面用它。
    /// 约束：工具声明不随参与者位变化才守得住请求体的稳定前缀；这一席调不调得动由放行面与
    ///    授权层判（`agentloop::domain::policy`），不由在不在场判。
    pub fn mechanism_ids(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for seg in &self.loops {
            for cast in &seg.cast {
                for id in &cast.tools {
                    if !out.iter().any(|have| have == id) {
                        out.push(id.clone());
                    }
                }
            }
        }
        out
    }

    /// 目的：一段里第一个参与者位（派节点时子会话按它取身份；静止段就是它唯一的身份）。
    pub fn member_role(&self, loop_id: &str) -> Option<&str> {
        self.of(loop_id)
            .and_then(|l| l.cast.first())
            .map(|c| c.role.as_str())
    }

    /// 目的：这一段开跑至少要几个人（所有参与者位的 `min` 之和）。
    pub fn min_members(&self, loop_id: &str) -> usize {
        self.of(loop_id)
            .map(|l| l.cast.iter().map(|c| c.min).sum())
            .unwrap_or(0)
    }

    /// 目的：装配期校验：参与者 id 非空且唯一；段 id 非空且唯一、参与者位非空且都引用在册参与者、流程段至少一个参与者位、静止段恰好一个、抑制的能力组是认识的那四个。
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
                return Err("流程段的 id 是空的（systools/loops.yaml）".to_string());
            }
            if lids.contains(&l.id.as_str()) {
                return Err(format!("流程段 id 重复：{}（systools/loops.yaml）", l.id));
            }
            lids.push(&l.id);
            if l.cast.is_empty() {
                return Err(format!(
                    "流程段 {} 一个参与者位都没声明（systools/loops.yaml）",
                    l.id
                ));
            }
            if l.builder.is_none() && l.cast.len() != 1 {
                return Err(format!(
                    "静止段 {} 只能有一个参与者位（它是没有流程的会话的静止身份；systools/loops.yaml）",
                    l.id
                ));
            }
            for c in &l.cast {
                if self.role(&c.role).is_none() {
                    return Err(format!(
                        "流程段 {} 引用了不在册的参与者：{}（systools/loops.yaml）",
                        l.id, c.role
                    ));
                }
            }
            for ability in &l.deny {
                if !matches!(ability.as_str(), FS_READ | FS_WRITE | EXEC | SHARED_WRITE) {
                    return Err(format!(
                        "流程段 {} 抑制了一个不认识的能力组：{}（systools/loops.yaml）",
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

    fn roles() -> Vec<String> {
        vec!["member".to_string(), "other".to_string()]
    }

    fn seg(id: &str, builder: Option<&str>, cast: Vec<Cast>) -> Loop {
        Loop {
            id: id.to_string(),
            builder: builder.map(|b| b.to_string()),
            cast,
            deny: Vec::new(),
            ask: Vec::new(),
            accepts: Vec::new(),
            produces: None,
        }
    }

    fn cast(role: &str, min: usize) -> Cast {
        Cast {
            role: role.to_string(),
            min,
            tools: Vec::new(),
        }
    }

    fn table(loops: Vec<Loop>) -> Loops {
        Loops {
            roles: roles(),
            loops,
        }
    }

    #[test]
    fn a_flow_segment_needs_at_least_one_participant() {
        let bad = table(vec![seg("flow", Some("flow"), Vec::new())]);
        let err = bad.validate().unwrap_err();
        assert!(err.contains("一个参与者位都没声明"), "{}", err);

        let ok = table(vec![seg("flow", Some("flow"), vec![cast("member", 2)])]);
        assert_eq!(ok.validate(), Ok(()));
    }

    #[test]
    fn a_standing_segment_holds_exactly_one_role() {
        let bad = table(vec![seg(
            "stand",
            None,
            vec![cast("member", 0), cast("other", 0)],
        )]);
        let err = bad.validate().unwrap_err();
        assert!(err.contains("只能有一个参与者位"), "{}", err);

        let ok = table(vec![seg("stand", None, vec![cast("member", 0)])]);
        assert_eq!(ok.validate(), Ok(()));
    }

    #[test]
    fn an_unknown_ability_group_is_refused() {
        let mut bad = table(vec![seg("stand", None, vec![cast("member", 0)])]);
        bad.loops[0].deny.push("fs-everything".to_string());
        let err = bad.validate().unwrap_err();
        assert!(err.contains("不认识的能力组"), "{}", err);
    }

    #[test]
    fn a_cast_must_name_a_listed_participant() {
        let bad = table(vec![seg("stand", None, vec![cast("ghost", 0)])]);
        let err = bad.validate().unwrap_err();
        assert!(err.contains("不在册的参与者"), "{}", err);
    }
}
