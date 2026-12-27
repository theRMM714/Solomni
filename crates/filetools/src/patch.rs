//! 目的：自由格式补丁的纯规则——解析 *** Add File / *** Update File / *** Expect: / SEARCH / REPLACE / *** End File（可选 *** Begin Patch / *** End Patch 外壳与 SEARCH 前 @@ 分隔），并做整行匹配编辑。
//! 管：`parse`（标记切段、Expect 必须紧跟 Update File、每块必须 End File 收尾）、`apply_edits`（按整行匹配、顺序应用、保留原换行风格）、错误文案。
//! 不管：读 stdin / `--file`、重复路径与锁内事务（在 `cli.rs` 与 `ops.rs`）；字面锚点编辑（在 `text.rs`）。
//! 联动：`ops::apply_patch` 调 `parse` 的结果；`cli.rs` 把解析错误按用法错误（退出 2）回执。

use crate::error::{FS_ANCHOR_AMBIGUOUS, FS_ANCHOR_NOT_FOUND, Fault};
use std::fmt;
use std::path::Path;

/// 目的：补丁里的一处整行替换：`search` / `replace` 都是多行文本（行间用 `\n`，不含行尾风格）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Edit {
    pub search: String,
    pub replace: String,
}

/// 目的：一个补丁块：新建（只允许目标不存在）或改写（必须带期望版本）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Block {
    Add {
        path: String,
        content: String,
        line: usize,
    },
    Update {
        path: String,
        expect: String,
        edits: Vec<Edit>,
        line: usize,
    },
}

impl Block {
    /// 目的：这一块改的是哪个路径（原样，还没规整）。
    pub(crate) fn path(&self) -> &str {
        match self {
            Block::Add { path, .. } | Block::Update { path, .. } => path,
        }
    }

    /// 目的：这一块从补丁的第几行（1 起）开始。
    pub(crate) fn line(&self) -> usize {
        match self {
            Block::Add { line, .. } | Block::Update { line, .. } => *line,
        }
    }
}

/// 目的：补丁解析失败的事实；每种都说清第几行、错在哪。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum ParseError {
    Empty,
    NoBlocks,
    UnknownMarker { line: usize, text: String },
    MissingPath { line: usize, marker: String },
    EmptyAdd { line: usize },
    EmptyUpdate { line: usize },
    EmptySearch { line: usize },
    MissingEnd { line: usize },
    SearchWithoutReplace { line: usize },
    ReplaceWithoutSearch { line: usize },
    StraySearch { line: usize },
    ExpectMissing { line: usize },
    ExpectMisplaced { line: usize },
    ExpectInvalid { line: usize, value: String },
    BeginPatchMisplaced { line: usize },
    EndPatchMisplaced { line: usize },
    AfterEndPatch { line: usize },
    MissingEndPatch { line: usize },
}

