//! 目的：模型目录适配器——OpenAI 兼容 GET {base_url}/models（实现 ports::ModelCatalog）。
//! 管：发现模型列表；端点补全与回落；响应形状校验；错误脱敏。
//! 不管：模型登记与持久化（在 registry）；端点候选逻辑（在 endpoint）。
//! 联动：实现 ports::ModelCatalog；由 detail.rs 重导出 HttpModelCatalog 供组合根装配；端点规则见 detail/endpoint.rs。

use super::endpoint::{
    Attempt, Memo, llm_owner, memo_get, memo_set, models_candidates, resolve_candidates,
};
use super::http_agent::{finish_request, redact};
use crate::kernel::api::admit;
use crate::kernel::ports::Log;
use crate::units::business::llm::ports::ModelCatalog;
use std::sync::Arc;

/// 目的：真实模型目录：ureq 出站，独立超时（比对话短，配置期等待）。
pub struct HttpModelCatalog {
    log: Arc<dyn Log + Send + Sync>,
    memo: Memo,
}

impl HttpModelCatalog {
    /// 目的：组合根注入日志端口（HTTP 失败落盘）与共享端点记忆。
    pub fn with_log(log: Arc<dyn Log + Send + Sync>, memo: Memo) -> HttpModelCatalog {
        HttpModelCatalog { log, memo }
    }

    /// 单次 GET：请求与解析都在此；失败按「可换候选 / 立即报」归类。
    fn fetch(&self, url: &str, api_key: &str) -> Attempt<Vec<String>> {
        let wait = admit::Wait::new(admit::WAIT_BUDGET);
        let _permit =
            match admit::acquire_outbound(admit::Lane::Interactive, &llm_owner(url), &wait) {
                Ok(permit) => permit,
                Err(error) => return Attempt::Fatal(error.to_string()),
            };
        let agent = super::http_agent::agent(10, 30);
        let resp = match finish_request(
            agent
                .get(url)
                .header("Authorization", &format!("Bearer {}", api_key))
                .call(),
            api_key,
        ) {
            Ok(r) => r,
            Err((msg, true)) => return Attempt::Retry(msg),
            Err((msg, false)) => return Attempt::Fatal(msg),
        };
        let mut got = resp.into_body();
        let body = match got.read_to_string() {
            Ok(t) => t,
            Err(e) => return Attempt::Retry(redact(e.to_string(), api_key)),
        };
        match parse_models(&body) {
            Ok(models) => Attempt::Ok(models),
            // 2xx 但不是模型清单形状（SPA 回落的 HTML 首页等）：这里不是该 API，换下一个候选。
            Err(e) => Attempt::Retry(e),
        }
    }
}

impl ModelCatalog for HttpModelCatalog {
    fn list_models(&self, base_url: &str, api_key: &str) -> Result<Vec<String>, String> {
        let memo_key = format!("{}|models", base_url);
        let candidates = match memo_get(&self.memo, &memo_key) {
            Some(url) => vec![url],
            None => models_candidates(base_url),
        };
        let outcome = resolve_candidates(
            &candidates,
            |url| self.fetch(url, api_key),
            |url, err, next| {
                self.log.warn(
                    "model_catalog::list_models",
                    &format!("端点 {} 不可用（{}），改试 {}", url, err, next),
                );
            },
        );
        match outcome {
            Ok((url, models)) => {
                memo_set(&self.memo, &memo_key, &url);
                Ok(models)
            }
            Err(e) => {
                self.log.error(
                    "model_catalog::list_models",
                    &format!("供应商 {} 全部候选端点失败：{}", base_url, e),
                );
                Err(e)
            }
        }
    }
}

/// 目的：解析 OpenAI 兼容 /models 响应：取 data[].id，按出现顺序去重。
///    形状不符或空列表 = 报错暴露，不静默兜底。
pub fn parse_models(body: &str) -> Result<Vec<String>, String> {
    let v: serde_json::Value =
        serde_json::from_str(body).map_err(|e| format!("响应不是 JSON：{}", e))?;
    let arr = v.get("data").and_then(|d| d.as_array()).ok_or_else(|| {
        let snippet: String = body.chars().take(200).collect();
        format!("响应缺少 data 数组：{}", snippet)
    })?;
    let mut out: Vec<String> = Vec::new();
    for m in arr {
        if let Some(id) = m.get("id").and_then(|x| x.as_str())
            && !id.is_empty()
            && !out.iter().any(|x| x == id)
        {
            out.push(id.to_string());
        }
    }
    if out.is_empty() {
        return Err("供应商未返回任何模型".to_string());
    }
    Ok(out)
}
