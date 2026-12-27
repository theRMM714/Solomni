//! 目的：grep 的匹配与输出编排——文件或目录递归，按正则 / 字面找行，带上下文、上限、过滤与每个命中文件的整文件版本。
//! 管：模式编译、glob 过滤、`ignore` 目录遍历（.gitignore/.ignore、隐藏、二进制）、命中与上下文拼行、截断说明、text / JSON 回执。
//! 不管：命令参数词法与取值范围（在产品 `filetools` 单元的统一命令 schema）；写盘与锁（不在 grep）；工作区专属过滤规则（只认标准忽略文件）。
//! 联动：`api::grep` 把 `GrepRequest` 转成 `GrepOptions`；版本用 `solomni_fs::hash::content_hash`。

use crate::paths;
use globset::GlobSet;
use ignore::WalkBuilder;
use serde::Serialize;
use solomni_fs::hash::content_hash;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// 目的：单条 grep 的输入选项。
#[derive(Debug, Clone)]
pub(crate) struct GrepOptions {
    pub path: PathBuf,
    pub pattern: String,
    pub globs: Vec<String>,
    pub ignore_case: bool,
    pub fixed: bool,
    pub context: usize,
    pub max: usize,
    pub files_only: bool,
    pub hidden: bool,
    pub no_ignore: bool,
}

/// 目的：grep 的失败：`usage = true` 是参数 / 模式 / glob 的用法错误，否则是读盘错误；按 grep 约定都退出 2。
#[derive(Debug, Clone)]
pub(crate) struct GrepFault {
    pub message: String,
    pub usage: bool,
}

impl GrepFault {
    fn usage(message: impl Into<String>) -> GrepFault {
        GrepFault {
            message: message.into(),
            usage: true,
        }
    }

    fn io(path: &Path, why: impl std::fmt::Display) -> GrepFault {
        GrepFault {
            message: format!("{} 读不了：{}", paths::display(path), why),
            usage: false,
        }
    }

    fn missing(path: &Path) -> GrepFault {
        GrepFault {
            message: format!("路径不存在：{}", paths::display(path)),
            usage: false,
        }
    }
}

/// 目的：grep 的匹配器：正则（缺省）或按字面；忽略大小写在构造时折进去。
enum Matcher {
    Literal { needle: String, fold: bool },
    Regex(regex::Regex),
}

impl Matcher {
    fn is_hit(&self, line: &str) -> bool {
        match self {
            Matcher::Literal { needle, fold } => {
                if *fold {
                    line.to_lowercase().contains(needle.as_str())
                } else {
                    line.contains(needle.as_str())
                }
            }
            Matcher::Regex(regex) => regex.is_match(line),
        }
    }
}

/// 目的：按 `fixed` / `ignore_case` 造匹配器；正则不合法时给出编译器的原因。
fn build_matcher(pattern: &str, fixed: bool, ignore_case: bool) -> Result<Matcher, GrepFault> {
    if fixed {
        return Ok(Matcher::Literal {
            needle: if ignore_case {
                pattern.to_lowercase()
            } else {
                pattern.to_string()
            },
            fold: ignore_case,
        });
    }
    regex::RegexBuilder::new(pattern)
        .case_insensitive(ignore_case)
        .build()
        .map(Matcher::Regex)
        .map_err(|e| {
            GrepFault::usage(format!(
                "--pattern 不是合法正则：{e}（按字面匹配请加 --fixed）"
            ))
        })
}

/// 目的：把 `--glob` 编译成一个集合；没有 glob 时返回 `None`（不过滤）。
fn build_globs(globs: &[String]) -> Result<Option<GlobSet>, GrepFault> {
    if globs.is_empty() {
        return Ok(None);
    }
    let mut builder = globset::GlobSetBuilder::new();
    for pattern in globs {
        let glob = globset::Glob::new(pattern)
            .map_err(|e| GrepFault::usage(format!("--glob 不合法：{pattern:?}：{e}")))?;
        builder.add(glob);
    }
    builder
        .build()
        .map(Some)
        .map_err(|e| GrepFault::usage(format!("--glob 构建失败：{e}")))
}

