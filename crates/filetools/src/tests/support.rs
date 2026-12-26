//! 目的：filetools 单测的共享夹具——每个用例一个独立临时目录，执行走公开 `run` 并捕获退出码与输出。
//! 管：`Scratch`（临时目录与读写辅助）、`Outcome`（退出码 / 输出的断言）、版本 / JSON 提取辅助。
//! 不管：被测逻辑本身；测试结束后目录自动清理。
//! 联动：`tests/` 下各用例文件共用这里。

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

    /// 目的：临时目录根路径的字符串形式（传给 run）。
    pub(crate) fn root_arg(&self) -> String {
        self.root.to_string_lossy().into_owned()
    }

    /// 目的：目录内一个相对路径的绝对 PathBuf。
    pub(crate) fn path(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    /// 目的：传给 `run` 的路径参数（宿主分隔符）。
    pub(crate) fn arg(&self, rel: &str) -> String {
        self.path(rel).to_string_lossy().into_owned()
    }

    /// 目的：回执里应出现的路径写法（统一 `/`）。
    pub(crate) fn shown(&self, rel: &str) -> String {
        self.arg(rel).replace('\\', "/")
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

    /// 目的：没有 stdin 地执行一条命令。
    pub(crate) fn run(&self, args: &[&str]) -> Outcome {
        self.run_stdin(args, b"")
    }

    /// 目的：带 stdin 执行一条命令。
    pub(crate) fn run_stdin(&self, args: &[&str], stdin: &[u8]) -> Outcome {
        let owned: Vec<String> = args.iter().map(|arg| arg.to_string()).collect();
        run_cli(&owned, stdin)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

/// 目的：一次 `run` 的结果：退出码 + 捕获到的 stdout 文本。
pub(crate) struct Outcome {
    pub code: i32,
    pub output: String,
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

/// 目的：执行一条 filetools 命令并捕获输出（stdin 是给定字节）。
pub(crate) fn run_cli(args: &[String], stdin: &[u8]) -> Outcome {
    let mut cursor = std::io::Cursor::new(stdin);
    let mut stdout: Vec<u8> = Vec::new();
    let code = crate::run(args, &mut cursor, &mut stdout);
    Outcome {
        code,
        output: String::from_utf8_lossy(&stdout).into_owned(),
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

/// 目的：把 `--json` 回执解析成 JSON 值，失败时带上原文。
pub(crate) fn json(outcome: &Outcome) -> Value {
    serde_json::from_str(&outcome.output)
        .unwrap_or_else(|error| panic!("不是合法 JSON：{error}\n{}", outcome.output))
}
