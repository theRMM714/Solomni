/* 目的：`/api/state` 快照在前端的投影（会话表、登记处、设置、围栏）与登记处变化通知。
 * 管：建初始状态；把快照写进状态（只为「后端说在跑」的会话建条目，已开的条目对齐快照）；
 *   运行态快照的唯一读法；登记处指纹变化时通知订阅者。
 * 不管：拉取快照（调用方用 `app/core/http.js`）、补历史、渲染；不为事件流里冒出的 sid 造会话。
 *   长路径缩写的根列表 pathRoots 也放这里（向导写入、转录读），它是界面状态，不对应任何接口。
 * 联动：会话表与运行态规则见 `docs/presentation/contracts.md` 的「顺序与去重」与
 *   `docs/session/session-model.md`；`app/main.js` 把它交给界面层。
 *   回执说明的词表收到后交给 `../core/i18n.js`（工具卡片按码渲染，不在前端复制中文表）。 */

import { setCatalog } from '../core/i18n.js';

const DEFAULT_SETTINGS = {
  streaming: true, show_reasoning: true, llm_timeout_secs: 300,
  discuss_remind_cap: 3, compact_at_percent: 70, compact_keep_percent: 15, compact_model: '',
  limits: { outbound: 8, outbound_background: 2, processes: 8, processes_per_owner: 4, loopback: 16 },
  context_docs: [],
};

export function createState() {
  return {
    modules: [], providers: [], models: [], core: null, rejected: [], agents: [],
    // 会话类型表（后端按 systools/profiles.yaml 给）：向导与侧栏的名字都查它。
    types: [],
    // 工作台表（后端按组合根登记的策略给）：新建向导的单选组照它画，缺省项也由它给。
    bench_policies: { default: '', policies: [] },
    // 工作区清单（后端按工作区记录给）：新建向导的"加入哪个工作区"、侧栏分组与删除文案都查它。
    workspaces: [],
    history: [],
    settings: { ...DEFAULT_SETTINGS },
    admission: null,
    fence: null,
    toolchains: null,
    vm_tools: [],
    i18n: { lang: 'zh-CN', messages: {} },
    sessions: new Map(),
    activeSid: null,
    treeOpen: new Set(),
    autoOpenedFor: null,
    rail: false,
    nodeBySid: new Map(),
    pathRoots: null,
  };
}

/** 快照（/api/state）说这条会话、或它的任一子会话在跑吗：只在本页没有实时知识时用。 */
export function snapshotRunning(state, sid) {
  const run = state.running;
  if (!run || !sid) return false;
  if (run.has(sid)) return true;
  const pre = sid + '--';
  for (const k of run) if (k.indexOf(pre) === 0) return true;
  return false;
}

/** 目的：按会话类型 id 取类型表里的那一条（没有就是 null）。 */
export function typeOf(state, kind) {
  return (state.types || []).find((t) => t.kind === kind) || null;
}

/** 目的：界面显示的类型名：表里有就用 name，没有（例如类型表删了这条）就退回 id。 */
export function typeLabel(state, kind) {
  const t = typeOf(state, kind);
  return (t && t.name) || kind || '';
}

/** 目的：会话视图的工作台能力位在前端的唯一投影（缺省空表，读的人不必判空）。
 * 快照新建、快照对齐与历史回放三处都从这里取，能力位口径只此一份。 */
export function sessionCapabilities(v) {
  return Array.isArray(v && v.capabilities) ? v.capabilities.slice() : [];
}

function newSession(v, h) {
  return {
    sid: v.sid, kind: v.kind || '', flows: !!v.flows, auto: !!v.auto,
    title: (h && h.name) || v.sid, run: v.run || 'active',
    parent: (h && h.parent) || null,
    lines: [], live: [], pending: v.pending || null, sending: false, answering: false,
    running: false, working: null, running_known: false,
    can_update_task: !!v.can_update_task,
    continue_action: v.continue || null,
    capabilities: sessionCapabilities(v),
    sandbox: v.sandbox, sandbox_ready: v.sandbox_ready, sandbox_missing: v.sandbox_missing || [],
    permission_profile: v.permission_profile || '', permission_label: v.permission_label || '',
    thinking: v.thinking || null,
    permission_narrowed: !!v.permission_narrowed, permission_parent: v.permission_parent || null,
    activating: false,
    done: !!(h && h.done), awaiting: null, fold: {}, scroll: {},
    context: v.context || null,
    usage_totals: v.usage_totals || null,
    shell: v.shell || null,
    work: null, workAt: 0, workDirty: false, workError: '',
    readonly: false, hydrated: false, buffer: [],
    // 工作区是会话的**父实体**：id 来自会话记录，名字 / 策略 / 外部根来自工作区清单（侧栏与删除文案用它）。
    workspace_id: v.workspace_id || (h && h.workspace) || '',
    workspace_name: v.workspace_name || (h && h.workspace) || '',
    workspace_policy: v.workspace_policy || '',
    workspace_policy_label: v.workspace_policy_label || '',
    workspace_root: v.workspace_root || null,
    workspace_missing: !!(v.workspace_missing || (h && h.workspace_missing)),
  };
}

