//! 目的：虚拟机 guest 内的轻量 `solomni work` 客户端（宿主安装为 `solomni`；也可直接作为 `solomni-work` 调）。
//! 约束：与宿主 CLI 共用同一份 crate 逻辑与端点协议；没有端点配置时退回本地 work。

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("work") {
        args.remove(0);
    }
    std::process::exit(solomni_work::cli::run(&args));
}
