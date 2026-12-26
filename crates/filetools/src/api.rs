//! 目的：solomni-filetools 的功能 API——参数已是类型化值，返回文本 + JSON 两种回执供上层选择。
//! 管：每个文件操作的前置用法检查、锁内事务调用、回执与错误形状（代码 / 文本 / JSON）。
//! 不管：argv、旗语、帮助与退出码（产品命令层）；锁、暂存与发布（solomni-fs）。
//! 联动：产品 `filetools` 单元把统一 schema 的参数转成这里的调用；本库不再公开 run。

use crate::error::{FS_INVALID_UTF8, Fault};
use crate::{diff, grep, ops, patch, paths, read};
use serde::Serialize;
use serde_json::Value;
use solomni_fs::hash::is_content_hash;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// 目的：一条成功回执的两种写法——给人读的 text 与给机器读的 json；code 是 grep 约定的成功语义。
#[derive(Debug, Clone)]
pub struct Reply {
    pub text: String,
    pub json: Value,
    pub code: i32,
}

/// 目的：一次调用的失败——已渲染成终端文案，并带退出码（用法 2 / 业务 1）。
#[derive(Debug, Clone)]
pub struct Failure {
    pub code: i32,
    pub text: String,
}

impl Failure {
    fn usage(message: impl Into<String>) -> Failure {
        Failure {
            code: 2,
            text: format!(
                "[用法] {}\n用 \"solomni filetools <命令> --help\" 查看该命令的用法。\n",
                message.into()
            ),
        }
    }

    fn runtime(fault: Fault) -> Failure {
        Failure {
            code: 1,
            text: format!("[错误] [{}] {}\n", fault.code, fault.message),
        }
    }

    fn grep(message: String) -> Failure {
        Failure {
            code: 2,
            text: format!("[错误] {message}\n"),
        }
    }
}

fn ok<T: Serialize>(receipt: &T, text: String, code: i32) -> Result<Reply, Failure> {
    let json = serde_json::to_value(receipt)
        .map_err(|e| Failure::usage(format!("结果无法序列化为 JSON：{e}")))?;
    Ok(Reply { text, json, code })
}

fn expect_hash(raw: &str, option: &str) -> Result<String, Failure> {
    let value = raw.trim();
    if !is_content_hash(value) {
        return Err(Failure::usage(format!(
            "{option} 必须是整份文件原始字节的 SHA-256（64 位小写十六进制）；收到：{raw:?}。可用 read 回执里的 version。"
        )));
    }
    Ok(value.to_string())
}

fn optional_expect(raw: Option<&str>, option: &str) -> Result<Option<String>, Failure> {
    match raw {
        Some(raw) => Ok(Some(expect_hash(raw, option)?)),
        None => Ok(None),
    }
}

fn read_input_bytes(path: &Path) -> Result<Vec<u8>, Failure> {
    std::fs::read(path).map_err(|error| Failure::runtime(Fault::io(path, error)))
}

fn read_input_text(path: &Path) -> Result<String, Failure> {
    let bytes = read_input_bytes(path)?;
    String::from_utf8(bytes).map_err(|_| Failure::runtime(Fault::invalid_utf8(path)))
}

fn text_source(
    inline: Option<&str>,
    file: Option<&Path>,
    inline_name: &str,
    file_name: &str,
    what: &str,
) -> Result<Option<String>, Failure> {
    match (inline, file) {
        (Some(_), Some(_)) => Err(Failure::usage(format!(
            "{inline_name} 与 {file_name} 只能给一个（{what}）"
        ))),
        (Some(text), None) => Ok(Some(text.to_string())),
        (None, Some(path)) => Ok(Some(read_input_text(path)?)),
        (None, None) => Ok(None),
    }
}

/// 目的：read —— 按行窗口读文本；回执带整文件版本。
pub fn read(path: &Path, offset: usize, limit: usize) -> Result<Reply, Failure> {
    let receipt = read::read_file(path, offset, limit).map_err(Failure::runtime)?;
    ok(&receipt, receipt.to_text(), 0)
}

/// 目的：list —— 列目录。
pub fn list(path: &Path) -> Result<Reply, Failure> {
    let receipt = read::list_dir(path).map_err(Failure::runtime)?;
    ok(&receipt, receipt.to_text(), 0)
}

