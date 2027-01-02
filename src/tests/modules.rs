//! 目的：模块子业务的测试——清单、契约校验、扫描复用与启停有效值。
//! 管：模块清单、目录变化后的清单、扫描结果复用与启停的用例。
//! 不管：清单来源机制（FsModules）的契约（在 `detail.rs`）；常驻服务的运行态（在 `residents.rs`）。
//! 联动：替身见 `doubles.rs`；被测实现在 `src/units/modules/`。
use super::prelude::*;
use crate::units::business::catalog::modules::api::Roster;

#[test]
pub(crate) fn entry_candidates_follow_the_shell_resolution_of_the_target() {
    // unix：没有扩展名解析，只有字面那个。
    assert_eq!(
        crate::units::business::catalog::modules::api::entry_candidates("build/indexer", "linux"),
        vec!["build/indexer".to_string()]
    );
    // Windows：cmd 按 PATHEXT 补扩展名（清单只写不带扩展名的那个）。
    assert_eq!(
        crate::units::business::catalog::modules::api::entry_candidates("build/indexer", "windows"),
        vec![
            "build/indexer".to_string(),
            "build/indexer.exe".to_string(),
            "build/indexer.cmd".to_string(),
            "build/indexer.bat".to_string(),
            "build/indexer.com".to_string(),
        ]
    );
}
#[test]
pub(crate) fn build_decl_is_validated_and_survives_the_scan() {
    use crate::units::business::catalog::modules::api::{BuildDecl, check_build};
    let mut m = module_of("idx").manifest;
    assert!(check_build(&m).is_ok(), "没写 build 段是合法的");
    m.build = Some(BuildDecl {
        command: String::new(),
        needs: Vec::new(),
        net: false,
    });
    assert!(check_build(&m).is_err(), "有 build 段但没写 command = 拒收");
    m.build = Some(BuildDecl {
        command: "make".to_string(),
        needs: vec!["cc".to_string(), "cc".to_string()],
        net: false,
    });
    assert!(check_build(&m).is_err(), "needs 重复 = 拒收");
    m.build = Some(BuildDecl {
        command: "make".to_string(),
        needs: vec!["C++".to_string()],
        net: false,
    });
    assert!(check_build(&m).is_err(), "能力名不合法 = 拒收");
    m.build = Some(BuildDecl {
        command: "make all".to_string(),
        needs: vec!["cc".to_string()],
        net: true,
    });
    assert!(check_build(&m).is_ok(), "{}", "正常的构建声明要过");
}

#[test]
pub(crate) fn local_entry_only_accepts_relative_paths() {
    use crate::units::business::catalog::modules::api::local_entry;
    assert_eq!(local_entry("build/indexer build"), Some("build/indexer"));
    assert_eq!(local_entry("./tools/run.sh"), Some("./tools/run.sh"));
    // Windows 写法也认（相对路径用反斜杠）。
    assert_eq!(
        local_entry("build\\indexer.exe build"),
        Some("build\\indexer.exe")
    );
    assert_eq!(
        local_entry("python tools/scan.py"),
        None,
        "裸名走 PATH / 运行能力"
    );
    assert_eq!(local_entry("indexer build"), None);
    assert_eq!(
        local_entry("/usr/bin/x build"),
        None,
        "绝对路径不在模块目录里找"
    );
    assert_eq!(local_entry("C:\\tools\\x.exe"), None);
    assert_eq!(local_entry("   "), None);
}
#[test]
pub(crate) fn roster_lists_modules() {
    let core = core_with(
        vec![module_of("a"), module_of("b")],
        gw(BTreeMap::new(), vec!["[]".into()]),
    );
    let r = core.modules_handle().roster();
    let ids: Vec<_> = r.modules.iter().map(|m| m.manifest.id.clone()).collect();
    assert_eq!(ids, vec!["a", "b"]);
}

