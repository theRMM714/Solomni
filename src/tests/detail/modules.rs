//! 目的：模块与包源码扫描的接受/拒绝契约。
//! 管：非法目录形态逐条给原因、服务与密钥声明、userdata 事实、依赖目录扫描。
//! 不管：模块运行、构建与安装。
//! 联动：隔离根 `tests::scratch`；清单格式见 docs/。

use super::*;

/// 目的：给扫描用的内容盘适配——私有区落在隔离根下的 `data/modules`，不碰源码树。
fn content_at(
    root: &std::path::Path,
) -> std::sync::Arc<dyn crate::units::resource::content::api::Content + Send + Sync> {
    std::sync::Arc::new(
        crate::units::resource::content::service::ContentService::new(
            root,
            Box::new(crate::units::resource::content::detail::FsContentFs),
        ),
    )
}

#[test]
fn fs_modules_accepts_valid_folders_and_rejects_each_illegal_form_with_a_reason() {
    let root = scratch("fs-modules");
    let dir = root.join("modules");
    let put = |folder: &str, yaml: &str| {
        let d = dir.join(folder);
        std::fs::create_dir_all(&d).expect("建模块目录");
        std::fs::write(d.join("module.yaml"), yaml).expect("写清单");
    };
    put(
        "good",
        "id: good\nversion: 0.1.0\nbrief: 简介\nsystem: 用法：good\n",
    );
    std::fs::create_dir_all(dir.join("nomanual")).expect("目录");
    std::fs::write(
        dir.join("nomanual").join("module.yaml"),
        "id: 别的名字\nversion: 0.1.0\nbrief: b\nsystem: s\n",
    )
    .expect("写");
    std::fs::create_dir_all(dir.join("missyaml")).expect("空目录");
    put(
        "reserved",
        "id: reserved\nversion: 0.1.0\nbrief: b\nsystem: s\ntools:\n  read:\n    command: python x.py\n",
    );
    put(
        "badcap",
        "id: badcap\nversion: 0.1.0\nbrief: b\nsystem: s\nruntimes: [Python]\n",
    );
    put("broken", "id: broken\nversion: 0.1.0\nbrief: [不是字符串\n");
    // 模块 id 是动作 id 前缀：与命令词撞名要拒收；版本必填。
    put("taken", "id: taken\nversion: 0.1.0\nbrief: b\nsystem: s\n");
    put("noversion", "id: noversion\nbrief: b\nsystem: s\n");

    let roster = FsModules::new(
        dir,
        crate::units::pure::tool_names::api::names(),
        vec!["taken".to_string()],
        content_at(&root),
    )
    .scan();
    let ids: Vec<&str> = roster
        .modules
        .iter()
        .map(|m| m.manifest.id.as_str())
        .collect();
    assert_eq!(ids, vec!["good"], "只有合法模块进清单，且按 id 排序");
    assert_eq!(
        roster.rejected.len(),
        7,
        "每种非法形式都要留下原因：{:?}",
        roster.rejected
    );
    let all = roster.rejected.join("\n");
    assert!(all.contains("id '别的名字' 与文件夹名不一致"), "{}", all);
    assert!(all.contains("缺少 module.yaml"), "{}", all);
    assert!(all.contains("保留名"), "内置工具名占用要拒收：{}", all);
    assert!(all.contains("不合法"), "运行能力名非法要拒收：{}", all);
    assert!(all.contains("非法"), "坏 yaml 要拒收：{}", all);
    assert!(
        all.contains("模块 id 'taken' 是保留名"),
        "与命令词撞名要拒收并说明：{}",
        all
    );
    assert!(all.contains("没写 version"), "缺版本要拒收并说明：{}", all);

    // 目录整个不存在 = 空清单（放入即出现，移出即消失）。
    let gone = FsModules::new(
        root.join("没有这个目录"),
        Vec::new(),
        Vec::new(),
        content_at(&root),
    )
    .scan();
    assert!(gone.modules.is_empty() && gone.rejected.is_empty());
    let _ = std::fs::remove_dir_all(&root);
}

