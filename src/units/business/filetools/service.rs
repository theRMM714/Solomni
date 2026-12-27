//! 目的：filetools 命令的参数对象 → solomni-filetools 类型化功能 API 的适配。
//! 管：统一 schema 已校验的 JSON 参数拆成调用参数、文本或 JSON 回执的选择、退出码回传。
//! 不管：参数类型与越界（统一 `Op` schema 已校验）、文件操作规则（solomni-filetools）。
//! 联动：api 调本模块；solomni-filetools::api 提供 read / list / grep / 各文件操作实现。

use super::api::Reply;
use serde_json::Value;
use solomni_filetools::api as ft;
use std::path::{Path, PathBuf};

fn text<'a>(args: &'a Value, name: &str) -> Option<&'a str> {
    args.get(name).and_then(Value::as_str)
}

fn flag(args: &Value, name: &str) -> bool {
    args.get(name).and_then(Value::as_bool).unwrap_or(false)
}

fn number(args: &Value, name: &str, default: usize) -> usize {
    args.get(name)
        .and_then(Value::as_u64)
        .map(|v| v as usize)
        .unwrap_or(default)
}

fn path<'a>(args: &'a Value, name: &str) -> Option<&'a Path> {
    text(args, name).map(Path::new)
}

fn greps(args: &Value) -> ft::GrepRequest {
    let globs = args
        .get("glob")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect()
        })
        .unwrap_or_default();
    ft::GrepRequest {
        path: text(args, "path").unwrap_or_default().into(),
        pattern: text(args, "pattern").unwrap_or_default().to_string(),
        globs,
        ignore_case: flag(args, "ignore_case"),
        fixed: flag(args, "fixed"),
        context: number(args, "context", 0),
        max: number(args, "max", 200),
        files_only: flag(args, "files_only"),
        hidden: flag(args, "hidden"),
        no_ignore: flag(args, "no_ignore"),
    }
}

fn call(id: &str, args: &Value) -> Result<ft::Reply, ft::Failure> {
    match id {
        "filetools_read" => ft::read(
            path(args, "path").unwrap_or(Path::new("")),
            number(args, "offset", 1),
            number(args, "limit", 2000),
        ),
        "filetools_list" => ft::list(path(args, "path").unwrap_or(Path::new(""))),
        "filetools_grep" => ft::grep(&greps(args)),
        "filetools_diff" => ft::diff(
            path(args, "old").unwrap_or(Path::new("")),
            path(args, "new").unwrap_or(Path::new("")),
            number(args, "context", 3),
        ),
        "filetools_write" => {
            let has_content = text(args, "content").is_some();
            let has_file = text(args, "content_file").is_some();
            if !has_content && !has_file {
                return Err(ft::Failure {
                    code: 2,
                    text: "[用法] filetools write 需要 content 或 content_file（统一入口不读 stdin）\n".to_string(),
                });
            }
            ft::write(
                path(args, "path").unwrap_or(Path::new("")),
                text(args, "content"),
                path(args, "content_file"),
                text(args, "expect"),
            )
        }
        "filetools_edit" => ft::edit(
            path(args, "path").unwrap_or(Path::new("")),
            text(args, "expect").unwrap_or(""),
            text(args, "old"),
            text(args, "new"),
            path(args, "old_file"),
            path(args, "new_file"),
            flag(args, "replace_all"),
            flag(args, "dry_run"),
        ),
        "filetools_delete" => ft::delete(
            path(args, "path").unwrap_or(Path::new("")),
            text(args, "expect").unwrap_or(""),
        ),
        "filetools_move" => ft::move_file(
            path(args, "from").unwrap_or(Path::new("")),
            path(args, "to").unwrap_or(Path::new("")),
            text(args, "expect").unwrap_or(""),
            text(args, "expect_dest"),
        ),
        "filetools_patch" => {
            let Some(file) = path(args, "file") else {
                return Err(ft::Failure {
                    code: 2,
                    text: "[用法] filetools patch 需要 file（统一入口不读 stdin）\n".to_string(),
                });
            };
            ft::patch(file, flag(args, "dry_run"))
        }
        other => Err(ft::Failure {
            code: 2,
            text: format!("[用法] 未知 filetools 命令：{other}\n"),
        }),
    }
}

/// 目的：fence_env 放进子进程的只读范围上下文（JSON）——给越界失败的分类和“允许的根”回执用。
/// 约束：不拿它授权；路径是否真能用仍由围栏的 OS 机制决定。
struct FenceScope {
    read: Vec<PathBuf>,
    write: Vec<PathBuf>,
}

impl FenceScope {
    fn from_env() -> Option<Self> {
        let raw = crate::kernel::api::env::var("SOLOMNI_FENCE_SCOPE")?;
        Self::from_json(&raw)
    }

    fn from_json(raw: &str) -> Option<Self> {
        let value: Value = serde_json::from_str(raw).ok()?;
        let paths = |key: &str| -> Option<Vec<PathBuf>> {
            value
                .get(key)?
                .as_array()?
                .iter()
                .map(|v| v.as_str().map(PathBuf::from))
                .collect()
        };
        let read = paths("read")?;
        let write = paths("write")?;
        if read.is_empty() && write.is_empty() {
            return None;
        }
        Some(FenceScope { read, write })
    }