#[test]
pub(crate) fn module_runtimes_are_validated() {
    let mut m = module_of("a");
    m.manifest.runtimes = vec!["python".to_string(), "cc".to_string()];
    assert!(crate::units::business::catalog::modules::api::check_runtimes(&m.manifest).is_ok());
    m.manifest.runtimes = vec!["Python".to_string()];
    assert!(
        crate::units::business::catalog::modules::api::check_runtimes(&m.manifest).is_err(),
        "大写不合法"
    );
    m.manifest.runtimes = vec!["python".to_string(), "python".to_string()];
    assert!(
        crate::units::business::catalog::modules::api::check_runtimes(&m.manifest)
            .unwrap_err()
            .contains("重复"),
        "重复声明要拒收"
    );
}

#[test]
pub(crate) fn module_tools_may_not_take_builtin_names() {
    let mut m = module_of("a");
    m.manifest
        .tools
        .insert("read_txt".to_string(), decl("python tools/read_txt.py"));
    assert!(
        crate::units::business::catalog::modules::api::check_tools(
            &m.manifest,
            &crate::units::pure::tool_names::api::names(),
        )
        .is_ok(),
        "普通工具名可用"
    );
    for name in ["shell", "submit_report", "tool_search"] {
        m.manifest
            .tools
            .insert(name.to_string(), decl("python tools/x.py"));
        let why = crate::units::business::catalog::modules::api::check_tools(
            &m.manifest,
            &crate::units::pure::tool_names::api::names(),
        )
        .unwrap_err();
        assert!(why.contains("保留名"), "内置工具名要拒收：{}", why);
        m.manifest.tools.remove(name);
    }
}
#[test]
pub(crate) fn effective_enablement_is_override_then_author_default() {
    let mut m = module_of("a");
    m.manifest.services.insert(
        "s".to_string(),
        crate::units::business::catalog::modules::api::ServiceDecl {
            adapter: "fake".to_string(),
            command: "run".to_string(),
            desc: String::new(),
            enabled: true,
            options: BTreeMap::new(),
            operations: Default::default(),
        },
    );
    let modules = test_modules_store(
        Arc::new(VecSource(vec![m])),
        Arc::new(InMemoryModuleState::new()),
    );
    assert!(modules.module_enabled("a"), "作者默认启用");
    assert!(modules.service_enabled("a", "s"), "服务作者默认启用");
    modules.set_module_enabled("a", false).expect("停用模块");
    assert!(!modules.module_enabled("a"));
    assert!(
        !modules.service_enabled("a", "s"),
        "模块停用 ⇒ 服务有效停用"
    );
    modules.set_module_enabled("a", true).expect("启用模块");
    modules
        .set_service_enabled("a", "s", false)
        .expect("停用服务");
    assert!(modules.module_enabled("a"));
    assert!(!modules.service_enabled("a", "s"));
    assert!(
        modules.set_module_enabled("nope", true).is_err(),
        "未知模块要报错"
    );
    assert!(
        modules.set_service_enabled("a", "nope", true).is_err(),
        "未知服务要报错"
    );
}

#[test]
pub(crate) fn a_third_party_module_is_pending_until_its_version_is_trusted() {
    let mut m = module_of("third");
    m.bundled = false;
    let trust = Arc::new(InMemoryModuleTrust::new());
    let modules = test_modules_with_trust(Arc::new(VecSource(vec![m.clone()])), Arc::clone(&trust));

    let roster = modules.roster();
    assert!(roster.modules.is_empty(), "未信任的第三方模块不进可用清单");
    assert_eq!(roster.pending.len(), 1, "它应当出现在待信任里");
    assert!(
        !modules.module_enabled("third"),
        "待信任的模块对 agent 与工具面不可见"
    );
    assert!(
        modules.set_module_enabled("third", true).is_err(),
        "未信任时不能操作它的启停"
    );

    modules.trust_module("third").expect("信任当前版本");
    assert!(modules.module_enabled("third"), "信任后按作者默认启用");
    assert!(modules.roster().pending.is_empty());

    modules.untrust_module("third").expect("撤销信任");
    assert_eq!(modules.roster().pending.len(), 1, "撤销后回到待信任");

    // 信任绑定版本：同一存储、换成下一版，必须重新确认。
    modules.trust_module("third").expect("再次信任 0.1.0");
    let mut next = m;
    next.manifest.version = "0.2.0".to_string();
    let upgraded = test_modules_with_trust(Arc::new(VecSource(vec![next])), trust);
    assert_eq!(
        upgraded.roster().pending.len(),
        1,
        "版本变了，旧的信任不再放行"
    );

    assert!(
        test_modules(Arc::new(VecSource(vec![module_of("harvest")])))
            .untrust_module("harvest")
            .is_err(),
        "随包模块不能撤销信任"
    );
}