/// 目的：一条相对路径过不过 glob：整条相对路径或文件名命中都算（`*.rs` 因此能匹配任意深度）。
fn glob_ok(set: &Option<GlobSet>, rel: &str) -> bool {
    let Some(set) = set else {
        return true;
    };
    if set.is_match(rel) {
        return true;
    }
    let name = rel.rsplit('/').next().unwrap_or(rel);
    set.is_match(name)
}

/// 目的：一个命中文件的回执：显示路径、整文件版本、展示的命中行数、是否在该文件内被截断。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct GrepFileReceipt {
    pub path: String,
    pub version: String,
    pub hits: usize,
    pub truncated: bool,
}

/// 目的：一条输出行：命中行（`hit = true`）或上下文行。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct GrepMatchReceipt {
    pub path: String,
    pub line: usize,
    pub text: String,
    pub hit: bool,
}

/// 目的：一次 grep 的回执：命中文件（带版本）、输出行、统计与截断标记。
#[derive(Debug, Clone, Serialize)]
pub(crate) struct GrepReceipt {
    pub command: &'static str,
    pub path: String,
    pub pattern: String,
    pub fixed: bool,
    pub ignore_case: bool,
    pub files_only: bool,
    pub files: Vec<GrepFileReceipt>,
    pub matches: Vec<GrepMatchReceipt>,
    pub hits: usize,
    pub files_count: usize,
    pub scanned: usize,
    pub skipped_binary: usize,
    pub truncated: bool,
    pub lossy: bool,
    pub context: usize,
    pub max: usize,
}

impl GrepReceipt {
    /// 目的：给人看的回执：文件列表（含版本）→ 命中行（`路径:行号:正文`）与上下文行（`路径-行号-正文`）→ 统计与截断说明。
    pub(crate) fn to_text(&self) -> String {
        let mut out = String::new();
        out.push_str(&format!("path: {}\npattern: {}\n", self.path, self.pattern));
        out.push_str("files:\n");
        if self.files.is_empty() {
            out.push_str("（没有命中）\n");
        }
        for file in &self.files {
            out.push_str(&format!(
                "{}\thits: {}\tversion: {}\n",
                file.path, file.hits, file.version
            ));
        }
        if !self.files_only {
            out.push_str("matches:\n");
            for row in &self.matches {
                let sep = if row.hit { ':' } else { '-' };
                out.push_str(&format!(
                    "{}{}{}{}{}\n",
                    row.path, sep, row.line, sep, row.text
                ));
            }
        }
        out.push_str(&format!(
            "stats: hits={} files={} scanned={} skipped_binary={} truncated={}\n",
            self.hits, self.files_count, self.scanned, self.skipped_binary, self.truncated
        ));
        if self.truncated {
            out.push_str(&format!(
                "note: 已达到 --max={} 的命中上限；后续文件不再扫描，可能还有命中未列出（可增大 --max 或缩窄范围）。\n",
                self.max
            ));
        }
        if self.lossy {
            out.push_str("note: 部分文件含非法 UTF-8 字节，正文按替换字符显示。\n");
        }
        out
    }
}

struct Target {
    path: PathBuf,
    display: String,
}

/// 目的：前 8 KiB 里出现 NUL 就当二进制（与 rg / git 的判据同源）。
fn probe_binary(head: &[u8]) -> bool {
    head.iter().take(8 * 1024).any(|byte| *byte == 0)
}

