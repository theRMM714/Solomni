//! 目的：只读的两条命令——按行窗口读文本（带整文件版本）与列目录（按名字排序）。
//! 管：`read_file`（整份读入算版本、严格 UTF-8、按 `.lines()` 口径取窗口）、`list_dir`（名字 / 是否目录 / 字节数）及回执的 text / JSON 形状。
//! 不管：锁与写盘（在 `ops.rs`）；搜索（在 `grep.rs`）；网络与权限策略（不在本库）。
//! 联动：`cli.rs` 解析参数后调用；版本用 `solomni_fs::hash::content_hash`（整份原始字节的 SHA-256）。

use crate::error::{FS_NOT_DIR, Fault};
use serde::Serialize;
use solomni_fs::hash::content_hash;
use std::path::Path;

/// 目的：read 的缺省起始行（1 起）。
#[cfg(test)]
pub(crate) const DEFAULT_READ_OFFSET: usize = 1;
/// 目的：read 的缺省行窗口大小。
#[cfg(test)]
pub(crate) const DEFAULT_READ_LIMIT: usize = 2000;

/// 目的：一次 read 的回执：窗口行、整文件版本、总行数与是否到末尾。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct ReadReceipt {
    pub command: &'static str,
    pub path: String,
    pub version: String,
    pub bytes: usize,
    pub total_lines: usize,
    pub offset: usize,
    pub limit: usize,
    pub start_line: Option<usize>,
    pub end_line: Option<usize>,
    pub lines: Vec<String>,
    pub eof: bool,
}

impl ReadReceipt {
    /// 目的：给人看的回执：清晰 header + 带行号正文 + 续读提示。
    pub(crate) fn to_text(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("path: {}\n", self.path));
        out.push_str(&format!("version: {}\n", self.version));
        out.push_str(&format!("bytes: {}\n", self.bytes));
        out.push_str(&format!("total_lines: {}\n", self.total_lines));
        match (self.start_line, self.end_line) {
            (Some(start), Some(end)) => out.push_str(&format!("window: {start}-{end}\n")),
            _ => out.push_str("window: none\n"),
        }
        if let (Some(start), false) = (self.start_line, self.lines.is_empty()) {
            out.push_str("---\n");
            for (i, line) in self.lines.iter().enumerate() {
                out.push_str(&format!("{}: {}\n", start + i, line));
            }
        }
        let footer = if self.total_lines == 0 {
            "文件为空（共 0 行）。".to_string()
        } else if let (Some(start), Some(end)) = (self.start_line, self.end_line) {
            if self.eof {
                format!(
                    "已显示第 {start}-{end} 行，共 {} 行（已到文件末尾）。",
                    self.total_lines
                )
            } else {
                format!(
                    "已显示第 {start}-{end} 行，共 {} 行；继续读用 offset={}。",
                    self.total_lines,
                    end + 1
                )
            }
        } else {
            format!(
                "offset={} 超出末行：该文件共 {} 行。",
                self.offset, self.total_lines
            )
        };
        out.push_str(&footer);
        out.push('\n');
        out
    }
}

/// 目的：按行窗口读一个文本文件：窗口只收 `offset` 起的 `limit` 行，但版本与总行数按整份文件算。
pub(crate) fn read_file(path: &Path, offset: usize, limit: usize) -> Result<ReadReceipt, Fault> {
    let meta = std::fs::metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Fault::missing(path),
        _ => Fault::io(path, e),
    })?;
    if meta.is_dir() {
        return Err(Fault::not_file(path, "是目录", "列目录用 list。"));
    }
    if !meta.is_file() {
        return Err(Fault::not_file(
            path,
            "不是普通文件",
            "read 只读普通文本文件。",
        ));
    }
    let bytes = std::fs::read(path).map_err(|e| Fault::io(path, e))?;
    let size = bytes.len();
    let version = content_hash(&bytes);
    let text = String::from_utf8(bytes).map_err(|_| Fault::invalid_utf8(path))?;
    let all: Vec<&str> = text.lines().collect();
    let total_lines = all.len();
    let offset = offset.max(1);
    let start_index = offset - 1;
    let selected: Vec<String> = all
        .iter()
        .skip(start_index)
        .take(limit)
        .map(|l| (*l).to_string())
        .collect();
    let start_line = (!selected.is_empty()).then_some(offset);
    let end_line = (!selected.is_empty()).then(|| offset + selected.len() - 1);
    let eof = end_line.is_none_or(|end| end >= total_lines);
    Ok(ReadReceipt {
        command: "read",
        path: crate::paths::display(path),
        version,
        bytes: size,
        total_lines,
        offset,
        limit,
        start_line,
        end_line,
        lines: selected,
        eof,
    })
}

/// 目的：目录里的一项：名字、是否目录、字节数（目录恒为 0）。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct ListEntry {
    pub name: String,
    pub is_dir: bool,
    pub bytes: u64,
}

/// 目的：一次 list 的回执（按名字排序；不带版本）。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct ListReceipt {
    pub command: &'static str,
    pub path: String,
    pub count: usize,
    pub entries: Vec<ListEntry>,
}

impl ListReceipt {
    /// 目的：给人看的目录清单：header + 每行 `名字<TAB>类型<TAB>字节数`。
    pub(crate) fn to_text(&self) -> String {
        let mut out = format!("path: {}\ncount: {}\n", self.path, self.count);
        if self.entries.is_empty() {
            out.push_str("（空目录）\n");
        }
        for entry in &self.entries {
            out.push_str(&format!(
                "{}\t{}\t{}\n",
                entry.name,
                if entry.is_dir { "dir" } else { "file" },
                entry.bytes
            ));
        }
        out
    }
}

/// 目的：列一个目录：按名字排序，给出名字 / 是否目录 / 字节数；不跟随链接读元数据。
pub(crate) fn list_dir(path: &Path) -> Result<ListReceipt, Fault> {
    let meta = std::fs::metadata(path).map_err(|e| match e.kind() {
        std::io::ErrorKind::NotFound => Fault::missing(path),
        _ => Fault::io(path, e),
    })?;
    if !meta.is_dir() {
        return Err(Fault::new(
            FS_NOT_DIR,
            format!("{} 不是目录；读文件用 read。", crate::paths::display(path)),
        ));
    }
    let reading = std::fs::read_dir(path).map_err(|e| Fault::io(path, e))?;
    let mut entries: Vec<ListEntry> = Vec::new();
    for item in reading {
        let entry = item.map_err(|e| Fault::io(path, e))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        let meta = entry.metadata().map_err(|e| Fault::io(&entry.path(), e))?;
        let is_dir = meta.is_dir();
        entries.push(ListEntry {
            name,
            is_dir,
            bytes: if is_dir { 0 } else { meta.len() },
        });
    }
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(ListReceipt {
        command: "list",
        path: crate::paths::display(path),
        count: entries.len(),
        entries,
    })
}