    /// 目的：目标是否落在给定根下；within 会走真实路径（盘符视图、junction、大小写别名都统一）。
    fn contains(roots: &[PathBuf], path: &Path) -> bool {
        roots
            .iter()
            .any(|root| crate::kernel::api::fs::within(root, path).is_ok())
    }

    fn allows_read(&self, path: &Path) -> bool {
        Self::contains(&self.read, path) || Self::contains(&self.write, path)
    }
}

fn scope_roots_text(roots: &[PathBuf]) -> String {
    if roots.is_empty() {
        "（无）".to_string()
    } else {
        roots
            .iter()
            .map(|p| p.to_string_lossy().into_owned())
            .collect::<Vec<_>>()
            .join("；")
    }
}

/// 目的：把 OS 围栏拒绝（FS_IO）改判成明确的越界码，并带上这次允许的根；只有 fence_env 带了范围才做。
/// 约束：路径不在根内且不是可由用户修的冲突；不改是范围内的普通 IO 错误。
fn classify_out_of_scope(failure: ft::Failure) -> ft::Failure {
    let Some(scope) = FenceScope::from_env() else {
        return failure;
    };
    rewrite_out_of_scope(failure, &scope)
}

fn rewrite_out_of_scope(failure: ft::Failure, scope: &FenceScope) -> ft::Failure {
    if failure.code != 1 {
        return failure;
    }
    let Some(body) = failure.text.strip_prefix("[错误] [FS_IO] ") else {
        return failure;
    };
    let body = body.trim_end_matches('\n');
    let (path_text, write) = if let Some((path, _)) = body.split_once(" 写盘失败：") {
        (path, true)
    } else if let Some((path, _)) = body.split_once(" 读写失败：") {
        (path, false)
    } else {
        return failure;
    };
    let path = Path::new(path_text);
    let inside = if write {
        FenceScope::contains(&scope.write, path)
    } else {
        scope.allows_read(path)
    };
    if inside {
        return failure;
    }
    let (action, note, roots) = if write {
        ("写入", "没有写盘", &scope.write)
    } else {
        ("读取", "没有执行", &scope.read)
    };
    ft::Failure {
        code: 1,
        text: format!(
            "[错误] [FS_OUTSIDE] {path_text} 不在本次允许{action}的根目录内。允许的根目录：{}。{note}；这是围栏范围限制，换名重试不会改变，请只在上述根目录内操作。\n",
            scope_roots_text(roots)
        ),
    }
}

pub(super) fn run(id: &str, args: &Value, json: bool) -> Reply {
    match call(id, args) {
        Ok(reply) => Reply {
            text: if json {
                format!(
                    "{}\n",
                    serde_json::to_string_pretty(&reply.json).unwrap_or_default()
                )
            } else {
                reply.text
            },
            code: reply.code,
        },
        Err(failure) => {
            let failure = classify_out_of_scope(failure);
            Reply {
                text: failure.text,
                code: failure.code,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn out_of_scope_io_gets_fs_outside_and_the_allowed_roots() {
        let base = std::env::temp_dir().join(format!("solomni-ft-scope-{}", std::process::id()));
        let root = base.join("allowed");
        std::fs::create_dir_all(&root).expect("mkdir root");
        let outside = base.join("escape.txt");
        let inside = root.join("ok.txt");
        let parsed = FenceScope::from_json(
            &serde_json::json!({"read": [root.to_string_lossy()], "write": [root.to_string_lossy()]})
                .to_string(),
        )
        .expect("scope JSON 要能解析");
        assert_eq!(parsed.write, vec![root.clone()]);
        let scope = FenceScope {
            read: vec![root.clone()],
            write: vec![root.clone()],
        };
        let write_failure = |path: &Path| ft::Failure {
            code: 1,
            text: format!(
                "[错误] [FS_IO] {} 写盘失败：当文件已存在时，无法创建该文件。 (os error 183)\n",
                path.display()
            ),
        };
        let got = rewrite_out_of_scope(write_failure(&outside), &scope);
        assert!(got.text.contains("[FS_OUTSIDE]"), "{}", got.text);
        assert!(got.text.contains("允许的根目录"), "{}", got.text);
        assert!(
            got.text.contains(&root.display().to_string()),
            "{}",
            got.text
        );
        assert!(got.text.contains("没有写盘"), "{}", got.text);
        assert_eq!(
            rewrite_out_of_scope(write_failure(&inside), &scope).text,
            write_failure(&inside).text,
            "根内的普通 IO 错误不能改判为越界"
        );

        let read_failure = |path: &Path| ft::Failure {
            code: 1,
            text: format!(
                "[错误] [FS_IO] {} 读写失败：拒绝访问。 (os error 5)\n",
                path.display()
            ),
        };
        let got = rewrite_out_of_scope(read_failure(&outside), &scope);
        assert!(got.text.contains("[FS_OUTSIDE]"), "{}", got.text);
        assert_eq!(
            rewrite_out_of_scope(read_failure(&inside), &scope).text,
            read_failure(&inside).text
        );

        let read_only = FenceScope {
            read: vec![root.clone()],
            write: Vec::new(),
        };
        let got = rewrite_out_of_scope(write_failure(&inside), &read_only);
        assert!(got.text.contains("[FS_OUTSIDE]"), "{}", got.text);
        assert!(
            got.text.contains("（无）"),
            "没有写根时也要说清楚：{}",
            got.text
        );
        let _ = std::fs::remove_dir_all(&base);
    }
}
