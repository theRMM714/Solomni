//! 目的：随包提示词书与机制段的自洽与加载契约。
//! 管：目录保留名、系统工具与机制段的自洽、会话种类与机制书、`YamlPrompts` 的缺文件与坏文件。
//! 不管：提示词渲染（见 src/tests/prompt.rs）。
//! 联动：隔离根 `tests::scratch`。

use super::*;

/// 目录保留名来自仓库自带的名字表（不在代码里硬编码）：布局固定的目录都必须在册。
#[test]
fn names_table_lists_directory_reserved_names() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let st = YamlSystools::new(assets_at(&root))
        .load(&crate::presentation::cli::catalog::command_book().expect("命令簿可构建"))
        .expect("读三张表");
    for want in ["work", "children"] {
        assert!(
            st.reserved_agents.iter().any(|n| n == want),
            "名字表里该有 {}：{:?}",
            want,
            st.reserved_agents
        );
    }
}

/// 总表与流程段声明必须自洽：悬空引用会被挡下（不靠人看）。
#[test]
fn catalog_and_mechanism_roles_are_self_consistent() {
    use crate::units::business::conversation::session::api::loop_problems;
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let decls = YamlDecls::new(assets_at(&root))
        .load()
        .expect("读会话形状声明");
    let st = YamlSystools::new(assets_at(&root))
        .load(&crate::presentation::cli::catalog::command_book().expect("命令簿可构建"))
        .expect("读系统工具与名字表");
    assert!(
        st.problems().is_empty(),
        "总表必须自洽：{:?}",
        st.problems()
    );
    assert!(
        loop_problems(decls.loops(), &st.tools).is_empty(),
        "流程段与总表必须自洽：{:?}",
        loop_problems(decls.loops(), &st.tools)
    );
    // 悬空引用会被 problems 逮到。
    let mut broken = st.tools.clone();
    broken.remove("agree");
    assert!(
        loop_problems(decls.loops(), &broken)
            .iter()
            .any(|p| p.contains("引用了不存在的系统工具")),
        "悬空引用必须被挡下：{:?}",
        loop_problems(decls.loops(), &broken)
    );
}

/// 机制册必须与流程段声明自洽：**适用的参与者**都在册；而且真实会话路径上每一席都拿得到机制说明——
/// 对应关系是数据，这里只校验不写死。
#[test]
fn mechanism_book_covers_every_seat_in_play() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let decls = YamlDecls::new(assets_at(&root))
        .load()
        .expect("读会话形状声明");
    for kind in ["single", "collab", "proxy"] {
        assert!(decls.known(kind), "缺会话类型：{}", kind);
    }
    let prompts = YamlPrompts::new(assets_at(&root))
        .load()
        .expect("读提示词册");
    // 装载时已校验两张表；这里只锁机制册的适用参与者都在声明里。
    let roles = &decls.loops().roles;
    let role_ids: Vec<&str> = roles.iter().map(|r| r.as_str()).collect();
    assert!(!prompts.core.mechanisms.is_empty(), "机制册不能为空");
    for m in &prompts.core.mechanisms {
        assert!(!m.seats.is_empty(), "一条机制至少要有一个适用参与者");
        for r in &m.seats {
            assert!(
                role_ids.contains(&r.as_str()),
                "适用参与者没在机制声明里：{}",
                r
            );
        }
    }
    for role in ["solo", "discussant", "executor", "proxy"] {
        assert!(
            !prompts.core.mechanisms_for(role).trim().is_empty(),
            "{} 没有机制说明",
            role
        );
    }
    assert!(
        prompts.core.mechanisms_for("planner").trim().is_empty(),
        "没配说明的参与者拿到空串"
    );
}

#[test]
fn yaml_prompts_loads_the_shipped_book_and_reports_missing_or_broken_files() {
    let root = scratch("yaml-prompts");
    let root_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let decls = YamlDecls::new(assets_at(&root_dir))
        .load()
        .expect("读会话形状声明");
    decls.validate().expect("产品自带的会话形状声明必须合法");
    let ok = YamlPrompts::new(assets_at(&root_dir))
        .load()
        .expect("产品自带提示词册必须合法");
    assert!(!ok.core.path_rules.is_empty());

    // 目录不存在 = 装配错误（如实报，不静默造默认文案）。
    let missing = YamlPrompts::new(assets_at(&root.join("nope")))
        .load()
        .unwrap_err();
    assert!(missing.contains("提示词册目录读不了"), "{}", missing);

    // 空目录 = 一个 .yaml 都没有，同样是装配错误。
    let empty = root.join("empty");
    std::fs::create_dir_all(empty.join("prompts")).expect("造空目录");
    assert!(
        YamlPrompts::new(assets_at(&empty))
            .load()
            .unwrap_err()
            .contains("一个 .yaml 都没有"),
        "空目录必须如实报错"
    );

    // 语法坏 = 如实报。
    let broken = root.join("broken");
    let dir = broken.join("prompts");
    std::fs::create_dir_all(&dir).expect("造坏目录");
    std::fs::write(dir.join("a.yaml"), "core: [不是映射").expect("造坏册子");
    assert!(
        YamlPrompts::new(assets_at(&broken))
            .load()
            .unwrap_err()
            .contains("提示词册非法")
    );

    // 键在两个文件里重复：**拆分时最可能犯的错**，必须被抓到（否则静默丢一份）。
    std::fs::write(dir.join("a.yaml"), "no_model: \"甲\"").expect("造册子");
    std::fs::write(dir.join("b.yaml"), "no_model: \"乙\"").expect("造重复键");
    assert!(
        YamlPrompts::new(assets_at(&broken))
            .load()
            .unwrap_err()
            .contains("重复"),
        "重复键必须如实报错"
    );

    let _ = std::fs::remove_dir_all(&root);
}

