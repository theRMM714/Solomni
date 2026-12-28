//! 目的：内容盘服务在真实磁盘上的边界用例。
//! 管：模块私有区的确保存在与落点。
//! 不管：运行包安装状态机（在 content 的 service 内联用例）；路径派生（domain）。
//! 联动：`src/units/resource/content/service.rs`、`detail/fs_content.rs`；隔离根 `tests::scratch`。

use crate::tests::scratch;
use crate::units::resource::content::api::Content;
use crate::units::resource::content::detail::FsContentFs;
use crate::units::resource::content::service::ContentService;

#[test]
fn ensure_userdata_creates_the_private_area() {
    let root = scratch("content-svc");
    let svc = ContentService::new(&root, Box::new(FsContentFs));
    assert!(svc.ensure_userdata("harvest"));
    assert!(svc.area("harvest").userdata().is_dir());
    assert_eq!(
        svc.area("harvest").userdata(),
        root.join("data")
            .join("modules")
            .join("harvest")
            .join("userdata")
    );
    let _ = std::fs::remove_dir_all(&root);
}