/// `services:` / `config:` 的语法校验：合法进清单；缺 adapter / 缺 env 各自拒收并说明。
#[test]
fn fs_modules_validates_service_and_config_declarations() {
    let root = scratch("fs-modules-services");
    let dir = root.join("modules");
    let put = |folder: &str, yaml: &str| {
        let d = dir.join(folder);
        std::fs::create_dir_all(&d).expect("建模块目录");
        std::fs::write(d.join("module.yaml"), yaml).expect("写清单");
    };
    put(
        "ok",
        "id: ok\nversion: 0.1.0\nbrief: b\nsystem: s\npermissions:\n  run: full\nservices:\n  fs:\n    adapter: mcp\n    command: npx -y server\nconfig:\n  version: 1\n  groups:\n    - key: auth\n      label: 认证\n      fields:\n        - key: token\n          label: 令牌\n          type: string\n          secret: true\n          env: TOKEN\n",
    );
    put(
        "noadapter",
        "id: noadapter\nversion: 0.1.0\nbrief: b\nsystem: s\nservices:\n  fs:\n    command: x\n",
    );
    put(
        "noenv",
        "id: noenv\nversion: 0.1.0\nbrief: b\nsystem: s\nconfig:\n  version: 1\n  groups:\n    - label: 认证\n      fields:\n        - key: token\n          label: 令牌\n          type: string\n          secret: true\n",
    );

    let roster = FsModules::new(
        dir,
        crate::units::pure::tool_names::api::names(),
        Vec::new(),
        content_at(&root),
    )
    .scan();
    let ids: Vec<&str> = roster
        .modules
        .iter()
        .map(|m| m.manifest.id.as_str())
        .collect();
    assert_eq!(ids, vec!["ok"], "只有合法模块进清单：{:?}", roster.rejected);
    let all = roster.rejected.join("\n");
    assert!(all.contains("adapter"), "缺 adapter 要拒收：{}", all);
    assert!(all.contains("env"), "缺 env 要拒收：{}", all);
    let _ = std::fs::remove_dir_all(&root);
}

/// 权限面的语法校验：词表、run: full 与 fs/net 互斥、共享区不可写、常驻服务必须声明 full。
/// 这些拒收都发生在扫描期：声明不成立时模块不进清单，而不是运行到一半才发现。
#[test]
fn fs_modules_validates_permission_declarations() {
    let root = scratch("fs-modules-perms");
    let dir = root.join("modules");
    let put = |folder: &str, yaml: &str| {
        let d = dir.join(folder);
        std::fs::create_dir_all(&d).expect("建模块目录");
        std::fs::write(d.join("module.yaml"), yaml).expect("写清单");
    };
    let head = |id: &str| format!("id: {}\nversion: 0.1.0\nbrief: b\nsystem: s\n", id);
    put(
        "fenced",
        &format!(
            "{}permissions:\n  fs:\n    read: [module, workspace]\n    write: [module]\n  net: off\n",
            head("fenced")
        ),
    );
    put(
        "full",
        &format!(
            "{}permissions:\n  run: full\nservices:\n  svc:\n    adapter: mcp\n    command: x\n",
            head("full")
        ),
    );
    put(
        "badrun",
        &format!("{}permissions:\n  run: sandboxed\n", head("badrun")),
    );
    put(
        "fullwithfs",
        &format!(
            "{}permissions:\n  run: full\n  fs:\n    read: [module]\n",
            head("fullwithfs")
        ),
    );
    put(
        "fullwithnet",
        &format!(
            "{}permissions:\n  run: full\n  net: off\n",
            head("fullwithnet")
        ),
    );
    put(
        "writespace",
        &format!(
            "{}permissions:\n  fs:\n    write: [workspace]\n",
            head("writespace")
        ),
    );
    put(
        "badread",
        &format!("{}permissions:\n  fs:\n    read: [host]\n", head("badread")),
    );
    put(
        "badnet",
        &format!("{}permissions:\n  net: always\n", head("badnet")),
    );
    put(
        "svcwithoutfull",
        &format!(
            "{}services:\n  svc:\n    adapter: mcp\n    command: x\n",
            head("svcwithoutfull")
        ),
    );
    put(
        "svcfenced",
        &format!(
            "{}permissions:\n  run: fenced\nservices:\n  svc:\n    adapter: mcp\n    command: x\n",
            head("svcfenced")
        ),
    );
    put(
        "dupdomain",
        &format!(
            "{}permissions:\n  fs:\n    read: [module, module]\n",
            head("dupdomain")
        ),
    );

    let roster = FsModules::new(
        dir,
        crate::units::pure::tool_names::api::names(),
        Vec::new(),
        content_at(&root),
    )
    .scan();
    let ids: Vec<&str> = roster
        .modules
        .iter()
        .map(|m| m.manifest.id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec!["fenced", "full"],
        "只有合法声明进清单：{:?}",
        roster.rejected
    );
    let all = roster.rejected.join("\n");
    assert!(
        all.contains("sandboxed") && all.contains("只认 fenced / full"),
        "run 档位非法要拒收并列出词表：{}",
        all
    );
    assert!(
        all.contains("full 之下不能声明 fs"),
        "full 与 fs 互斥：{}",
        all
    );
    assert!(
        all.contains("full 之下不能声明 net"),
        "full 与 net 互斥：{}",
        all
    );
    assert!(
        all.contains("不能写 workspace") && all.contains("work_commit"),
        "写共享区要拒收并指出替代路径：{}",
        all
    );
    assert!(
        all.contains("'host'") || all.contains("不合法"),
        "读域非法要拒收：{}",
        all
    );
    assert!(
        all.contains("always") && all.contains("session / off"),
        "网络档非法要拒收并列出词表：{}",
        all
    );
    assert!(
        all.contains("常驻服务") && all.contains("run: full"),
        "有服务必须以宿主权限声明：{}",
        all
    );
    assert!(
        all.contains("permissions.run 必须是 full"),
        "写了 fenced 但带服务也要拒收（声明与事实不能不符）：{}",
        all
    );
    assert!(
        all.contains("重复声明了：module"),
        "同一域重复声明要拒收：{}",
        all
    );

    // 声明的落地语义：读共享区为真、run: full 为真；缺省（无声明）两者都假。
    let by_id = |id: &str| {
        roster
            .modules
            .iter()
            .find(|m| m.manifest.id == id)
            .and_then(|m| m.manifest.permissions.clone())
            .expect("合法模块带声明")
    };
    assert!(by_id("fenced").reads_workspace(), "fs.read 含 workspace");
    assert!(by_id("fenced").net_off(), "net: off");
    assert!(!by_id("fenced").runs_full(), "未写 run 就是围栏档");
    assert_eq!(
        by_id("fenced").brief(),
        "读共享区（只读）；断网",
        "界面与信任卡片要能看到超出基线的要求"
    );
    assert!(by_id("full").runs_full(), "run: full");
    assert!(!by_id("full").reads_workspace(), "full 之下没有路径域");
    assert!(!by_id("full").net_off(), "full 之下没有网络档");
    assert_eq!(by_id("full").brief(), "宿主权限（run: full，不经围栏）");
    assert_eq!(
        crate::units::business::catalog::modules::api::Permissions::default().brief(),
        "",
        "没声明任何超出基线的要求时不打扰"
    );
    let _ = std::fs::remove_dir_all(&root);
}

