//! 目的：通用请求/响应队列机制——一对进程在同一个目录用 JSON 文件交接请求与响应。
//! 管：目录创建、请求/响应的原子落盘与取出、id 校验、大小上限与等待超时。
//! 不管：请求/响应的业务语义、谁执行、权限与围栏（都由调用方决定）。
//! 联动：`kernel::api::control` 是对外面；shell-only 的 CLI 通道与 Python shim 共用文件命名。

use std::path::PathBuf;
use std::time::{Duration, Instant};

const MAX_PAYLOAD: usize = 4 * 1024 * 1024;

/// 目的：控制通道的稳定错误分类。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ControlError {
    /// 目的：目录/文件读写失败。
    Io(String),
    /// 目的：id 不是安全文件名。
    InvalidId,
    /// 目的：单条消息超过上限。
    TooLarge,
    /// 目的：等响应超时。
    Timeout,
}

/// 目的：一条已取出的消息。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Message {
    pub id: String,
    pub payload: Vec<u8>,
}

/// 目的：一个目录上的请求/响应队列；请求名 `req-<id>.json`，响应名 `resp-<id>.json`。
#[derive(Debug, Clone)]
pub struct Queue {
    root: PathBuf,
}

impl Queue {
    /// 目的：打开（必要时创建）一个队列目录。
    pub fn open(root: impl Into<PathBuf>) -> Result<Queue, ControlError> {
        let root = root.into();
        std::fs::create_dir_all(&root).map_err(|e| ControlError::Io(e.to_string()))?;
        Ok(Queue { root })
    }

    /// 目的：写一条请求（原子：tmp + rename）。
    pub fn send(&self, id: &str, payload: &[u8]) -> Result<(), ControlError> {
        self.put("req", id, payload)
    }

    /// 目的：写一条响应（原子：tmp + rename）。
    pub fn respond(&self, id: &str, payload: &[u8]) -> Result<(), ControlError> {
        self.put("resp", id, payload)
    }

    /// 目的：取一条请求；没有就返回 None。
    pub fn take(&self) -> Result<Option<Message>, ControlError> {
        self.take_one("req")
    }

    /// 目的：等一条响应（轮询）；超时返回 Timeout。
    pub fn wait_response(&self, id: &str, timeout: Duration) -> Result<Vec<u8>, ControlError> {
        validate(id)?;
        let path = self.root.join(format!("resp-{}.json", id));
        let started = Instant::now();
        loop {
            if path.exists() {
                let body = std::fs::read(&path).map_err(|e| ControlError::Io(e.to_string()))?;
                let _ = std::fs::remove_file(&path);
                return Ok(body);
            }
            if started.elapsed() >= timeout {
                return Err(ControlError::Timeout);
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn put(&self, kind: &str, id: &str, payload: &[u8]) -> Result<(), ControlError> {
        validate(id)?;
        if payload.len() > MAX_PAYLOAD {
            return Err(ControlError::TooLarge);
        }
        let path = self.root.join(format!("{}-{}.json", kind, id));
        let tmp = self
            .root
            .join(format!(".{}-{}-{}.tmp", kind, id, std::process::id()));
        std::fs::write(&tmp, payload).map_err(|e| ControlError::Io(e.to_string()))?;
        std::fs::rename(&tmp, &path).map_err(|e| ControlError::Io(e.to_string()))
    }

    fn take_one(&self, kind: &str) -> Result<Option<Message>, ControlError> {
        let rd = std::fs::read_dir(&self.root).map_err(|e| ControlError::Io(e.to_string()))?;
        for entry in rd {
            let entry = entry.map_err(|e| ControlError::Io(e.to_string()))?;
            let name = entry.file_name().to_string_lossy().to_string();
            let prefix = format!("{}-", kind);
            if !name.starts_with(&prefix) || !name.ends_with(".json") {
                continue;
            }
            let id = name
                .trim_start_matches(&prefix)
                .trim_end_matches(".json")
                .to_string();
            if validate(&id).is_err() {
                continue;
            }
            let path = entry.path();
            let body = std::fs::read(&path).map_err(|e| ControlError::Io(e.to_string()))?;
            let _ = std::fs::remove_file(&path);
            return Ok(Some(Message { id, payload: body }));
        }
        Ok(None)
    }
}

fn validate(id: &str) -> Result<(), ControlError> {
    if id.is_empty() || id.len() > 64 {
        return Err(ControlError::InvalidId);
    }
    if !id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err(ControlError::InvalidId);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    fn temp() -> PathBuf {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        std::env::temp_dir().join(format!(
            "solomni-control-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
    }

    #[test]
    fn queue_round_trips_requests_and_responses() {
        let dir = temp();
        let _ = std::fs::remove_dir_all(&dir);
        let q = Queue::open(&dir).expect("open");
        q.send("a1", b"{\"x\":1}").expect("send");
        let m = q.take().expect("take").expect("some");
        assert_eq!(m.id, "a1");
        assert_eq!(m.payload, b"{\"x\":1}");
        q.respond("a1", b"ok").expect("respond");
        assert_eq!(
            q.wait_response("a1", Duration::from_secs(1)).expect("resp"),
            b"ok"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn invalid_ids_and_oversize_are_refused() {
        let dir = temp();
        let q = Queue::open(&dir).expect("open");
        assert_eq!(q.send("../x", b""), Err(ControlError::InvalidId));
        assert_eq!(
            q.send("a", &vec![0; MAX_PAYLOAD + 1]),
            Err(ControlError::TooLarge)
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
