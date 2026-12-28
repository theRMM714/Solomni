//! 目的：work 端点的集成契约——本地 IPC 与共享邮箱服务同一命令、拒绝错误凭证、客户端入口落位。
//! 管：只覆盖 `solomni_work::endpoint` 的公开契约；隔离落点与清理在本文件内。
//! 不管：具体 work 命令的语义与权限（由调用方 handler 决定）。
//! 联动：经 `solomni_work::endpoint` 公开面驱动；`cargo test -p solomni-work` 自动发现。

use solomni_work::api::CliOutcome;
use solomni_work::endpoint::{
    CONFIG_REL, EndpointConfig, EndpointHandler, install_clients, serve_sandbox, try_remote_at,
};
use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

struct TempRoot(PathBuf);

impl TempRoot {
    fn new(tag: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "solomni-work-endpoint-{tag}-{}-{}",
            std::process::id(),
            NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
        ));
        let _ = fs::remove_dir_all(&path);
        fs::create_dir_all(&path).expect("建端点用例隔离根");
        Self(path)
    }
}

impl Drop for TempRoot {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// 目的：本地 IPC 与共享邮箱都服务同一条命令；错误凭证被端点拒绝。
#[test]
fn local_and_mailbox_transports_serve_the_same_command() {
    let sandbox = TempRoot::new("sandbox");
    let handler: EndpointHandler = Arc::new(|args| {
        Ok(CliOutcome {
            code: 0,
            stdout: args.join(" "),
            stderr: String::new(),
        })
    });
    let server = serve_sandbox(&sandbox.0, handler).unwrap();
    let config_path = sandbox.0.join(CONFIG_REL);
    let text = fs::read_to_string(&config_path).expect("端点配置");
    let config: EndpointConfig = serde_json::from_str(&text).expect("端点配置是 JSON");
    assert!(
        config.name.len() <= 107,
        "本地 IPC 名要能进入 Linux 抽象命名空间（≤107 字节）：{}",
        config.name
    );
    let args = vec!["status".to_string(), "--json".to_string()];
    let local = try_remote_at(&sandbox.0, &args).expect("本地 IPC");
    assert_eq!(local.code, 0, "本地 IPC 正常返回：{}", local.stderr);
    assert_eq!(local.stdout, "status --json");

    // 本地 IPC 名不通时回落到共享邮箱：同一个端点在另一条传输上给出同样结果。
    let mut mailbox_only = config.clone();
    mailbox_only.name = format!(
        "solomni-work-missing-{}-{}",
        std::process::id(),
        NEXT_TEMP.fetch_add(1, Ordering::Relaxed)
    );
    fs::write(
        &config_path,
        serde_json::to_string_pretty(&mailbox_only).unwrap(),
    )
    .expect("改端点配置");
    let mail = try_remote_at(&sandbox.0, &args).expect("共享邮箱");
    assert_eq!(mail.code, 0, "共享邮箱正常返回：{}", mail.stderr);
    assert_eq!(mail.stdout, "status --json");

    let mut wrong = config;
    wrong.token = "wrong".to_string();
    fs::write(&config_path, serde_json::to_string_pretty(&wrong).unwrap()).expect("改端点配置");
    let rejected = try_remote_at(&sandbox.0, &args).expect("错误凭证也应由端点回应");
    assert_eq!(rejected.code, 1, "错误凭证必须被端点拒绝");
    drop(server);
}

/// 目的：安装客户端时先落等待入口，再复制真实宿主二进制。
#[test]
fn install_clients_places_waiting_shim_and_host_binary() {
    let sandbox = TempRoot::new("clients");
    let src_root = TempRoot::new("client-src");
    let src = src_root.0.join("stub");
    fs::write(&src, b"stub").unwrap();
    install_clients(&sandbox.0, &src, None).unwrap();
    let bin = sandbox.0.join(".work").join("bin");
    let shim = if std::env::consts::EXE_SUFFIX.is_empty() {
        bin.join("solomni")
    } else {
        bin.join("solomni.cmd")
    };
    assert!(
        shim.is_file(),
        "入口应在真实客户端之前落位：{}",
        shim.display()
    );
    let body = fs::read_to_string(&shim).unwrap();
    assert!(body.contains("solomni-bin"), "入口应等待真实客户端：{body}");
    assert!(
        bin.join(format!("solomni-bin{}", std::env::consts::EXE_SUFFIX))
            .is_file(),
        "真实客户端应已复制"
    );
}
