/* 冒烟：app/stores/state.js 的快照投影、运行态对账与登记处变化通知。
 * 用法：node src/presentation/web/assets/app/stores/stores.smoke.cjs   （输出 STORES-SMOKE-OK / FAIL）
 * 盯的契约：会话表只由后端给（只为在跑的会话建条目）；有实时知识时快照不覆盖运行态；
 *   登记处指纹变了才通知，一个订阅者出错不拖垮其它订阅者。 */
const s = require("./state.js");

const fails = [];
const check = (ok, name) => { if (!ok) fails.push(name); };

const st = s.createState();
check(st.sessions instanceof Map && st.activeSid === null && st.settings.compact_keep_percent === 15, "初始状态形状");

const snap = {
  modules: [{ id: "m" }],
  sessions: [
    { sid: "w1", running: true, agent: "collab", continue: { id: "c" } },
    { sid: "w2", running: false },
    { sid: "w3--甲", running: true },
  ],
  history: [{ name: "w1", parent: null, done: false }, { name: "w3--甲" }],
};
const opened = s.projectSnapshot(st, snap);
check(opened.some((x) => x.sid === "w1") && opened.find((x) => x.sid === "w1").agent === "collab",
  "只为在跑的会话建条目");
check(st.sessions.has("w1") && !st.sessions.has("w2"), "不在跑的会话不建条目");
check(opened[0].continue_action && opened[0].continue_action.id === "c", "上下文继续取自后端视图");
check(opened[0].running === true && opened[0].running_known === false, "新条目按快照对账运行态");
check(s.snapshotRunning(st, "w3") === true, "子会话在跑也算父会话在跑");
check(s.snapshotRunning(st, "w2") === false && s.snapshotRunning(st, "") === false, "未在跑 / 空 sid");
check(st.settings.streaming === true && st.settings.compact_keep_percent === 15 && st.settings.compact_model === "", "缺 settings 时退回默认值（含压缩保留与总结模型）");
check(s.projectSnapshot(st, snap).length === 0, "已建的条目不重复建");

const w1 = st.sessions.get("w1");
w1.running_known = true; w1.running = false; w1.working = "x";
s.projectSnapshot(st, snap);
check(w1.running === false && w1.working === "x", "有实时知识时快照不覆盖运行态");
w1.running_known = false;
s.projectSnapshot(st, { sessions: [{ sid: "w1", running: false }] });
check(w1.running === false && w1.working === null, "没有实时知识时快照说没跑就清掉 working");
w1.readonly = true; w1.continue_action = null;
s.projectSnapshot(st, { sessions: [{ sid: "w1", continue: { id: "c" } }] });
check(w1.continue_action === null, "只读视图不显示上下文继续");

s.projectSnapshot(st, { sessions: [{ sid: "w1", permission_profile: "offline", permission_label: "离线" }] });
check(w1.permission_profile === "offline" && w1.permission_label === "离线", "权限字段随快照更新");
s.projectSnapshot(st, { sessions: [{ sid: "w1", permission_profile: "", permission_label: "" }] });
check(w1.permission_profile === "" && w1.permission_label === "", "权限空值也覆盖旧档（不拿旧值兜底）");

const errs = [];
const reg = s.createRegistryWatch(st, (e) => errs.push(e.message));
let hits = 0;
reg.on(() => { throw new Error("坏订阅者"); });
const off = reg.on(() => { hits += 1; });
check(reg.check() === true, "第一次检查算变化");
check(reg.check() === false, "指纹没变不算变化");
st.models = [{ id: "m1" }];
check(reg.check() === true, "登记处变了算变化");
reg.notify();
check(hits === 1 && errs.length === 1 && errs[0] === "坏订阅者", "订阅者出错不拖垮其它订阅者");
off();
reg.notify();
check(hits === 1, "退订后不再通知");

/* ---------- 会话域轻量投影：按版本/作用域只改受影响的条目 ---------- */
const st2 = s.createState();
const snap2 = {
  history_version: 4,
  history: [{ name: "a", agent: "single", ts: 1, done: false, run: "active" }, { name: "b", agent: "single", ts: 2, done: false, run: "active" }],
  history_damaged: [],
  sessions: [
    { sid: "a", running: true, agent: "single", run: "active", usage_totals: { calls: 1 }, pending: null },
    { sid: "b", running: false, agent: "single", run: "active", usage_totals: { calls: 1 }, pending: null },
  ],
};
const opened2 = s.projectSnapshot(st2, snap2);
check(st2.historyVersion === 4 && opened2.length === 1 && st2.sessions.has("a"), "快照种下历史版本与在跑会话");
const a2 = st2.sessions.get("a");
const b2 = st2.sessions.get("b");
const scoped = s.projectSessionState(st2, {
  history_version: 4,
  sid: "a", found: true, known: true,
  sessions: [{ sid: "a", running: true, agent: "single", run: "active", usage_totals: { calls: 2 }, shell: { command: "ls" } }],
}, { scopedSid: "a" });
check(scoped && scoped.changed.has("a") && !scoped.changed.has("b") && !scoped.historyChanged,
  "带 sid 响应只改组该会话，不动历史列表");
