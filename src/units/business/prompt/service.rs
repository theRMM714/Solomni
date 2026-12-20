//! 目的：提示词册的入站面实现与装配入口。
//! 管：实现 api::Prompt；load 装载一次后只答不问；持有者全进程只有一处。
//! 不管：文件系统与 yaml 解析（在 detail/yaml_prompts.rs）；渲染细节（在 domain/prompt.rs）。
//! 联动：状态就是 domain 的 Prompts；组合根调用 load 得到 Arc<dyn Prompt> 交给 runtime。

use crate::units::business::prompt::api::{EnvFacts, Prompt, Segment, Vars};
use crate::units::business::prompt::domain::prompt::{Prompts, render};
use crate::units::business::prompt::ports::PromptSource;
use std::sync::Arc;

impl Prompt for Prompts {
    fn text(&self, seg: Segment) -> &str {
        self.core.segment(seg)
    }

    fn render(&self, seg: Segment, vars: Vars) -> String {
        render(self.core.segment(seg), vars)
            .expect("提示词渲染失败：变量缺失属于装配错误，须修复 prompts/ 或调用方")
    }

    fn mechanism(&self, kind: &str) -> String {
        self.core.mechanisms_for(kind)
    }

    fn env(&self, facts: EnvFacts<'_>, vars: Vars) -> String {
        render(&self.core.env_for(&facts), vars)
            .expect("提示词渲染失败：变量缺失属于装配错误，须修复 prompts/ 或调用方")
    }

    fn audit_texts(&self, kind: &str) -> Vec<(String, String)> {
        let core = &self.core;
        let mut out: Vec<(String, String)> = vec![
            ("agent.system".to_string(), core.agent.system.clone()),
            ("proxy.system".to_string(), core.proxy.system.clone()),
            (
                "tool_calling.envelope".to_string(),
                core.tool_calling_envelope.clone(),
            ),
            (
                "tool_calling.native".to_string(),
                core.tool_calling_native.clone(),
            ),
            (
                "tool_calling.shell_only".to_string(),
                core.tool_calling_shell_only.clone(),
            ),
        ];
        let mechanism = core.mechanisms_for(kind);
        if !mechanism.trim().is_empty() {
            out.push((format!("mechanism[{}]", kind), mechanism));
        }
        out
    }
}

/// 目的：组合根专用：装载册子（缺文件 / 缺键 = 装配错误，如实报错）。
pub fn load(source: &dyn PromptSource) -> Result<Arc<dyn Prompt>, String> {
    Ok(Arc::new(source.load()?))
}
