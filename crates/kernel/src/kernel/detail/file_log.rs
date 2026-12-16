//! 目的：运行日志的输出适配器——`Log` 端口的落盘、级别过滤与多 sink 扇出实现。
//! 管：`FileLog` 每次运行在 `logs/` 下按时间戳建一个文件、逐行追加并对外给出路径；`ThresholdLog` 按最低级别过滤；`FanoutLog` 把同一事件送给多个 sink。
//! 不管：什么时候记、记什么级别（调用方决定）；终端长什么样（由组合根注入的 sink 决定）；日志轮转与归档。
//! 联动：端口在 `crates/kernel/src/kernel/ports.rs`；由入口层的组合根构造（`src/entry/`）。

use crate::kernel::detail::clock;
use crate::kernel::ports::{Log, LogLevel};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

pub struct FileLog {
    file: Mutex<File>,
    /// 目的：本次运行的日志文件路径；清理日志时用它把这一份排除。
    path: PathBuf,
    /// 构造说明（进程参数），写在构造调用方，不占字段。
    _origin: String,
}

impl FileLog {
    /// 目的：创建本次运行的时间戳日志文件（目录由调用方给，内核不派生产品盘面）。
    /// 参数：`dir` 是日志目录；`origin` 是这次运行的说明（进程参数），写进文件头供对账。
    pub fn new(dir: &std::path::Path, origin: &str) -> Result<FileLog, String> {
        fs::create_dir_all(dir).map_err(|e| format!("建日志目录失败：{}", e))?;
        // 时间戳：本地时区的可读名 + 毫秒（防同秒重启覆盖）。
        let now = clock::local_now();
        let name = format!(
            "{:04}{:02}{:02}-{:02}{:02}{:02}-{:03}",
            now.year, now.month, now.day, now.hour, now.minute, now.second, now.millis
        );
        let path: PathBuf = dir.join(name).with_extension("log");
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| format!("建日志文件失败：{}", e))?;
        let mut file = file;
        let _ = writeln!(file, "=== {}（{}）===", origin, path.display());
        Ok(FileLog {
            file: Mutex::new(file),
            path,
            _origin: String::new(),
        })
    }

    /// 目的：本次运行的日志文件路径。
    pub fn path(&self) -> &std::path::Path {
        &self.path
    }

    fn write(&self, level: LogLevel, at: &str, msg: &str) {
        let now = clock::local_now();
        let line = format!(
            "{:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03} [{}] {}: {}\n",
            now.year,
            now.month,
            now.day,
            now.hour,
            now.minute,
            now.second,
            now.millis,
            level.label(),
            at,
            msg
        );
        if let Ok(mut f) = self.file.lock() {
            let _ = f.write_all(line.as_bytes());
            let _ = f.flush();
        }
    }
}

impl Log for FileLog {
    fn debug(&self, at: &str, msg: &str) {
        self.write(LogLevel::Debug, at, msg);
    }
    fn info(&self, at: &str, msg: &str) {
        self.write(LogLevel::Info, at, msg);
    }
    fn warn(&self, at: &str, msg: &str) {
        self.write(LogLevel::Warn, at, msg);
    }
    fn error(&self, at: &str, msg: &str) {
        self.write(LogLevel::Error, at, msg);
    }
    fn purge(&self, name: &str) -> bool {
        let Some(dir) = self.path.parent() else {
            return false;
        };
        if name.is_empty() || name.contains('/') || name.contains('\\') {
            return false;
        }
        if self.path.file_name().and_then(|n| n.to_str()) == Some(name) {
            return false;
        }
        fs::remove_file(dir.join(name)).is_ok()
    }
}

/// 目的：按最低级别过滤的日志适配器——低于阈值的调用不转给内层。
pub struct ThresholdLog {
    inner: Arc<dyn Log + Send + Sync>,
    min: LogLevel,
}

impl ThresholdLog {
    /// 目的：包住一个 sink，只把 `min` 及以上的级别转给它。
    pub fn new(inner: Arc<dyn Log + Send + Sync>, min: LogLevel) -> ThresholdLog {
        ThresholdLog { inner, min }
    }
}

impl Log for ThresholdLog {
    fn debug(&self, at: &str, msg: &str) {
        if LogLevel::Debug >= self.min {
            self.inner.debug(at, msg);
        }
    }
    fn info(&self, at: &str, msg: &str) {
        if LogLevel::Info >= self.min {
            self.inner.info(at, msg);
        }
    }
    fn warn(&self, at: &str, msg: &str) {
        if LogLevel::Warn >= self.min {
            self.inner.warn(at, msg);
        }
    }
    fn error(&self, at: &str, msg: &str) {
        if LogLevel::Error >= self.min {
            self.inner.error(at, msg);
        }
    }
    fn purge(&self, name: &str) -> bool {
        self.inner.purge(name)
    }
}

/// 目的：把同一日志事件送给多个 sink 的适配器。
pub struct FanoutLog {
    sinks: Vec<Arc<dyn Log + Send + Sync>>,
}

impl FanoutLog {
    /// 目的：按给定顺序组合多个 sink；每次调用逐个转发，`purge` 逐个尝试并取是否任一成功。
    pub fn new(sinks: Vec<Arc<dyn Log + Send + Sync>>) -> FanoutLog {
        FanoutLog { sinks }
    }
}

impl Log for FanoutLog {
    fn debug(&self, at: &str, msg: &str) {
        for sink in &self.sinks {
            sink.debug(at, msg);
        }
    }
    fn info(&self, at: &str, msg: &str) {
        for sink in &self.sinks {
            sink.info(at, msg);
        }
    }
    fn warn(&self, at: &str, msg: &str) {
        for sink in &self.sinks {
            sink.warn(at, msg);
        }
    }
    fn error(&self, at: &str, msg: &str) {
        for sink in &self.sinks {
            sink.error(at, msg);
        }
    }
    fn purge(&self, name: &str) -> bool {
        let mut removed = false;
        for sink in &self.sinks {
            removed |= sink.purge(name);
        }
        removed
    }
}
