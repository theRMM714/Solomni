//! 目的：HTTP 入站契约的**唯一定义**：路由目录 + 匹配器。
//! 管：路由表（方法、路径模式、入站面、请求/响应形状、状态码、说明）与匹配、路径参数解析、百分号解码、目录 JSON 输出。
//! 不管：请求分发与响应构造（`src/presentation/web.rs`）；文档表本身的维护（`docs/presentation/contracts.md` 的 ROUTES 段由契约测试与这里比对）。
//! 联动：`src/presentation/web.rs` 按本目录分发，所以「代码里有路由但目录里没有」在结构上不可能发生；反向缺口由 `src/tests/routes.rs` 逐条点名。

use serde_json::json;

/// 目的：一条路由。`id` 是分发键：`src/presentation/web.rs` 只按它分发，不再自己写 (method, path) 匹配。
pub struct Route {
    pub id: &'static str,
    pub method: &'static str,
    /// 目的：路径模式；`{name}` 段是参数（匹配时按段取值）。
    pub pattern: &'static str,
    /// 目的：它落到哪个入站面（文档与覆盖检查用）。
    pub capability: &'static str,
    pub request: &'static str,
    pub response: &'static str,
    pub statuses: &'static [u16],
    pub note: &'static str,
}

/// 目的：全部 HTTP 路由。新增一条 = 在这里加一行 + 在 `src/presentation/web.rs` 加一个分支（契约测试会盯着两者）。
pub const ROUTES: &[Route] = &[
    Route {
        id: "index",
        method: "GET",
        pattern: "/",
        capability: "静态资源",
        request: "—",
        response: "index.html",
        statuses: &[200],
        note: "界面壳（no-store，改完立刻生效）",
    },
    Route {
        id: "asset",
        method: "GET",
        pattern: "/assets/{*path}",
        capability: "静态资源",
        request: "—",
        response: "编译期嵌入表里的文件",
        statuses: &[200, 404],
        note: "前端脚本 / 样式（build.rs 扫描 assets/ 生成；表外路径一律 404）",
    },
    Route {
        id: "events",
        method: "GET",
        pattern: "/api/events",
        capability: "事件台（core::api::EventBus）",
        request: "查询 sid / since",
        response: "{lines:[{seq,sid,events}],head,oldest}",
        statuses: &[200],
        note: "长轮询：有新事件立刻回，否则最多等 20s",
    },
    Route {
        id: "state",
        method: "GET",
        pattern: "/api/state",
        capability: "ModulesOps::state + ResidentOps（定义/状态视图） + SecretOps（vault 状态视图） + SessionOps::session_views + RegistryOps::state + HistoryOps::snapshot + SessionOps::workspace_state",
        request: "—",
        response: "{modules,modules_version,modules_error,pending,services,residents_version,residents_error,mcp_connections,rejected,fence,toolchains,vm_tools,providers,models,core,agents,agent_tools,settings,registry_version,registry_error,vault,vault_version,vault_error,admission,i18n,workspace_version,workspace_error,workspaces,history_version,sessions,history,history_damaged,ws_url,boot_id}",
        statuses: &[200, 400],
        note: "整份概览；同一份 HistorySnapshot 产出 `history_version` / `sessions` / `history` / `history_damaged`；一律不含密钥（`modules[].runtimes` 给创建向导预判虚拟根够不够；`i18n` 是回执说明的词表；`history_damaged` 是 meta 读取 / 解析失败而列表跳过的会话记录 `[{name,path,error}]`，`path` 为相对历史根的 `meta.yaml` 路径）",
    },
    Route {
        id: "session.state",
        method: "GET",
        pattern: "/api/session-state",
        capability: "HistoryOps::snapshot + SessionOps::session_views（同一快照；会话域轻量读取）",
        request: "查询 since / sid（均可选）",
        response: "{history_version,sessions,history?,history_damaged?,sid?,found?,known?}",
        statuses: &[200, 400],
        note: "会话域轻量读取：每次都先取同一份历史快照对账；`history` / `history_damaged` 仅在未带 `since` 或 `since` 不等于 `history_version` 时下发；`sessions` 按当前运行态与同一快照重算，带 `sid` 时只组装该会话并回报 `found`（在当前会话视图里）/ `known`（历史里有记录或损坏条目）",
    },
    Route {
        id: "domain.state",
        method: "GET",
        pattern: "/api/domain-state",
        capability: "RegistryOps::state + ModulesOps::state + SessionOps::workspace_state + ResidentOps（各自同一快照版本）",
        request: "查询 since_workspace / since_registry / since_modules（均可选）",
        response: "{workspace_version,workspace_error,registry_version,registry_error,modules_version,modules_error,residents_version,residents_error,workspaces?,providers?,models?,core?,agents?,agent_tools?,settings?,i18n?,modules?,pending?,rejected?,services,mcp_connections,vault,vault_version,vault_error,admission}",
        statuses: &[200, 400],
        note: "非会话域轻量读取：工作区 / 登记处 / 模块按共享快照版本对账，对应 since 等于该域版本时省略未变化区段；常驻服务 / MCP 连接视图依赖运行态、模块与 vault，不能按定义版本省略，每次下发；版本 / 错误与 vault 状态始终下发；不做 ETag / 304",
    },
    Route {
        id: "ws",
        method: "GET",
        pattern: "/api/ws",
        capability: "传输元数据",
        request: "—",
        response: "{ws_url,boot_id}",
        statuses: &[200],
        note: "WebSocket 发现：每次重连前取当前地址与进程代次；不含业务状态",
    },
    Route {
        id: "module.config",
        method: "GET",
        pattern: "/api/modules/{id}/config",
        capability: "ModulesOps::state（同一快照的配置值、声明与版本）+ SecretOps::module_secrets_view（单次同锁读取同一 vault 状态与模块声明字段）",
        request: "—",
        response: "{module,version,groups,values,secrets,vault}",
        statuses: &[200, 400],
        note: "模块配置表单：声明（分组/字段/类型/条件显示）+ 非秘密有效值 + 秘密字段是否已配置 + 同一模块快照 version（config.json 外部变化会升版本）；秘密值永不回显",
    },
    Route {
        id: "resident.detail",
        method: "GET",
        pattern: "/api/residents/{module}/{name}",
        capability: "ResidentOps::service_detail",
        request: "—",
        response: "{service:{module,name,adapter,definition_changed,state,reason,approval,approval_code,pending,refresh_problem,approved,discovered,declared,changes,candidate_digest,rejected}}",
        statuses: &[200, 400],
        note: "常驻服务操作定义的完整按需视图（完整定义 / 差异 / 批准状态）；/api/state 的 services 只放状态摘要",
    },
    Route {
        id: "mcp_connection.detail",
        method: "GET",
        pattern: "/api/mcp-connections/{id}",
        capability: "ResidentOps::connection_detail",
        request: "—",
        response: "{connection:{id,definition_changed,transport,target,enabled,key_configured,auth,header,timeout_secs,state,reason,approval,approval_code,pending,refresh_problem,approved,discovered,changes,candidate_digest,rejected}}",
        statuses: &[200, 400],
        note: "核心级 MCP 连接操作定义的完整按需视图（完整定义 / 差异 / 批准状态）；/api/state 的 mcp_connections 只放状态摘要",
    },
    Route {
        id: "commands",
        method: "GET",
        pattern: "/api/commands",
        capability: "CommandOps::list",
        request: "查询 sid",
        response: "{actions:[{id,desc,params,available,reason}]}",
        statuses: &[200, 400],
        note: "动作目录：这个调用者此刻能做什么（含可用性）；前端据此渲染，不写第二份清单",
    },
    Route {
        id: "command",
        method: "POST",
        pattern: "/api/commands/{id}",
        capability: "CommandOps::execute",
        request: "{…按动作声明}",
        response: "{head} / {events}（重放快照） / {ok,…}",
        statuses: &[200, 400],
        note: "一次动作：参数按 各单元的 commands.yaml 校验 → callers 授权 → 执行 → 审计（stop / answer_card 生成期间也立刻生效）",
    },
    Route {
        id: "session.config",
        method: "GET",
        pattern: "/api/sessions/{sid}/config",
        capability: "SessionOps::config",
        request: "—",
        response: "{config}",
        statuses: &[200, 400],
        note: "配置视图：能改什么、现在是什么、缺什么",
    },
    Route {
        id: "session.files",
        method: "GET",
        pattern: "/api/sessions/{sid}/files",
        capability: "SessionOps::files",
        request: "—",
        response: "{work,agents,roots}",
        statuses: &[200, 404],
        note: "@ 菜单与长路径缩写用（相对清单 + 真实根）",
    },
    Route {
        id: "dirs",
        method: "GET",
        pattern: "/api/dirs",
        capability: "宿主目录浏览",
        request: "查询 path（可选；省略 = 用户主目录）",
        response: "{path,parent,roots:[盘符],dirs:[{name,path}]}",
        statuses: &[200, 400],
        note: "建会话时选工作区目录用；只在本机 Web 上提供目录列表，不读写文件内容",
    },
    Route {
        id: "guest_tools.status",
        method: "GET",
        pattern: "/api/guest-tools",
        capability: "Provision::guest_tools_status",
        request: "—",
        response: "{installed,candidate,available,generation,guest,solomni_mini,check_updates}",
        statuses: &[200, 400],
        note: "设置→安装与更新页：已装 guest-tools 版本与频道兼容候选；只查不装",
    },
    Route {
        id: "guest_tools.install",
        method: "POST",
        pattern: "/api/guest-tools/install",
        capability: "Provision::guest_tools_install",
        request: "{confirm:bool}",
        response: "{ok,version,changed} / {lines}",
        statuses: &[200, 400],
        note: "设置→安装与更新页：只有 confirm=true 才下载校验并切 current；同步完成后只影响新 guest",
    },
    Route {
        id: "solomni_mini.install",
        method: "POST",
        pattern: "/api/solomni-mini/install",
        capability: "Provision::solomni_mini_install",
        request: "{confirm:bool}",
        response: "{ok,result:{ok,version,changed},lines}",
        statuses: &[200, 400],
        note: "设置→安装与更新页：只有 confirm=true 才从 guest 更新频道下载校验并原子替换 solomni-mini；local hash 对齐后才算完成",
    },
    Route {
        id: "settings.get",
        method: "GET",
        pattern: "/api/settings",
        capability: "RegistryOps::settings",
        request: "—",
        response: "{settings}",
        statuses: &[200, 400],
        note: "基本设置",
    },
    Route {
        id: "history.list",
        method: "GET",
        pattern: "/api/history",
        capability: "HistoryOps::list",
        request: "—",
        response: "{sessions}",
        statuses: &[200, 400],
        note: "落盘会话清单",
    },
    Route {
        id: "history.open",
        method: "GET",
        pattern: "/api/history/{name}",
        capability: "HistoryOps::open",
        request: "—",
        response: "{meta,events,live,head,shell}",
        statuses: &[200, 404],
        note: "读回历史：盘上转录 + 事件台上它之外的实时尾巴 + 合流时的头部序号（水位）",
    },
    Route {
        id: "history.delete",
        method: "POST",
        pattern: "/api/history/{name}/delete",
        capability: "HistoryOps::delete",
        request: "—",
        response: "{ok}",
        statuses: &[200, 400],
        note: "删除会话时核心会请求撤销该会话的围栏授权",
    },
    Route {
        id: "tiers",
        method: "GET",
        pattern: "/api/tiers",
        capability: "SessionOps::sandbox_choices",
        request: "?workspace=<id>（可选：按该工作区共享区根判逐档可用性）",
        response: "{tiers:{policies:[{decl:{id,name,hint,params,choices},needs,available,refusal,fixable}],guests,capabilities}}",
        statuses: &[200, 400, 404],
        note: "执行环境的选择表：每个登记的策略自带可用性、逐项前置与能不能补；带 workspace 时外部根工作区把靠写访问控制项成立的围栏标不可选（与创建落点同源）；呈现层照抄，不写死策略名",
    },
    Route {
        id: "processes",
        method: "GET",
        pattern: "/api/processes",
        capability: "Provision::processes",
        request: "—",
        response: "{procs:[{pid,alive,purpose,owner,since}]}",
        statuses: &[200, 400],
        note: "现在在跑什么：产品亲手起的长驻子进程（QEMU / 共享进程）与它们的归属；`alive=false` 表示账上还留着、进程已没（等对账清）",
    },
    Route {
        id: "setup.status",
        method: "GET",
        pattern: "/api/setup/status",
        capability: "Provision::status + job",
        request: "查询 since / wait",
        response: "{deps:[{id,guest,present,install,probe,source,url,size_mb,note}],job:{running,seq,lines,error},missing,pending}",
        statuses: &[200, 400],
        note: "依赖补齐的状态 + 作业进度：`pending` 是还没装的条目 id（界面据此决定装什么）；`wait=1` 挂起等新行（长轮询，最多 20s）",
    },
    Route {
        id: "setup.plan",
        method: "GET",
        pattern: "/api/setup/plan",
        capability: "SessionOps::fix_plan",
        request: "查询 policy",
        response: "{steps:[{id,label,url,size_mb,note}]}",
        statuses: &[200, 400],
        note: "某个执行环境策略缺的依赖怎么补：由策略自己登记的那个补齐器列清单；不缺 = 空表",
    },
    Route {
        id: "setup.ensure",
        method: "POST",
        pattern: "/api/setup/ensure",
        capability: "SessionOps::fix_plan + fix_start",
        request: "{policy, deps?:[id], confirm?:bool}",
        response: "{steps:[{id,label,url,size_mb,note}],note} / {ok,deps}",
        statuses: &[200, 400],
        note: "deps 不点名 = 这个策略现在缺的那些；confirm 才起下载安装作业，否则只回清单；不缺直接回 {ok,deps:[]}",
    },
    Route {
        id: "setup.job",
        method: "DELETE",
        pattern: "/api/setup/job",
        capability: "Provision::cancel",
        request: "—",
        response: "{ok}",
        statuses: &[200],
        note: "取消当前补齐作业（即发即忘）",
    },
    Route {
        id: "storage",
        method: "GET",
        pattern: "/api/storage",
        capability: "Storage::report",
        request: "—",
        response: "{report:{generatedAt,managedBytes,capBytes,categories,policy,job}}",
        statuses: &[200, 400],
        note: "空间盘点：构建缓存 / 下载缓存 / 过期可写层 / 日志 / 虚拟根 / 会话 / 模块产物",
    },
    Route {
        id: "storage.gc",
        method: "POST",
        pattern: "/api/storage/gc",
        capability: "Storage::gc",
        request: "{apply?:bool}",
        response: "{ok,report:{actions,skipped,freedBytes,overCap}}",
        statuses: &[200, 400],
        note: "按预算回收一次；apply=false 只预览，不删",
    },
    Route {
        id: "storage.clean",
        method: "POST",
        pattern: "/api/storage/clean",
        capability: "Storage::clean",
        request: "{kind,id?,module?,confirm:bool}",
        response: "{report} / {started:{running,seq,lines}}",
        statuses: &[200, 400],
        note: "显式清理整卷/按模块/下载缓存/可写层/日志；guest-reset 启动还原作业（必须 confirm）",
    },
    Route {
        id: "runtimes",
        method: "GET",
        pattern: "/api/runtimes",
        capability: "RuntimePackageOps::runtime_package_list",
        request: "—",
        response: "{dir,packages:[{id,version,bytes,files,installedAt,source,sha256,declarers,usedBy,pinnedBy,manual}],rejected}",
        statuses: &[200, 400],
        note: "已装运行包：与 PackageSource 同一份 Library 事实 + install.json（来源/指纹/时间）+ 占用与定版",
    },
    Route {
        id: "runtimes.install",
        method: "POST",
        pattern: "/api/runtimes/install",
        capability: "RuntimePackageOps::runtime_install",
        request: "{source,sha256?,yes?:bool}",
        response: "{status,id,version,kind,prefix,bytes,files,sha256,sourceSha256,alreadyInstalled,problems,warnings,declarers}",
        statuses: &[200, 400],
        note: "yes 为假只给安装计划（预览）；yes 为真才暂存、检查并原子换入；来源 = 本地目录/归档或 https 归档 URL",
    },
    Route {
        id: "runtimes.remove",
        method: "POST",
        pattern: "/api/runtimes/remove",
        capability: "RuntimePackageOps::runtime_remove",
        request: "{id,version,yes?:bool}",
        response: "{status,id,version,blockers,removable,warnings,bytes,files} / {status,id,version,freedBytes,warnings}",
        statuses: &[200, 400],
        note: "yes 为假只给预览（blockers 点名占用的会话/服务）；yes 为真被占用就如实拒绝，否则删掉这个精确版本",
    },
];

