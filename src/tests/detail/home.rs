//! 目的：登记处目录适配器在真实磁盘上的边界用例。
//! 管：缺文件读 `None`、写后读回原样且不留临时文件、写时自建目录。
//! 不管：文档名与私密策略（在 home 的 domain / service）；端口契约替身（在别处）。
//! 联动：`src/units/resource/home/detail/fs_home.rs`；隔离根 `tests::scratch`。

use crate::tests::scratch;
use crate::units::resource::home::detail::fs_home::FsHome;
use crate::units::resource::home::ports::HomeFiles;

/// 目的：缺文件不报错（首启没有设置），写后读回原样，且不留临时文件。
#[test]
fn missing_reads_none_and_write_round_trips() {
    let dir = scratch("home-roundtrip");
    let files = FsHome::new(dir.clone());
    assert_eq!(files.read("settings.yaml").unwrap(), None);
    files.write("settings.yaml", "a: 1\n", true).unwrap();
    assert_eq!(
        files.read("settings.yaml").unwrap().as_deref(),
        Some("a: 1\n")
    );
    let left: Vec<String> = std::fs::read_dir(&dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(left, vec!["settings.yaml".to_string()]);
    let _ = std::fs::remove_dir_all(&dir);
}

/// 目的：写会自建目录（首启登记处目录还不存在）。
#[test]
fn write_creates_the_directory() {
    let dir = scratch("home-mkdir");
    let files = FsHome::new(dir.join("nested"));
    files.write("agents.yaml", "agents: {}\n", true).unwrap();
    assert!(dir.join("nested").join("agents.yaml").is_file());
    let _ = std::fs::remove_dir_all(&dir);
}