impl fmt::Display for ParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let text = match self {
            ParseError::Empty => "补丁正文是空的：从 stdin 或 --file 提供 *** Add File / *** Update File 块。".to_string(),
            ParseError::NoBlocks => "没认出任何补丁标记（要 *** Add File: 路径 或 *** Update File: 路径；Update 还要紧跟 *** Expect: <sha256>）".to_string(),
            ParseError::UnknownMarker { line, text } => format!("第 {line} 行看不懂的标记 *** {text}（只认 Add File / Update File / Expect / SEARCH / REPLACE / End File / Begin Patch / End Patch）"),
            ParseError::MissingPath { line, marker } => format!("第 {line} 行的 {marker} 后面没写路径"),
            ParseError::EmptyAdd { line } => format!("第 {line} 行的 Add File 后面没有内容"),
            ParseError::EmptyUpdate { line } => format!("第 {line} 行的 Update File 后面没有 SEARCH / REPLACE 块"),
            ParseError::EmptySearch { line } => format!("第 {line} 行的 SEARCH 是空的（要在文件开头插入，就把开头那几行一起写进 SEARCH）"),
            ParseError::MissingEnd { line } => format!("第 {line} 行起的这一块没有 *** End File 收尾（后面可能还有别的话）：请给每一块都补上 *** End File。"),
            ParseError::SearchWithoutReplace { line } => format!("第 {line} 行的 SEARCH 后面没有 REPLACE"),
            ParseError::ReplaceWithoutSearch { line } => format!("第 {line} 行的 REPLACE 前面没有 SEARCH"),
            ParseError::StraySearch { line } => format!("第 {line} 行的 SEARCH 不在 Update File 块里"),
            ParseError::ExpectMissing { line } => format!("第 {line} 行的 Update File 块缺少紧邻的 *** Expect: <sha256>：改已有文件必须带期望版本（先用 read 取 version）；Add File 只用于新建。"),
            ParseError::ExpectMisplaced { line } => format!("第 {line} 行的 *** Expect 位置不对：它必须紧跟在 Update File 之后、第一个 SEARCH 之前，不能带正文，也不能出现在 Add File 块里。"),
            ParseError::ExpectInvalid { line, value } => {
                if value.is_empty() {
                    format!("第 {line} 行的 *** Expect 后面没写版本（要 64 位小写十六进制 SHA-256）")
                } else {
                    format!("第 {line} 行的 *** Expect 不是 64 位小写十六进制 SHA-256：{value:?}")
                }
            }
            ParseError::BeginPatchMisplaced { line } => format!("第 {line} 行的 *** Begin Patch 只能放在第一个块之前，且整份补丁只能有一次。"),
            ParseError::EndPatchMisplaced { line } => format!("第 {line} 行的 *** End Patch 没有配对的 *** Begin Patch，或外壳位置不对：外壳可选，但写了就必须包住整份补丁。"),
            ParseError::AfterEndPatch { line } => format!("第 {line} 行的标记出现在 *** End Patch 之后：*** End Patch 必须收尾整份补丁。"),
            ParseError::MissingEndPatch { line } => format!("第 {line} 行的 *** Begin Patch 没有 *** End Patch 收尾。"),
        };
        f.write_str(&text)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Marker {
    Add,
    Update,
    Search,
    Replace,
    End,
    Expect,
    BeginPatch,
    EndPatch,
    Unknown(String),
}

struct Section {
    marker: Marker,
    rest: String,
    body: Vec<String>,
    line: usize,
}

/// 目的：认出一行是不是标记（行首必须是 `*** `；名字大小写不敏感；冒号后的内容按标记解读）。
fn marker(line: &str) -> Option<(Marker, String)> {
    let rest = line.strip_prefix("*** ")?;
    let (head, tail) = match rest.find(':') {
        Some(i) => (&rest[..i], &rest[i + 1..]),
        None => (rest, ""),
    };
    let head = head.trim();
    let kind = if head.eq_ignore_ascii_case("Add File") || head.eq_ignore_ascii_case("Add") {
        Marker::Add
    } else if head.eq_ignore_ascii_case("Update File") || head.eq_ignore_ascii_case("Update") {
        Marker::Update
    } else if head.eq_ignore_ascii_case("SEARCH") {
        Marker::Search
    } else if head.eq_ignore_ascii_case("REPLACE") {
        Marker::Replace
    } else if head.eq_ignore_ascii_case("End File") || head.eq_ignore_ascii_case("End") {
        Marker::End
    } else if head.eq_ignore_ascii_case("Expect") {
        Marker::Expect
    } else if head.eq_ignore_ascii_case("Begin Patch") {
        Marker::BeginPatch
    } else if head.eq_ignore_ascii_case("End Patch") {
        Marker::EndPatch
    } else {
        Marker::Unknown(head.to_string())
    };
    Some((kind, tail.trim().to_string()))
}

/// 目的：Update 块里用作 hunk 分隔的独立 @@ 行（可带上下文标题）——不是搜索正文。
fn is_hunk_separator(raw: &str) -> bool {
    let text = raw.trim_end();
    text == "@@" || text.starts_with("@@ ") || text.starts_with("@@\t")
}

/// 目的：只有下一处非空行是 SEARCH / End File / End Patch 的 @@，才当分隔符剥掉；正文里的 @@ 仍是内容。
fn separator_before_block(lines: &[&str], at: usize) -> bool {
    if !is_hunk_separator(lines[at]) {
        return false;
    }
    let Some(next) = lines[at + 1..].iter().find(|l| !l.trim().is_empty()) else {
        return false;
    };
    matches!(
        marker(next).map(|(marker, _)| marker),
        Some(Marker::Search | Marker::End | Marker::EndPatch)
    )
}

