//! 目的：模块与包源码扫描的接受/拒绝契约。
//! 管：非法目录形态逐条给原因、服务与密钥声明、userdata 事实、依赖目录扫描。
//! 不管：模块运行、构建与安装。
//! 联动：隔离根 `tests::scratch`；清单格式见 docs/。

use super::*;
use crate::units::resource::content::detail::FsContentFs;
use crate::units::resource::content::service::ContentService;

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
        "id: reserved\nversion: 0.1.0\nbrief: b\nsystem: s\ntools:\n  shell:\n    command: python x.py\n",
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

/// 权限面的语法校验：词表、run: full 与 fs/net 互斥、共享区不可写；常驻服务不再强制 full（缺省 fenced）。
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
        "svcdefault",
        &format!(
            "{}services:\n  svc:\n    adapter: mcp\n    command: x\n",
            head("svcdefault")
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
        vec!["fenced", "full", "svcdefault", "svcfenced"],
        "只有合法声明进清单：{:?}",
        roster.rejected
    );
    assert!(
        !roster.rejected.iter().any(|r| r.contains("svcdefault")),
        "常驻服务缺省不再强制 full：{:?}",
        roster.rejected
    );
    assert!(
        !roster.rejected.iter().any(|r| r.contains("svcfenced")),
        "常驻服务显式 fenced 要进清单：{:?}",
        roster.rejected
    );
    let by_module = |id: &str| {
        roster
            .modules
            .iter()
            .find(|m| m.manifest.id == id)
            .expect("模块进清单")
    };
    assert!(
        by_module("svcdefault").manifest.permissions.is_none(),
        "没写 permissions = 围栏档（缺省）"
    );
    assert!(
        !by_module("svcfenced")
            .manifest
            .permissions
            .as_ref()
            .expect("声明存在")
            .runs_full(),
        "显式 fenced 服务就是围栏档"
    );
    assert!(
        by_module("full")
            .manifest
            .permissions
            .as_ref()
            .expect("声明存在")
            .runs_full(),
        "full 仍可显式声明（宿主权限例外）"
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
fn fs_packages_scans_the_two_level_dependency_folder_and_reports_each_rejection() {
    let root = scratch("fs-packages");
    let dir = root.join("runtimes");
    let put = |id: &str, version: &str, yaml: Option<&str>| {
        let d = dir.join(id).join(version);
        std::fs::create_dir_all(&d).expect("建包目录");
        if let Some(y) = yaml {
            std::fs::write(d.join("package.yaml"), y).expect("写清单");
        }
    };
    put(
        "python",
        "3.12.4",
        Some("id: python\nversion: 3.12.4\nprefix: opt/rt/py\n"),
    );
    put(
        "python",
        "3.11.9",
        Some("id: python\nversion: 3.11.9\nprefix: opt/rt/py2\n"),
    );
    put("bad", "1", Some("id: Python\nversion: 1\nprefix: opt/p\n"));
    put("noyaml", "1", None);
    put(
        "wrong",
        "2",
        Some("id: python\nversion: 3\nprefix: opt/w\n"),
    );
    // 旧平铺形状不再接受；hidden 的暂存/回收目录不参与扫描。
    std::fs::create_dir_all(dir.join("flat")).expect("建旧形状目录");
    std::fs::write(
        dir.join("flat").join("package.yaml"),
        "id: flat\nversion: 1\nprefix: opt/flat\n",
    )
    .expect("写旧形状清单");
    put(
        ".staging-tmp",
        "1",
        Some("id: staging\nversion: 1\nprefix: opt/s\n"),
    );
    put(
        "badkind",
        "1",
        Some("id: badkind\nversion: 1\nkind: nope\n"),
    );

    let src = FsPackages::new(dir);
    let lib = src.scan();
    assert_eq!(lib.versions_of("python").len(), 2, "同 id 多版本并存");
    let all = lib.rejected.join("\n");
    assert!(all.contains("kind 只认"), "清单校验还要跑：{}", all);
    assert!(all.contains("缺少 package.yaml"), "{}", all);
    assert!(all.contains("与目录名不一致"), "{}", all);
    assert!(all.contains("不再是合法布局"), "{}", all);
    assert!(
        !all.contains("staging"),
        "hidden 暂存目录不进入扫描：{}",
        all
    );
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

#[test]
fn content_install_stages_commits_lists_and_removes_two_level_slots() {
    use crate::units::resource::content::api::{Content, ContentInstall};
    let root = scratch("content-install-slots");
    let mk = |name: &str, version: &str, payload: &str| {
        let d = root.join(name);
        std::fs::create_dir_all(d.join("bin")).expect("建来源包");
        std::fs::write(
            d.join("package.yaml"),
            format!("id: python\nversion: {version}\nprefix: opt/rt/python\n"),
        )
        .expect("写 package.yaml");
        std::fs::write(d.join("bin").join("python"), payload).expect("写载荷");
        d
    };
    let src1 = mk("src-v1", "1", "one");
    let src2 = mk("src-v2", "2", "two");
    let svc = ContentService::new(&root, Box::new(FsContentFs));
    let staged = svc.stage(src1.to_str().unwrap(), None).expect("暂存");
    assert_eq!(staged.files, 2, "package.yaml + bin 文件");
    assert!(!staged.sha256.is_empty());
    svc.commit_stage(&staged, "python", "1").expect("换入");
    let slot_dir = root.join("data").join("runtimes").join("python").join("1");
    assert!(slot_dir.join("package.yaml").is_file());
    assert!(
        slot_dir.join("install.json").is_file(),
        "commit 写 install.json"
    );
    let lib = FsPackages::new(svc.runtimes()).scan();
    assert_eq!(lib.packages.len(), 1);
    assert_eq!(lib.packages[0].source_dir, slot_dir, "扫描结果指向版本槽位");
    let slots = svc.slots().expect("扫槽位");
    assert_eq!(slots.len(), 1);
    let rec = slots[0].record.clone().expect("install.json 记录");
    assert_eq!(rec.source, src1.to_str().unwrap());
    assert_eq!(rec.sha256, staged.sha256);
    let again = svc.stage(src1.to_str().unwrap(), None).expect("再暂存");
    assert!(
        svc.commit_stage(&again, "python", "1").is_err(),
        "已存在的槽位不能被覆盖"
    );
    svc.discard_stage(&again).expect("清掉未提交的暂存");
    let staged2 = svc
        .stage(src2.to_str().unwrap(), None)
        .expect("暂存第二个版本");
    svc.commit_stage(&staged2, "python", "2")
        .expect("并存的另一版本");
    assert_eq!(
        FsPackages::new(svc.runtimes())
            .scan()
            .versions_of("python")
            .len(),
        2
    );
    let freed = svc.remove_slot("python", "1").expect("删一个版本");
    assert!(freed > 0);
    assert!(!slot_dir.exists(), "删掉的槽位不留目录");
    let lib = FsPackages::new(svc.runtimes()).scan();
    assert_eq!(lib.versions_of("python").len(), 1, "另一个版本还在");
    assert_eq!(lib.versions_of("python")[0].version, "2");
    let _ = std::fs::remove_dir_all(&root);
}

struct ReadyResident;

impl crate::units::business::residents::api::ResidentOps for ReadyResident {
    fn services(&self) -> Result<Vec<crate::units::business::residents::api::ServiceView>, String> {
        Ok(vec![crate::units::business::residents::api::ServiceView {
            run: "fenced".to_string(),
            module: "harvest".to_string(),
            name: "svc".to_string(),
            adapter: "fake".to_string(),
            state: crate::units::business::residents::api::ServiceState::Ready,
            operations: Vec::new(),
            reason: String::new(),
            approval: crate::units::business::residents::api::ApprovalState::Confirmed,
            refresh_problem: None,
        }])
    }
    fn start(
        &self,
        _m: &str,
        _n: &str,
        _l: &str,
    ) -> Result<Vec<crate::units::business::residents::api::Operation>, String> {
        Err("测试替身不启动".to_string())
    }
    fn stop(&self, _m: &str, _n: &str) -> Result<(), String> {
        Ok(())
    }
    fn call(
        &self,
        _m: &str,
        _n: &str,
        _op: &str,
        _a: &serde_json::Value,
        _ask: Option<&dyn crate::kernel::ports::AskUser>,
    ) -> Result<crate::units::business::residents::api::Receipt, String> {
        Err("测试替身不调用".to_string())
    }
    fn reap(&self, _l: &str) -> Result<(), String> {
        Ok(())
    }
    fn service_detail(
        &self,
        _m: &str,
        _n: &str,
    ) -> Result<crate::units::business::residents::api::ServiceDetail, String> {
        Err("测试替身不提供详情".to_string())
    }
    fn approve_operations(
        &self,
        _expected: u64,
        _m: &str,
        _n: &str,
    ) -> Result<crate::units::business::residents::api::ServiceDetail, String> {
        Err("测试替身不确认基线".to_string())
    }
    fn keep_old_operations(
        &self,
        _expected: u64,
        _m: &str,
        _n: &str,
    ) -> Result<crate::units::business::residents::api::ServiceDetail, String> {
        Err("测试替身不保留旧清单".to_string())
    }
    fn forget_module(&self, _expected: u64, _m: &str) -> Result<(), String> {
        Ok(())
    }
}

fn runtime_package_meta(
    name: &str,
    modules: &[&str],
) -> crate::units::business::session_model::api::SessionMeta {
    use crate::units::business::sandbox::api as sb;
    crate::units::business::session_model::api::SessionMeta {
        multi_nodes: None,
        context_docs: Vec::new(),
        usage_totals: Default::default(),
        name: name.to_string(),
        spec: crate::tests::builders::seeded_spec("single"),
        modules: modules.iter().map(|s| s.to_string()).collect(),
        task: None,
        ts: 1,
        agents: Vec::new(),
        sandbox: sb::SandboxDecl::of(sb::HOST_POLICY),
        facts: sb::SandboxFacts {
            side: crate::units::pure::exec_model::api::Side::Host,
            ..Default::default()
        },
        permission: Default::default(),
        access: sb::AccessPlan::host(false),
        worktree: true,
        workspace: crate::tests::builders::versioned_workspace(),
        parent: None,
        node: None,
        thinking: None,
        run: crate::units::business::session_model::api::RunState::Active,
    }
}

#[test]
fn runtime_packages_install_is_idempotent_and_remove_refuses_live_users() {
    use crate::units::business::runtime::api::RuntimePackageOps;
    use crate::units::resource::content::api::ContentInstall;
    let root = scratch("runtime-packages-ops");
    let install_dir = root.join("data").join("runtimes");
    let mk = |name: &str, version: &str, payload: &str| {
        let d = root.join(name);
        std::fs::create_dir_all(d.join("bin")).expect("建来源包");
        std::fs::write(
            d.join("package.yaml"),
            format!("id: python\nversion: {version}\nprefix: opt/rt/python\n"),
        )
        .expect("写 package.yaml");
        std::fs::write(d.join("bin").join("python"), payload).expect("写载荷");
        d
    };
    let src1 = mk("src-v1", "1", "one");
    let src2 = mk("src-v2", "2", "two");
    let src2b = mk("src-v2b", "2", "two-changed");
    let content = std::sync::Arc::new(ContentService::new(&root, Box::new(FsContentFs)));
    let packages = crate::tests::doubles::test_packages(std::sync::Arc::new(FsPackages::new(
        install_dir.clone(),
    )));
    let module = crate::tests::doubles::module_with_runtimes("harvest", &["python"]);
    let modules = crate::tests::doubles::test_modules(std::sync::Arc::new(
        crate::tests::doubles::VecSource(vec![module]),
    ));
    let store = std::sync::Arc::new(crate::tests::doubles::InMemoryHistory::new());
    store.metas.lock().unwrap().insert(
        "live".to_string(),
        runtime_package_meta("live", &["harvest"]),
    );
    let history: std::sync::Arc<
        dyn crate::units::business::turn_state::api::History + Send + Sync,
    > = std::sync::Arc::new(
        crate::units::business::conversation::session::service::SessionService::new(store.clone()),
    );
    let svc = crate::units::business::runtime::service::packages::RuntimePackageService::new(
        crate::units::business::runtime::service::packages::RuntimePackageDeps {
            install: content.clone(),
            packages: packages.clone(),
            modules,
            history,
            residents: std::sync::Arc::new(crate::units::business::residents::api::NoResidents),
        },
    );
    let p1 = src1.to_str().unwrap();
    let preview = svc.runtime_install(p1, None, false).unwrap();
    assert_eq!(preview["status"], "preview");
    assert!(content.slots().unwrap().is_empty(), "没有 --yes 不写盘");
    let done = svc.runtime_install(p1, None, true).unwrap();
    assert_eq!(done["status"], "installed");
    let again = svc.runtime_install(p1, None, true).unwrap();
    assert_eq!(again["status"], "unchanged", "同版本同内容幂等");
    let staged2 = svc
        .runtime_install(src2.to_str().unwrap(), None, true)
        .unwrap();
    assert_eq!(staged2["status"], "installed");
    let changed = svc.runtime_install(src2b.to_str().unwrap(), None, true);
    assert!(changed.is_err(), "同版本不同内容要拒绝");
    assert!(changed.unwrap_err().contains("已经装过且内容不同"));
    let listed = svc.runtime_package_list().unwrap();
    let rows = listed["packages"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().any(|r| {
        r["version"] == "1"
            && r["usedBy"]
                .as_array()
                .unwrap()
                .iter()
                .any(|u| u.as_str().unwrap().contains("live"))
    }));
    let before = svc.runtime_remove("python", "1", false).unwrap();
    assert_eq!(before["removable"], false);
    assert!(
        before["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b.as_str().unwrap().contains("会话「live」"))
    );
    let blocked = svc.runtime_remove("python", "1", true);
    assert!(blocked.is_err() && blocked.unwrap_err().contains("正在使用"));
    store.metas.lock().unwrap().get_mut("live").unwrap().run =
        crate::units::business::session_model::api::RunState::Stopped;
    let ok = svc.runtime_remove("python", "1", true).unwrap();
    assert_eq!(ok["status"], "removed");
    assert!(packages.library().pick("python", "1").is_none());
    assert!(
        packages.library().pick("python", "2").is_some(),
        "另一个版本保留"
    );
    let svc_ready = crate::units::business::runtime::service::packages::RuntimePackageService::new(
        crate::units::business::runtime::service::packages::RuntimePackageDeps {
            install: content.clone(),
            packages: packages.clone(),
            modules: crate::tests::doubles::test_modules(std::sync::Arc::new(
                crate::tests::doubles::VecSource(vec![
                    crate::tests::doubles::module_with_runtimes("harvest", &["python"]),
                ]),
            )),
            history: std::sync::Arc::new(
                crate::units::business::conversation::session::service::SessionService::new(store),
            ),
            residents: std::sync::Arc::new(ReadyResident),
        },
    );
    let re = svc_ready.runtime_remove("python", "2", false).unwrap();
    assert!(
        re["blockers"]
            .as_array()
            .unwrap()
            .iter()
            .any(|b| b.as_str().unwrap().contains("常驻服务 harvest/svc")),
        "就绪常驻服务也点名占用：{}",
        re["blockers"]
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
/// 目的：清单扫描缓存必须跟得上真实目录——放入即出现、改清单即生效、移走即消失，不靠重启。
fn roster_follows_the_modules_dir_without_a_restart() {
    let root = scratch("modules-scan-cache");
    let dir = root.join("modules");
    std::fs::create_dir_all(&dir).expect("建模块目录");
    let content = content_at(&root);
    let timing = crate::units::business::catalog::modules::service::ModulesTiming {
        stable_window: std::time::Duration::from_millis(20),
        debounce: std::time::Duration::from_millis(5),
        max_debounce: std::time::Duration::from_millis(10),
        healthy_interval: std::time::Duration::from_millis(20),
        degraded_interval: std::time::Duration::from_millis(5),
        retry_interval: std::time::Duration::from_millis(10),
    };
    let modules = crate::tests::doubles::assembly::test_modules_with_timing(
        Arc::new(FsModules::new(
            dir.clone(),
            crate::units::pure::tool_names::api::names(),
            crate::units::business::catalog::modules::api::reserved_names(),
            content,
        )),
        timing,
    );
    let ids = |modules: &dyn crate::units::business::catalog::modules::api::Modules| {
        modules
            .roster()
            .modules
            .iter()
            .map(|m| m.manifest.id.clone())
            .collect::<Vec<_>>()
    };
    let pending = |modules: &dyn crate::units::business::catalog::modules::api::Modules| {
        modules
            .roster()
            .pending
            .iter()
            .map(|m| m.manifest.id.clone())
            .collect::<Vec<_>>()
    };
    let put = |folder: &str, yaml: &str| {
        let d = dir.join(folder);
        std::fs::create_dir_all(&d).expect("建模块目录");
        std::fs::write(d.join("module.yaml"), yaml).expect("写清单");
    };
    assert!(ids(modules.as_ref()).is_empty(), "目录还不存在 = 空清单");

    put("a", "id: a\nversion: 0.1.0\nbrief: 甲\nsystem: s\n");
    wait_until(std::time::Duration::from_secs(3), || {
        !ids(modules.as_ref()).is_empty() || !pending(modules.as_ref()).is_empty()
    });
    let roster = modules.roster();
    assert_eq!(
        roster
            .pending
            .iter()
            .map(|m| m.manifest.id.clone())
            .collect::<Vec<_>>(),
        vec!["a"],
        "放入即出现：第三方模块先出现在待信任（拒收：{:?}）",
        roster.rejected
    );
    assert!(roster.modules.is_empty(), "未信任前不进可用清单");
    modules.trust_module(modules.version(), "a").expect("信任");
    assert_eq!(ids(modules.as_ref()), vec!["a"], "信任后进入可用清单");

    // 改 module.yaml：目录条目没变，只有文件内容变了——清单与启停都要跟着变。
    put(
        "a",
        "id: a\nversion: 0.1.0\nbrief: 改过的甲\nsystem: s\nenabled: false\n",
    );
    wait_until(std::time::Duration::from_secs(3), || {
        modules
            .roster()
            .modules
            .first()
            .is_some_and(|m| m.manifest.brief == "改过的甲")
    });
    let roster = modules.roster();
    assert_eq!(
        roster.modules[0].manifest.brief, "改过的甲",
        "改了清单要重新解析"
    );
    assert!(!modules.module_enabled("a"), "作者默认改为停用");

    put("b", "id: b\nversion: 0.1.0\nbrief: 乙\nsystem: s\n");
    wait_until(std::time::Duration::from_secs(3), || {
        pending(modules.as_ref()) == vec!["b"]
    });
    assert_eq!(ids(modules.as_ref()), vec!["a"], "已信任的不受影响");
    assert_eq!(
        pending(modules.as_ref()),
        vec!["b"],
        "再放一个即出现在待信任"
    );

    std::fs::write(dir.join("b").join("module.yaml"), "id: 坏\n").expect("写坏清单");
    wait_until(std::time::Duration::from_secs(3), || {
        !modules.roster().rejected.is_empty()
    });
    let roster = modules.roster();
    assert_eq!(ids(modules.as_ref()), vec!["a"], "改坏即退出可用清单");
    assert!(pending(modules.as_ref()).is_empty(), "也退出待信任");
    assert_eq!(
        roster.rejected.len(),
        1,
        "并留下拒收原因：{:?}",
        roster.rejected
    );

    std::fs::remove_dir_all(dir.join("a")).expect("移出");
    std::fs::remove_dir_all(dir.join("b")).expect("移出");
    wait_until(std::time::Duration::from_secs(3), || {
        let r = modules.roster();
        r.modules.is_empty() && r.pending.is_empty() && r.rejected.is_empty()
    });
    let roster = modules.roster();
    assert!(
        roster.modules.is_empty() && roster.pending.is_empty() && roster.rejected.is_empty(),
        "移出即消失"
    );
    let _ = std::fs::remove_dir_all(&root);
}