/// 目的：grep 的已校验输入。
#[derive(Debug, Clone, Default)]
pub struct GrepRequest {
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

/// 目的：grep —— 搜索文件或目录递归；没有命中仍是成功回执，code = 1。
pub fn grep(request: &GrepRequest) -> Result<Reply, Failure> {
    let options = grep::GrepOptions {
        path: request.path.clone(),
        pattern: request.pattern.clone(),
        globs: request.globs.clone(),
        ignore_case: request.ignore_case,
        fixed: request.fixed,
        context: request.context,
        max: request.max,
        files_only: request.files_only,
        hidden: request.hidden,
        no_ignore: request.no_ignore,
    };
    let receipt = grep::run_grep(&options).map_err(|fault| {
        if fault.usage {
            Failure::usage(fault.message)
        } else {
            Failure::grep(fault.message)
        }
    })?;
    let code = if receipt.hits == 0 { 1 } else { 0 };
    ok(&receipt, receipt.to_text(), code)
}

/// 目的：diff —— 只读比较两份文本文件。
pub fn diff(old: &Path, new: &Path, context: usize) -> Result<Reply, Failure> {
    let receipt = diff::diff_files(old, new, context).map_err(Failure::runtime)?;
    ok(&receipt, receipt.to_text(), 0)
}

/// 目的：write —— 新建，或带 expect 整份覆盖。
pub fn write(
    path: &Path,
    content: Option<&str>,
    content_file: Option<&Path>,
    expect: Option<&str>,
) -> Result<Reply, Failure> {
    if content.is_some() && content_file.is_some() {
        return Err(Failure::usage("content 与 content_file 只能二选一"));
    }
    let bytes = match (content, content_file) {
        (Some(text), None) => text.as_bytes().to_vec(),
        (None, Some(file)) => read_input_bytes(file)?,
        _ => {
            return Err(Failure::usage(
                "filetools write 需要 content 或 content_file（统一入口不读 stdin）",
            ));
        }
    };
    if std::str::from_utf8(&bytes).is_err() {
        return Err(Failure::runtime(Fault::new(
            FS_INVALID_UTF8,
            "要写入的内容不是合法 UTF-8：write 只写 UTF-8 文本。",
        )));
    }
    let expect = optional_expect(expect, "--expect")?;
    let receipt = ops::write_file(path, &bytes, expect.as_deref()).map_err(Failure::runtime)?;
    ok(&receipt, receipt.to_text(), 0)
}

/// 目的：edit —— 锁内版本匹配后按字面锚点替换（或 dry-run 预览）。
#[allow(clippy::too_many_arguments)]
pub fn edit(
    path: &Path,
    expect: &str,
    old: Option<&str>,
    new: Option<&str>,
    old_file: Option<&Path>,
    new_file: Option<&Path>,
    replace_all: bool,
    dry_run: bool,
) -> Result<Reply, Failure> {
    let expect = expect_hash(expect, "--expect")?;
    let old = text_source(old, old_file, "old", "old_file", "edit 的锚点原文")?
        .ok_or_else(|| Failure::usage("edit 缺少 old 文本或 old_file"))?;
    let new = text_source(new, new_file, "new", "new_file", "替换文本")?
        .ok_or_else(|| Failure::usage("edit 缺少 new 文本或 new_file（删除锚点用 new = 空串）"))?;
    if old.is_empty() {
        return Err(Failure::usage("old 不能为空：锚点必须是非空原文"));
    }
    let outcome = ops::edit_file(path, &expect, &old, &new, replace_all, dry_run)
        .map_err(Failure::runtime)?;
    match outcome {
        ops::EditOutcome::Written(receipt) => ok(&receipt, receipt.to_text(), 0),
        ops::EditOutcome::Preview(preview) => ok(&preview, preview.to_text(), 0),
    }
}

/// 目的：delete —— 锁内版本匹配后删除普通文件。
pub fn delete(path: &Path, expect: &str) -> Result<Reply, Failure> {
    let expect = expect_hash(expect, "--expect")?;
    let receipt = ops::delete_file(path, &expect).map_err(Failure::runtime)?;
    ok(&receipt, receipt.to_text(), 0)
}

/// 目的：move —— 源必须带 expect；目标存在还必须带 expect_dest。
pub fn move_file(
    from: &Path,
    to: &Path,
    expect: &str,
    expect_dest: Option<&str>,
) -> Result<Reply, Failure> {
    let expect = expect_hash(expect, "--expect")?;
    let expect_dest = optional_expect(expect_dest, "--expect-dest")?;
    if ops::is_same_path(from, to).map_err(Failure::runtime)? {
        return Err(Failure::usage("move 的源和目标不能是同一个路径"));
    }
    let receipt =
        ops::move_file(from, to, &expect, expect_dest.as_deref()).map_err(Failure::runtime)?;
    ok(&receipt, receipt.to_text(), 0)
}

/// 目的：patch —— 从文件读补丁正文并应用（全有或全无）。
pub fn patch(file: &Path, dry_run: bool) -> Result<Reply, Failure> {
    let bytes = read_input_bytes(file)?;
    let body = String::from_utf8(bytes)
        .map_err(|_| Failure::runtime(Fault::new(FS_INVALID_UTF8, "补丁正文不是合法 UTF-8。")))?;
    let blocks = patch::parse(&body).map_err(|error| Failure::usage(error.to_string()))?;
    let mut resolved: Vec<PathBuf> = Vec::with_capacity(blocks.len());
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    for (index, block) in blocks.iter().enumerate() {
        let label = Path::new(block.path());
        let abs = paths::resolve(label).map_err(Failure::runtime)?;
        if let Some(first) = seen.insert(paths::key(&abs), index + 1) {
            return Err(Failure::usage(format!(
                "同一路径在补丁里出现了两次：{}（第 {} 块与第 {} 块，第 {} 行起）；重复路径拒绝，整笔不写。",
                paths::display(label),
                first,
                index + 1,
                block.line()
            )));
        }
        resolved.push(abs);
    }
    let outcome = ops::apply_patch(&blocks, &resolved, dry_run).map_err(Failure::runtime)?;
    match outcome {
        ops::PatchOutcome::Written(receipt) => ok(&receipt, receipt.to_text(), 0),
        ops::PatchOutcome::Preview(preview) => ok(&preview, preview.to_text(), 0),
    }
}
