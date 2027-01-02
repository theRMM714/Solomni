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
  compact_at_percent: 70, compact_keep_percent: 15, compact_model: '',
  limits: { outbound: 8, outbound_background: 2, processes: 8, processes_per_owner: 4, loopback: 16 },
  context_docs: [],
};

export function createState() {
  return {
    modules: [], pending: [], services: [], providers: [], models: [], core: null, rejected: [], agents: [], agent_tools: [], mcp_connections: [],
    // 工作区清单（后端按工作区记录给）：新建向导的"加入哪个工作区"、侧栏分组与删除文案都查它。
    workspaces: [],
    history: [],
    // 历史目录（list + damaged）的版本：会话域端点据此省略未变化的历史载荷，不代表运行态版本。
    historyVersion: null,
    // 记录损坏被后端跳过的会话（name / path / error）：侧栏两档都在「记录损坏」组里如实列出。
    historyDamaged: [],
    // 非会话域的共享快照版本 / 错误态：写入口按打开时的基线版本提交 expected_version。
    workspaceVersion: null,
    workspaceError: null,
    registryVersion: null,
    registryError: null,
    modulesVersion: null,
    modulesError: null,
    vault: null,
    residentsVersion: null,
    residentsError: null,
    vaultVersion: null,
    vaultError: null,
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
    wsUrl: null,
    wsBootId: null,
    // 首屏四态的输入：首次快照到达前 loaded=false，首次拉取失败记 loadError 供主区渲染错误态与重试。
    loaded: false,
    loadError: null,
  };
}