function align(state, cur, v) {
  cur.can_update_task = !!v.can_update_task;
  // 能力位随工作台策略走：启用版本管理的会话才有留档/删除/恢复（前端只认这份投影）。
  cur.capabilities = sessionCapabilities(v);
  cur.run = v.run || 'active';
  // 类型与流程是落盘事实：变了就跟着变（类型表改名不影响已开会话的 kind）。
  if (v.kind !== undefined) cur.kind = v.kind;
  if (v.flows !== undefined) cur.flows = !!v.flows;
  if (v.auto !== undefined) cur.auto = !!v.auto;
  cur.pending = v.pending || null;
  // 只读视图不显示上下文继续（只有启用）。
  if (!cur.readonly) cur.continue_action = v.continue || null;
  cur.sandbox = v.sandbox;
  cur.sandbox_ready = v.sandbox_ready;
  cur.sandbox_missing = v.sandbox_missing || [];
  // 工作区事实（名字 / 策略 / 外部根 / 是否还在）随快照刷新：删了工作区要当场标红。
  if (v.workspace_id) cur.workspace_id = v.workspace_id;
  if (v.workspace_name) cur.workspace_name = v.workspace_name;
  cur.workspace_policy = v.workspace_policy || cur.workspace_policy;
  cur.workspace_policy_label = v.workspace_policy_label || cur.workspace_policy_label;
  cur.workspace_root = v.workspace_root || null;
  cur.workspace_missing = !!v.workspace_missing;
  cur.permission_profile = v.permission_profile || cur.permission_profile;
  cur.permission_label = v.permission_label || cur.permission_label;
  if (v.thinking !== undefined) cur.thinking = v.thinking || null;
  if (v.context_freshness !== undefined) cur.context_freshness = !!v.context_freshness;
  if (v.freshness_keep_percent !== undefined) cur.freshness_keep_percent = Number(v.freshness_keep_percent);
  // 约定文档名单是工作根会话级事实（后端读工作根 meta）：整份替换，不做增量合并。
  if (Array.isArray(v.context_docs)) cur.context_docs = v.context_docs.slice();
  cur.freshness_stats = v.freshness_stats || null;
  cur.permission_narrowed = !!v.permission_narrowed;
  cur.permission_parent = v.permission_parent || null;
  if (v.context !== undefined) cur.context = v.context || null;
  if (v.usage_totals !== undefined) cur.usage_totals = v.usage_totals || null;
  // 活动会话以服务端运行槽为准（null = 被回档截掉）；历史回放保留 /api/history 的派生值。
  if (!cur.readonly && v.shell !== undefined) cur.shell = v.shell || null;
  // 运行态只对账、不覆盖：有实时知识时快照更旧，迟到的轮询不能把已收尾的回合标回「在跑」。
  if (!cur.running_known) {
    cur.running = snapshotRunning(state, cur.sid);
    if (!cur.running) cur.working = null;
  }
}

/**
 * 把一份快照写进状态。
 * @returns {object[]} 本次新建的会话条目（调用方负责补盘上转录）。
 */
export function projectSnapshot(state, s) {
  state.modules = s.modules || [];
  state.providers = s.providers || [];
  state.models = s.models || [];
  state.core = s.core || null;
  state.rejected = s.rejected || [];
  state.agents = s.agents || [];
  state.types = s.session_types || [];
  state.bench_policies = s.bench_policies || { default: '', policies: [] };
  state.workspaces = s.workspaces || [];
  state.history = s.history || [];
  state.views = new Map((s.sessions || []).map((v) => [v.sid, v]));
  state.running = new Set(
    [].concat(
      (s.sessions || []).filter((v) => v.running).map((v) => v.sid),
      (state.history || []).filter((h) => h.running).map((h) => h.name),
    ),
  );
  const opened = [];
  for (const v of state.views.values()) {
    if (state.sessions.has(v.sid) || !state.running.has(v.sid)) continue;
    const h = (state.history || []).find((x) => x.name === v.sid);
    const cur = newSession(v, h);
    state.sessions.set(v.sid, cur);
    opened.push(cur);
  }
  for (const cur of state.sessions.values()) {
    const v = state.views.get(cur.sid);
    if (v) align(state, cur, v);
  }
  state.settings = s.settings || { ...DEFAULT_SETTINGS };
  state.admission = s.admission || null;
  state.fence = s.fence || null;
  state.toolchains = s.toolchains || null;
  state.wsUrl = s.ws_url || null;
  // 外部工具现状（登记值 / 项目内那份 / 这次用哪份）：设置页直接渲染，不在前端重算。
  state.vm_tools = Array.isArray(s.vm_tools) ? s.vm_tools : [];
  // 回执说明的词表随快照下来：工具卡片按码取文本，不自己复制一份中文表。
  if (s.i18n) { state.i18n = s.i18n; setCatalog(s.i18n); }
  return opened;
}

/**
 * 登记处变化通知：订阅者只同步列表与下拉选项，不重建表单主体（轮询每 3 秒都会走到这里）。
 * `check()` 在快照写入后调用：指纹变了才通知，返回是否变了。
 */
export function createRegistryWatch(state, onListenerError) {
  const listeners = new Set();
  let print = '';
  const fingerprint = () => JSON.stringify([
    state.providers, state.models, state.agents, state.core,
    state.settings && state.settings.thinking,
  ]);
  return {
    on(fn) {
      listeners.add(fn);
      return () => listeners.delete(fn);
    },
    notify() {
      for (const fn of Array.from(listeners)) {
        try { fn(); } catch (e) { onListenerError(e); }
      }
    },
    check() {
      const next = fingerprint();
      const changed = next !== print;
      print = next;
      return changed;
    },
  };
}