/// 目的：**散文与 schema 的同一事实**：read 的 limit 说明必须与它的缺省值和上限一致。
///   提示词写"尽量多"、schema 却是 2000，模型会按前者预期一份超长回执，再把截断当成工具坏了。
#[test]
fn read_limit_description_matches_its_default_and_max() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let st = YamlSystools::new(assets_at(&root))
        .load(&crate::presentation::cli::catalog::command_book().expect("命令簿可构建"))
        .expect("读工具总表");
    let read = st.tools.get("read").expect("总表里有 read");
    let limit = read
        .params
        .as_ref()
        .and_then(|p| p.get("limit"))
        .expect("read.limit 有参数声明");
    assert_eq!(
        limit.default.as_ref().and_then(|v| v.as_u64()),
        Some(2000),
        "read.limit 的缺省值"
    );
    assert_eq!(limit.max, Some(2000.0), "read.limit 的上限");
    assert!(
        limit.desc.contains("2000"),
        "read.limit 的说明要与 schema 一致（写明 2000）：{}",
        limit.desc
    );
}

/// 目的：**模块公共规则只在一个地方**：路径写法、产物发布、userdata 边界原先逐字抄在每个模块的
///   system 里，三份副本必然漂移。它们上收到 `texts.yaml` 的 `module_rules`，由身份块只在有模块时注入一次。
/// 判据：每个模块的 system 都不再含这三条公共句；公共段本身非空。
#[test]
fn module_shared_rules_are_not_copied_into_each_module() {
    use crate::units::business::catalog::modules::api::ModuleManifest;
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let p = YamlPrompts::new(assets_at(&root))
        .load()
        .expect("读提示词册");
    assert!(
        !p.core.module_rules.trim().is_empty(),
        "模块公共规则段不能为空"
    );
    let stems = [
        "路径一律按【工作环境】给出的写法",
        "收尾怎么把产物发布进共享区",
        "userdata/ 是模块自己的跨任务私有区",
    ];
    let modules = root.join("modules");
    for entry in std::fs::read_dir(&modules).expect("读 modules/") {
        let dir = entry.expect("目录项").path();
        let file = dir.join("module.yaml");
        if !file.is_file() {
            continue;
        }
        let raw = std::fs::read_to_string(&file).expect("读 module.yaml");
        let m: ModuleManifest = yaml_serde::from_str(&raw)
            .unwrap_or_else(|e| panic!("{} 解析失败：{}", file.display(), e));
        for stem in stems {
            assert!(
                !m.system.contains(stem),
                "{} 的 system 又复制了公共规则「{}」——它只该在 texts.yaml 的 module_rules 里出现一次",
                m.id,
                stem
            );
        }
    }
}

/// 目的：**静态身份块有预算**：L0 每回合都进上下文，任何一段无意识的膨胀都会永久挤占任务上下文。
/// 判据：在最重的组合（两个通道的调用约定与补丁传输都算上、模块非空、含工作环境）下，
///   单回合身份块不超过 20000 字符（中文近似 token）；超了就该把内容移出 L0 或删冗余。
#[test]
fn a_turn_identity_block_stays_within_budget() {
    use crate::units::business::prompt::api::EnvFacts;
    const MAX_CHARS: usize = 20_000;
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let p = YamlPrompts::new(assets_at(&root))
        .load()
        .expect("读提示词册");
    let core = &p.core;
    let fixed = [
        core.agent.system.as_str(),
        core.agent.chara.as_str(),
        core.tool_calling_native.as_str(),
        core.tool_calling_envelope.as_str(),
        core.patch_guide.as_str(),
        core.patch_transport_native.as_str(),
        core.patch_transport_envelope.as_str(),
        core.module_rules.as_str(),
        core.path_rules.as_str(),
        core.tools_this_turn.as_str(),
        core.compact_prompt.as_str(),
        core.discuss_reminder.as_str(),
    ]
    .iter()
    .map(|s| s.chars().count())
    .sum::<usize>();
    for sandbox in ["host", "vm"] {
        for os in ["linux", "windows", "macos"] {
            for shared in ["direct", "versioned"] {
                for channel in ["native", "envelope"] {
                    let facts = EnvFacts {
                        sandbox,
                        os,
                        shared,
                        channel,
                        tools: &[],
                        modules: true,
                    };
                    let env = core.env_for(&facts).chars().count();
                    let total = fixed + env;
                    assert!(
                        total <= MAX_CHARS,
                        "{sandbox}/{os}/{shared}/{channel} 的身份块 {total} 字符，超过预算 {MAX_CHARS}"
                    );
                }
            }
        }
    }
}

