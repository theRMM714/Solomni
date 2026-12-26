//! 目的：测试用内存文件内容夹具——约定文档判定读取与回写断言共用同一份文本。
//! 管：`MemoryFiles`（按路径存文本）、`InMemoryContentReader` 与 `test_context_for_files`。
//! 不管：真实磁盘（在 `detail/`）、工具执行（文件读写已不在产品内）。
//! 联动：`src/units/business/context/ports.rs` 的 `ContentReader`。

use super::*;

/// 目的：内存文件系统：按绝对路径存文本，供约定文档判定与测试断言共用。
#[derive(Default)]
pub(crate) struct MemoryFiles {
    pub(crate) files: Mutex<BTreeMap<String, String>>,
}

impl MemoryFiles {
    pub(crate) fn new() -> MemoryFiles {
        MemoryFiles::default()
    }

    /// 目的：放一份测试文件（路径按路径组件给）。
    pub(crate) fn seed(&self, parts: &[&str], text: &str) {
        self.files
            .lock()
            .expect("锁")
            .insert(p(parts), text.to_string());
    }

    /// 目的：读一份测试文件文本。
    pub(crate) fn get(&self, parts: &[&str]) -> Option<String> {
        self.files.lock().expect("锁").get(&p(parts)).cloned()
    }
}

/// 目的：测试用上下文读取器：读同一份 `MemoryFiles` 的文件，供约定文档判定走内存盘。
struct InMemoryContentReader {
    io: Arc<MemoryFiles>,
}

impl crate::units::business::context::ports::ContentReader for InMemoryContentReader {
    fn read(
        &self,
        root: &std::path::Path,
        rel: &str,
        cap: u64,
    ) -> Result<Option<crate::units::business::context::ports::FileContent>, String> {
        let path = crate::kernel::api::path::join_rel(root, rel)?;
        let key = path.to_string_lossy().into_owned();
        let Some(text) = self.io.files.lock().expect("锁").get(&key).cloned() else {
            return Ok(None);
        };
        let want = usize::try_from(cap).unwrap_or(usize::MAX);
        let truncated = text.len() > want;
        let body = if truncated {
            let mut end = want;
            while end > 0 && !text.is_char_boundary(end) {
                end -= 1;
            }
            text[..end].to_string()
        } else {
            text.clone()
        };
        Ok(Some(crate::units::business::context::ports::FileContent {
            hash: crate::kernel::api::hash::content_hash(text.as_bytes()),
            size: text.len() as u64,
            text: (!body.contains('\0')).then_some(body),
            truncated,
        }))
    }
}

/// 目的：测试用上下文服务：按给定内存盘造，和同一批测试共用文件内容。
pub(crate) fn test_context_for_files(
    io: Arc<MemoryFiles>,
) -> Arc<dyn crate::units::business::context::api::Context> {
    Arc::new(
        crate::units::business::context::service::ContextService::new(Arc::new(
            InMemoryContentReader { io },
        )),
    )
}
impl ScriptedHost {
    pub(crate) fn new(replies: Vec<&str>) -> ScriptedHost {
        ScriptedHost {
            sent: Arc::new(Mutex::new(Vec::new())),
            replies: Mutex::new(replies.into_iter().map(str::to_string).collect()),
        }
    }
}

struct ScriptedSession {
    sent: Arc<Mutex<Vec<String>>>,
    replies: Mutex<std::collections::VecDeque<String>>,
}

impl crate::kernel::ports::Service for ScriptedSession {
    fn send(&mut self, line: &str) -> Result<(), String> {
        self.sent.lock().expect("锁").push(line.to_string());
        Ok(())
    }
    fn recv(&mut self) -> Result<String, String> {
        self.replies
            .lock()
            .expect("锁")
            .pop_front()
            .ok_or_else(|| "脚本没有更多应答".to_string())
    }
    fn kill(&mut self) {
        self.sent.lock().expect("锁").push("<kill>".to_string());
    }
}

impl crate::kernel::ports::ServiceHost for ScriptedHost {
    fn open(
        &self,
        _spec: &crate::kernel::ports::ServiceSpec,
    ) -> Result<Box<dyn crate::kernel::ports::Service>, String> {
        let replies: std::collections::VecDeque<String> =
            self.replies.lock().expect("锁").clone().into();
        Ok(Box::new(ScriptedSession {
            sent: Arc::clone(&self.sent),
            replies: Mutex::new(replies),
        }))
    }
}

/// 目的：测试里登记模型的最小字段（思考强度默认空；要测思考的用例再改字段）。
pub(crate) fn model_draft(
    id: &str,
    name: &str,
    api_model: &str,
    provider: &str,
    note: &str,
    context: u64,
) -> crate::units::pure::registry_model::api::ModelDraft {
    crate::units::pure::registry_model::api::ModelDraft {
        id: id.to_string(),
        name: name.to_string(),
        api_model: api_model.to_string(),
        provider: provider.to_string(),
        note: note.to_string(),
        tools: crate::units::pure::registry_model::api::ToolMode::Envelope,
        context,
        thinking: Default::default(),
    }
}