/// 目的：命中结果：路由 + 路径参数（按 pattern 里出现的名字取值；已百分号解码）。
pub struct Matched {
    pub route: &'static Route,
    pub params: Vec<(&'static str, String)>,
}

impl Matched {
    /// 目的：取一个路径参数；目录保证只出现 pattern 里声明过的名字。
    pub fn param(&self, name: &str) -> String {
        self.params
            .iter()
            .find(|(n, _)| *n == name)
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    }
}

/// 目的：按目录匹配一次请求（方法 + 路径；查询串不参与匹配）。
/// 约束：末段 `{*name}` 是尾部通配，吞下其余一个或多个段，逐段解码后用 `/` 连接。
pub fn matches(method: &str, url: &str) -> Option<Matched> {
    let path = url.split('?').next().unwrap_or("");
    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    for route in ROUTES {
        if route.method != method {
            continue;
        }
        let pat: Vec<&str> = route.pattern.split('/').filter(|s| !s.is_empty()).collect();
        let tail = pat
            .last()
            .and_then(|p| p.strip_prefix("{*"))
            .and_then(|x| x.strip_suffix('}'));
        let fixed = if tail.is_some() {
            pat.len() - 1
        } else {
            pat.len()
        };
        let len_ok = match tail {
            Some(_) => segs.len() > fixed,
            None => segs.len() == fixed,
        };
        if !len_ok {
            continue;
        }
        let mut params: Vec<(&'static str, String)> = Vec::new();
        let mut hit = true;
        for (p, s) in pat[..fixed].iter().zip(segs.iter()) {
            if let Some(name) = p.strip_prefix('{').and_then(|x| x.strip_suffix('}')) {
                // p 取自 route.pattern（'static），所以参数名同样是 'static。
                params.push((name, url_decode(s)));
            } else if p != s {
                hit = false;
                break;
            }
        }
        if hit {
            if let Some(name) = tail {
                let rest: Vec<String> = segs[fixed..].iter().map(|s| url_decode(s)).collect();
                params.push((name, rest.join("/")));
            }
            return Some(Matched { route, params });
        }
    }
    None
}

/// 目的：路径段百分号解码（%XX；路径里没有 '+' 语义）。前端用 encodeURIComponent，故必须解回来。
pub fn url_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out: Vec<u8> = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// 目的：目录的 JSON 形态（`--print-routes` 与契约测试共用同一份事实）。
pub fn catalog_json() -> serde_json::Value {
    json!(
        ROUTES
            .iter()
            .map(|r| json!({
                "id": r.id,
                "method": r.method,
                "pattern": r.pattern,
                "capability": r.capability,
                "request": r.request,
                "response": r.response,
                "statuses": r.statuses,
                "note": r.note,
            }))
            .collect::<Vec<_>>()
    )
}