#[test]
pub(crate) fn author_can_ship_a_module_disabled() {
    let mut m = module_of("a");
    m.manifest.enabled = false;
    let modules = test_modules(Arc::new(VecSource(vec![m])));
    assert!(!modules.module_enabled("a"), "作者默认停用");
}

#[test]
pub(crate) fn overrides_survive_a_reload() {
    let store = Arc::new(InMemoryModuleState::new());
    let source = Arc::new(VecSource(vec![module_of("a")]));
    let first = test_modules_store(
        Arc::clone(&source) as Arc<dyn ModuleSource + Send + Sync>,
        Arc::clone(&store)
            as Arc<
                dyn crate::units::business::catalog::modules::ports::ModuleStateStore + Send + Sync,
            >,
    );
    first.set_module_enabled("a", false).expect("停用");
    let second = test_modules_store(
        source,
        store
            as Arc<
                dyn crate::units::business::catalog::modules::ports::ModuleStateStore + Send + Sync,
            >,
    );
    assert!(!second.module_enabled("a"), "覆盖要落盘并在下次装配时载入");
}

#[test]
pub(crate) fn ops_exposes_enablement_reads() {
    let (_handle, faces) = crate::tests::ops_with(vec![module_of("a")], vec!["[]"]);
    assert!(faces.modules.module_enabled("a").expect("读模块启用"));
    let view = faces.modules.roster_view().expect("读清单视图");
    assert_eq!(view.switches.len(), 1, "可用模块各有一条启停");
    assert!(view.switches[0].enabled, "视图与逐个读取同一判据");
    assert!(
        view.switches[0].services.is_empty(),
        "模块没声明服务 = 没有服务启停"
    );
}

/// 目的：会数自己扫了几次的清单来源；目录戳由测试显式切换，模拟目录变化。
struct CountingSource {
    roster: Roster,
    scans: AtomicUsize,
    stamp: AtomicUsize,
}

impl ModuleSource for CountingSource {
    fn scan(&self) -> Roster {
        self.scans.fetch_add(1, Ordering::SeqCst);
        self.roster.clone()
    }

    fn stamp(&self) -> crate::units::business::catalog::modules::ports::SourceStamp {
        crate::units::business::catalog::modules::ports::SourceStamp::of(vec![
            crate::units::business::catalog::modules::ports::StampEntry {
                name: format!("目录状态 {}", self.stamp.load(Ordering::SeqCst)),
                dir: true,
                manifest: None,
            },
        ])
    }
}

#[test]
pub(crate) fn roster_rescans_only_when_the_source_stamp_changes() {
    let source = Arc::new(CountingSource {
        roster: Roster {
            modules: vec![module_of("a")],
            pending: Vec::new(),
            rejected: Vec::new(),
        },
        scans: AtomicUsize::new(0),
        stamp: AtomicUsize::new(0),
    });
    let modules = test_modules(Arc::clone(&source) as Arc<dyn ModuleSource + Send + Sync>);
    assert_eq!(modules.roster().modules.len(), 1);
    // 清单、逐个启停、清单视图、信任用例都走同一份扫描结果：目录戳未变就不重扫。
    for _ in 0..3 {
        modules.roster();
    }
    assert!(modules.module_enabled("a"));
    let _ = modules.roster_view();
    assert!(
        modules.trust_module("a").is_ok(),
        "随包模块重复信任是幂等成功"
    );
    assert_eq!(
        source.scans.load(Ordering::SeqCst),
        1,
        "目录戳未变：复用扫描结果"
    );

    source.stamp.store(1, Ordering::SeqCst);
    modules.roster();
    assert_eq!(
        source.scans.load(Ordering::SeqCst),
        2,
        "目录戳变了：下一次清单必须重扫"
    );
    modules.roster();
    assert_eq!(source.scans.load(Ordering::SeqCst), 2, "重扫后再次复用");
}