/// 目的：解析补丁文本；标记之前的散行忽略，每个块必须以 `*** End File` 收尾。
pub(crate) fn parse(text: &str) -> Result<Vec<Block>, ParseError> {
    if text.trim().is_empty() {
        return Err(ParseError::Empty);
    }
    let lines: Vec<&str> = text.lines().collect();
    let mut sections: Vec<Section> = Vec::new();
    for (i, raw) in lines.iter().enumerate() {
        if separator_before_block(&lines, i) {
            continue;
        }
        if let Some((marker, rest)) = marker(raw) {
            sections.push(Section {
                marker,
                rest,
                body: Vec::new(),
                line: i + 1,
            });
        } else if let Some(last) = sections.last_mut() {
            last.body.push(raw.to_string());
        }
    }
    let mut blocks: Vec<Block> = Vec::new();
    let mut begin_line: Option<usize> = None;
    let mut ended = false;
    let mut i = 0usize;
    while i < sections.len() {
        let section = &sections[i];
        if ended {
            return Err(ParseError::AfterEndPatch { line: section.line });
        }
        match &section.marker {
            Marker::Add => {
                let path = need_path(section)?;
                if let Some(next) = sections.get(i + 1)
                    && next.marker == Marker::Expect
                {
                    return Err(ParseError::ExpectMisplaced { line: next.line });
                }
                if section.body.iter().all(|l| l.trim().is_empty()) {
                    return Err(ParseError::EmptyAdd { line: section.line });
                }
                match sections.get(i + 1) {
                    Some(next) if next.marker == Marker::End => {
                        blocks.push(Block::Add {
                            path,
                            content: section.body.join("\n"),
                            line: section.line,
                        });
                        i += 2;
                    }
                    _ => return Err(ParseError::MissingEnd { line: section.line }),
                }
            }
            Marker::BeginPatch => {
                if begin_line.is_some() || !blocks.is_empty() {
                    return Err(ParseError::BeginPatchMisplaced { line: section.line });
                }
                begin_line = Some(section.line);
                i += 1;
            }
            Marker::EndPatch => {
                if begin_line.is_none() {
                    return Err(ParseError::EndPatchMisplaced { line: section.line });
                }
                ended = true;
                i += 1;
            }
            Marker::Update => {
                let path = need_path(section)?;
                let start = section.line;
                let Some(first) = sections.get(i + 1) else {
                    return Err(ParseError::ExpectMissing { line: start });
                };
                let expect = match &first.marker {
                    Marker::Expect => {
                        let value = first.rest.trim().to_string();
                        if value.is_empty() || !solomni_fs::hash::is_content_hash(&value) {
                            return Err(ParseError::ExpectInvalid {
                                line: first.line,
                                value,
                            });
                        }
                        if !first.body.iter().all(|l| l.trim().is_empty()) {
                            return Err(ParseError::ExpectMisplaced { line: first.line });
                        }
                        value
                    }
                    Marker::Unknown(name) => {
                        return Err(ParseError::UnknownMarker {
                            line: first.line,
                            text: name.clone(),
                        });
                    }
                    _ => return Err(ParseError::ExpectMissing { line: start }),
                };
                let mut edits: Vec<Edit> = Vec::new();
                let mut j = i + 2;
                loop {
                    let Some(sec) = sections.get(j) else {
                        return Err(ParseError::MissingEnd { line: start });
                    };
                    match &sec.marker {
                        Marker::End => {
                            if edits.is_empty() {
                                return Err(ParseError::EmptyUpdate { line: start });
                            }
                            blocks.push(Block::Update {
                                path,
                                expect,
                                edits,
                                line: start,
                            });
                            j += 1;
                            break;
                        }
                        Marker::BeginPatch | Marker::EndPatch => {
                            return Err(ParseError::MissingEnd { line: start });
                        }
                        Marker::Search => {
                            if sec.body.iter().all(|l| l.trim().is_empty()) {
                                return Err(ParseError::EmptySearch { line: sec.line });
                            }
                            let search = sec.body.join("\n");
                            let Some(replacement) = sections.get(j + 1) else {
                                return Err(ParseError::SearchWithoutReplace { line: sec.line });
                            };
                            if replacement.marker != Marker::Replace {
                                return Err(ParseError::SearchWithoutReplace { line: sec.line });
                            }
                            edits.push(Edit {
                                search,
                                replace: replacement.body.join("\n"),
                            });
                            j += 2;
                        }
                        Marker::Expect => {
                            return Err(ParseError::ExpectMisplaced { line: sec.line });
                        }
                        Marker::Replace => {
                            return Err(ParseError::ReplaceWithoutSearch { line: sec.line });
                        }
                        Marker::Add | Marker::Update => {
                            return Err(ParseError::MissingEnd { line: start });
                        }
                        Marker::Unknown(name) => {
                            return Err(ParseError::UnknownMarker {
                                line: sec.line,
                                text: name.clone(),
                            });
                        }
                    }
                }
                i = j;
            }
            Marker::Search => return Err(ParseError::StraySearch { line: section.line }),
            Marker::Replace => {
                return Err(ParseError::ReplaceWithoutSearch { line: section.line });
            }
            Marker::Expect => {
                return Err(ParseError::ExpectMisplaced { line: section.line });
            }
            Marker::End => i += 1,
            Marker::Unknown(name) => {
                return Err(ParseError::UnknownMarker {
                    line: section.line,
                    text: name.clone(),
                });
            }
        }
    }
    if let Some(line) = begin_line
        && !ended
    {
        return Err(ParseError::MissingEndPatch { line });
    }
    if blocks.is_empty() {
        return Err(ParseError::NoBlocks);
    }
    Ok(blocks)
}