check(a2.usage_totals.calls === 2 && a2.shell && a2.shell.command === "ls", "运行态/用量字段应用到了该会话");
check(st2.history[0].name === "a" && st2.history[1].name === "b" && !st2.sessions.has("b"), "没有 sid 的会话不被这次响应新建或改写");

const histUpdate = s.projectSessionState(st2, {
  history_version: 5,
  history: [{ name: "c", agent: "single", ts: 3, done: false, run: "active" }],
  history_damaged: [{ name: "bad", path: "bad/meta.yaml", error: "坏了" }],
  sessions: [],
}, { scopedSid: null });
check(histUpdate && histUpdate.historyChanged && st2.historyVersion === 5
  && st2.history[0].name === "c" && st2.historyDamaged[0].name === "bad",
  "带 history 的响应更新目录与损坏列表并推进水位");
check(st2.views instanceof Map && st2.views.size === 0 && st2.running.size === 0,
  "无 sid 响应按当前视图表覆盖旧视图与运行集合");
check(st2.sessions.has("a"), "无 sid 视图清掉不改变已打开会话条目（由页面开关管理）");

const stale = s.projectSessionState(st2, { history_version: 4, sessions: [{ sid: "a", usage_totals: { calls: 99 } }] }, { scopedSid: "a" });
check(stale === null && a2.usage_totals.calls === 2, "旧 history_version 的响应不得覆盖当前状态");
const missed = s.projectSessionState(st2, { history_version: 6, sessions: [] }, { scopedSid: "a" });
check(missed && missed.staleHistory && st2.historyVersion === 5, "水位变了但响应没带历史时拒绝应用，保留版本等重拉");

// 未知 sid：found=false, known=false → 触发列表读取；known=true → 只说明当前无会话视图。
const missing = s.projectSessionState(st2, { history_version: 5, sid: "ghost", found: false, known: false, sessions: [] }, { scopedSid: "ghost" });
check(missing && missing.found === false && missing.known === false, "未知 sid 区分不出不存在时交由列表刷新发现");
const onlyHist = s.projectSessionState(st2, { history_version: 5, sid: "c", found: false, known: true, sessions: [] }, { scopedSid: "c" });
check(onlyHist && onlyHist.found === false && onlyHist.known === true, "历史里存在但当前不在会话视图的 sid 不误报为不存在");
// 关闭会话后，迟到的带 sid 响应也不能重新建出该会话条目。
st2.sessions.delete("a");
const late = s.projectSessionState(st2, {
  history_version: 5, sid: "a", found: true, known: true,
  sessions: [{ sid: "a", running: true, agent: "single", run: "active" }],
}, { scopedSid: "a" });
check(late && late.opened.length === 0 && !st2.sessions.has("a"), "带 sid 响应不得重开已关闭的会话");