/// 载入即确保每个模块有私有区（`data/modules/<id>/userdata`）：没有就建出来，已存在的不动（幂等）；
/// 源码树里不长数据；建不了才置 None。
#[test]
fn fs_modules_reads_the_private_area_fact() {
    let root = scratch("fs-modules-userdata");
    let dir = root.join("modules");
    let put = |folder: &str| {
        let d = dir.join(folder);
        std::fs::create_dir_all(&d).expect("建模块目录");
        std::fs::write(
            d.join("module.yaml"),
            format!("id: {}\nversion: 0.1.0\nbrief: b\nsystem: s\n", folder),
        )
        .expect("写清单");
    };
    put("with");
    put("without");
    let kept = root
        .join("data")
        .join("modules")
        .join("with")
        .join("userdata");
    std::fs::create_dir_all(&kept).expect("建已有的私有区");
    std::fs::write(kept.join("keep.txt"), "x").expect("放已有的状态");

    let roster = FsModules::new(
        dir.clone(),
        crate::units::pure::tool_names::api::names(),
        Vec::new(),
        content_at(&root),
    )
    .scan();
    let fact = |id: &str| {
        roster
            .modules
            .iter()
            .find(|m| m.manifest.id == id)
            .and_then(|m| m.private.clone())
            .expect("模块在清单里且拿到私有区")
    };
    assert_eq!(
        fact("with"),
        kept,
        "已有的私有区就地复用：data/modules/<id>/userdata"
    );
    assert_eq!(
        fact("without"),
        root.join("data")
            .join("modules")
            .join("without")
            .join("userdata"),
        "原本没有的会被建出来，且落在 data/ 下"
    );
    assert!(
        !dir.join("without").join("userdata").exists(),
        "源码树里不长数据"
    );
    assert!(kept.join("keep.txt").is_file(), "已存在的不动（幂等）");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn fs_packages_scans_the_dependency_folder_and_reports_each_rejection() {
    let root = scratch("fs-packages");
    let dir = root.join("runtimes");
    let put = |folder: &str, yaml: Option<&str>| {
        let d = dir.join(folder);
        std::fs::create_dir_all(&d).expect("建包目录");
        if let Some(y) = yaml {
            std::fs::write(d.join("package.yaml"), y).expect("写清单");
        }
    };
    put(
        "py",
        Some("id: python\nversion: 3.12.4\nprefix: opt/rt/py\n"),
    );
    put(
        "py2",
        Some("id: python\nversion: 3.12.4\nprefix: opt/rt/py2\n"),
    );
    put("bad", Some("id: Python\nversion: 1\nprefix: opt/p\n"));
    put("noyaml", None);

    let src = FsPackages::new(dir);
    let lib = src.scan();
    assert_eq!(
        lib.versions_of("python").len(),
        1,
        "同 (id, version) 只收一份"
    );
    assert_eq!(lib.rejected.len(), 3, "{:?}", lib.rejected);
    let all = lib.rejected.join("\n");
    assert!(all.contains("只收先出现的那份"), "{}", all);
    assert!(
        all.contains("package.yaml 非法") || all.contains("id"),
        "{}",
        all
    );
    assert!(all.contains("缺少 package.yaml"), "{}", all);
    assert!(
        src.dir().is_absolute() && src.dir().ends_with("runtimes"),
        "dir() 如实报位置"
    );
    assert!(
        FsPackages::new(root.join("没有这个目录"))
            .scan()
            .packages
            .is_empty(),
        "目录不存在 = 空包库"
    );
    let _ = std::fs::remove_dir_all(&root);
}
