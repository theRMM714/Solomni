//! 目的：随包只读内容在真实安装根上的边界用例。
//! 管：`systools/` 固定文档与 `Doc` 清单一一对应、盘上存在且非空可读。
//! 不管：提示词册的枚举排序（在 assets 单元内联用例）；文档形态与解码（消费方）。
//! 联动：`src/units/resource/assets/api.rs`、`service.rs`、`detail/fs_assets.rs`。

use crate::units::resource::assets::api::{Assets, Doc};
use crate::units::resource::assets::detail::FsAssetFs;
use crate::units::resource::assets::service::AssetsService;
use std::path::PathBuf;

/// 目的：固定文档不只在常量里自证：盘上 `systools/<file>` 真的存在、可读且非空。
#[test]
fn every_document_has_a_name_and_a_label() {
    let install = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let assets = AssetsService::new(&install, Box::new(FsAssetFs));
    for doc in [Doc::Names, Doc::Presets] {
        assert!(doc.file_name().ends_with(".yaml"));
        assert!(doc.label().starts_with("systools/") || doc.label().starts_with("agents/"));
        assert!(
            install.join(doc.label()).is_file(),
            "盘上要有固定文档 {}",
            doc.label()
        );
        let text = assets.read(doc).expect("固定文档要能从安装根读出来");
        assert!(!text.trim().is_empty(), "{} 不能是空文档", doc.label());
    }
}