fn need_path(section: &Section) -> Result<String, ParseError> {
    if section.rest.trim().is_empty() {
        return Err(ParseError::MissingPath {
            line: section.line,
            marker: match section.marker {
                Marker::Add => "Add File".to_string(),
                _ => "Update File".to_string(),
            },
        });
    }
    Ok(section.rest.trim().to_string())
}

/// 目的：一处修改失败的事实：按整行匹配找不到、或命中多处。
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum EditFault {
    NotFound {
        edit: usize,
        total: usize,
        search: String,
    },
    Ambiguous {
        edit: usize,
        lines: Vec<usize>,
    },
}

impl EditFault {
    /// 目的：翻成带块号的稳定失败（`FS_ANCHOR_NOT_FOUND` / `FS_ANCHOR_AMBIGUOUS`），说明整笔不写。
    pub(crate) fn into_fault(self, block: usize, path: &Path) -> Fault {
        match self {
            EditFault::NotFound {
                edit,
                total,
                search,
            } => Fault::new(
                FS_ANCHOR_NOT_FOUND,
                format!(
                    "补丁第 {block} 块第 {edit} 处 SEARCH 按整行匹配找不到（{} 共 {total} 行）：{}；没有任何文件被写入。请重新 read 后照抄原文（含缩进）。",
                    crate::paths::display(path),
                    crate::text::preview(&search, 160)
                ),
            ),
            EditFault::Ambiguous { edit, lines } => {
                let shown: Vec<String> = lines.iter().map(usize::to_string).collect();
                Fault::new(
                    FS_ANCHOR_AMBIGUOUS,
                    format!(
                        "补丁第 {block} 块第 {edit} 处 SEARCH 命中 {} 处（第 {} 行），这次要求唯一：补足上下文；没有任何文件被写入。",
                        lines.len(),
                        shown.join("、")
                    ),
                )
            }
        }
    }
}

/// 目的：在内容上按顺序应用若干处整行替换，返回新内容与替换处数。
/// 约束：按整行比较（缩进逐字符相等）；行尾风格（`\r\n` 还是 `\n`）与末尾有没有换行都跟原文件一致；失败不返回半成品。
pub(crate) fn apply_edits(current: &str, edits: &[Edit]) -> Result<(String, usize), EditFault> {
    let eol = if current.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut lines: Vec<String> = current.lines().map(str::to_string).collect();
    for (k, edit) in edits.iter().enumerate() {
        let want: Vec<&str> = edit.search.lines().collect();
        let hits = find_lines(&lines, &want);
        if hits.is_empty() {
            return Err(EditFault::NotFound {
                edit: k + 1,
                total: lines.len(),
                search: edit.search.clone(),
            });
        }
        if hits.len() > 1 {
            return Err(EditFault::Ambiguous {
                edit: k + 1,
                lines: hits.iter().map(|i| i + 1).collect(),
            });
        }
        let at = hits[0];
        let new: Vec<String> = edit.replace.lines().map(str::to_string).collect();
        lines.splice(at..at + want.len(), new);
    }
    let mut out = lines.join(eol);
    if current.ends_with('\n') && !out.is_empty() {
        out.push_str(eol);
    }
    Ok((out, edits.len()))
}

/// 整行精确匹配的全部起点。
fn find_lines(lines: &[String], want: &[&str]) -> Vec<usize> {
    let mut out = Vec::new();
    if want.is_empty() || want.len() > lines.len() {
        return out;
    }
    for i in 0..=(lines.len() - want.len()) {
        if want
            .iter()
            .enumerate()
            .all(|(j, needle)| lines[i + j] == *needle)
        {
            out.push(i);
        }
    }
    out
}