/// 目的：**提示词里的补丁演示必须能被真解析器接受**：模型照抄演示，演示错一行就是一轮轮回失败。
/// 判据：渲染后的 `patch_guide` 里从第一个 `***` 行到最后一个 `***` 行的切片喂 `parse_patch` 必须成功，
///   且恰好读出「一块 Update 改 note.txt + 一块 Add 新建 out.md」——少一行 `*** End File`、
///   块序写反、标记写成两三个星号，都会在这里当场失败，而不是等真模型踩。
#[test]
fn the_patch_demo_in_prompts_parses() {
    use crate::units::business::prompt::api::{Prompt, Segment};
    use crate::units::business::tools::api::parse_patch;
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let p = YamlPrompts::new(assets_at(&root))
        .load()
        .expect("读提示词册");
    let guide = p.render(
        Segment::PatchGuide,
        &[
            ("work_root", "/work".to_string()),
            ("sandbox_root", "/sandbox".to_string()),
        ],
    );
    let lines: Vec<&str> = guide.lines().collect();
    let first = lines
        .iter()
        .position(|l| l.starts_with("*** "))
        .expect("演示里该有标记行");
    let last = lines
        .iter()
        .rposition(|l| l.starts_with("*** "))
        .expect("演示里该有标记行");
    let demo = lines[first..=last].join("\n");
    let blocks = parse_patch(&demo).unwrap_or_else(|f| panic!("演示解析失败（{f:?}）：\n{demo}"));
    assert_eq!(
        blocks.len(),
        2,
        "演示该是「改一处 + 新建一份」两块：{blocks:?}\n{demo}"
    );
    assert_eq!(
        blocks[0].path(),
        "/sandbox/note.txt",
        "第一块改的是 note.txt：{demo}"
    );
    assert_eq!(
        blocks[1].path(),
        "/sandbox/out.md",
        "第二块新建 out.md：{demo}"
    );
}

/// 目的：**会话不变量段**里不出现任何工具名（环境块、身份、调用约定、机制说明、工具块标题）。
/// 判据：工具总表的每个 id 当词按边界扫这些段；命中 = 有一席会看到它拿不到的工具
/// （"none 档还看得见 work_*""讨论席看得见写工具"就是这一类）。
/// 为什么是这些段：它们每一席都会渲染，而工具清单只能由「本回合可调面」派生（工具块、补丁指南、模块工具参数）。
/// 例外（按需注入，不算不变量）：`discuss_reminder`（只在讨论轮、且四个动词在面里时）、
/// `compact_prompt`（压缩请求自带该工具）、`patch_guide`（面里有补丁工具才追加）。
#[test]
fn shared_segments_never_name_a_tool() {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let st = YamlSystools::new(assets_at(&root))
        .load(&crate::presentation::cli::catalog::command_book().expect("命令簿可构建"))
        .expect("读工具总表");
    let p = YamlPrompts::new(assets_at(&root))
        .load()
        .expect("读提示词册");
    let core = &p.core;
    let mut blocks: Vec<(String, String)> = Vec::new();
    // 环境块把两档共享区模式都渲染一遍：两档都是不变量段，都不能点工具名。
    for (sandbox, os) in crate::units::business::prompt::api::REQUIRED_ENVS {
        for shared in ["versioned", "direct"] {
            let facts = crate::units::business::prompt::api::EnvFacts {
                sandbox,
                os,
                shared,
                channel: "native",
                tools: &[],
                modules: false,
            };
            blocks.push((
                format!("环境块（{} / {} / {}）", sandbox, os, shared),
                core.env_for(&facts),
            ));
        }
    }
    blocks.push(("agent.system".into(), core.agent.system.clone()));
    blocks.push(("agent.chara".into(), core.agent.chara.clone()));
    blocks.push(("proxy.system".into(), core.proxy.system.clone()));
    blocks.push(("chat_protocol".into(), core.chat_protocol.clone()));
    blocks.push(("path_rules".into(), core.path_rules.clone()));
    blocks.push(("module_rules".into(), core.module_rules.clone()));
    blocks.push(("tools_this_turn".into(), core.tools_this_turn.clone()));
    blocks.push((
        "tool_calling_envelope".into(),
        core.tool_calling_envelope.clone(),
    ));
    blocks.push((
        "tool_calling_native".into(),
        core.tool_calling_native.clone(),
    ));
    for m in &core.mechanisms {
        blocks.push((format!("机制说明 {:?}", m.seats), m.text.clone()));
    }
    let mut leaks: Vec<String> = Vec::new();
    for (label, text) in &blocks {
        for id in st.tools.keys() {
            if mentions_id(text, id) {
                leaks.push(format!("{} 提到 {}", label, id));
            }
        }
    }
    assert!(
        leaks.is_empty(),
        "会话不变量段里出现了工具名——它们会漏给拿不到该工具的那一席，改成不点名的指代：{:#?}",
        leaks
    );
}

