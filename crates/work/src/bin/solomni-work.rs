//! 目的：此 crate 不再自带 CLI；solomni work 的命令执行层已迁到产品 versions 单元。
//! 约束：旧 solomni-work guest CLI 制品入口暂留为不可用桩；guest 制品重建归后续任务。

fn main() {
    eprintln!(
        "solomni-work 的 CLI 已迁到产品命令层（solomni work …）；这个旧 guest 二进制入口暂不可用。"
    );
    std::process::exit(2);
}
