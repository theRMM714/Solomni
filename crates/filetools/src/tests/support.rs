//! 目的：filetools 单测的共享夹具——每个用例一个独立临时目录，经公开类型化 API 执行并捕获回执。
//! 管：`Scratch`（临时目录与读写辅助）、`Outcome`（退出码 / 文本 / JSON 的统一断言）、版本提取辅助。
//! 不管：被测逻辑本身；测试结束后临时目录与一次性补丁文件自动清理。
//! 联动：`tests/` 下各用例文件共用这里；不经过任何测试专用 CLI 或帮助实现。

use crate::api::{Failure, Reply};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

/// 目的：一个用例独占的临时目录；离开作用域时删除。
pub(crate) struct Scratch {
    root: PathBuf,
}

impl Scratch {
    /// 目的：建一个带 `tag` 的唯一临时目录（进程号 + 原子计数；先清掉同名残留）。
    pub(crate) fn new(tag: &str) -> Scratch {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let root = std::env::temp_dir().join(format!(
            "solomni-filetools-{}-{}-{}",
            std::process::id(),
            tag,
            n
        ));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("创建测试临时目录");
        Scratch { root }
    }

    /// 目的：临时目录根路径。
    pub(crate) fn root(&self) -> &Path {
        &self.root
    }

    /// 目的：目录内一个相对路径的绝对 PathBuf。
    pub(crate) fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    /// 目的：传给外部接口 / 补丁正文的聚合路径字符串（宿主分隔符）。
    pub(crate) fn arg(&self, rel: &str) -> String {
        self.path(rel).to_string_lossy().into_owned()
    }

    /// 目的：回执里应出现的路径写法（统一 `/`）。
    pub(crate) fn shown(&self, rel: &str) -> String {
        self.path(rel).to_string_lossy().replace('\\', "/")
    }

    /// 目的：在临时目录里写一份文件（父目录按需建）。
    pub(crate) fn write(&self, rel: &str, content: &[u8]) {
        let path = self.path(rel);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("创建父目录");
        }
        std::fs::write(&path, content).expect("写测试文件");
    }

    /// 目的：读一份原始字节。
    pub(crate) fn read(&self, rel: &str) -> Vec<u8> {
        std::fs::read(self.path(rel)).expect("读测试文件")
    }

    /// 目的：按 UTF-8 读回文本。
    pub(crate) fn text(&self, rel: &str) -> String {
        String::from_utf8(self.read(rel)).expect("测试文件应为 UTF-8")
    }

    /// 目的：路径是否存在。
    pub(crate) fn exists(&self, rel: &str) -> bool {
        self.path(rel).exists()
    }

    /// 目的：临时目录根下的直接子项名字（排序）；用来确认失败时没有落下暂存临时文件。
    pub(crate) fn names(&self) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(&self.root)
            .expect("列测试目录")
            .map(|item| {
                item.expect("目录项")
                    .file_name()
                    .to_string_lossy()
                    .into_owned()
            })
            .collect();
        names.sort();
        names
    }

    /// 目的：把补丁正文写到临时目录外的一次性文件，再走公开 `api::patch`。
    pub(crate) fn apply_patch(&self, body: &str, dry_run: bool) -> Outcome {
        let patch = PatchFile::new(body);
        done(crate::api::patch(&patch.path, dry_run))
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// 目的：一次调用的一次性补丁文件；离开作用域时删除，不混进用例目录。
struct PatchFile {
    path: PathBuf,
}

impl PatchFile {
    fn new(body: &str) -> PatchFile {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let n = NEXT.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "solomni-filetools-patch-{}-{}.patch",
            std::process::id(),
            n
        ));
        std::fs::write(&path, body).expect("写一次性补丁文件");
        PatchFile { path }
    }
}

impl Drop for PatchFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// 目的：类型化 API 的一次回执（成功取 text / json，失败取错误文本与 code）。
pub(crate) struct Outcome {
    pub code: i32,
    pub output: String,
    pub json: Value,
}

/// 目的：把 `Result<Reply, Failure>` 统一成一条回执，便于按退出码、文本与 JSON 断言。
pub(crate) fn done(result: Result<Reply, Failure>) -> Outcome {
    match result {
        Ok(reply) => Outcome {
            code: reply.code,
            output: reply.text,
            json: reply.json,
        },
        Err(failure) => Outcome {
            code: failure.code,
            output: failure.text,
            json: Value::Null,
        },
    }
}

impl Outcome {
    /// 目的：断言退出 0。
    pub(crate) fn ok(&self) -> &Outcome {
        self.exit(0);
        self
    }

    /// 目的：断言退出码等于 `want`。
    pub(crate) fn exit(&self, want: i32) -> &Outcome {
        assert_eq!(
            self.code, want,
            "期望退出 {want}，实际 {}；输出：\n{}",
            self.code, self.output
        );
        self
    }

    /// 目的：断言输出包含某段文字。
    pub(crate) fn has(&self, needle: &str) -> &Outcome {
        assert!(
            self.output.contains(needle),
            "期望输出含 {needle:?}，实际：\n{}",
            self.output
        );
        self
    }

    /// 目的：断言输出不含某段文字。
    pub(crate) fn lacks(&self, needle: &str) -> &Outcome {
        assert!(
            !self.output.contains(needle),
            "期望输出不含 {needle:?}，实际：\n{}",
            self.output
        );
        self
    }
}

/// 目的：整份字节的内容哈希（与回执同口径）。
pub(crate) fn sha(bytes: &[u8]) -> String {
    solomni_fs::hash::content_hash(bytes)
}

/// 目的：从 read / write / edit 的文本回执里取第一条 `version: …`。
pub(crate) fn text_version(outcome: &Outcome) -> String {
    outcome
        .output
        .lines()
        .find_map(|line| line.strip_prefix("version: "))
        .unwrap_or_else(|| panic!("回执里没有 version：\n{}", outcome.output))
        .to_string()
}

/// 目的：取这条回执的 JSON 值（失败回执没有 JSON，调用方应先断言成功）。
pub(crate) fn json(outcome: &Outcome) -> Value {
    outcome.json.clone()
}