/* ---------- 非会话域共享快照投影：按域版本合并、错误态同快照、低版本不回退 ---------- */
const st3 = s.createState();
s.projectSnapshot(st3, { workspace_version: 3, registry_version: 5, registry_error: null, modules_version: 2, modules_error: null, workspaces: [{ id: "w1" }], providers: [{ id: "p1" }], modules: [{ id: "m1" }], history_version: 1, history: [], history_damaged: [], sessions: [] });
check(st3.workspaceVersion === 3 && st3.registryVersion === 5 && st3.modulesVersion === 2, "整份快照种下非会话域版本");
const ce = Object.assign(new Error("登记处版本已变化"), { code: "version_conflict" });
check(s.isVersionConflict(ce) && !s.isVersionConflict(new Error("登记处版本已变化（当前 6，调用方 5）")), "版本冲突只认稳定 code，不看中文文案");
const changed1 = s.projectDomainState(st3, { workspace_version: 4, registry_version: 6, registry_error: "登记处坏了", modules_version: 3, modules_error: "模块坏了", workspaces: [{ id: "w2" }], providers: [{ id: "p2" }], settings: { streaming: false }, modules: [{ id: "m2" }], pending: [], rejected: ["bad"], services: [], mcp_connections: [], vault: "unlocked" });
check(changed1.workspace && changed1.registry && changed1.modules && changed1.errors, "域读取高版本区段标记变化");
check(st3.workspaceVersion === 4 && st3.workspaces[0].id === "w2" && st3.registryVersion === 6 && st3.registryError === "登记处坏了" && st3.providers[0].id === "p2" && st3.modulesVersion === 3 && st3.modulesError === "模块坏了" && st3.modules[0].id === "m2" && st3.rejected[0] === "bad", "域读取按版本合并数据与错误态");
const oldDomain = s.projectDomainState(st3, { workspace_version: 3, registry_version: 5, registry_error: null, modules_version: 2, modules_error: null, workspaces: [{ id: "old" }], providers: [{ id: "old" }], modules: [{ id: "old" }] });
check(!oldDomain.workspace && !oldDomain.registry && !oldDomain.modules && st3.workspaces[0].id === "w2" && st3.providers[0].id === "p2" && st3.modules[0].id === "m2" && st3.registryError === "登记处坏了", "低版本域区段不能覆盖当前状态与错误态");
// 同版本但错误态字段存在（修复后错误清空伴随版本推进；同版本重放幂等）
const sameDomain = s.projectDomainState(st3, { workspace_version: 4, registry_version: 6, registry_error: "登记处坏了", modules_version: 3, modules_error: "模块坏了" });
check(!sameDomain.workspace && !sameDomain.registry && !sameDomain.modules && st3.registryError === "登记处坏了", "同版本无变化不误报变化");
// 模块监视：模块域版本 / 错误 / 服务变化触发通知，且一个订阅者出错不影响其它。
const mwatch = s.createModulesWatch(st3, () => {});
let moduleHits = 0;
mwatch.on(() => { moduleHits += 1; });
check(mwatch.check() === true, "模块监视首次检查算变化");
check(mwatch.check() === false, "模块域未变不通知");
st3.modulesError = "新的模块错误";
check(mwatch.check() === true, "模块错误态变化触发通知");
mwatch.notify();
check(moduleHits === 1, "模块监视通知订阅者");

/* ---------- S7：常驻服务 / MCP 连接 / vault 域版本、条件省略与错误态 ---------- */
const st4 = s.createState();
s.projectSnapshot(st4, { workspace_version: 1, registry_version: 2, modules_version: 3, residents_version: 4, residents_error: null, services: [{ module: 'm', name: 's' }], mcp_connections: [{ id: 'c' }], vault: 'unlocked', vault_version: 2, vault_error: null, history_version: 1, history: [], history_damaged: [], sessions: [] });
check(st4.residentsVersion === 4 && st4.services.length === 1 && st4.mcp_connections.length === 1 && st4.vault === 'unlocked' && st4.vaultVersion === 2, '整份快照种下常驻服务 / 连接 / vault 域');
const residentSame = s.projectDomainState(st4, { residents_version: 4, residents_error: null, vault: 'unlocked', vault_version: 2, vault_error: null });
check(!residentSame.services && st4.services.length === 1 && st4.mcp_connections.length === 1, '常驻服务同版本且省略区段时保留当前数据');
const residentViewChanged = s.projectDomainState(st4, { residents_version: 4, residents_error: null, services: [{ module: 'm', name: 's', state: 'ready' }], mcp_connections: [{ id: 'c', key_configured: false }], vault: 'unlocked', vault_version: 2, vault_error: null });
check(residentViewChanged.services && st4.residentsVersion === 4 && st4.services[0].state === 'ready' && st4.mcp_connections[0].key_configured === false, '定义版本不变但运行态 / vault 配置变化时同版本视图区段仍更新');
const residentChanged = s.projectDomainState(st4, { residents_version: 5, residents_error: '连接登记非法', services: [], mcp_connections: [{ id: 'c2' }], vault: 'stale', vault_version: 3, vault_error: 'vault 外部修改', admission: null });
check(residentChanged.services && residentChanged.vault && st4.residentsVersion === 5 && st4.services.length === 0 && st4.mcp_connections[0].id === 'c2', '常驻服务高版本区段替换数据并标变化');
check(st4.residentsError === '连接登记非法' && residentChanged.errors, '常驻服务错误态随快照更新并触发错误横幅');
check(st4.vault === 'stale' && st4.vaultVersion === 3 && st4.vaultError === 'vault 外部修改', 'vault 状态 / 版本 / 错误同快照更新');
const staleResident = s.projectDomainState(st4, { residents_version: 4, residents_error: null, services: [{ module: 'old' }], mcp_connections: [], vault: 'stale', vault_version: 2, vault_error: null });
check(!staleResident.services && !staleResident.vault && st4.services.length === 0 && st4.mcp_connections[0].id === 'c2' && st4.vaultVersion === 3 && st4.vaultError === 'vault 外部修改', '低版本常驻服务 / vault 区段不得回退');
check(residentChanged.errors === true && st4.residentsError === '连接登记非法', '错误态变化可供外壳重画');


if (fails.length) {
  for (const f of fails) console.log("FAIL " + f);
  console.log("STORES-SMOKE-FAIL");
  process.exit(1);
}
console.log("STORES-SMOKE-OK");
