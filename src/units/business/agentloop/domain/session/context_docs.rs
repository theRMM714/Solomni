//! 目的：会话的**约定文档**上下文——注入行、变化回执与它们的账本。
//! 管：`DocSeen`（账本条目：整份指纹 + 可用于行差异的正文）、`note_context_doc`（建会话时的头部注入行）、
//!   `note_context_doc_change`（回合边界追加的变化 / 删除回执）、账本的读与整体回填。
//! 不管：文件怎么读（`workspace::api::Workspace::read_work` 与 `workbench` 的 `BenchDriver::doc_state`）、
//!   什么时候判（`engine/driver.rs` 的 `sync_context_docs`）、名单从哪来（`session_model` 的 meta）。
//! 联动：行仍是 `session.rs` 的 `inject_line` 落的（自成一条回复的口径只有一处）；
//!   重建时由 `turn` 的 `replay_docs` 从转录回填，见 docs/session/session-model.md 二。

use crate::units::business::agentloop::domain::session::AgentSession;
use crate::units::business::llm::api::Msg;
use crate::units::business::transcript::api::SessionEvent;

/// 目的：一条约定文档在上下文里的当前记录（账本条目，派生自转录的注入行 / 回执行）。
/// 约束：`sha256` 是**整份文件**的指纹（不受注入截断影响）；`body` 只在上次注入的是完整正文时留着，
///   用于渲染改动摘要——被截断过时为 None。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DocSeen {
    /// 目的：上次记录时的整份指纹。
    pub sha256: String,
    /// 目的：上次注入的完整正文（截断过 = None）。
    pub body: Option<String>,
}

impl AgentSession {
    /// 目的：把一份**约定文档**注入会话历史头部（建会话时按名单逐份调它）：
    ///   上下文里是 user 角色（这些指令要够重，且请求至少要有一条 user），转录里是系统行（界面按系统行渲染）。
    /// 参数：`path` 是工作区里的斜杠相对路径；`body` 是注入的正文（可能只是开头一段）；
    ///   `sha256` 是**整份文件**的指纹；`size` 是完整字节数；`truncated` = 正文只是开头。
    /// 约束：正文只活在 `line` 里——重建按它还原消息，`payload` 只放不参与还原的元数据（路径 / 指纹 /
    ///   大小 / 是否截断），后续回合据此判"盘上还是不是这一份"；**不进观察账本**，记了就等于允许不经
    ///   `read` 整份覆盖这份文档（见 docs/session/session-model.md 二）。
    pub fn note_context_doc(
        &mut self,
        path: &str,
        body: &str,
        sha256: &str,
        size: u64,
        truncated: bool,
    ) -> Vec<SessionEvent> {
        let mut text = format!("[约定文档 · {}]\n", path);
        text.push_str(body);
        if truncated {
            text.push_str(&format!(
                "\n[已截断：共 {} 字节，只注入了开头；需要其余用 read 读 {}]",
                size, path
            ));
        }
        let payload = serde_json::json!({
            "doc": path,
            "sha256": sha256,
            "bytes": size,
            "truncated": truncated,
        });
        let events = self.inject_line(&text, Msg::user(text.clone()), false, Some(payload));
        // 同时记进账本：正文只有"完整注入过"才留着，供下次变化时做行差异。
        self.docs.insert(
            path.to_string(),
            DocSeen {
                sha256: sha256.to_string(),
                body: (!truncated).then(|| body.to_string()),
            },
        );
        events
    }

    /// 目的：记一条**约定文档已变更 / 已删除**的回执（追加在历史末尾，不改前面任何一行）。
    /// 参数：`sha256` / `size` / `body` 是当前整份的指纹、大小与上限内完整正文（`None` = 文件已不在）；
    ///   `diff` 是能直接进上下文的改动摘要，没有就只报路径并提示重读。
    /// 约束：回执同样是转录里的一等系统行、上下文里的 user 消息——**追加**在末尾，所以不动已缓存的
    ///   前缀；记完同步账本（新指纹 + 新正文，正文只在完整时留），下一回合按新值判。
    pub fn note_context_doc_change(
        &mut self,
        path: &str,
        sha256: Option<&str>,
        size: Option<u64>,
        body: Option<&str>,
        diff: Option<&str>,
    ) -> Vec<SessionEvent> {
        let (head, note) = match (sha256, size) {
            (Some(_), Some(n)) => (
                format!("[约定文档已更新 · {} · 现共 {} 字节]\n", path, n),
                "内容已变化，未附改动摘要；需要时用 read 读。",
            ),
            _ => (format!("[约定文档已删除 · {}]\n", path), ""),
        };
        let text = match diff {
            Some(d) => format!("{}改动摘要（unified 格式）：\n{}", head, d),
            None => format!("{}{}", head, note),
        };
        let payload = serde_json::json!({
            "doc": path,
            "sha256": sha256,
            "bytes": size,
            "changed": sha256.is_some(),
            "deleted": sha256.is_none(),
        });
        let events = self.inject_line(&text, Msg::user(text.clone()), false, Some(payload));
        match sha256 {
            Some(sha) => {
                self.docs.insert(
                    path.to_string(),
                    DocSeen {
                        sha256: sha.to_string(),
                        body: body.map(|b| b.to_string()),
                    },
                );
            }
            None => {
                self.docs.remove(path);
            }
        }
        events
    }

    /// 目的：约定文档账本（每回合的变化判定读它）。
    pub fn docs(&self) -> &std::collections::BTreeMap<String, DocSeen> {
        &self.docs
    }

    /// 目的：整体替换约定文档账本（重建时由转录回填；注入行本身也走 `note_context_doc`）。
    pub fn set_docs(&mut self, docs: std::collections::BTreeMap<String, DocSeen>) {
        self.docs = docs;
    }
}