#[test]
pub(crate) fn roster_follows_the_modules_dir_without_a_restart() {
    use crate::units::business::catalog::modules::detail::FsModules;
    use crate::units::resource::content::api::Content;
    let root = crate::tests::scratch("modules-scan-cache");
    let dir = root.join("modules");
    let content: Arc<dyn Content + Send + Sync> = Arc::new(
        crate::units::resource::content::service::ContentService::new(
            &root,
            Box::new(crate::units::resource::content::detail::FsContentFs),
        ),
    );
    let modules = test_modules(Arc::new(FsModules::new(
        dir.clone(),
        crate::units::pure::tool_names::api::names(),
        crate::units::business::catalog::modules::api::reserved_names(),
        content,
    )));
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
    modules.trust_module("a").expect("信任");
    assert_eq!(ids(modules.as_ref()), vec!["a"], "信任后进入可用清单");

    // 改 module.yaml：目录条目没变，只有文件内容变了——清单与启停都要跟着变。
    put(
        "a",
        "id: a\nversion: 0.1.0\nbrief: 改过的甲\nsystem: s\nenabled: false\n",
    );
    let roster = modules.roster();
    assert_eq!(
        roster.modules[0].manifest.brief, "改过的甲",
        "改了清单要重新解析"
    );
    assert!(!modules.module_enabled("a"), "作者默认改为停用");

    put("b", "id: b\nversion: 0.1.0\nbrief: 乙\nsystem: s\n");
    assert_eq!(ids(modules.as_ref()), vec!["a"], "已信任的不受影响");
    assert_eq!(
        pending(modules.as_ref()),
        vec!["b"],
        "再放一个即出现在待信任"
    );

    std::fs::write(dir.join("b").join("module.yaml"), "id: 坏\n").expect("写坏清单");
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
    let roster = modules.roster();
    assert!(
        roster.modules.is_empty() && roster.pending.is_empty() && roster.rejected.is_empty(),
        "移出即消失"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
pub(crate) fn roster_view_switches_agree_with_the_individual_reads() {
    let mut m = module_of("a");
    let service = |on: bool| crate::units::business::catalog::modules::api::ServiceDecl {
        adapter: "fake".to_string(),
        command: "run".to_string(),
        desc: String::new(),
        enabled: on,
        options: BTreeMap::new(),
        operations: Default::default(),
    };
    m.manifest.services.insert("s".to_string(), service(true));
    m.manifest
        .services
        .insert("off".to_string(), service(false));
    let mut pending = module_of("third");
    pending.bundled = false;
    let modules = test_modules(Arc::new(VecSource(vec![m, pending])));

    let check = |modules: &dyn crate::units::business::catalog::modules::api::Modules| {
        let view = modules.roster_view();
        assert_eq!(
            view.roster.modules.len(),
            view.switches.len(),
            "视图只给可用模块的启停"
        );
        for (m, s) in view.roster.modules.iter().zip(&view.switches) {
            assert_eq!(&s.id, &m.manifest.id, "顺序与清单一致");
            assert_eq!(
                s.enabled,
                modules.module_enabled(&s.id),
                "模块有效值同一判据"
            );
            assert_eq!(
                s.services.len(),
                m.manifest.services.len(),
                "每个声明的服务都给有效值"
            );
            for name in m.manifest.services.keys() {
                assert_eq!(
                    s.services.get(name).copied().unwrap_or(false),
                    modules.service_enabled(&s.id, name),
                    "服务 {} 有效值同一判据",
                    name
                );
            }
        }
        assert!(
            view.roster.pending.iter().all(|p| p.manifest.id == "third"),
            "待信任模块不进视图的启停"
        );
    };
    check(modules.as_ref());
    modules.set_module_enabled("a", false).expect("停用模块");
    check(modules.as_ref());
    assert!(
        !modules.roster_view().switches[0].services["s"],
        "模块停用 ⇒ 服务一律 false"
    );
    modules.set_module_enabled("a", true).expect("启用模块");
    modules
        .set_service_enabled("a", "s", false)
        .expect("停用服务");
    check(modules.as_ref());
}
