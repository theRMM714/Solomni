//! 目的：Web 通道的启动：把围栏事实翻成呈现层要的结构，然后交给 `presentation::web::serve`。
//! 管：端口、围栏事实（含运行期授权）与异常退出码。
//! 不管：终端通道（`presentation::cli`）、核心装配（`entry/assembly`）。
//! 联动：`src/main.rs` 与 `entry/startup.rs`（`FenceReport`）、`presentation/web`。

pub(crate) fn serve_web(
    faces: crate::presentation::faces::Faces,
    port: u16,
    report: &crate::entry::startup::FenceReport,
    authority: Option<std::sync::Arc<crate::kernel::api::fence::FenceAuthority>>,
) {
    // 与启动报告同一份事实：能力取本机，实际取授权后的路径级围栏。
    let (phase, error) = match &authority {
        Some(a) => (a.phase_label().to_string(), a.error()),
        None => ("ready".to_string(), None),
    };
    let fence = crate::presentation::web::FenceInfo {
        fs: report.cap.fs,
        net: report.cap.net,
        tree: report.cap.tree,
        note: report.cap.note.clone(),
        effective_fs: report.fs,
        effective_net: report.net,
        write_allowed: report.write_allowed,
        phase,
        error,
        authority,
    };
    if let Err(e) = crate::presentation::web::serve(faces, port, fence) {
        eprintln!("[Web 服务异常] {}", e);
        std::process::exit(1);
    }
}
