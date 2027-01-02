//! 目的：一次模型调用的通道参数与思考档——流式与预算取值、思考片段、树上可用思考档与按根设置。
//! 管：思考档视图、`set_thinking`；`llm_opts` / `llm_opts_for` / 思考片段转调 turn（判据只有一处）。
//! 不管：通道本身（llm 能力）、会话配置落盘（`config.rs`）。
//! 联动：api 层的设置接口改思考档；调用参数与会话档位的判据在 `turn::api`。
//!   本方法族只碰 registry / history / running / sessions 这四个字段。

use super::*;
use crate::units::business::conversation::session::api::{subtree_of, work_root};

impl SessionOpsService {
    /// 目的：这条工作里思考档位要作用到哪些模型（每个 agent 的模型；没有 agent 的会话用核心默认）。
    /// 约束：去重；核心内部编排不跟会话档，因此在有 agent 名单的工作里不额外塞核心模型。
    pub(crate) fn thinking_models_in_tree(
        &self,
        registry: &dyn Registry,
        root: &str,
    ) -> Vec<String> {
        let core = registry.core_model();
        let mut out: Vec<String> = Vec::new();
        let push = |m: String, out: &mut Vec<String>| {
            if !m.is_empty() && !out.contains(&m) {
                out.push(m);
            }
        };
        for sid in subtree_of(self.history.as_ref(), root) {
            let Ok(meta) = self.history.meta(&sid) else {
                continue;
            };
            if meta.agents.is_empty() {
                if let Some(c) = &core {
                    push(c.clone(), &mut out);
                }
            } else {
                for a in &meta.agents {
                    if let Some(id) = a.model.clone().or_else(|| core.clone()) {
                        push(id, &mut out);
                    }
                }
            }
        }
        out
    }

    /// 目的：一条工作的思考强度视图：当前选择 + 这组模型共同的默认档 + 只列已映射的档。
    /// 约束：可选 = 所有相关模型都登记了该档；没有统一默认时由前端保留一个「跟随默认」状态项。
    pub(crate) fn thinking_view_for_root(
        &self,
        registry: &dyn Registry,
        root: &str,
    ) -> ThinkingView {
        let level = self
            .history
            .meta(root)
            .ok()
            .and_then(|m| m.thinking.clone());
        let models = self.thinking_models_in_tree(registry, root);
        self.thinking_view_from(registry, level, models)
    }

    /// 目的：从已加载的共享快照取同一棵工作树的思考强度视图（不逐个重读 meta）。
    pub(crate) fn thinking_view_for_root_snapshot(
        &self,
        registry: &dyn Registry,
        root: &str,
        snapshot: &crate::units::business::session_model::api::HistorySnapshot,
    ) -> ThinkingView {
        let level = snapshot.meta(root).and_then(|m| m.thinking.clone());
        let core = registry.core_model();
        let mut models: Vec<String> = Vec::new();
        let push = |m: String, out: &mut Vec<String>| {
            if !m.is_empty() && !out.contains(&m) {
                out.push(m);
            }
        };
        for sid in super::snapshot_subtree(snapshot, root) {
            let Some(meta) = snapshot.meta(&sid) else {
                continue;
            };
            if meta.agents.is_empty() {
                if let Some(c) = &core {
                    push(c.clone(), &mut models);
                }
            } else {
                for a in &meta.agents {
                    if let Some(id) = a.model.clone().or_else(|| core.clone()) {
                        push(id, &mut models);
                    }
                }
            }
        }
        self.thinking_view_from(registry, level, models)
    }

