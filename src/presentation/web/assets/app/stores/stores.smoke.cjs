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
  ],
  history: [{ name: "w1", parent: null, done: false }, { name: "w3--甲", running: true }],
};
const opened = s.projectSnapshot(st, snap);
check(opened.length === 1 && opened[0].sid === "w1" && opened[0].agent === "collab",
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

if (fails.length) {
  for (const f of fails) console.log("FAIL " + f);
  console.log("STORES-SMOKE-FAIL");
  process.exit(1);
}
console.log("STORES-SMOKE-OK");