/** 目的：模块域变化通知（清单 / 启停 / 信任 / 配置或错误态推进时触发），只同步对应视图与按钮基线。 */
export function createModulesWatch(state, onListenerError) {
  const listeners = new Set();
  let print = '';
  const fingerprint = () => JSON.stringify([
    state.modules, state.pending, state.rejected, state.modulesVersion, state.modulesError,
    state.services, state.mcp_connections, state.residentsVersion, state.residentsError,
    state.vault, state.vaultVersion, state.vaultError,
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

/** 快照（/api/state）说这条会话、或它的任一子会话在跑吗：只在本页没有实时知识时用。 */
export function snapshotRunning(state, sid) {
  const run = state.running;
  if (!run || !sid) return false;
  if (run.has(sid)) return true;
  const pre = sid + '--';
  for (const k of run) if (k.indexOf(pre) === 0) return true;
  return false;
}

/** 目的：按名字取 agent 登记项（没有就是 null）。 */
export function typeOf(state, agent) {
  return (state.agents || []).find((a) => a.name === agent) || null;
}

/** 目的：界面显示的 agent 名；登记处找不到就退回落盘名。 */
export function typeLabel(state, agent) {
  const a = typeOf(state, agent);
  return (a && a.name) || agent || '';
}

/** 目的：会话视图的工作台能力位在前端的唯一投影（缺省空表，读的人不必判空）。
 * 快照新建、快照对齐与历史回放三处都从这里取，能力位口径只此一份。 */
export function sessionCapabilities(v) {
  return Array.isArray(v && v.capabilities) ? v.capabilities.slice() : [];
}

/** 目的：会话所选执行环境声明的策略能力 id（与 /api/tiers 的 decl.capabilities 同源）；空 = 未声明任何能力。 */
export function sandboxCapabilities(v) {
  return Array.isArray(v && v.sandbox_capabilities) ? v.sandbox_capabilities.slice() : [];
}

function newSession(v, h) {
  return {
    sid: v.sid, agent: v.agent || (h && h.agent) || '',
    title: (h && h.name) || v.sid, run: v.run || 'active',
    parent: (h && h.parent) || null,
    lines: [], live: [], pending: v.pending || null, sending: false, answering: false,
    running: false, working: null, running_known: false,
    can_update_task: !!v.can_update_task,
    continue_action: v.continue || null,
    capabilities: sessionCapabilities(v),
    sandbox_capabilities: sandboxCapabilities(v),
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
    worktree: v.worktree !== false,
    workspace_root: v.workspace_root || null,
    workspace_missing: !!(v.workspace_missing || (h && h.workspace_missing)),
  };
}

function align(state, cur, v) {
  cur.can_update_task = !!v.can_update_task;
  // 能力位随工作台策略走：启用版本管理的会话才有留档/删除/恢复（前端只认这份投影）。
  cur.capabilities = sessionCapabilities(v);
  cur.sandbox_capabilities = sandboxCapabilities(v);
  cur.run = v.run || 'active';
  // 根 agent 名是落盘事实：变了就跟着变。
  if (v.agent !== undefined) cur.agent = v.agent;
  cur.pending = v.pending || null;
  // 只读视图不显示上下文继续（只有启用）。
  if (!cur.readonly) cur.continue_action = v.continue || null;
  cur.sandbox = v.sandbox;
  cur.sandbox_ready = v.sandbox_ready;
  cur.sandbox_missing = v.sandbox_missing || [];
  // 工作区事实（名字 / 外部根 / 是否还在）随快照刷新：删了工作区要当场标红。
  if (v.workspace_id) cur.workspace_id = v.workspace_id;
  if (v.workspace_name) cur.workspace_name = v.workspace_name;
  if (v.worktree !== undefined) cur.worktree = v.worktree !== false;
  cur.workspace_root = v.workspace_root || null;
  cur.workspace_missing = !!v.workspace_missing;
  // 权限是后端每个快照的权威事实：显式字段覆盖（空值也要落下来，不能拿旧档兜底）。
  if (v.permission_profile !== undefined) cur.permission_profile = v.permission_profile || '';
  if (v.permission_label !== undefined) cur.permission_label = v.permission_label || '';
  if (v.thinking !== undefined) cur.thinking = v.thinking || null;
  // 约定文档名单是工作根会话级事实（后端读工作根 meta）：整份替换，不做增量合并。
  if (Array.isArray(v.context_docs)) cur.context_docs = v.context_docs.slice();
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
export function projectSnapshot(state, s, opts) {
  const o = opts || {};
  const text = (v) => (typeof v === 'string' && v ? v : null);
  const incomingBoot = s.boot_id || null;
  const bootChanged = !!(state.wsBootId && incomingBoot && state.wsBootId !== incomingBoot);
  if (bootChanged) {
    // 进程代次切换是显式重置：新服务版本可低于旧服务，允许重新对齐。
    state.historyVersion = null;
    state.workspaceVersion = null;
    state.registryVersion = null;
    state.modulesVersion = null;
    state.residentsVersion = null;
    state.vaultVersion = null;
  }
  const skipDomain = !!o.skipDomain;
  const skipSessions = !!o.skipSessions;
  const accept = (incoming, current) => !skipDomain && (bootChanged
    || !Number.isInteger(incoming) || !Number.isInteger(current) || incoming >= current);
  const acceptWorkspace = accept(s.workspace_version, state.workspaceVersion);
  const acceptRegistry = accept(s.registry_version, state.registryVersion);
  const acceptModules = accept(s.modules_version, state.modulesVersion);
  const acceptResidents = accept(s.residents_version, state.residentsVersion);
  const acceptVault = !skipDomain && (bootChanged || !Number.isInteger(s.vault_version) || !Number.isInteger(state.vaultVersion) || s.vault_version >= state.vaultVersion);
  if (acceptWorkspace) {
    state.workspaces = s.workspaces || [];
    state.workspaceVersion = Number.isInteger(s.workspace_version) ? s.workspace_version : null;
    state.workspaceError = text(s.workspace_error);
  }
  if (acceptRegistry) {
    state.providers = s.providers || [];
    state.models = s.models || [];
    state.core = s.core || null;
    state.agents = s.agents || [];
    state.agent_tools = s.agent_tools || [];
    state.registryVersion = Number.isInteger(s.registry_version) ? s.registry_version : null;
    state.registryError = text(s.registry_error);
    state.settings = s.settings || { ...DEFAULT_SETTINGS };
    if (s.i18n) { state.i18n = s.i18n; setCatalog(s.i18n); }
  }
  if (acceptModules) {
    state.modules = s.modules || [];
    state.pending = s.pending || [];
    state.rejected = s.rejected || [];
    state.modulesVersion = Number.isInteger(s.modules_version) ? s.modules_version : null;
    state.modulesError = text(s.modules_error);
  }
  if (acceptResidents) {
    state.services = s.services || [];
    state.mcp_connections = s.mcp_connections || [];
    state.residentsVersion = Number.isInteger(s.residents_version) ? s.residents_version : null;
    state.residentsError = text(s.residents_error);
  }
  if (!skipDomain) {
    state.admission = s.admission || null;
  }
  if (acceptVault) {
    if (s.vault !== undefined) state.vault = s.vault;
    if (Number.isInteger(s.vault_version)) state.vaultVersion = s.vault_version;
    if (Object.prototype.hasOwnProperty.call(s, 'vault_error')) state.vaultError = text(s.vault_error);
  }
  const historyStale = !skipSessions && !o.forceHistory && !bootChanged
    && Number.isInteger(s.history_version) && Number.isInteger(state.historyVersion)
    && s.history_version < state.historyVersion;
  const opened = [];
  if (!skipSessions && !historyStale) {
    state.history = s.history || [];
    state.historyDamaged = Array.isArray(s.history_damaged) ? s.history_damaged.slice() : [];
    state.historyVersion = Number.isInteger(s.history_version) ? s.history_version : null;
    state.views = new Map((s.sessions || []).map((v) => [v.sid, v]));
    state.running = new Set((s.sessions || []).filter((v) => v.running).map((v) => v.sid));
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
  }
  state.fence = s.fence || null;
  state.toolchains = s.toolchains || null;
  state.wsUrl = s.ws_url || null;
  state.wsBootId = incomingBoot || state.wsBootId;
  // 外部工具现状（登记值 / 项目内那份 / 这次用哪份）：设置页直接渲染，不在前端重算。
  state.vm_tools = Array.isArray(s.vm_tools) ? s.vm_tools : [];
  // 快照成功即视为主区已就绪；失败态在 shell.js 的落错误路径里写 loadError。
  state.loaded = true;
  state.loadError = null;
  return opened;
}

/** 目的：把非会话域轻量读取按各域版本合并进状态；低版本区段不回退，高版本区段才覆盖，错误态与版本同快照更新。
 * 返回本次实际变化的分区，供外壳决定重画哪些区域。 */
export function projectDomainState(state, s) {
  const changed = { workspace: false, registry: false, modules: false, services: false, errors: false, admission: false, vault: false };
  const num = (v) => (Number.isInteger(v) ? v : null);
  const text = (v) => (typeof v === 'string' && v ? v : null);
  if (Number.isInteger(s.workspace_version)) {
    const cur = num(state.workspaceVersion);
    if (cur === null || s.workspace_version > cur) {
      state.workspaceVersion = s.workspace_version;
      if (Object.prototype.hasOwnProperty.call(s, 'workspace_error')) {
        const next = text(s.workspace_error);
        if (state.workspaceError !== next) { state.workspaceError = next; changed.errors = true; }
      }
      if (Array.isArray(s.workspaces) && !sameJson(state.workspaces, s.workspaces)) {
        state.workspaces = s.workspaces;
        changed.workspace = true;
      }
    } else if (s.workspace_version === cur && Array.isArray(s.workspaces) && !sameJson(state.workspaces, s.workspaces)) {
      state.workspaces = s.workspaces;
      changed.workspace = true;
    }
  }
  if (Number.isInteger(s.registry_version)) {
    const cur = num(state.registryVersion);
    if (cur === null || s.registry_version >= cur) {
      if (cur === null || s.registry_version > cur) changed.registry = true;
      state.registryVersion = s.registry_version;
      if (Object.prototype.hasOwnProperty.call(s, 'registry_error')) {
        const next = text(s.registry_error);
        if (state.registryError !== next) { state.registryError = next; changed.errors = true; }
      }
      for (const key of ['providers', 'models', 'agents', 'agent_tools']) {
        if (Array.isArray(s[key]) && !sameJson(state[key], s[key])) { state[key] = s[key]; changed.registry = true; }
      }
      if (Object.prototype.hasOwnProperty.call(s, 'core') && state.core !== s.core) { state.core = s.core; changed.registry = true; }
      if (s.settings && !sameJson(state.settings, s.settings)) { state.settings = s.settings; changed.registry = true; }
      if (s.i18n) { state.i18n = s.i18n; setCatalog(s.i18n); }
    }
  }
  if (Number.isInteger(s.modules_version)) {
    const cur = num(state.modulesVersion);
    if (cur === null || s.modules_version >= cur) {
      if (cur === null || s.modules_version > cur) changed.modules = true;
      state.modulesVersion = s.modules_version;
      if (Object.prototype.hasOwnProperty.call(s, 'modules_error')) {
        const next = text(s.modules_error);
        if (state.modulesError !== next) { state.modulesError = next; changed.errors = true; }
      }
      for (const key of ['modules', 'pending', 'rejected']) {
        if (Array.isArray(s[key]) && !sameJson(state[key], s[key])) { state[key] = s[key]; changed.modules = true; }
      }
    }
  }
  if (Object.prototype.hasOwnProperty.call(s, 'admission')) {
    const next = s.admission || null;
    if (!sameJson(state.admission, next)) { state.admission = next; changed.admission = true; }
  }
  if (Number.isInteger(s.residents_version)) {
    const cur = num(state.residentsVersion);
    if (cur === null || s.residents_version > cur || s.residents_version === cur) {
      if (cur === null || s.residents_version > cur) { changed.services = true; }
      state.residentsVersion = s.residents_version;
      if (Object.prototype.hasOwnProperty.call(s, 'residents_error')) {
        const next = text(s.residents_error);
        if (state.residentsError !== next) { state.residentsError = next; changed.errors = true; }
      }
      for (const key of ['services', 'mcp_connections']) {
        if (Array.isArray(s[key]) && !sameJson(state[key], s[key])) { state[key] = s[key]; changed.services = true; }
      }
    }
  }
  if (Number.isInteger(s.vault_version)) {
    const cur = num(state.vaultVersion);
    if (cur === null || s.vault_version >= cur) {
      if (cur === null || s.vault_version > cur) changed.vault = true;
      state.vaultVersion = s.vault_version;
      if (Object.prototype.hasOwnProperty.call(s, 'vault')) { state.vault = s.vault; changed.vault = true; }
      if (Object.prototype.hasOwnProperty.call(s, 'vault_error')) { const next = text(s.vault_error); if (state.vaultError !== next) { state.vaultError = next; changed.vault = true; } }
    }
  }
  return changed;
}

/** 目的：版本冲突与普通校验错误的唯一前端判据：只认后端稳定 code（version_conflict），不解析中文文案。 */
export function isVersionConflict(err) {
  return !!(err && (err.code === 'version_conflict' || (err.data && err.data.code === 'version_conflict')));
}

function sameJson(a, b) {
  if (a === b) return true;
  try { return JSON.stringify(a) === JSON.stringify(b); } catch (e) { return false; }
}

/**
 * 目的：把会话域轻量读取的结果只投影到 history / views / running 与已开的会话。
 * 约束：不覆盖整份登记处与设置；`scopedSid` 只更新那一条会话，不新建/重开它；
 *   网关按请求代次丢弃乱序响应，这里只处理当前响应。
 * @returns {{opened: object[], changed: Set<string>, historyChanged: boolean, runningChanged: boolean, pendingChanged: boolean, sidebarViewChanged: boolean, tabsChanged: boolean, gateChanged: Set<string>, chromeChanged: Set<string>, found: boolean, known: boolean, scopedSid: string|null, staleHistory?: boolean}|null}
 */
export function projectSessionState(state, s, opts) {
  const scopedSid = opts && opts.scopedSid ? opts.scopedSid : null;
  const prevVersion = state.historyVersion;
  const nextVersion = Number.isInteger(s.history_version) ? s.history_version : prevVersion;
  if (typeof prevVersion === 'number' && typeof nextVersion === 'number' && nextVersion < prevVersion) return null;
  if (nextVersion !== prevVersion && !Array.isArray(s.history)) {
    return {
      opened: [], changed: new Set(), historyChanged: false, runningChanged: false,
      pendingChanged: false, sidebarViewChanged: false, tabsChanged: false,
      gateChanged: new Set(), chromeChanged: new Set(), found: s.found !== false,
      known: s.known !== false, scopedSid, staleHistory: true,
    };
  }
  state.historyVersion = nextVersion;
  let historyChanged = false;
  if (Array.isArray(s.history)) {
    const nextDamaged = Array.isArray(s.history_damaged) ? s.history_damaged.slice() : [];
    historyChanged = !sameJson(state.history, s.history) || !sameJson(state.historyDamaged, nextDamaged);
    state.history = s.history;
    state.historyDamaged = nextDamaged;
  }
  const list = Array.isArray(s.sessions) ? s.sessions : [];
  const prevViews = state.views instanceof Map ? state.views : new Map();
  const nextViews = scopedSid ? new Map(prevViews) : new Map();
  const changed = new Set();
  const gateChanged = new Set();
  const chromeChanged = new Set();
  let runningChanged = false;
  let pendingChanged = false;
  let sidebarViewChanged = false;
  let tabsChanged = false;
  let found = true;
  for (const v of list) {
    if (!v || !v.sid) continue;
    if (scopedSid && v.sid !== scopedSid) continue;
    const old = prevViews.get(v.sid);
    if (!old || !sameJson(old, v)) {
      changed.add(v.sid);
      if (!old || !!old.running !== !!v.running) { runningChanged = true; tabsChanged = true; }
      if (!old || !sameJson(old.pending, v.pending)) { pendingChanged = true; tabsChanged = true; }
      if (!old || !!old.sandbox_ready !== !!v.sandbox_ready || (old.run || '') !== (v.run || '')) sidebarViewChanged = true;
      if (!old || !!old.running !== !!v.running || !sameJson(old.pending, v.pending)
        || (old.run || '') !== (v.run || '') || !sameJson(old.continue || null, v.continue || null)) {
        gateChanged.add(v.sid);
      }
      if (!old || !!old.running !== !!v.running || (old.run || '') !== (v.run || '')
        || !!old.can_update_task !== !!v.can_update_task
        || !sameJson(old.continue || null, v.continue || null)) {
        chromeChanged.add(v.sid);
      }
    }
    nextViews.set(v.sid, v);
  }
  if (scopedSid && s.found === false && !list.some((v) => v.sid === scopedSid)) {
    found = false;
    const old = prevViews.get(scopedSid);
    if (old) {
      nextViews.delete(scopedSid);
      if (old.running) { runningChanged = true; tabsChanged = true; }
      if (old.pending) { pendingChanged = true; tabsChanged = true; }
      if (old.sandbox_ready === false || old.run) sidebarViewChanged = true;
      gateChanged.add(scopedSid);
      chromeChanged.add(scopedSid);
      changed.add(scopedSid);
    }
  }
  if (!scopedSid) {
    for (const [sid, old] of prevViews) {
      if (nextViews.has(sid) || !old) continue;
      if (old.running) { runningChanged = true; tabsChanged = true; }
      if (old.pending) { pendingChanged = true; tabsChanged = true; }
      if (old.sandbox_ready === false || old.run) sidebarViewChanged = true;
      changed.add(sid);
      gateChanged.add(sid);
      chromeChanged.add(sid);
    }
  }
  state.views = nextViews;
  if (scopedSid) {
    if (!(state.running instanceof Set)) state.running = new Set();
    if (!found) state.running.delete(scopedSid);
    else for (const v of list) {
      if (v.sid !== scopedSid) continue;
      if (v.running) state.running.add(v.sid); else state.running.delete(v.sid);
    }
  } else {
    state.running = new Set(list.filter((v) => v.running).map((v) => v.sid));
  }
  const opened = [];
  for (const v of list) {
    if (!v || !v.sid || state.sessions.has(v.sid) || !v.running) continue;
    if (scopedSid) continue;
    const h = (state.history || []).find((x) => x.name === v.sid);
    const cur = newSession(v, h);
    state.sessions.set(v.sid, cur);
    opened.push(cur);
    tabsChanged = true;
  }
  for (const sid of changed) {
    const cur = state.sessions.get(sid);
    if (!cur) continue;
    const v = nextViews.get(sid);
    if (v) align(state, cur, v);
  }
  return {
    opened, changed, historyChanged, runningChanged, pendingChanged, sidebarViewChanged,
    tabsChanged, gateChanged, chromeChanged, found, known: s.known !== false, scopedSid,
  };
}

/**
 * 登记处变化通知：订阅者只同步列表与下拉选项，不重建表单主体（轮询每 3 秒都会走到这里）。
 * `check()` 在快照写入后调用：指纹变了才通知，返回是否变了。
 */
export function createRegistryWatch(state, onListenerError) {
  const listeners = new Set();
  let print = '';
  const fingerprint = () => JSON.stringify([
    state.providers, state.models, state.agents, state.mcp_connections, state.core,
    state.settings && state.settings.thinking,
    state.registryVersion, state.registryError,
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