    fn thinking_view_from(
        &self,
        registry: &dyn Registry,
        level: Option<String>,
        models: Vec<String>,
    ) -> ThinkingView {
        let catalog = &registry.app().thinking.levels;
        let views = registry.model_views();
        let defaults: Vec<Option<String>> = models
            .iter()
            .map(|m| {
                views
                    .iter()
                    .find(|v| v.id.as_str() == m.as_str())
                    .and_then(|v| v.thinking.default.clone())
            })
            .collect();
        // 共同默认：所有模型都设了同一个默认档才成立；否则没有可替用户选中的单一档。
        let default_level = defaults.first().cloned().flatten().filter(|first| {
            defaults
                .iter()
                .all(|d| d.as_deref() == Some(first.as_str()))
        });
        let mut options = Vec::new();
        if !models.is_empty() {
            for l in catalog {
                if models
                    .iter()
                    .all(|m| registry.thinking_supports(Some(m), &l.id))
                {
                    options.push(OptionView {
                        id: l.id.clone(),
                        label: l.id.clone(),
                    });
                }
            }
        }
        let label = match level.as_deref().or(default_level.as_deref()) {
            Some(l) => l.to_string(),
            None if defaults.iter().any(|d| d.is_some()) => "各模型默认".to_string(),
            None => "未设置".to_string(),
        };
        let current_ok = match &level {
            Some(l) => models
                .iter()
                .all(|m| registry.thinking_supports(Some(m), l)),
            None => true,
        };
        let note = if models.is_empty() {
            "登记处还没有可用模型：先登记供应商与模型".to_string()
        } else if !current_ok {
            "当前档位有模型没登记：下一次生成会如实报错；改模型登记或在状态栏换一档".to_string()
        } else if options.is_empty() {
            "这组模型没有共同登记的思考档：先到「模型登记」补映射".to_string()
        } else if level.is_none() && default_level.is_none() && defaults.iter().any(|d| d.is_some())
        {
            "各模型的默认思考档不同：切换后整棵工作树共用一个档".to_string()
        } else {
            String::new()
        };
        ThinkingView {
            level,
            default_level,
            label,
            options,
            note,
        }
    }

    /// 目的：切换这条工作的思考强度：写在工作根 meta 上，整棵子树共享。
    /// 约束：整棵 work tree 有会话在生成时拒绝；档位不在目录里、或任一相关模型没登记该档 = 拒绝并列出原因。
    pub(crate) fn set_thinking(
        &mut self,
        turn: &mut Turn,
        registry: &dyn Registry,
        sid: &str,
        level: &str,
    ) -> Result<(), String> {
        let level = level.trim();
        let root = work_root(self.history.as_ref(), sid)?;
        for s in subtree_of(self.history.as_ref(), &root) {
            if turn.is_running(&s) {
                return Err(Turn::running_refusal(&s));
            }
        }
        if !level.is_empty() {
            let catalog = &registry.app().thinking.levels;
            if !catalog.iter().any(|l| l.id == level) {
                return Err(format!(
                    "思考档位 {} 不在全局目录里（现有：{}）",
                    level,
                    catalog
                        .iter()
                        .map(|l| l.id.as_str())
                        .collect::<Vec<_>>()
                        .join(" / ")
                ));
            }
            let missing: Vec<String> = self
                .thinking_models_in_tree(registry, &root)
                .into_iter()
                .filter(|m| !registry.thinking_supports(Some(m), level))
                .collect();
            if !missing.is_empty() {
                return Err(format!(
                    "这些模型没有登记思考档位 {}：{}；先到「模型登记」补映射",
                    level,
                    missing.join("、")
                ));
            }
        }
        let mut meta = self.history.meta(&root)?;
        meta.thinking = if level.is_empty() {
            None
        } else {
            Some(level.to_string())
        };
        self.history.save_meta(&meta)?;
        self.record_config(turn, &root, &meta);
        // 内存里的会话按旧参数装着：整棵丢掉，下一次访问按新档位从转录重建。
        for s in subtree_of(self.history.as_ref(), &root) {
            turn.take(&s);
        }
        Ok(())
    }

    /// 目的：改这条工作的**约定文档名单**：写在工作根 meta 上，整棵子树共享。
    /// 约束：名单是**意图**，真正生效在回合边界的收敛（`AgentSession::plan_context_docs`）——新加的等下一
    ///   个回合注入（盘上没有就这回合什么都不做，之后写出来会自动补上）；去掉的只是**停止跟踪**，已注入
    ///   的正文仍是转录事实，要连正文一起撤掉只能回档。校验与创建期同一把尺子（`validate_context_list`）；
    ///   整棵 work tree 有会话在生成时拒绝；改完丢掉内存会话，下一次访问按新名单从转录重建——
    ///   名单是落盘事实，回放与实时必须产出同一条请求。
    pub(crate) fn set_context_docs(
        &mut self,
        turn: &mut Turn,
        sid: &str,
        docs: &[String],
    ) -> Result<(), String> {
        let root = work_root(self.history.as_ref(), sid)?;
        for s in subtree_of(self.history.as_ref(), &root) {
            if turn.is_running(&s) {
                return Err(Turn::running_refusal(&s));
            }
        }
        let mut meta = self.history.meta(&root)?;
        crate::units::business::catalog::registry::api::validate_context_list(docs)?;
        if meta.context_docs == docs {
            return Ok(());
        }
        meta.context_docs = docs.to_vec();
        self.history.save_meta(&meta)?;
        self.record_config(turn, &root, &meta);
        for s in subtree_of(self.history.as_ref(), &root) {
            turn.take(&s);
        }
        Ok(())
    }
}
