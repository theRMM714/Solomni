//! 目的：命令 handler 的注册契约——已解析的命令声明对上一份可执行的实现，固定登记、只读分发。
//! 管：`Outcome`（调用完成后前端的去向）与 `HandlerRegistry<C, A>`（按命令 id 查 handler）。
//! 不管：各命令的业务语义、解析与校验（在 `op`）、上下文类型（由组合根给）、打印与终端 I/O。
//! 联动：业务单元向注册表交 handler 闭包；呈现层持有上下文，完成解析后只按 `Op::id` 查表调用。

use crate::op::Op;
use serde_json::Value;
use std::collections::BTreeMap;

/// 目的：一条命令跑完后前端该做什么。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// 目的：跑完了，退出码给命令行；TUI 只把它当一行输出。
    Done(i32),
    /// 目的：转入 Web 转录中心（端口）。
    Web(u16),
    /// 目的：退出（只在转录中心里出现）。
    Exit,
}

type Handler<C, A> = Box<dyn Fn(&C, &A, &Op, &Value) -> Outcome + Send + Sync>;

/// 目的：handler 的固定注册表：按规范命令 id 查找，首次绑定后只读；重词或空词由 `bind` 当场拒绝。
pub struct HandlerRegistry<C, A: ?Sized = ()> {
    handlers: BTreeMap<String, Handler<C, A>>,
}

impl<C, A: ?Sized> Default for HandlerRegistry<C, A> {
    fn default() -> Self {
        Self::new()
    }
}

impl<C, A: ?Sized> HandlerRegistry<C, A> {
    /// 目的：建立空注册表；由组合根在服务就绪后显式绑定 handler。
    pub fn new() -> Self {
        HandlerRegistry {
            handlers: BTreeMap::new(),
        }
    }

    /// 目的：绑定一条命令的 handler；空 id 或重复绑定立即报错，不悄悄覆盖。
    pub fn bind<F>(&mut self, id: impl Into<String>, run: F) -> Result<(), String>
    where
        F: Fn(&C, &A, &Op, &Value) -> Outcome + Send + Sync + 'static,
    {
        let id = id.into();
        if id.trim().is_empty() {
            return Err("handler 没有命令 id".to_string());
        }
        if self.handlers.contains_key(&id) {
            return Err(format!("命令 {} 的 handler 重复注册", id));
        }
        self.handlers.insert(id, Box::new(run));
        Ok(())
    }

    /// 目的：这条命令是不是有显式 handler（用于用通用动作 handler 补空缺时不覆盖专门实现）。
    pub fn contains(&self, id: &str) -> bool {
        self.handlers.contains_key(id)
    }

    /// 目的：按 `Op` 的规范 id 查 handler；参数已由调用方按同一条声明校验过。
    pub fn dispatch(&self, ctx: &C, aux: &A, op: &Op, args: &Value) -> Option<Outcome> {
        self.handlers.get(&op.id).map(|run| run(ctx, aux, op, args))
    }

    /// 目的：已绑定的命令 id（按字典序）——诊断与覆盖门禁读它。
    pub fn ids(&self) -> Vec<&str> {
        self.handlers.keys().map(String::as_str).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn op(id: &str) -> Op {
        Op {
            id: id.to_string(),
            aliases: Vec::new(),
            group: String::new(),
            brief: String::new(),
            phase: crate::commands::Phase::Core,
            executor: crate::op::Executor::Core,
            boundary: crate::commands::Boundary::InProcess,
            confirm: false,
            cli: Vec::new(),
            human: true,
            agent: false,
            engine: false,
            visibility: "user".to_string(),
            runtime: crate::Runtime::None,
            schema: crate::schema::ToolSchema {
                desc: String::new(),
                params: None,
                parallel: false,
            },
            json: None,
        }
    }

    #[test]
    fn bound_handler_runs_by_canonical_id() {
        let mut registry: HandlerRegistry<i32> = HandlerRegistry::new();
        registry
            .bind("demo", |ctx, _aux, op, args| {
                Outcome::Done(*ctx + args["n"].as_i64().unwrap_or(0) as i32 + op.id.len() as i32)
            })
            .unwrap();
        let args = serde_json::json!({ "n": 2 });
        assert_eq!(
            registry.dispatch(&1, &(), &op("demo"), &args),
            Some(Outcome::Done(7))
        );
        assert_eq!(registry.dispatch(&1, &(), &op("unknown"), &args), None);
        assert!(registry.contains("demo"));
        assert_eq!(registry.ids(), vec!["demo"]);
    }

    #[test]
    fn duplicate_or_empty_bindings_are_refused() {
        let mut registry: HandlerRegistry<()> = HandlerRegistry::new();
        registry
            .bind("same", |_, _, _, _| Outcome::Done(0))
            .unwrap();
        assert!(registry.bind("same", |_, _, _, _| Outcome::Exit).is_err());
        assert!(registry.bind(" ", |_, _, _, _| Outcome::Exit).is_err());
    }
}