/// 目的：grep 的执行体：找目标文件、逐文件匹配、汇总回执；读盘失败返回 `GrepFault`。
pub(crate) fn run_grep(opts: &GrepOptions) -> Result<GrepReceipt, GrepFault> {
    let matcher = build_matcher(&opts.pattern, opts.fixed, opts.ignore_case)?;
    let globs = build_globs(&opts.globs)?;
    let max = opts.max.max(1);
    let meta = match std::fs::metadata(&opts.path) {
        Ok(meta) => meta,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(GrepFault::missing(&opts.path));
        }
        Err(e) => return Err(GrepFault::io(&opts.path, e)),
    };
    let mut targets: Vec<Target> = Vec::new();
    if meta.is_file() {
        targets.push(Target {
            path: opts.path.clone(),
            display: paths::display(&opts.path),
        });
    } else if meta.is_dir() {
        // 先确认根目录能读：根都打不开时按错误退出，而不是冒充「没有命中」。
        if let Err(e) = std::fs::read_dir(&opts.path) {
            return Err(GrepFault::io(&opts.path, e));
        }
        let mut builder = WalkBuilder::new(&opts.path);
        builder
            .hidden(!opts.hidden)
            .ignore(!opts.no_ignore)
            .git_ignore(!opts.no_ignore)
            .git_exclude(!opts.no_ignore)
            .git_global(false)
            .parents(false)
            .require_git(false)
            .follow_links(false)
            .sort_by_file_path(|a, b| a.cmp(b));
        for item in builder.build() {
            let Ok(entry) = item else { continue };
            if entry.depth() == 0 {
                continue;
            }
            if !entry
                .file_type()
                .map(|kind| kind.is_file())
                .unwrap_or(false)
            {
                continue;
            }
            let rel = entry
                .path()
                .strip_prefix(&opts.path)
                .unwrap_or(entry.path());
            let rel_display = paths::display(rel);
            if !glob_ok(&globs, &rel_display) {
                continue;
            }
            targets.push(Target {
                path: entry.path().to_path_buf(),
                display: paths::display(&opts.path.join(rel)),
            });
        }
        targets.sort_by(|a, b| a.display.cmp(&b.display));
    } else {
        return Err(GrepFault {
            message: format!("{} 既不是文件也不是目录。", paths::display(&opts.path)),
            usage: false,
        });
    }
    let mut files: Vec<GrepFileReceipt> = Vec::new();
    let mut rows: Vec<GrepMatchReceipt> = Vec::new();
    let mut total_hits = 0usize;
    let mut scanned = 0usize;
    let mut skipped_binary = 0usize;
    let mut truncated = false;
    let mut lossy = false;
    for target in &targets {
        if total_hits >= max {
            truncated = true;
            break;
        }
        let bytes = std::fs::read(&target.path).map_err(|e| GrepFault::io(&target.path, e))?;
        scanned += 1;
        if probe_binary(&bytes) {
            skipped_binary += 1;
            continue;
        }
        let file_lossy = std::str::from_utf8(&bytes).is_err();
        lossy |= file_lossy;
        let text = String::from_utf8_lossy(&bytes);
        let all: Vec<&str> = text.lines().collect();
        let room = max - total_hits;
        let mut hit_indices: Vec<usize> = Vec::new();
        let mut more = false;
        for (i, line) in all.iter().enumerate() {
            if matcher.is_hit(line) {
                if hit_indices.len() < room {
                    hit_indices.push(i);
                } else {
                    more = true;
                    break;
                }
            }
        }
        if hit_indices.is_empty() {
            continue;
        }
        let version = content_hash(&bytes);
        let displayed = hit_indices.len();
        total_hits += displayed;
        truncated |= more;
        if !opts.files_only {
            let hit_set: BTreeSet<usize> = hit_indices.iter().copied().collect();
            let mut last: Option<usize> = None;
            for &hit in &hit_indices {
                let from = hit.saturating_sub(opts.context);
                let to = (hit + opts.context).min(all.len() - 1);
                for (i, text) in all.iter().enumerate().skip(from).take(to - from + 1) {
                    if last.is_some_and(|seen| i <= seen) {
                        continue;
                    }
                    rows.push(GrepMatchReceipt {
                        path: target.display.clone(),
                        line: i + 1,
                        text: (*text).to_string(),
                        hit: hit_set.contains(&i),
                    });
                    last = Some(i);
                }
            }
        }
        files.push(GrepFileReceipt {
            path: target.display.clone(),
            version,
            hits: displayed,
            truncated: more,
        });
    }
    Ok(GrepReceipt {
        command: "grep",
        path: paths::display(&opts.path),
        pattern: opts.pattern.clone(),
        fixed: opts.fixed,
        ignore_case: opts.ignore_case,
        files_only: opts.files_only,
        files_count: files.len(),
        files,
        matches: rows,
        hits: total_hits,
        scanned,
        skipped_binary,
        truncated,
        lossy,
        context: opts.context,
        max,
    })
}