/// 目的：**工具描述只描述自身**——不点名其它命令/工具 id，不承载编排步骤。
/// 编排提示（先后顺序、冲突处置、工具选择）写在身份说明与任务提示词里。
/// 判据：`tool: true` 条目的 brief 与有效 desc 按词边界扫全部命令 id；除自身外零命中。
#[test]
fn tool_descriptions_only_name_themselves() {
    let book = crate::presentation::cli::catalog::command_book().expect("命令簿可构建");
    let ids: Vec<&str> = book.commands().iter().map(|c| c.name.as_str()).collect();
    let mut leaks: Vec<String> = Vec::new();
    for cmd in book.commands().iter().filter(|c| c.tool) {
        let desc = cmd.desc.as_deref().unwrap_or(cmd.brief.as_str());
        for (field, text) in [("brief", cmd.brief.as_str()), ("desc", desc)] {
            for other in &ids {
                if *other != cmd.name.as_str() && mentions_id(text, other) {
                    leaks.push(format!(
                        "{} / {} 引用了其它命令 id {}",
                        cmd.name, field, other
                    ));
                }
            }
        }
    }
    assert!(
        leaks.is_empty(),
        "工具描述只描述自身，不点名其它命令/工具 id；编排提示写在身份或任务提示词：{:#?}",
        leaks
    );
}

#[derive(serde::Deserialize)]
struct ModuleToolDescFile {
    id: String,
    #[serde(default)]
    tools: std::collections::BTreeMap<String, ModuleToolDesc>,
}

#[derive(serde::Deserialize)]
struct ModuleToolDesc {
    #[serde(default)]
    desc: String,
    #[serde(default)]
    params: Option<std::collections::BTreeMap<String, ModuleParamDesc>>,
}

#[derive(serde::Deserialize)]
struct ModuleParamDesc {
    #[serde(default)]
    desc: String,
}

/// 目的：**模块工具描述同样只描述自身**——不点名其它内置命令或其它模块工具 id。
/// 判据：`modules/*/module.yaml` 的工具 `desc` 与参数 `desc` 按词边界扫全部命令 id 与限定模块工具 id（不含自身）。
#[test]
fn builtin_module_tool_descriptions_only_name_themselves() {
    let book = crate::presentation::cli::catalog::command_book().expect("命令簿可构建");
    let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("modules");
    let mut modules: Vec<ModuleToolDescFile> = Vec::new();
    for entry in std::fs::read_dir(&dir).expect("读 modules 目录") {
        let path = entry.expect("读目录项").path().join("module.yaml");
        if !path.is_file() {
            continue;
        }
        let text = std::fs::read_to_string(&path).expect("读 module.yaml");
        modules.push(yaml_serde::from_str(&text).expect("读模块工具描述"));
    }
    let mut ids: Vec<String> = book.commands().iter().map(|c| c.name.clone()).collect();
    for m in &modules {
        for name in m.tools.keys() {
            ids.push(format!("{}.{}", m.id, name));
        }
    }
    let mut leaks: Vec<String> = Vec::new();
    for m in &modules {
        for (name, tool) in &m.tools {
            let own = format!("{}.{}", m.id, name);
            let mut texts: Vec<&str> = vec![tool.desc.as_str()];
            if let Some(params) = &tool.params {
                texts.extend(params.values().map(|p| p.desc.as_str()));
            }
            for text in texts {
                for other in &ids {
                    if *other != own && mentions_id(text, other) {
                        leaks.push(format!("{} 提到 {}", own, other));
                    }
                }
            }
        }
    }
    assert!(
        leaks.is_empty(),
        "模块工具描述只描述自身，不点名其它命令/工具 id：{:#?}",
        leaks
    );
}
