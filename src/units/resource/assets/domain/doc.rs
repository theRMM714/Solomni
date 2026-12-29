//! 目的：随包只读固定文档清单——一份文档一个变体，文件名只在这里出现。
//! 管：文档名与文件名的一一对应。
//! 不管：文档形态（各消费方的 `detail` 里）；读盘（`service` 经端口）。
//! 联动：`registry` 读 `Presets`（`agents/`）；命令/工具目录在 `各单元的 commands.yaml` 编译进二进制；契约见 docs/assets/README.md。

/// 目的：随包只读的固定文档。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Doc {
    /// 内置 agent 预设表（`presets.yaml`）：标准与代理两个只读预设。
    Presets,
}

impl Doc {
    /// 目的：文档在 `agents/` 下的文件名。
    pub fn file_name(self) -> &'static str {
        match self {
            Doc::Presets => "presets.yaml",
        }
    }

    /// 目的：消费者写错误文案时用的相对路径（`agents/<文件名>`）。
    /// 返回：静态相对路径，不含宿主目录。
    pub fn label(self) -> &'static str {
        match self {
            Doc::Presets => "agents/presets.yaml",
        }
    }
}
