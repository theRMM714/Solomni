//! 目的：`ContentReader` 的文件系统实现：只读、防越界、流式算整份指纹、正文按上限截取。
//! 管：`FsContentReader`。
//! 不管：过期判定与文档比较（在 `service`）。
//! 联动：`ContextService` 持有本实现；读取只发生在 detail。

use crate::kernel::api::hash::Sha256;
use crate::kernel::api::path::join_rel;
use crate::units::business::context::ports::{ContentReader, FileContent};
use std::io::Read;
use std::path::Path;

/// 目的：上下文单元的真实文件读取器。
pub struct FsContentReader;

impl ContentReader for FsContentReader {
    fn read(&self, root: &Path, rel: &str, cap: u64) -> Result<Option<FileContent>, String> {
        let path = join_rel(root, rel)?;
        match std::fs::metadata(&path) {
            Ok(meta) if meta.is_file() => {}
            Ok(_) => return Ok(None),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(format!("看 {} 失败：{}", path.display(), e)),
        }
        crate::kernel::api::fs::within(root, &path).map_err(|fault| fault.message)?;
        let mut file = std::fs::File::open(&path)
            .map_err(|e| format!("打开 {} 失败：{}", path.display(), e))?;
        let want = usize::try_from(cap).unwrap_or(usize::MAX);
        let mut prefix: Vec<u8> = Vec::new();
        let mut sha = Sha256::new();
        let mut size: u64 = 0;
        let mut buf = [0u8; 64 * 1024];
        loop {
            let n = file
                .read(&mut buf)
                .map_err(|e| format!("读 {} 失败：{}", path.display(), e))?;
            if n == 0 {
                break;
            }
            size += n as u64;
            sha.update(&buf[..n]);
            if prefix.len() < want {
                let take = (want - prefix.len()).min(n);
                prefix.extend_from_slice(&buf[..take]);
            }
        }
        Ok(Some(FileContent {
            hash: sha.finish_hex(),
            size,
            text: decode_prefix(&prefix),
            truncated: size > cap,
        }))
    }
}

/// 目的：把取到的字节前缀解成 UTF-8 文本；含 NUL 或非法 UTF-8 = None。
fn decode_prefix(bytes: &[u8]) -> Option<String> {
    if bytes.contains(&0) {
        return None;
    }
    for end in (0..=bytes.len()).rev() {
        if let Ok(text) = std::str::from_utf8(&bytes[..end]) {
            return Some(text.to_string());
        }
    }
    None
}
