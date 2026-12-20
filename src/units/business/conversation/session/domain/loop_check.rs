//! 目的：段与角色声明同系统工具总表的自洽断言——它是装配期与测试门禁的唯一判据。
//! 管：`problems`（角色 / 段 / 参与者位 / 工具面四者的自洽检查）。
//! 不管：角色与段声明本身（在 `session_model/domain/mechanism.rs`）；工具总表（在 `tools`）；工具面怎么合成（在 `assemble`）。
//! 联动：`main.rs` 装配期调它把启动失败挡在最前面；测试门禁按它判角色与动作表是否同步（经会话单元的 `api::loop_problems`）。

use crate::units::business::session_model::api::{EXEC, FS_READ, FS_WRITE, Loops, SHARED_WRITE};
use crate::units::business::tools::api::ToolBook;

/// 目的：段与参与者声明的自洽检查，空 = 一切正常。
/// 约束：每条都是机械断言（由装配期与测试门禁消费）——参与者 id 全局唯一；段 id 唯一、参与者位不为空、参与者位引用的参与者都在册；段抑制的能力组必须是认识的那四个；参与者位声明的每个机制动作都在总表里。
pub fn problems(loops: &Loops, book: &ToolBook) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen: Vec<&str> = Vec::new();
    for r in &loops.roles {
        if seen.contains(&r.as_str()) {
            out.push(format!("参与者 id 重复：{}", r));
        }
        seen.push(r);
    }
    let mut lids: Vec<&str> = Vec::new();
    for l in &loops.loops {
        if lids.contains(&l.id.as_str()) {
            out.push(format!("流程段 id 重复：{}", l.id));
        }
        lids.push(&l.id);
        if l.cast.is_empty() {
            out.push(format!("流程段 {} 一个参与者位都没声明", l.id));
        }
        for c in &l.cast {
            if loops.role(&c.role).is_none() {
                out.push(format!("流程段 {} 引用了不在册的参与者：{}", l.id, c.role));
            }
            for id in &c.tools {
                if !book.contains_key(id) {
                    out.push(format!(
                        "流程段 {} 的参与者位 {} 引用了不存在的系统工具：{}",
                        l.id, c.role, id
                    ));
                }
            }
        }
        for id in &l.ask {
            if !book.contains_key(id) {
                out.push(format!(
                    "流程段 {} 要用户点头的动作在总表里没有：{}",
                    l.id, id
                ));
            }
        }
        for ability in &l.deny {
            if !matches!(ability.as_str(), FS_READ | FS_WRITE | EXEC | SHARED_WRITE) {
                out.push(format!(
                    "流程段 {} 抑制了一个不认识的能力组：{}",
                    l.id, ability
                ));
            }
        }
    }
    out
}
