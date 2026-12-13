//! 目的：钉收敛后的权限模型——两档网络开关、共享区路径归属、固定授予的围栏，以及工作区提交工具的消费。
//! 管：档位与父子收窄、共享区三态与覆盖/收窄/黑名单、沙箱落点、围栏规格、提交与读作用域过滤。
//! 不管：平台真机验收（tests/<平台>/）；确认队列本身（见 src/tests/session/）。
//! 联动：src/units/pure/permission/、src/units/business/workspace/domain/scope.rs、docs/permission/README.md。

use crate::tests::doubles::{
    InMemoryWorkStore, InMemoryWorkspace, abs, test_sandbox, test_workspace, test_workspace_store,
};
use crate::units::business::workbench::api::Area;
use crate::units::business::workbench::api::BenchLayout;
use crate::units::pure::permission::api::{
    PermissionDefaults, PermissionLayer, PermissionOverride, PermissionSet, ProfileId,
};
use crate::units::pure::permission::api::{ScopeMode, SharedEdit, SharedScope, validate_entry};

fn paths(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn pset(profile: ProfileId) -> PermissionSet {
    PermissionDefaults { profile }.to_permission_set()
}

/// 目的：档位只有两档，且**只有网络开关不同**——其余一切固定授予，不由档位表达。
#[test]
fn profiles_are_two_tiers_that_differ_only_in_network() {
    assert_eq!(ProfileId::all(), [ProfileId::Offline, ProfileId::Online]);
    assert_eq!(ProfileId::default(), ProfileId::Offline);
    assert!(!pset(ProfileId::Offline).allows_network());
    assert!(pset(ProfileId::Online).allows_network());
    for p in ProfileId::all() {
        assert_eq!(ProfileId::parse(p.as_str()), Ok(p), "写法要能往返");
        assert!(!p.label().is_empty());
        assert!(!p.summary().is_empty());
        assert_eq!(p.spec().id, p);
    }
    let why = ProfileId::parse("workspace").expect_err("旧档位已不存在");
    assert!(why.contains("offline"), "{}", why);
}

/// 目的：父子合并只动档位——根可换档，子只能更严。
#[test]
fn permission_set_root_and_narrowing_only_touch_the_tier() {
    let base = pset(ProfileId::Offline);
    let root = base
        .apply_root(&PermissionLayer {
            profile: Some(ProfileId::Online),
        })
        .expect("根可以换档");
    assert!(root.allows_network());
    let child = pset(ProfileId::Online)
        .apply_narrowing(&PermissionLayer {
            profile: Some(ProfileId::Offline),
        })
        .expect("子会话可以更严");
    assert!(!child.allows_network());
    let why = pset(ProfileId::Offline)
        .apply_narrowing(&PermissionLayer {
            profile: Some(ProfileId::Online),
        })
        .expect_err("子会话不能放宽");
    assert!(why.contains("更宽"), "{}", why);
    // 空层什么都不改：不声明就不动。
    assert_eq!(
        pset(ProfileId::Online),
        pset(ProfileId::Online)
            .apply_root(&PermissionLayer::default())
            .unwrap()
    );
    let _ = PermissionOverride::default();
}

/// 目的：共享区范围是三态，空集合不再兼作整棵。
#[test]
fn shared_scope_is_explicitly_tristate() {
    let all = ScopeMode::All;
    let none = ScopeMode::None;
    let docs = ScopeMode::Paths(paths(&["docs"]));
    assert!(all.allows("anything/at/all"));
    assert!(!none.allows("docs/x"));
    assert!(docs.allows("docs/x"));
    assert!(docs.allows("docs"));
    assert!(!docs.allows("docsx/y"), "按路径组件匹配，不做字符串前缀");
    assert_eq!(all.intersect(&docs), docs);
    assert_eq!(none.intersect(&all), none);
    assert_eq!(
        docs.intersect(&ScopeMode::Paths(paths(&["docs/a"]))),
        ScopeMode::Paths(paths(&["docs/a"]))
    );
    assert_eq!(docs.intersect(&ScopeMode::Paths(paths(&["src"]))), none);
    assert!(none.is_subset_of(&docs));
    assert!(docs.is_subset_of(&all));
    assert!(!all.is_subset_of(&docs));
    assert!(!docs.is_subset_of(&none));

    // serde：三个写法都能读，别的不认。
    let read = |s: &str| serde_json::from_str::<ScopeMode>(s).expect(s);
    assert_eq!(read("\"all\""), ScopeMode::All);
    assert_eq!(read("\"none\""), ScopeMode::None);
    assert_eq!(
        read(r#"["docs","src"]"#),
        ScopeMode::Paths(paths(&["docs", "src"]))
    );
    assert!(serde_json::from_str::<ScopeMode>("\"every\"").is_err());
}

/// 目的：沙箱落点——私有区恒可写、模块目录恒只读、共享主副本只读，读共享区由归属判。
#[test]
fn sandbox_places_are_fixed_except_the_shared_scope() {
    let mut sb = test_sandbox("a1", &["data"]);
    let shared = sb.shared.clone();
    let module = sb.modules.get("data").expect("模块目录").clone();
    assert!(sb.can_read(&Area::Shared, &shared.join("docs").join("x")));
    assert!(
        !sb.can_write(&Area::Shared, &shared.join("docs").join("x")),
        "共享区主副本永不被直接写：改动经 work_commit"
    );
    assert!(
        sb.can_write(&Area::Private, &sb.private.join("x")),
        "沙箱恒可写"
    );
    assert!(sb.can_read(&Area::Module("data".to_string()), &module.join("script.py")));
    assert!(
        !sb.can_write(&Area::Module("data".to_string()), &module.join("script.py")),
        "模块目录对 agent 整块只读（userdata 只给模块进程自己）"
    );

    // 共享区读范围：三态直接生效，黑名单优先。
    sb.scope = SharedScope {
        read: ScopeMode::Paths(paths(&["docs"])),
        write: ScopeMode::All,
        deny: paths(&["docs/secret.txt"]),
    };
    assert!(sb.can_read(&Area::Shared, &shared.join("docs").join("x")));
    assert!(!sb.can_read(&Area::Shared, &shared.join("src").join("x")));
    assert!(!sb.can_read(&Area::Shared, &shared.join("docs").join("secret.txt")));
    sb.scope.read = ScopeMode::None;
    assert!(!sb.can_read(&Area::Shared, &shared.join("docs").join("x")));
}

/// 目的：Linux 只读基线必须带上 DNS 与两系 CA 路径——漏掉它们，联网档在 guest 里解析失败或 TLS 校验失败。
/// 约束：本机 Linux 后端与 guest 助手共用这份契约；改条目先看这两个消费者。
#[test]
fn linux_baseline_covers_dns_and_ca_paths() {
    use crate::kernel::api::fence::LINUX_READ_ONLY_BASELINE;
    for path in [
        "/etc/resolv.conf",
        "/etc/hosts",
        "/etc/nsswitch.conf",
        "/run/systemd/resolve",
        "/etc/ssl/certs",
        "/etc/pki/tls/certs",
        "/etc/pki/ca-trust",
    ] {
        assert!(
            LINUX_READ_ONLY_BASELINE.contains(&path),
            "只读基线缺 {path}：DNS 或 TLS 会在围栏里失败"
        );
    }
}

/// 目的：围栏按固定规则推——私有区 + 模块私有区可写，模块源码目录只读，共享区永不进围栏。
#[test]
fn fence_spec_grants_fixed_surfaces() {
    use crate::kernel::api::fence::{Access, Reach};
    let mut sb = test_sandbox("a1", &[]);
    let module = abs(&["mods", "data"]);
    sb.modules.insert("data".to_string(), module.clone());
    sb.module_data
        .insert("data".to_string(), module.join("userdata"));

    let session = crate::units::business::tools::api::plan_for_session(
        &sb,
        crate::kernel::api::fence::NetPolicy::from_flag(false),
    );
    assert!(
        session.paths(Access::Read, Reach::Tree).contains(&module),
        "模块目录对 agent 只读"
    );
    assert!(
        session.write_roots().contains(&module.join("userdata")),
        "模块进程可写自己的 userdata"
    );
    assert!(
        !session.write_roots().contains(&module),
        "agent 不能整块写模块目录"
    );
    assert!(
        !session.write_roots().contains(&sb.shared),
        "共享区永不被直接写"
    );
    assert!(session.write_roots().contains(&sb.private), "私有沙箱可写");
    assert_eq!(session.home, sb.private, "HOME/TEMP 落在私有沙箱");
    assert!(!session.net.on(), "离线档不给网络");

    // 一次调用：模块工具带上该模块的 userdata；不带模块就不给。
    let call = crate::units::business::tools::api::plan_for_call(&sb, Some("data"), &session);
    assert_eq!(
        call.home,
        module.join("userdata"),
        "模块工具 HOME/TEMP 落在自己的 userdata"
    );
    assert!(call.write_roots().contains(&module.join("userdata")));
    assert!(call.write_roots().contains(&sb.private));
    assert!(!call.write_roots().contains(&module));
    assert!(!call.paths(Access::Read, Reach::Tree).contains(&sb.shared));
    let call = crate::units::business::tools::api::plan_for_call(&sb, None, &session);
    assert!(!call.write_roots().contains(&module.join("userdata")));
    assert!(call.paths(Access::Read, Reach::Tree).contains(&module));

    // 网络只由创建时解析的 AccessPlan 决定：围栏自己不再读权限档或全局开关。
    assert!(
        crate::units::business::tools::api::plan_for_session(
            &sb,
            crate::kernel::api::fence::NetPolicy::from_flag(true)
        )
        .net
        .on()
    );
    assert!(
        !crate::units::business::tools::api::plan_for_session(
            &sb,
            crate::kernel::api::fence::NetPolicy::from_flag(false)
        )
        .net
        .on()
    );
}

/// 目的：共享区的只读授予随模块声明走——只有声明 `fs.read: workspace` 的那次调用拿到它。
/// 约束：基线与 shell 调用永远不给（共享区默认对围栏进程不可达）；只读意味着写面一点都不变。
#[test]
fn workspace_read_grant_follows_the_module_declaration() {
    use crate::kernel::api::fence::{Access, Reach};
    use crate::units::business::workbench::api::ModuleAccess;
    let mut sb = test_sandbox("a1", &["data", "other"]);
    sb.module_data
        .insert("data".to_string(), abs(&["mods", "data"]).join("userdata"));
    let net = crate::kernel::api::fence::NetPolicy::from_flag(false);

    // 未声明：会话并集与按次围栏都没有共享区。
    let session = crate::units::business::tools::api::plan_for_session(&sb, net.clone());
    assert!(
        !session
            .paths(Access::Read, Reach::Tree)
            .contains(&sb.shared),
        "没有模块声明读共享区：会话并集不该出现它"
    );
    let call = crate::units::business::tools::api::plan_for_call(&sb, Some("data"), &session);
    assert!(
        !call.paths(Access::Read, Reach::Tree).contains(&sb.shared),
        "未声明就不授共享区：{:?}",
        call.paths(Access::Read, Reach::Tree)
    );

    // data 声明读共享区：并集里要有它（撤销才收得干净），但只有 data 的那次调用拿得到。
    sb.module_access.insert(
        "data".to_string(),
        ModuleAccess {
            read_workspace: true,
            run_full: false,
            net_off: true,
        },
    );
    let session = crate::units::business::tools::api::plan_for_session(&sb, net);
    assert!(
        session
            .paths(Access::Read, Reach::Tree)
            .contains(&sb.shared),
        "会话并集要覆盖可能签发过的只读授予"
    );
    let call = crate::units::business::tools::api::plan_for_call(&sb, Some("data"), &session);
    assert!(
        call.paths(Access::Read, Reach::Tree).contains(&sb.shared),
        "声明了才授共享区只读：{:?}",
        call.paths(Access::Read, Reach::Tree)
    );
    assert!(
        !call.write_roots().contains(&sb.shared),
        "只读：写面不变（写共享区走 work_commit）"
    );
    let other = crate::units::business::tools::api::plan_for_call(&sb, Some("other"), &session);
    assert!(
        !other.paths(Access::Read, Reach::Tree).contains(&sb.shared),
        "别的模块的调用不带这条授予"
    );
    let shell = crate::units::business::tools::api::plan_for_call(&sb, None, &session);
    assert!(
        !shell.paths(Access::Read, Reach::Tree).contains(&sb.shared),
        "shell 调用永远不授共享区"
    );

    // 声明断网：那一场调用的网络档收到 Off —— 会话更宽也收窄，别处照会话。
    let wide = crate::units::business::tools::api::plan_for_session(
        &sb,
        crate::kernel::api::fence::NetPolicy::from_flag(true),
    );
    assert!(wide.net.on(), "前提：会话放行网络");
    let call = crate::units::business::tools::api::plan_for_call(&sb, Some("data"), &wide);
    assert!(
        !call.net.on(),
        "声明 net: off 的模块，它那次调用必须断网（只能收窄）"
    );
    sb.module_access.insert(
        "other".to_string(),
        ModuleAccess {
            read_workspace: false,
            run_full: false,
            net_off: false,
        },
    );
    let other = crate::units::business::tools::api::plan_for_call(&sb, Some("other"), &wide);
    assert!(other.net.on(), "没声明断网的模块照会话");
    let shell = crate::units::business::tools::api::plan_for_call(&sb, None, &wide);
    assert!(shell.net.on(), "shell 调用不受模块声明约束");
}

/// 目的：plain（单树直写）带围栏时，共享树就是**可写 home**——围栏投影不把它当只读主副本。
/// 约束：private==shared（与 seats.rs 单树直写一致）；模块声明读共享区时那条只读授予被 normalize
///   收掉（home 已覆盖它），写面含共享树，供 guest 可写挂载与本机写 ACE 按它算。
///   这是 plain×vm / plain×host 成立的围栏层证据；真机收窄由三平台探针给。
#[test]
fn plain_bench_fences_the_shared_tree_as_a_writable_home() {
    use crate::kernel::api::fence::{Access, NetPolicy, Reach};
    use crate::units::business::workbench::api::ModuleAccess;
    let mut sb = test_sandbox("a1", &["data"]);
    // plain：私有根折叠进共享树（seats.rs 单树直写）。
    sb.shared_writable = true;
    sb.private = sb.shared.clone();
    let userdata = abs(&["mods", "data"]).join("userdata");
    sb.module_data.insert("data".to_string(), userdata.clone());
    sb.module_access.insert(
        "data".to_string(),
        ModuleAccess {
            read_workspace: true,
            run_full: false,
            net_off: false,
        },
    );
    let net = NetPolicy::from_flag(false);

    let session = crate::units::business::tools::api::plan_for_session(&sb, net.clone());
    assert_eq!(session.home, sb.shared, "plain：HOME/TEMP 落在共享树");
    assert!(
        session.write_roots().contains(&sb.shared),
        "plain：共享树是可写根（挂载与写 ACE 按它算）"
    );
    assert!(
        !session
            .paths(Access::Read, Reach::Tree)
            .contains(&sb.shared),
        "只读授予被可写 home 覆盖收掉，不与 home 冲突"
    );

    let call = crate::units::business::tools::api::plan_for_call(&sb, Some("data"), &session);
    assert_eq!(
        call.home, userdata,
        "plain 下模块工具 HOME 仍是模块 userdata"
    );
    assert!(
        call.write_roots().contains(&sb.shared),
        "plain×fence：模块调用也能写共享树"
    );
    assert!(
        !call.paths(Access::Read, Reach::Tree).contains(&sb.shared),
        "声明读共享区在 plain 下退化为可写 home，不再另授只读"
    );
    assert!(
        call.write_roots().contains(&userdata),
        "模块 userdata 照旧可写"
    );
}

/// 目的：`permissions.run: full` 的落地语义——本机档换成无围栏计划（网络意图照会话），虚拟机档如实拒收。
/// 约束：这是声明唯一的执行面翻译；未声明就必须原样沿用会话计划（不悄悄换档）。
#[test]
fn declared_full_switches_the_access_plan_only_on_the_host() {
    use crate::units::business::sandbox::api::{AccessPlan, Isolation};
    let host = AccessPlan::host(true);
    assert_eq!(
        AccessPlan::for_module(false, &host).expect("围栏档不受影响"),
        None,
        "没声明 run: full 就不换档"
    );
    let full = AccessPlan::for_module(true, &host)
        .expect("本机档给得了宿主权限")
        .expect("声明了就要换档");
    assert!(full.unfenced, "宿主权限 = 不经围栏");
    assert_eq!(full.isolation, Isolation::None, "没有任何隔离机制参与");
    assert!(full.net.on(), "网络意图照会话（无围栏档没有可收的边界）");
    assert!(
        !full.requirements.filesystem,
        "无围栏档不再向机制要文件围栏"
    );

    let vm = AccessPlan::vm(true);
    let err = AccessPlan::for_module(true, &vm).expect_err("虚拟机档给不了宿主权限");
    assert!(
        err.contains("虚拟机档") && err.contains("full"),
        "拒收要说清是哪条声明与为什么：{}",
        err
    );
}

/// 目的：外部工作区的共享根不是可写入面——shell 的围栏不含它，内置工具也不能写它。
/// 约束：外部磁盘的改动由 work_sync 采纳；work_adopt_sandbox 对它返回空是预期，不是门禁例外。
#[test]
fn external_shared_root_is_not_a_shell_write_surface() {
    use crate::kernel::api::fence::{Access, Reach};
    let external = abs(&["external", "proj"]);
    let mut sb = test_sandbox("a1", &[]);
    sb.shared = external.clone();
    let session = crate::units::business::tools::api::plan_for_session(
        &sb,
        crate::kernel::api::fence::NetPolicy::from_flag(false),
    );
    assert!(
        !session.write_roots().contains(&external),
        "共享根永不被直接写"
    );
    let call = crate::units::business::tools::api::plan_for_call(&sb, None, &session);
    assert!(
        !call.write_roots().contains(&external)
            && !call.paths(Access::Read, Reach::Tree).contains(&external),
        "按次围栏不含共享根：{:?}",
        call.write_roots()
    );
    assert!(!sb.can_write(&Area::Shared, &sb.shared.join("x")));
}

/// 目的：work_status 的路径清单按读归属过滤，显式越界路径直接拒绝。
#[test]
fn work_status_filters_paths_outside_read_scope() {
    use crate::units::business::versions::api::{CommitRequest, PushRequest, WorkHandler};
    use crate::units::pure::exec_model::api::{ToolCtx, ToolHandler};

    let dirs = std::sync::Arc::new(InMemoryWorkspace::new());
    let store = std::sync::Arc::new(InMemoryWorkStore::new());
    let ws = test_workspace_store(dirs, store.clone());
    ws.ensure_layout(
        "w",
        &["a".to_string(), "b".to_string()],
        BenchLayout::store(),
    )
    .unwrap();
    let sb_b = ws
        .roots("w", &["b".to_string()])
        .unwrap()
        .agents
        .get("b")
        .cloned()
        .unwrap();
    store.write_under(&sb_b, "public.txt", b"p").unwrap();
    store.write_under(&sb_b, "secret.txt", b"s").unwrap();
    let req = CommitRequest {
        paths: vec!["public.txt".to_string(), "secret.txt".to_string()],
        deletes: Vec::new(),
        message: "提交".to_string(),
        time: 1,
        line: 1,
    };
    ws.work_commit("w", "b", "w--b", &req).unwrap();
    ws.work_push(
        "w",
        "b",
        "w--b",
        &PushRequest {
            message: "发布".to_string(),
            time: 1,
            line: 1,
        },
    )
    .unwrap();
    ws.work_pull(
        "w",
        "a",
        &["public.txt".to_string(), "secret.txt".to_string()],
    )
    .unwrap();
    let sb_a = ws
        .roots("w", &["a".to_string()])
        .unwrap()
        .agents
        .get("a")
        .cloned()
        .unwrap();
    store.write_under(&sb_a, "extra-secret.txt", b"x").unwrap();

    let scope = SharedScope {
        read: ScopeMode::Paths(paths(&["public.txt"])),
        ..Default::default()
    };
    let h = WorkHandler::new(ws.versions.clone(), "w", "a", scope);
    let ctx = ToolCtx {
        session: "s",
        agent: "a",
        line: 1,
    };
    let out = h.run(&ctx, "work_status", "{}");
    assert!(out.ok, "{}", out.output);
    assert!(out.output.contains("public.txt"), "{}", out.output);
    assert!(!out.output.contains("secret.txt"), "{}", out.output);
    assert!(!out.output.contains("extra-secret.txt"), "{}", out.output);

    let denied = h.run(&ctx, "work_status", r#"{"paths":["secret.txt"]}"#);
    assert!(
        !denied.ok && denied.output.contains("读取被拒"),
        "{}",
        denied.output
    );
}

/// 目的：work_lost 的清单与恢复也按读归属收口，不能拿备份绕过范围。
#[test]
fn work_lost_is_scoped_by_read_permission() {
    use crate::units::business::versions::api::WorkHandler;
    use crate::units::pure::exec_model::api::{ToolCtx, ToolHandler};

    let dirs = std::sync::Arc::new(InMemoryWorkspace::new());
    let store = std::sync::Arc::new(InMemoryWorkStore::new());
    let ws = test_workspace_store(dirs, store.clone());
    ws.ensure_layout("w", &["a".to_string()], BenchLayout::store())
        .unwrap();
    let root = ws.roots("w", &[]).unwrap().store.join("lost").join("a");
    store
        .write_under(&root, "public/lost.txt", b"public-lost")
        .unwrap();
    store
        .write_under(&root, "secret/lost.txt", b"secret-lost")
        .unwrap();

    let scope = SharedScope {
        read: ScopeMode::Paths(paths(&["public"])),
        ..Default::default()
    };
    let h = WorkHandler::new(ws.versions.clone(), "w", "a", scope);
    let ctx = ToolCtx {
        session: "s",
        agent: "a",
        line: 1,
    };
    let out = h.run(&ctx, "work_lost", "{}");
    assert!(out.ok, "{}", out.output);
    assert!(out.output.contains("public/lost.txt"), "{}", out.output);
    assert!(!out.output.contains("secret/lost.txt"), "{}", out.output);

    let denied = h.run(&ctx, "work_lost", r#"{"path":"secret/lost.txt"}"#);
    assert!(
        !denied.ok && denied.output.contains("读取被拒"),
        "{}",
        denied.output
    );
    let restore = h.run(
        &ctx,
        "work_lost",
        r#"{"path":"secret/lost.txt","restore":true,"expect_current":""}"#,
    );
    assert!(
        !restore.ok && restore.output.contains("读取被拒"),
        "{}",
        restore.output
    );
}

/// 目的：work_versions / work_resolve 也按读归属收口，不能拿它们绕过范围。
#[test]
fn work_versions_and_resolve_are_scoped_by_read_permission() {
    use crate::units::business::versions::api::WorkHandler;
    use crate::units::pure::exec_model::api::{ToolCtx, ToolHandler};
    let ws = test_workspace(std::sync::Arc::new(InMemoryWorkspace::new()));
    let scope = SharedScope {
        read: ScopeMode::Paths(paths(&["docs"])),
        ..Default::default()
    };
    let h = WorkHandler::new(ws.versions.clone(), "w", "a", scope);
    let ctx = ToolCtx {
        session: "s",
        agent: "a",
        line: 1,
    };
    let v = h.run(&ctx, "work_versions", r#"{"path":"secret/x"}"#);
    assert!(!v.ok && v.output.contains("读取被拒"), "{}", v.output);
    let r = h.run(
        &ctx,
        "work_resolve",
        r#"{"paths":["secret/x"],"take":"local"}"#,
    );
    assert!(!r.ok && r.output.contains("读取被拒"), "{}", r.output);

    let bad_take = h.run(
        &ctx,
        "work_resolve",
        r#"{"paths":["docs/a"],"take":"nope"}"#,
    );
    assert!(!bad_take.ok && bad_take.output.contains("upstream 或 local"));
    let no_path = h.run(&ctx, "work_versions", "{}");
    assert!(!no_path.ok && no_path.output.contains("path"));
}

/// 目的：没有提交范围时，work_commit / work_push 直接拒绝——范围是准入门槛，不是提示。
#[test]
fn no_write_scope_refuses_commit_and_push() {
    use crate::units::business::versions::api::WorkHandler;
    use crate::units::pure::exec_model::api::{ToolCtx, ToolHandler};
    let ws = test_workspace(std::sync::Arc::new(InMemoryWorkspace::new()));
    let scope = SharedScope {
        write: ScopeMode::None,
        ..Default::default()
    };
    let h = WorkHandler::new(ws.versions.clone(), "w", "a", scope);
    let ctx = ToolCtx {
        session: "s",
        agent: "a",
        line: 1,
    };
    let c = h.run(&ctx, "work_commit", "{}");
    assert!(!c.ok && c.output.contains("提交被拒"), "{}", c.output);
    let p = h.run(&ctx, "work_push", "{}");
    assert!(!p.ok && p.output.contains("推送被拒"), "{}", p.output);
}

/// 目的：条目写法是硬校验——相对、无空段、无上级段；点代表整棵。
#[test]
fn entries_must_be_clean_relative_paths() {
    for bad in ["", "  ", "/abs", "C:/x", "a//b", "a/../b", "\\srv"] {
        assert!(validate_entry(bad).is_err(), "{:?} 应被拒", bad);
    }
    for ok in ["docs", "docs/x", "a.b/c", "."] {
        assert!(
            validate_entry(ok).is_ok(),
            "{:?} 应通过：{:?}",
            ok,
            validate_entry(ok)
        );
    }
    let scope = SharedScope {
        read: ScopeMode::Paths(paths(&["/abs"])),
        ..Default::default()
    };
    let why = scope.validate().expect_err("绝对路径条目要报错");
    assert!(why.contains("shared.read"), "{}", why);

    // 黑名单命中：空表 = 不拦；"." = 整棵拦截；按组件匹配。
    assert!(!crate::units::pure::permission::api::hit(&[], "docs/x"));
    assert!(crate::units::pure::permission::api::hit(
        &paths(&["docs"]),
        "docs/x"
    ));
    assert!(crate::units::pure::permission::api::hit(
        &paths(&["docs"]),
        "docs"
    ));
    assert!(!crate::units::pure::permission::api::hit(
        &paths(&["docs"]),
        "docsx/y"
    ));
    assert!(crate::units::pure::permission::api::hit(
        &paths(&["."]),
        "anything"
    ));
    // 两侧空白与尾部分隔符削掉；组件内部的空格是合法目录名，原样保留。
    assert_eq!(
        crate::units::pure::permission::api::normalize("  docs\\sub\\ "),
        "docs/sub"
    );
    assert_eq!(
        crate::units::pure::permission::api::normalize("docs/ 子 目录"),
        "docs/ 子 目录"
    );
}

/// 目的：覆盖 / 收窄只会更严——子会话交上来的任何一条范围都必须落在父的范围内。
#[test]
fn shared_scope_narrowing_never_widens() {
    let modes = [
        ScopeMode::All,
        ScopeMode::None,
        ScopeMode::Paths(paths(&["docs"])),
        ScopeMode::Paths(paths(&["docs/a"])),
        ScopeMode::Paths(paths(&["src"])),
    ];
    for parent in &modes {
        let base = SharedScope {
            read: parent.clone(),
            write: parent.clone(),
            deny: Vec::new(),
        };
        for child in &modes {
            let edit = SharedEdit {
                read: Some(child.clone()),
                write: Some(child.clone()),
                deny: Vec::new(),
            };
            match base.apply_narrowing(&edit) {
                Ok(out) => {
                    assert!(
                        out.read.is_subset_of(parent),
                        "收窄结果必须落在父范围内：{:?} vs {:?}",
                        out.read,
                        parent
                    );
                    assert_eq!(out.read, parent.intersect(child));
                }
                Err(why) => {
                    assert!(
                        !child.is_subset_of(parent),
                        "只有放宽才该被拒：{:?} vs {:?}（{}）",
                        child,
                        parent,
                        why
                    );
                }
            }
        }
        // 根覆盖是整体替换：任意三态都合法。
        for child in &modes {
            let edit = SharedEdit {
                read: Some(child.clone()),
                ..Default::default()
            };
            let out = base.apply_root(&edit).expect("根覆盖不设上限");
            assert_eq!(&out.read, child);
        }
    }
}

/// 目的：共享区配置的读写形状固定——未知字段拒绝、缺省整棵、黑名单追加去重。
#[test]
fn shared_scope_serde_and_merge_edges() {
    let full: SharedScope =
        serde_json::from_str(r#"{"read":"none","write":["docs"],"deny":["secret"]}"#).unwrap();
    assert_eq!(full.read, ScopeMode::None);
    assert_eq!(full.write, ScopeMode::Paths(paths(&["docs"])));
    assert_eq!(full.deny, paths(&["secret"]));
    let empty: SharedScope = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, SharedScope::default());
    assert!(
        serde_json::from_str::<SharedScope>(r#"{"nope":1}"#).is_err(),
        "未知字段要拒"
    );

    let base = SharedScope::default();
    let out = base
        .apply_root(&SharedEdit {
            read: Some(ScopeMode::None),
            write: None,
            deny: paths(&["secret", "secret", " keys "]),
        })
        .unwrap();
    assert_eq!(out.read, ScopeMode::None);
    assert_eq!(out.write, ScopeMode::All, "没声明的面不改");
    assert_eq!(out.deny, paths(&["secret", " keys "]), "黑名单去重");
    assert!(!out.read_ok("docs/x"), "读范围关了就是关了");
    assert!(out.write_ok("docs/x"), "写范围没动");
    assert_eq!(out.read_roots_listing(), "（无）");
    assert_eq!(out.with_hard_deny(&paths(&["secret"])).deny.len(), 2);
}

/// 目的：能力词汇的稳定 id 就是它上线的名字——机器可读入口（`--print-host-capabilities`）与界面不能各说一套。
#[test]
fn policy_capability_ids_match_their_serialized_names() {
    use crate::units::business::sandbox::api::PolicyCapability;
    for capability in [
        PolicyCapability::Fenced,
        PolicyCapability::FsScope,
        PolicyCapability::FsDeny,
        PolicyCapability::NetOff,
        PolicyCapability::NetPublic,
        PolicyCapability::NetLocalPorts,
        PolicyCapability::NetDomainAllowlist,
        PolicyCapability::ProcessTree,
        PolicyCapability::EnvWhitelist,
        PolicyCapability::VmGuest,
        PolicyCapability::TargetAcls,
    ] {
        let name = serde_json::to_value(capability)
            .expect("能力可序列化")
            .as_str()
            .expect("序列化成字符串")
            .to_string();
        assert_eq!(
            name,
            capability.id(),
            "能力 id 与上线名字分叉：界面与机器可读入口会报出两个名字"
        );
    }
}
