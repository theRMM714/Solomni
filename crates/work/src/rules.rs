//! 目的：work 过滤名单（`.workignore`）的唯一语义与规则校验——与 gitignore 同引擎。
//! 管：WORKIGNORE / 种子 / Rules 编译与判定 / check_rule / 上限常量。
//! 不管：目录遍历与内容扫描（util.rs）；规则文件读写（local.rs 的 ignore 用例）。

use ignore::gitignore::{Gitignore, GitignoreBuilder};
use std::path::Path;

pub const WORKIGNORE: &str = ".workignore";

/// 目的：初始规则：版本库元数据、依赖缓存与 clone scratch；.work 自身永远不算内容。
pub const WORKIGNORE_SEED: &str = "\
# 工作区内容过滤：本文件决定哪些路径不算工作区内容（初始导入、未跟踪清单、提交展开与 grep 都按它）。
# 语法同 .gitignore：一行一条规则；# 开头是注释；! 开头表示放行；/ 开头锚定工作区根；dir/ 只匹配目录。
# 由 work_ignore 工具维护；显式点名的单个文件路径不受它限制。
.work
.git
.svn
.hg
node_modules
target
__pycache__
.venv
venv
.clone
# 运行期 HOME/TEMP 与工具缓存可能落在工作区根：这些不是工作区内容。
.tmp
.solomni
AppData
npm-cache
node-compile-cache
.npm
.pnpm-store
.cache
.node-gyp
.pytest_cache
.mypy_cache
.ruff_cache
.tox
.nox
.nuget
.gradle
.m2
.next
.turbo
.parcel-cache
.rustup
.coverage
.DS_Store
Thumbs.db";

pub const MAX_RULE_CHARS: usize = 512;
pub const MAX_RULE_LINES: usize = 200;
pub const MAX_RULE_BYTES: usize = 8 * 1024;

pub struct Rules {
    inner: Option<Gitignore>,
}

impl Rules {
    pub fn compile(root: &Path, text: &str) -> Result<Rules, String> {
        if text.trim().is_empty() {
            return Ok(Rules { inner: None });
        }
        let mut builder = GitignoreBuilder::new(root);
        for (i, line) in text.lines().enumerate() {
            let trimmed = line.trim();
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            if let Err(e) = builder.add_line(None, line) {
                return Err(format!("过滤规则第 {} 行不合法（{}）：{}", i + 1, line, e));
            }
        }
        let gi = builder
            .build()
            .map_err(|e| format!("过滤规则不合法：{}", e))?;
        Ok(Rules { inner: Some(gi) })
    }

    pub fn is_ignored(&self, rel: &str, is_dir: bool) -> bool {
        match &self.inner {
            None => false,
            Some(gi) => matches!(
                gi.matched_path_or_any_parents(Path::new(rel), is_dir),
                ignore::Match::Ignore(_)
            ),
        }
    }
}

pub fn check_rule(line: &str) -> Result<(), String> {
    let t = line.trim();
    if t.is_empty() {
        return Err("过滤规则不能是空行".to_string());
    }
    if t.chars().count() > MAX_RULE_CHARS {
        return Err(format!(
            "过滤规则太长（上限 {} 个字符）：{}",
            MAX_RULE_CHARS, t
        ));
    }
    if t.contains('\0') {
        return Err("过滤规则不能含 NUL 字符".to_string());
    }
    let body = t.strip_prefix('!').unwrap_or(t);
    let mut chars = body.chars();
    let drive =
        matches!((chars.next(), chars.next()), (Some(c), Some(':')) if c.is_ascii_alphabetic());
    if drive || body.starts_with('\\') || body.starts_with("//") {
        return Err(format!(
            "过滤规则只认工作区内的相对路径，不能是绝对路径：{}",
            t
        ));
    }
    if body.split(['/', '\\']).any(|seg| seg == "..") {
        return Err(format!("过滤规则不能跳出工作区（含 ..）：{}", t));
    }
    if matches!(t, "*" | "**" | "/*" | "/**") {
        return Err(format!("这条规则会忽略全部文件，不能这么写：{}", t));
    }
    Ok(())
}

/// 目的：把规则行拼回文本；非空即以换行收尾。
pub fn join_rules(lines: &[String]) -> String {
    if lines.is_empty() {
        return String::new();
    }
    let mut out = lines.join("\n");
    out.push('\n');
    out
}
