//! 目的：产品侧的会话 work 受控端点——为每个版本化会话树/agent 沙箱起本地 IPC 与共享目录邮箱，把 CLI 交给核心执行。
//! 管：扫描工作区沙箱、维护端点生命周期、把客户端命令转发到 runtime 句柄。
//! 不管：具体版本行为与权限（versions/session_ops）；传输协议与请求帧（solomni_work::endpoint）。
//! 联动：assembly_boot 在核心起来后启动；agent 沙箱里的 `solomni work` 经端点配置找到这里。

use crate::kernel::ports::Log;
use crate::units::business::runtime::api::Handle;
use crate::units::pure::layout::api as layout;
use solomni_work::endpoint::{EndpointHandler, EndpointServer, install_shims, serve_sandbox};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Duration;

const SCAN_INTERVAL: Duration = Duration::from_millis(20);

/// 目的：启动后台扫描线程（进程退出即随之结束；产品运行期间持续发现新会话树）。
pub(crate) fn start(root: PathBuf, handle: Handle, log: Arc<dyn Log + Send + Sync>) {
    let workspaces = layout::workspaces(&root);
    let _ = thread::Builder::new()
        .name("work-endpoint-scan".to_string())
        .spawn(move || scan(root, workspaces, handle, log));
}

fn scan(root: PathBuf, workspaces: PathBuf, handle: Handle, log: Arc<dyn Log + Send + Sync>) {
    let mut servers: BTreeMap<PathBuf, EndpointServer> = BTreeMap::new();
    let mut failed: BTreeSet<PathBuf> = BTreeSet::new();
    if guest_client_path(&root).is_none() {
        let guests = layout::vm(&root).join("guest");
        let provisioned = fs::read_dir(&guests)
            .map(|mut it| it.next().is_some())
            .unwrap_or(false);
        if provisioned {
            log.warn(
                "entry::work_endpoint",
                "未找到虚拟机 guest 的 Linux solomni-mini 客户端（node build-guest-cli.js 可产出）；guest 内本地 CLI 暂不可用",
            );
        }
    }
    loop {
        let found = discover(&workspaces);
        let alive: BTreeSet<PathBuf> = found.iter().map(|x| x.0.clone()).collect();
        servers.retain(|path, _| alive.contains(path));
        failed.retain(|path| alive.contains(path));
        for (sandbox, tree, agent) in found {
            if servers.contains_key(&sandbox) {
                continue;
            }
            let h = handle.clone();
            let t = tree.clone();
            let a = agent.clone();
            let handler: EndpointHandler = Arc::new(move |args| h.work_endpoint_cli(&t, &a, &args));
            match serve_sandbox(&sandbox, handler) {
                Ok(server) => {
                    servers.insert(sandbox.clone(), server);
                    failed.remove(&sandbox);
                    if let Err(e) = install_shims(&sandbox) {
                        log.warn(
                            "entry::work_endpoint",
                            &format!("放会话 CLI 入口失败（{}）：{e}", sandbox.display()),
                        );
                    }
                    let sandbox_bg = sandbox.clone();
                    let root_bg = root.clone();
                    let log_bg = Arc::clone(&log);
                    let _ = thread::Builder::new()
                        .name(format!("work-client-{}", sandbox.display()))
                        .spawn(move || {
                            if let Err(e) = install_client(&sandbox_bg, &root_bg) {
                                log_bg.warn(
                                    "entry::work_endpoint",
                                    &format!(
                                        "把会话 CLI 放进沙箱失败（{}）：{e}",
                                        sandbox_bg.display()
                                    ),
                                );
                            }
                        });
                }
                Err(e) => {
                    if failed.insert(sandbox.clone()) {
                        log.warn(
                            "entry::work_endpoint",
                            &format!("起会话 work 端点失败（{}）：{e}", sandbox.display()),
                        );
                    }
                }
            }
        }
        thread::sleep(SCAN_INTERVAL);
    }
}

/// 目的：发现当前版本化工作区下的所有会话树 agent 沙箱：路径 → (树名, agent 名)。
fn discover(workspaces: &Path) -> Vec<(PathBuf, String, String)> {
    let mut out = Vec::new();
    let Ok(ws_entries) = fs::read_dir(workspaces) else {
        return out;
    };
    for ws in ws_entries.flatten() {
        let ws_path = ws.path();
        if !real_dir(&ws_path) || !ws_path.join(".work").join("config.yaml").is_file() {
            continue;
        }
        let Ok(tree_entries) = fs::read_dir(ws_path.join("trees")) else {
            continue;
        };
        for tree in tree_entries.flatten() {
            let tree_path = tree.path();
            if !real_dir(&tree_path) {
                continue;
            }
            let Some(tree_name) = tree.file_name().to_str().map(str::to_string) else {
                continue;
            };
            let Ok(agent_entries) = fs::read_dir(&tree_path) else {
                continue;
            };
            for agent in agent_entries.flatten() {
                let agent_path = agent.path();
                if !real_dir(&agent_path) {
                    continue;
                }
                let Some(agent_name) = agent.file_name().to_str().map(str::to_string) else {
                    continue;
                };
                out.push((agent_path, tree_name.clone(), agent_name));
            }
        }
    }
    out
}

fn real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path)
        .map(|m| m.is_dir() && !m.file_type().is_symlink())
        .unwrap_or(false)
}

/// 目的：让沙箱内可直接执行 `solomni work`：宿主 CLI 与 guest 客户端交给端点 crate 安装到 `.work/bin`。
fn install_client(sandbox: &Path, root: &Path) -> Result<(), String> {
    let exe = std::env::current_exe().map_err(|e| format!("取产品可执行文件失败：{e}"))?;
    let guest = guest_client_path(root);
    solomni_work::endpoint::install_client_binaries(sandbox, &exe, guest.as_deref())
}

/// 目的：找到虚拟机 guest 的 Linux CLI——与 boot 注入共用 `vm::api::guest_cli_path`。
fn guest_client_path(root: &Path) -> Option<PathBuf> {
    crate::units::business::vm::api::guest_cli_path(root)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discover_skips_unversioned_workspaces_and_symlinks() {
        let base = std::env::temp_dir().join(format!(
            "solomni-endpoint-scan-{}-{}",
            std::process::id(),
            crate::kernel::api::procs::unix_seconds()
        ));
        let ws = base.join("w");
        let sandbox = ws.join("trees").join("t").join("a");
        fs::create_dir_all(&sandbox).unwrap();
        fs::create_dir_all(ws.join(".work")).unwrap();
        fs::write(ws.join(".work").join("config.yaml"), "version: 1\n").unwrap();
        let plain = base.join("plain");
        fs::create_dir_all(plain.join("trees").join("t").join("a")).unwrap();
        let got = discover(&base);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].1, "t");
        assert_eq!(got[0].2, "a");
        let _ = fs::remove_dir_all(&base);
    }
}
