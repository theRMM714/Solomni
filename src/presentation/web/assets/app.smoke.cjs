/* 前端冒烟测试（桩 DOM + 桩 fetch）：跑 app/ 分层入口的初始化路径，暴露引用错误。
 * 用法：node src/presentation/web/assets/app.smoke.cjs   （输出 FRONTEND-INIT-OK / FAIL）
 * 为什么需要：前端是 no-build 原生 JS，浏览器只在运行时才发现未定义变量，
 * 这类错误会让整个界面初始化失败（例：renderSidebar 误引用外部作用域变量）。
 */
const fs = require("fs");
const path = require("path");
const vm = require("vm");
const alerts = [];
const loadErrors = [];
let eventPolls = 0;
// 应用侧异常一律走 console.error（features/shell/shell.js 的 eventError）：这里记下来，当成硬失败。
// 为什么必须有它：连接状态已经不看应用异常了，没有这一条，"渲染里抛异常"就会悄悄溜过去。
const consoleErrors = [];
// /api/sessions/{sid}/files 的桩：按会话记被拉取的次数——"每次打开 @ 菜单都重拉"靠它验。
const filesBySid = new Map();
// 执行环境候选的临时覆盖（仅向导拒因用例用，用完清空，避免污染其它用例）。
let tiersStub = null;
// 首屏四态：boot 后、首次 /api/state 返回前的同步窗口（loading 态）。
let mainBootLoading = false;
// /api/state 的桩：**在跑的会话由后端会话表给**（前端不再从事件流里造会话）。
// smoke-w 一开始就在跑：启动时的状态刷新据此建标签页并补盘上转录，随后轮询把实时行接上。
const stateStub = {
  sessions: [{ sid: "smoke-w", running: true }],
  fence: { fs: true, net: true, tree: true, effective_fs: true, effective_net: true, write_allowed: true },
};
function el(tag) {
  const node = {
    tag: tag || "",
    textContent: "", value: "", className: "", dataset: {}, style: {},
    children: [], _h: {},
    classList: {
      add(c) { if (!node.className.split(/\s+/).includes(c)) node.className = (node.className + ' ' + c).trim(); },
      remove(c) { node.className = node.className.split(/\s+/).filter((x) => x && x !== c).join(' '); },
      contains(c) { return node.className.split(/\s+/).includes(c); },
      toggle(c, force) {
        const has = node.classList.contains(c);
        const want = force === undefined ? !has : !!force;
        if (want) node.classList.add(c); else node.classList.remove(c);
        return want;
      },
    },
    // 事件处理器**记下来**（不丢）：冒烟要能像用户那样触发它（如向导里切档位、勾模块）。
    addEventListener(t, f) { (node._h[t] = node._h[t] || []).push(f); },
    setPointerCapture() { node.captured = (node.captured || 0) + 1; },
    releasePointerCapture() { node.released = (node.released || 0) + 1; },
    setAttribute(k, v) { (node.attrs = node.attrs || {})[k] = String(v); },
    querySelector: () => el(),
    appendChild(c) { node.children.push(c); if (c) c.parentNode = node; },
    removeChild(c) { const i = node.children.indexOf(c); if (i >= 0) node.children.splice(i, 1); if (c) c.parentNode = null; return c; },
    contains(n) { return node.children.indexOf(n) >= 0; },
    getBoundingClientRect() { return { left: 0, top: 0, right: 0, bottom: 0 }; },
    focus() {},
    select() {},
    onclick: null,
  };
  // 真实 DOM：innerHTML = '' 会清空子节点。桩不模拟这一条，整帧重建就会留着旧节点。
  let html = "";
  Object.defineProperty(node, "innerHTML", {
    get: () => html,
    set: (v) => { html = v; if (v === "") node.children = []; },
  });
  return node;
}
// notice/confirmBox 要能跑起来：桩一个最小 DOM（含 #notice-root）。
// 选择器结果**按选择器记忆**：setConn 写过的元素要能读回来（否则测不出"状态点被误置红"）。
const noticeRoot = el();
const els = new Map();
const sandbox = {
  document: {
    querySelector: (s) => {
      if (s === "#notice-root") return noticeRoot;
      if (!els.has(s)) els.set(s, el());
      return els.get(s);
    },
    createElement: (t) => el(t),
    addEventListener() {},
  },
  // 原生弹窗是红线：换自研弹窗之后，这里被调用一次就算失败。
  alert: (m) => alerts.push(m),
  confirm: (m) => { alerts.push(m); return true; },
  console: {
    log: console.log,
    warn: console.warn,
    error: (...a) => { consoleErrors.push(a.map((x) => String((x && x.stack) || x)).join(" ")); console.error(...a); },
  },
  JSON, Promise, Map, Set, Error, Object, Array, String, Number, Boolean, Math, Date,
  setTimeout, clearTimeout,
  fetch: async (url) => {
    const u = String(url);
    if (u.indexOf("/api/ws") === 0) {
      return { ok: true, json: async () => ({ ws_url: 'ws://127.0.0.1:9/ws', boot_id: 'boot-smoke' }) };
    }
    if (u.indexOf("/api/state") === 0) {
      return {
        ok: true,
        json: async () => ({
          modules: [{ id: "research", brief: "调研", runtimes: ["python", "ruby"] }],
          providers: [], rejected: ["broken-mod"], agents: [], agent_tools: [], history: [],
          settings: { streaming: true, show_reasoning: true, llm_timeout_secs: 300, compact_at_percent: 70, compact_keep_percent: 15, compact_model: '' },
          agent_tools: [
            { id: 'shell', group: 'shell', brief: '在会话沙箱里执行命令' },
            { id: 'filetools_read', group: 'filetools', brief: '读取文件' },
          ],
          agents: [
            { name: 'standard', note: '标准工作 agent（默认）。', builtin: true, tools: ['shell', 'filetools_read'] },
            { name: 'proxy', note: '带会话工具的核心代理。', builtin: true, tools: ['shell'] },
          ],
          // 工作区是一等实体：会话在某个工作区里开，工作台（版本化与否）由它定。
          bench_policies: {
            default: 'versioned',
            policies: [
              { id: 'versioned', name: '版本控制', hint: '建版本库，可提交 / fork / 分支', needs_fence: true },
              { id: 'plain', name: '无版本控制', hint: '不建版本库，直接写目录', needs_fence: false },
            ],
          },
          workspaces: [{ id: 'ws-v', name: 'ws-v', policy: 'versioned', policy_label: '版本控制', root: null, created_at: 1, trees: [] }],
          fence: stateStub.fence,
          sessions: stateStub.sessions,
          ws_url: 'ws://127.0.0.1:9/ws',
          boot_id: 'boot-smoke',
        }),
      };
    }
    if (u.indexOf("/api/session-state") === 0) {
      return {
        ok: true,
        json: async () => ({ history_version: 0, sessions: [] }),
      };
    }
    if (u.indexOf("/api/history/") === 0) {
      // **合流**：盘上转录 + 事件台上它之外的尾巴 + 合流时的头部序号（水位）。
      return {
        ok: true,
        json: async () => ({
          meta: { name: "smoke-w", agent: "single", done: false },
          events: [
            { type: "transcript", lines: [{ id: 0, kind: "user", speaker: "用户", line: "刷新前的一句" }] },
          ],
          live: [{ type: "notice", text: "[建组] 甲" }],
          head: 2,
        }),
      };
    }
    if (u.indexOf("/api/events") === 0) {
      eventPolls += 1;
      if (eventPolls === 1) {
        // **水位（head=2）以下的重放**：与合流给出的内容逐条相同——必须一条都不重复应用。
        return {
          ok: true,
          json: async () => ({
            lines: [
              { seq: 1, sid: "smoke-w", events: [{ type: "transcript", lines: [{ id: 0, kind: "user", speaker: "用户", line: "刷新前的一句" }] }] },
              { seq: 2, sid: "smoke-w", events: [{ type: "notice", text: "[建组] 甲" }] },
            ],
            head: 2, oldest: 1,
          }),
        };
      }
      if (eventPolls === 2) {
        // 水位**之上**的实时行：照收（并且仍然显示"已连接"）。
        return {
          ok: true,
          json: async () => ({
            lines: [{ seq: 3, sid: "smoke-w", events: [{ type: "transcript", lines: [{ id: 1, kind: "msg", speaker: "甲", verb: "say", line: "完整一句" }] }] }],
            head: 3, oldest: 1,
          }),
        };
      }
      return new Promise(() => {}); // 长轮询挂着等新事件（不空转）
    }
    if (u.indexOf("/api/tiers") === 0) {
      if (tiersStub) return { ok: true, json: async () => tiersStub(u) };
      // 执行环境的选择表由后端给：策略自带可用性、逐项前置、参数与补法；界面照抄，不写死策略名。
      return {
        ok: true,
        json: async () => ({
          tiers: {
            default: "host",
            policies: [
              { decl: { id: "host", name: "本机", hint: "直接在本机跑（不套客机）", desc: "本机围栏的完整说明。", capabilities: ["fenced", "net_off", "net_public"], params: null }, needs: [], available: true, refusal: "", fixable: false },
              {
                decl: {
                  id: "vm", name: "客机", hint: "在虚拟机里跑（镜像与运行包按 guest 走）", desc: "客机的完整说明。", capabilities: ["fenced", "net_off", "net_public", "vm_guest"],
                  params: { guest: { type: "string", required: true, non_empty: true, desc: "虚拟根名", values: ["debian"] } },
                  choices: { guest: "guests" },
                },
                needs: [], available: true, refusal: "", fixable: true,
              },
            ],
            guests: [{
              guest: "debian", label: "debian-13-genericcloud-amd64", os: "linux", arch: "amd64",
              ready: true, missing: [], install: "data/.vm/guest/debian-13", runtimes: ["python"],
            }],
            capabilities: {},
          },
        }),
      };
    }
    if (u.indexOf("/api/sessions/") === 0 && u.indexOf("/files") > 0) {
      const m = u.match(/\/api\/sessions\/([^/]+)\/files/);
      const sid = m ? decodeURIComponent(m[1]) : "";
      const n = (filesBySid.get(sid) || 0) + 1;
      filesBySid.set(sid, n);
      // 第一次列出一个文件；第二次（会外已删）空清单——前端不该跨打开缓存。
      const work = n === 1 ? ["gone.txt"] : [];
      return {
        ok: true,
        json: async () => ({
          work: work,
          agents: [],
          roots: { work: "/x/work", agents: [] },
          usage: {
            files: work.length,
            bytes: work.length,
            work: { files: work.length, bytes: work.length },
            agents: {},
          },
        }),
      };
    }
    throw new Error("poll-not-stubbed");
  },
};
// WS 替身：连上即投与长轮询同形的事件批（水位重放 seq1/2 + 实时 seq3），验事件应用与连接状态。
class FakeWebSocket {
  constructor(url) {
    this.url = url; this.readyState = 0;
    this.onopen = this.onmessage = this.onclose = this.onerror = null;
    setTimeout(() => {
      this.readyState = 1;
      if (this.onopen) this.onopen();
      if (this.onmessage) this.onmessage({ data: JSON.stringify({ type: 'hello', boot_id: 'boot-smoke', head: 2, oldest: 1 }) });
    }, 0);
  }
  send(data) {
    const m = JSON.parse(data);
    if (m.type !== 'subscribe') return;
    const emit = (lines, head) => { if (this.onmessage) this.onmessage({ data: JSON.stringify({ type: 'events', lines, head, oldest: 1 }) }); };
    setTimeout(() => emit([
      { seq: 1, sid: 'smoke-w', events: [{ type: 'transcript', lines: [{ id: 0, kind: 'user', speaker: '用户', line: '刷新前的一句' }] }] },
      { seq: 2, sid: 'smoke-w', events: [{ type: 'notice', text: '[建组] 甲' }] },
    ], 2), 5);
    setTimeout(() => emit([
      { seq: 3, sid: 'smoke-w', events: [{ type: 'transcript', lines: [{ id: 1, kind: 'msg', speaker: '甲', verb: 'say', line: '完整一句' }] }] },
    ], 3), 10);
  }
  close() { this.readyState = 3; if (this.onclose) this.onclose(); }
}
sandbox.WebSocket = FakeWebSocket;
sandbox.window = sandbox;
sandbox.globalThis = sandbox;
try {
  vm.runInNewContext(fs.readFileSync(path.join(__dirname, "md.js"), "utf8"), sandbox, { filename: "md.js" });
} catch (e) { loadErrors.push("md load error: " + e.message); }
// 与浏览器同一段装配；再把入口铺到沙箱上，让 vm 片段按原名调用（测试内作用，生产没有全局业务函数）。
const main = require("./app/main.js");
try {
  const booted = main.boot(sandbox);
  // 入口按原名挂到沙箱（getter 转发，读到的永远是模块里的当前值）；state / api / ui 与 $ 由装配提供。
  for (const k of Object.keys(booted)) Object.defineProperty(sandbox, k, { get: () => booted[k], configurable: true });
  // ui 层入口（notice / confirmBox / promptBox / 叠层弹窗）也按原名铺进沙箱：装配把它们装在 ui 上。
  for (const k of Object.keys(main.context.ui)) Object.defineProperty(sandbox, k, { get: () => main.context.ui[k], configurable: true });
  sandbox.state = main.context.state;
  sandbox.api = main.context.api;
  sandbox.ui = main.context.ui;
  sandbox.$ = (sel) => sandbox.document.querySelector(sel);
  // 主区四态（一）：未收到快照 → composer / 分隔条隐藏、加载占位可见。
  const composerBoot = els.get('#composer');
  const splitterBoot = els.get('#composer-splitter');
  const streamBoot = els.get('#stream');
  const loadingWrap = ((streamBoot && streamBoot.children) || []).find((c) => c.className === 'empty');
  const loadingTip = loadingWrap && (loadingWrap.children || [])[0];
  mainBootLoading = !!(composerBoot && composerBoot.classList.contains('hidden')
    && splitterBoot && splitterBoot.classList.contains('hidden')
    && loadingWrap && loadingTip && String(loadingTip.textContent || '').length > 0);
} catch (e) { loadErrors.push("boot error: " + e.message); }
setTimeout(async () => {
  // 主区四态（二）：首次快照到达且无活动会话 → 空态可见、输入区隐藏。
  let mainEmptyRule = false;
  if (!loadErrors.length) {
    try {
      const composer = els.get('#composer');
      const splitter = els.get('#composer-splitter');
      const streamHtml = String((els.get('#stream') || {}).innerHTML || '');
      mainEmptyRule = !!(composer && composer.classList.contains('hidden')
        && splitter && splitter.classList.contains('hidden')
        && streamHtml.indexOf('class="empty"') >= 0);
      if (!mainEmptyRule) loadErrors.push('空态主区检查：composer=' + (composer && composer.className)
        + ' splitter=' + (splitter && splitter.className) + ' stream=' + streamHtml.slice(0, 100));
    } catch (e) { loadErrors.push('空态主区检查失败：' + e.message); }
  }
  // 正向观察面：自研居中弹窗真的渲染出来（只断言"原生没被调用"是不够的——那样全删掉也能过）。
  let rendered = false;
  let tierWarned = false;
  if (!loadErrors.length) {
    try {
      // 记的是虚拟机档、本机现在承载不了：打开前要给提示（不拦打开）。
      vm.runInNewContext(
        "state.history = [{ name: 'w', agent: 'single', ts: 1, done: true, sandbox: { policy: 'vm' } }];" +
          "state.views = new Map([['w', { sid: 'w', sandbox: 'vm', sandbox_ready: false, sandbox_missing: ['本机虚拟机监视器不可用'] }]]);" +
          "warnIfSandboxUnavailable('w');",
        sandbox
      );
      tierWarned = noticeRoot.children.length > 0;
      noticeRoot.innerHTML = ''; noticeRoot.children = [];
      vm.runInNewContext("notice('测试', '内容', 'err')", sandbox);
      // 桩 DOM 不实现 innerHTML 解析，所以按"打开了 + 挂上了子节点"判断渲染。
      rendered = noticeRoot.className.indexOf("open") >= 0 && noticeRoot.children.length > 0;
    } catch (e) { loadErrors.push("notice 调用失败：" + e.message); }
    // 装配钉子：ui 层六个入口必须齐（promptBox 曾漏抄，造成「重命名点了没反应」）；
    // promptBox 真往返一次：预填值 → 点确认 → resolve 原值，且遮罩收起。
    const uiMissing = ["notice", "confirmBox", "promptBox", "openModal", "openModalLayer", "closeModal"]
      .filter((k) => typeof main.context.ui[k] !== "function");
    if (uiMissing.length) loadErrors.push("ui 入口缺失：" + uiMissing.join(","));
    if (!uiMissing.length) {
      try {
        const pending = main.context.ui.promptBox("重命名工作区", "改显示名", "旧名", "重命名");
        const find = (n, pred) => (pred(n) ? n : (n.children || []).map((c) => find(c, pred)).find(Boolean));
        const input = find(noticeRoot, (n) => n.tag === "input");
        const yes = find(noticeRoot, (n) => n.textContent === "重命名" && n.onclick);
        if (!input || input.value !== "旧名") loadErrors.push("promptBox 预填值不对");
        else if (!yes) loadErrors.push("promptBox 确认按钮没找到");
        else {
          yes.onclick();
          const got = await pending;
          if (got !== "旧名") loadErrors.push("promptBox 确认没回原值：" + got);
          if (noticeRoot.className.indexOf("open") >= 0) loadErrors.push("promptBox 确认后遮罩没收起");
        }
      } catch (e) { loadErrors.push("promptBox 往返失败：" + e.message); }
    }
  }
  // 每条消息都要显示身份（说话人 · 动词）：正文**追加**，不许把身份标题一起抹掉。
  // 真实 DOM 里 el.innerHTML = … 会清空子节点——桩 DOM 默认是一根普通属性，测不出这个错，
  // 所以这里用**会清空 children 的**严格元素来验（agree 这类非 line 类的消息不能丢说话人）。
  let identityKept = false;
  if (!loadErrors.length) {
    try {
      const parts = vm.runInNewContext(
        "lineParts({ kind: 'msg', speaker: '资料手', verb: 'agree', line: '同意' })",
        sandbox
      );
      const p = parts[0];
      const strict = { children: [], className: "", appendChild(c) { strict.children.push(c); } };
      Object.defineProperty(strict, "innerHTML", {
        set() { strict.children = []; },
        get() { return ""; },
      });
      const who = { textContent: p.who };
      strict.appendChild(who);
      vm.runInNewContext("appendBody", sandbox)(strict, p.cls, p.text);
      identityKept = String(p.who).indexOf("资料手 · agree") >= 0 && strict.children.indexOf(who) >= 0;
    } catch (e) { loadErrors.push("身份标题检查失败：" + e.message); }
  }
  // 约定文档注入行：给人看的是一行摘要，全文默认折叠；普通系统行不受影响（照旧整段显示）。
  if (!loadErrors.length) {
    try {
      const parts = vm.runInNewContext(
        "lineParts({ kind: 'system', system: true, line: '[约定文档 · AGENTS.md]\\n规矩一\\n规矩二', reply: 0, payload: { doc: 'AGENTS.md', bytes: 40, truncated: true } })",
        sandbox
      );
      const p = parts[0];
      if (!p || String(p.cls).indexOf("doc") < 0) throw new Error("没走摘要样式：" + JSON.stringify(p));
      if (String(p.text).indexOf("AGENTS.md") < 0 || String(p.text).indexOf("40") < 0) {
        throw new Error("摘要没报出文件名与大小：" + p.text);
      }
      if (String(p.text).indexOf("只注入了开头") < 0) throw new Error("截断要写在摘要里：" + p.text);
      if (p.docBody !== "规矩一\n规矩二") throw new Error("全文要剥掉行首的标记头：" + JSON.stringify(p.docBody));
      const sess = { fold: {}, scroll: {} };
      const block = vm.runInNewContext("lineBlock", sandbox)(p, sess, "7", false);
      const hasFold = JSON.stringify(block.node, (k, v) => (k === "children" ? v.map((c) => c.tag || c.className) : v)).indexOf("details") >= 0;
      if (!hasFold) throw new Error("全文没挂进默认折叠的块");
      const plain = vm.runInNewContext(
        "lineParts({ kind: 'system', system: true, line: '提醒正文', reply: 3 })[0]",
        sandbox
      );
      if (plain.docBody) throw new Error("普通系统行不该有折叠正文");
    } catch (e) { loadErrors.push("约定文档行折叠检查失败：" + e.message); }
  }
  // **轮询取到事件后状态点必须是"已连接"**：这条钉住一个真实缺陷——轮询的状态刷新分支调了
  // 一个作用域外的函数（agent 登记弹窗内部的 renderList），每轮都抛 ReferenceError，
  // 被同一个 catch 当成"断线"，状态点因此一直红着，而服务其实好好的。
  let pollConn = "";
  let pollApplied = false;
  let hydratedHistory = false;
  if (!loadErrors.length) {
    try {
      pollConn = String(els.get("#conn-text").textContent || "");
      const r = vm.runInNewContext(
        "(function () { const s = state.sessions.get('smoke-w') || { lines: [] };" +
          " const texts = s.lines.map(function (l) { return l.text; });" +
          " const count = function (t) { return texts.filter(function (x) { return x === t; }).length; };" +
          " return { n: s.lines.length, first: (s.lines[0] || {}).text, last: (s.lines[s.lines.length - 1] || {}).text," +
          "          dup: count('刷新前的一句'), notice: count('[建组] 甲'), floor: s.floor };" +
          "})()",
        sandbox
      );
      pollApplied = r.n > 0;
      // **合流 + 水位**（刷新后整段重复的回归钉）：盘上转录与事件台尾巴各出现一次，
      // 水位（head=2）以下的重放批次一条都不许再应用，水位之上的实时行照收。
      hydratedHistory = r.n === 3 && String(r.first || "").indexOf("刷新前的一句") >= 0
        && r.dup === 1 && r.notice === 1 && r.floor === 2 && String(r.last || "").indexOf("完整一句") >= 0;
      if (!hydratedHistory) loadErrors.push("合流/水位检查：" + JSON.stringify(r));
    } catch (e) { loadErrors.push("轮询检查失败：" + e.message); }
  }
  // **权威行到达后流式块必须被替换**：否则那一行会一直挂着闪烁光标（"已落盘的还在流式"）。
  let liveReplaced = false;
  let liveClearedOnIdle = false;
  let toolReasoningRendered = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () { const s = { sid: 'x', lines: [], live: [], fold: {}, scroll: {} };" +
          "absorb(s, { type: 'delta', kind: 'text', speaker: '甲', text: '半截' }); const afterDelta = s.live.length;" +
          "absorb(s, { type: 'transcript', lines: [{ id: 1, line: '[甲:say] 完整一句' }] });" +
          "return { afterDelta: afterDelta, afterTranscript: s.live.length, lines: s.lines.length }; })()",
        sandbox
      );
      liveReplaced = r.afterDelta === 1 && r.afterTranscript === 0 && r.lines === 1;
      if (!liveReplaced) loadErrors.push("流式替换检查：delta 后 live=" + r.afterDelta + "、定稿后 live=" + r.afterTranscript + "、行数=" + r.lines);
    } catch (e) { loadErrors.push("流式替换检查失败：" + e.message); }
  }

  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () { const s = { sid: 'x', lines: [], live: [], fold: {}, scroll: {} };" +
          "absorb(s, { type: 'delta', kind: 'text', speaker: '甲', text: '半截' });" +
          "const before = s.live.length; absorb(s, { type: 'working', agent: null });" +
          "return { before: before, after: s.live.length, running: s.running === true, working: s.working }; })()",
        sandbox
      );
      liveClearedOnIdle = r.before === 1 && r.after === 0 && !r.running && r.working === null;
      if (!liveClearedOnIdle) loadErrors.push("空闲收尾检查：idle 前=" + r.before + "、idle 后=" + r.after + "、running=" + r.running);
    } catch (e) { loadErrors.push("空闲收尾检查失败：" + e.message); }
  }
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () { const s = { sid: 'x', lines: [], live: [], fold: {}, scroll: {} };" +
          "absorb(s, { type: 'transcript', lines: [{ id: 1, line: '[甲:say] 完整一句', reasoning: '过程说明' }] });" +
          "return { reasoning: s.lines[0].reasoning, show: state.settings.show_reasoning }; })()",
        sandbox
      );
      toolReasoningRendered = r.reasoning === '过程说明' && r.show === true;
    } catch (e) { loadErrors.push("定稿思维链检查失败：" + e.message); }
  }
  // **重置快照重置事件**：清空旧视图，按服务端给的活动视图整体重建（刷新/多端同一条路径）。
  let snapshotApplies = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () { const s = { sid: 'x', lines: [{ cls: 'user', who: '用户', text: '旧' }], live: [{ kind: 'msg' }]," +
          "  fold: { k: true }, scroll: { k: 1 }, pending: { id: 'old' }, done: true, readonly: true };" +
          "absorb(s, { type: 'snapshot', events: [{ type: 'transcript', lines: [{ id: 0, kind: 'user', speaker: '用户', line: '新' }] }] });" +
          "return { n: s.lines.length, text: (s.lines[0] || {}).text, live: s.live.length," +
          "  fold: Object.keys(s.fold).length, scroll: Object.keys(s.scroll).length," +
          "  pending: s.pending, done: s.done, readonly: s.readonly }; })()",
        sandbox
      );
      snapshotApplies = r.n === 1 && r.text === '新' && r.live === 0
        && r.fold === 0 && r.scroll === 0 && r.pending === null
        && r.done === false && r.readonly === false;
      if (!snapshotApplies) loadErrors.push("重置快照重置检查：" + JSON.stringify(r));
    } catch (e) { loadErrors.push("重置快照重置检查失败：" + e.message); }
  }
  // **只读历史会话**：不渲染输入区，只留「启用会话」；只读这句话只出现一次（底部条）。
  let readonlyRule = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () { const s = { sid: 'ro', can_update_task: false, running: false, running_known: true," +
          "  sending: false, activating: false, done: true, readonly: true, lines: [], live: [], fold: {}, scroll: {}," +
          "  continue_action: null };" +
          "state.sessions.set('ro', s); state.activeSid = 'ro';" +
          "syncComposer(s); const bar = document.querySelector('#readonly-bar');" +
          "const note = sessionNote(s);" +
          "return { children: (bar.children || []).map((x) => String(x.textContent || ''))," +
          "  note: note && note.textContent }; })()",
        sandbox
      );
      const joined = (r.children || []).join('|');
      readonlyRule = joined.indexOf('只读') >= 0 && joined.indexOf('启用会话') >= 0 && r.note === null;
      if (!readonlyRule) loadErrors.push("只读会话检查：" + JSON.stringify(r));
    } catch (e) { loadErrors.push("只读会话检查失败：" + e.message); }
  }
  // **只读条 / 冻结条的恢复入口 = f(本视图 readonly, run, 在跑)**：正在跑不给按钮；已归档给「恢复归档」；
  //  已停止与只读历史给「启用会话」，输入区收起。历史快照里过期的 run 不算数。
  //  翻车现场：停止后点「继续」，history 里那条 run 还停在 stopped，条子先显示「继续」、再变成「启用会话」；
  //  现在「继续」不承担解冻——解冻只有「启用会话」这一个入口。
  let continueBarRules = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () { const read = function (extra) {" +
          "  const s = Object.assign({ sid: 'ro2', can_update_task: false, running: false, running_known: true," +
          "    sending: false, activating: false, done: true, readonly: true, lines: [], live: [], fold: {}, scroll: {}," +
          "    continue_action: null }, extra);" +
          "  state.sessions.set('ro2', s); state.activeSid = 'ro2'; syncComposer(s);" +
          "  const bar = document.querySelector('#readonly-bar');" +
          "  return { text: (bar.children || []).map(function (x) { return String(x.textContent || ''); }).join('|')," +
          "    buttons: (bar.children || []).filter(function (x) { return x.tagName === 'BUTTON' || x.onclick; }).length };" +
          " };" +
          " state.history = [{ name: 'ro2', run: 'stopped' }];" +
          " const live = read({ run: 'active' });" +
          " const stopped = read({ run: 'stopped' });" +
          " const archived = read({ run: 'archived' });" +
          " const busy = read({ run: 'active', sending: true });" +
          // 输入区显隐只能从 classList 的调用上看：桩 DOM 的 classList 不打进 className。
          " const composer = document.querySelector('#composer'); const calls = [];" +
          " composer.classList = { add: function (c) { calls.push('+' + c); }," +
          "   remove: function (c) { calls.push('-' + c); } };" +
          " const frozen = read({ run: 'stopped', readonly: false }); const frozenCls = calls.join(',');" +
          " calls.length = 0; read({ run: 'active', readonly: false }); const liveCls = calls.join(',');" +
          " return { live: live, stopped: stopped, archived: archived, busy: busy, frozen: frozen," +
          "   frozenCls: frozenCls, liveCls: liveCls }; })()",
        sandbox
      );
      // 历史快照说 stopped、本视图已经 active：只信本视图 → 只有「启用会话」。
      const liveOk = r.live.text.indexOf('启用会话') >= 0 && r.live.text.indexOf('继续') < 0 && r.live.buttons === 1;
      // 已停止：和只读历史同一条路——给「启用会话」，不给「继续」。
      const stoppedOk = r.stopped.text.indexOf('启用会话') >= 0 && r.stopped.text.indexOf('已停止') >= 0
        && r.stopped.text.indexOf('继续') < 0 && r.stopped.buttons === 1;
      // 活动视图被停止后（readonly 还是 false）：只读条照样出现，输入区收起；活跃视图把输入区放回来。
      const frozenOk = r.frozen.text.indexOf('启用会话') >= 0 && r.frozen.buttons === 1
        && r.frozenCls.indexOf('+hidden') >= 0 && r.liveCls.indexOf('-hidden') >= 0;
      // 已归档：给「恢复归档」。
      const archivedOk = r.archived.text.indexOf('恢复归档') >= 0 && r.archived.buttons === 1;
      // 正在跑：一个按钮都不给。
      const busyOk = r.busy.buttons === 0 && r.busy.text.indexOf('正在跑') >= 0;
      continueBarRules = liveOk && stoppedOk && archivedOk && busyOk && frozenOk;
      if (!continueBarRules) loadErrors.push("只读条恢复入口检查：" + JSON.stringify(r));
    } catch (e) { loadErrors.push("只读条恢复入口检查失败：" + e.message); }
  }
  // **一行的画法只有一处**：身份在上（每个 kind 都有）、思维链次之、正文按 kind。
  //  ① 只有思维链的行照画（身份 + 思维链），但不留空正文；②完全没内容的行不占位；③工具卡片带身份。
  let lineRule = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          " const s = { sid: 'bl', lines: [" +
          "   { id: 9, reply: 9, cls: 'line', who: '资料手 · say', speaker: '资料手', verb: 'say', text: '正文', reasoning: '思维链' }," +
          "   { id: 10, reply: 9, cls: 'tool', who: '资料手', text: '', tool: { speaker: '资料手', name: 'read', ok: true, args: '{}', output: 'ok' } }," +
          "   { id: 11, reply: 11, cls: 'user', who: '用户', text: '问一句' }" +
          " ], live: [], fold: {}, scroll: {} };" +
          " state.sessions.set('bl', s); state.activeSid = 'bl';" +
          " const box = document.querySelector('#stream'); box.children.length = 0; renderStream(true);" +
          " const all = []; (function walk(n) { for (const c of (n.children || [])) { all.push(c); walk(c); } })(box);" +
          " const clsOf = function (n) { return String(n.className).split(' '); };" +
          " const turns = all.filter(function (n) { return clsOf(n)[0] === 'turn'; });" +
          " const first = turns[0] || { children: [] };" +
          " const head = (first.children || []).filter(function (c) { return clsOf(c)[0] === 'turn-head'; })[0];" +
          " const body = (first.children || []).filter(function (c) { return clsOf(c)[0] === 'turn-body'; })[0] || { children: [] };" +
          " const bodyCls = (body.children || []).map(function (c) { return clsOf(c)[0]; });" +
          " const cotNode = (body.children || []).filter(function (c) { return clsOf(c)[0] === 'cot'; })[0];" +
          " const userRows = all.filter(function (n) { return clsOf(n).indexOf('user') >= 0; });" +
          " return { turns: turns.length, head: !!head," +
          "   cot: bodyCls.indexOf('cot') >= 0, cotClosed: !!cotNode && cotNode.open === false," +
          "   text: bodyCls.indexOf('turn-text') >= 0," +
          "   tools: bodyCls.indexOf('fold') >= 0, user: userRows.length };" +
          "})()",
        sandbox
      );
      lineRule = r.turns === 1 && r.head && r.cot && r.cotClosed && r.text && r.tools && r.user === 1;
      if (!lineRule) loadErrors.push('行画法检查：' + JSON.stringify(r));
    } catch (e) { loadErrors.push('行画法检查失败：' + e.message); }
  }
  // **tool-only 回复**：思维链挂在第一条 tool 行上；没有正文也要把思维链渲染出来。
  let toolOnlyReasoning = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          " const s = { sid: 'tl', lines: [" +
          "   { id: 1, reply: 1, cls: 'tool', who: '资料手', text: '', reasoning: '工具前的想法'," +
          "     tool: { speaker: '资料手', name: 'read', ok: true, args: '{}', output: 'ok' } }" +
          " ], live: [], fold: {}, scroll: {} };" +
          " state.sessions.set('tl', s); state.activeSid = 'tl';" +
          " const box = document.querySelector('#stream'); box.children.length = 0; renderStream(true);" +
          " const all = []; (function walk(n) { for (const c of (n.children || [])) { all.push(c); walk(c); } })(box);" +
          " const clsOf = function (n) { return String(n.className).split(' '); };" +
          " const turn = all.filter(function (n) { return clsOf(n)[0] === 'turn'; })[0] || { children: [] };" +
          " const body = (turn.children || []).filter(function (c) { return clsOf(c)[0] === 'turn-body'; })[0] || { children: [] };" +
          " const cot = (body.children || []).filter(function (c) { return clsOf(c)[0] === 'cot'; })[0] || { children: [] };" +
          " const text = (cot.children || []).map(function (c) { return String(c.textContent || ''); }).join('|');" +
          " return { cot: String(cot.className).split(' ')[0] === 'cot', text: text, tools: (body.children || []).some(function (c) { return clsOf(c)[0] === 'fold'; }) }; })()",
        sandbox
      );
      toolOnlyReasoning = r.cot && r.tools && String(r.text).indexOf('工具前的想法') >= 0;
      if (!toolOnlyReasoning) loadErrors.push('tool-only 思维链检查：' + JSON.stringify(r));
    } catch (e) { loadErrors.push('tool-only 思维链检查失败：' + e.message); }
  }
  // **定稿只追加**：新增行不重建已渲染的轮；同一 reply 的后续行只重建最后那一轮。
  let incrementalAppend = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          " const s = { sid: 'inc', lines: [], live: [], fold: {}, scroll: {} };" +
          " state.sessions.set('inc', s); state.activeSid = 'inc';" +
          " const box = document.querySelector('#stream'); box.children.length = 0;" +
          " absorb(s, { type: 'transcript', lines: [{ id: 1, reply: 1, kind: 'msg', speaker: '甲', verb: 'say', line: '第一句' }] });" +
          " renderStream(true);" +
          " const done = box.children[0];" +
          " const loop = done.children[0] || { children: [] };" +
          " const body = loop.children[1] || { children: [] };" +
          " const first = body.children[0];" +
          " absorb(s, { type: 'transcript', lines: [{ id: 2, reply: 2, kind: 'msg', speaker: '甲', verb: 'say', line: '第二句' }] });" +
          " renderStream();" +
          " const kept = box.children[0] === done && done.children[0] === loop && body.children[0] === first;" +
          " absorb(s, { type: 'transcript', lines: [{ id: 3, reply: 3, kind: 'msg', speaker: '甲', verb: 'say', line: '第三句' }] });" +
          " renderStream();" +
          " const turns = body.children.filter(function (c) { return String(c.className).split(' ')[0] === 'turn'; });" +
          " return { kept: kept, count: turns.length, keptFirst: body.children[0] === first };" +
          "})()",
        sandbox
      );
      incrementalAppend = r.kept && r.count === 3;
      if (!incrementalAppend) loadErrors.push('增量渲染检查：' + JSON.stringify(r));
    } catch (e) { loadErrors.push('增量渲染检查失败：' + e.message); }
  }
  // **回合折叠的显隐**：末条是工具卡（中间产物）就整回合折进去；末条是助手正文就只留它。
  let loopFoldDom = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          " const s = { sid: 'lf', lines: [], live: [], fold: {}, scroll: {} };" +
          " state.sessions.set('lf', s); state.activeSid = 'lf';" +
          " const box = document.querySelector('#stream'); box.children.length = 0;" +
          " const findLoop = function (n) {" +
          "   for (const c of (n.children || [])) {" +
          "     if (String(c.className).split(' ')[0] === 'loop') return c;" +
          "     const f = findLoop(c); if (f) return f;" +
          "   } return null;" +
          " };" +
          " const shown = function (loop) {" +
          "   const body = (loop.children || [])[1] || { children: [] };" +
          "   /* 只数内容节点：流式容器、打字指示与浮标是这一回合的尾巴，不算折叠要收的东西。 */" +
          "   const tailCls = ['jump-bottom', 'stream-live', 'typing'];" +
          "   return (body.children || []).filter(function (c) {" +
          "     const cls = String(c.className).split(' ');" +
          "     return cls.indexOf('hidden') < 0 && tailCls.indexOf(cls[0]) < 0;" +
          "   }).length;" +
          " };" +
          " absorb(s, { type: 'transcript', lines: [" +
          "   { id: 1, reply: 1, kind: 'user', speaker: '用户', line: '做吧' }," +
          "   { id: 2, reply: 2, kind: 'msg', speaker: '甲', verb: 'say', line: '这就跑' }," +
          "   { id: 3, reply: 2, kind: 'tool', speaker: '甲', line: ''," +
          "     tool: { speaker: '甲', name: 'read', ok: true, args: '{}', output: 'ok' } }" +
          " ]});" +
          " renderStream(true);" +
          " const openShown = shown(findLoop(box));" +
          " s.fold = { 'L1:loop': false };" +
          " renderStream(true);" +
          " const l1 = findLoop(box);" +
          " const foldedShown = shown(l1);" +
          " const folded = String(l1.className).split(' ').indexOf('collapsed') >= 0;" +
          " absorb(s, { type: 'transcript', lines: [" +
          "   { id: 4, reply: 4, kind: 'user', speaker: '用户', line: '再改一处' }," +
          "   { id: 5, reply: 5, kind: 'msg', speaker: '甲', verb: 'say', line: '改好了' }" +
          " ]});" +
          " renderStream(true);" +
          " const loops = (function count(n) { let k = 0;" +
          "   for (const c of (n.children || [])) { if (String(c.className).split(' ')[0] === 'loop') k += 1; k += count(c); }" +
          "   return k; })(box);" +
          " const l2 = (function last(n, acc) { for (const c of (n.children || [])) {" +
          "   if (String(c.className).split(' ')[0] === 'loop') acc.push(c); last(c, acc); } return acc; })(box, []);" +
          " return { openShown: openShown, foldedShown: foldedShown, folded: folded, loops: loops," +
          "   newestShown: l2.length ? shown(l2[l2.length - 1]) : -1 };" +
          "})()",
        sandbox
      );
      loopFoldDom = r.openShown === 2 && r.folded && r.foldedShown === 0 && r.loops === 2 && r.newestShown === 2;
      if (!loopFoldDom) loadErrors.push('回合折叠检查：' + JSON.stringify(r));
    } catch (e) { loadErrors.push('回合折叠检查失败：' + e.message); }
  }
  // **双滚动**：全局唯一浮标仍在 #stream 末尾；展开回合的 .loop-body 是内层滚动区。
  // 滚动监听用 #stream 的 capture 委托（scroll 不冒泡；回合体不挂 scroll handler）。
  // 跟随 = 外层在底 && 最新回合内层在底；内层滚离底后新内容不把用户拉回；浮标同时滚外层与最新内层。
  let nestedScroll = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          " const s = { sid: 'ns', lines: [], live: [], fold: {}, scroll: {} };" +
          " state.sessions.set('ns', s); state.activeSid = 'ns';" +
          " const box = document.querySelector('#stream'); box.children.length = 0;" +
          " absorb(s, { type: 'transcript', lines: [" +
          "   { id: 1, reply: 1, kind: 'user', speaker: '用户', line: '开始' }," +
          "   { id: 2, reply: 2, kind: 'msg', speaker: '甲', verb: 'say', line: '第一回合回答' }," +
          "   { id: 3, reply: 3, kind: 'user', speaker: '用户', line: '再来' }," +
          "   { id: 4, reply: 4, kind: 'msg', speaker: '甲', verb: 'say', line: '第二回合回答' }" +
          " ]});" +
          " renderStream(true);" +
          " const cls = (n) => String(n.className || '').split(' ');" +
          " const all = []; (function walk(n) { for (const c of (n.children || [])) { all.push(c); walk(c); } })(box);" +
          " const jumps = all.filter((n) => cls(n).indexOf('jump-bottom') >= 0);" +
          " const bodies = all.filter((n) => cls(n).indexOf('loop-body') >= 0);" +
          " const jump = jumps[0];" +
          " const newest = bodies[bodies.length - 1];" +
          " box.scrollHeight = 1000; box.clientHeight = 400; box.scrollTop = 600;" +
          " newest.scrollHeight = 1000; newest.clientHeight = 300; newest.scrollTop = 700;" +
          " const onScroll = (box._h.scroll || [])[0];" +
          " if (onScroll) onScroll({ target: box });" +
          " const hiddenAtBottom = cls(jump).indexOf('hidden') >= 0 && cls(jump).indexOf('fresh') < 0;" +
          " newest.scrollTop = 100;" +
          " if (onScroll) onScroll({ target: newest });" +
          " const shownAway = cls(jump).indexOf('hidden') < 0 && cls(jump).indexOf('fresh') < 0;" +
          " const outerBefore = box.scrollTop, innerBefore = newest.scrollTop;" +
          " absorb(s, { type: 'transcript', lines: [{ id: 5, reply: 5, kind: 'msg', speaker: '甲', verb: 'say', line: '新消息' }] });" +
          " renderStream();" +
          " const keptAway = box.scrollTop === outerBefore && newest.scrollTop === innerBefore;" +
          " const fresh = cls(jump).indexOf('fresh') >= 0;" +
          " const click = (jump._h.click || [])[0];" +
          " if (click) click();" +
          " const jumped = box.scrollTop === box.scrollHeight && newest.scrollTop === newest.scrollHeight && cls(jump).indexOf('hidden') >= 0 && cls(jump).indexOf('fresh') < 0;" +
          " return { jumps: jumps.length, lastIsJump: box.children[box.children.length - 1] === jump," +
          "   loopBodyHandlers: bodies.filter((b) => b._h && b._h.scroll).length," +
          "   streamHandlers: (box._h.scroll || []).length, hiddenAtBottom: hiddenAtBottom," +
          "   shownAway: shownAway, keptAway: keptAway, fresh: fresh, jumped: jumped };" +
          "})()",
        sandbox
      );
      nestedScroll = r.jumps === 1 && r.lastIsJump && r.loopBodyHandlers === 0 && r.streamHandlers === 1
        && r.hiddenAtBottom && r.shownAway && r.keptAway && r.fresh && r.jumped;
      if (!nestedScroll) loadErrors.push('双滚动检查：' + JSON.stringify(r));
    } catch (e) { loadErrors.push('双滚动检查失败：' + e.message); }
  }
  // **双滚动重建恢复**：同会话整帧重建按回合 key 保存/恢复各 .loop-body.scrollTop，外层 scrollTop 同时恢复；
  // 跟随态的整帧重建则外层与最新回合内层一起贴底（实现见 stream.js 的 scrollToBottom）。
  let nestedRestore = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          " const s = { sid: 'rs', lines: [], live: [], fold: {}, scroll: {} };" +
          " state.sessions.set('rs', s); state.activeSid = 'rs';" +
          " const box = document.querySelector('#stream'); box.children.length = 0;" +
          " absorb(s, { type: 'transcript', lines: [" +
          "   { id: 1, reply: 1, kind: 'user', speaker: '用户', line: '开始' }," +
          "   { id: 2, reply: 2, kind: 'msg', speaker: '甲', verb: 'say', line: '第一回合回答' }," +
          "   { id: 3, reply: 3, kind: 'user', speaker: '用户', line: '再来' }," +
          "   { id: 4, reply: 4, kind: 'msg', speaker: '甲', verb: 'say', line: '第二回合回答' }" +
          " ]});" +
          " renderStream(true);" +
          " const cls = (n) => String(n.className || '').split(' ');" +
          " const bodiesOf = function () { const out = []; (function walk(n) { for (const c of (n.children || [])) { if (cls(c).indexOf('loop-body') >= 0) out.push(c); walk(c); } })(box); return out; };" +
          " const before = bodiesOf();" +
          " box.scrollHeight = 2000; box.clientHeight = 400; box.scrollTop = 100;" +
          " before[0].scrollHeight = 1000; before[0].clientHeight = 300; before[0].scrollTop = 120;" +
          " before[1].scrollHeight = 1000; before[1].clientHeight = 300; before[1].scrollTop = 40;" +
          " const onScroll = (box._h.scroll || [])[0]; if (onScroll) onScroll({ target: box });" +
          " renderStream(true);" +
          " const after = bodiesOf();" +
          " const outerRestored = box.scrollTop === 100;" +
          " const innerRestored = after.length === 2 && after[0] !== before[0] && after[0].scrollTop === 120 && after[1].scrollTop === 40;" +
          " return { outerRestored: outerRestored, innerRestored: innerRestored, stop: after[0] && after[0].scrollTop, stop2: after[1] && after[1].scrollTop };" +
          "})()",
        sandbox
      );
      nestedRestore = r.outerRestored && r.innerRestored;
      if (!nestedRestore) loadErrors.push('双滚动重建恢复检查：' + JSON.stringify(r));
    } catch (e) { loadErrors.push('双滚动重建恢复检查失败：' + e.message); }
  }

  // **乐观回显被权威行替换**：待定行没有 id，替换时必须整帧重建，不能留下旧节点。
  let pendingReplaced = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          " const s = { sid: 'pend', capabilities: ['versions'], lines: [], live: [], fold: {}, scroll: {} };" +
          " state.sessions.set('pend', s); state.activeSid = 'pend';" +
          " const box = document.querySelector('#stream'); box.children.length = 0;" +
          " s.lines.push({ cls: 'user', who: '用户', text: '乐观', pending: true });" +
          " renderStream(true);" +
          " absorb(s, { type: 'transcript', lines: [{ id: 1, reply: 1, kind: 'user', speaker: '用户', line: '乐观' }] });" +
          " renderStream();" +
          " const done = box.children[0] || { children: [] };" +
          " const all = []; (function walk(n) { for (const c of (n.children || [])) { all.push(c); walk(c); } })(done);" +
          " const rows = all.filter(function (n) { return String(n.className).split(' ').indexOf('user') >= 0; });" +
          " const act = all.some(function (n) { return String(n.className).indexOf('line-act') >= 0; });" +
          " return { rows: rows.length, act: act };" +
          "})()",
        sandbox
      );
      pendingReplaced = r.rows === 1;
      if (!pendingReplaced) loadErrors.push('乐观回显替换检查：' + JSON.stringify(r));
    } catch (e) { loadErrors.push('乐观回显替换检查失败：' + e.message); }
  }
  // **内容类系统提示是一等行**：kind=notice 的转录行有 id（重置快照靠它），界面按系统行画。
  let noticeRow = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          " const s = { sid: 'nt', lines: [], live: [], fold: {}, scroll: {} };" +
          " absorb(s, { type: 'transcript', lines: [{ id: 7, reply: 7, kind: 'notice', line: '[建组] a' }] });" +
          " const l = s.lines[0] || {};" +
          " return { id: l.id, cls: l.cls, text: l.text, n: s.lines.length };" +
          "})()",
        sandbox
      );
      noticeRow = r.n === 1 && r.id === 7 && String(r.cls).indexOf('sys') >= 0
        && String(r.cls).indexOf('notice') >= 0 && r.text === '[建组] a';
      if (!noticeRow) loadErrors.push('notice 行检查：' + JSON.stringify(r));
    } catch (e) { loadErrors.push('notice 行检查失败：' + e.message); }
  }
  // **弹层只在遮罩上按下并松开才关**：拖选跨出面板不关，点外面才关。
  let modalDismiss = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          " const root = document.querySelector('#modal-root');" +
          " root.children.length = 0; root.className = 'modal-root';" +
          " openModal('关闭判据', function () {});" +
          " const overlay = root.children[0];" +
          " const panel = overlay.children[0];" +
          " const down = (overlay._h.pointerdown || [])[0];" +
          " const click = (overlay._h.click || [])[0];" +
          " if (!down || !click) return { bound: false };" +
          " down({ target: panel }); click({ target: overlay });" +
          " const kept = root.className.indexOf('open') >= 0;" +
          " down({ target: overlay }); click({ target: overlay });" +
          " const closed = root.className.indexOf('open') < 0;" +
          " return { bound: true, kept: kept, closed: closed };" +
          "})()",
        sandbox
      );
      modalDismiss = r.bound && r.kept && r.closed;
      if (!modalDismiss) loadErrors.push('弹层关闭判据：' + JSON.stringify(r));
    } catch (e) { loadErrors.push('弹层关闭判据失败：' + e.message); }
  }
  // **改需求按钮**：没有能力位就根本不渲染（不是灰着）；会话工作时不可点。
  let taskButtonRule = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          "function st(can, busy) { return { sid: 'x', can_update_task: can, running: busy, running_known: true, sending: false, done: false, readonly: false, lines: [], live: [] }; }" +
          "syncSendButton(st(false, false)); const off = document.querySelector('#btn-update-task').className;" +
          "syncSendButton(st(true, false)); const on = document.querySelector('#btn-update-task').className;" +
          "syncSendButton(st(true, true)); const busyHidden = document.querySelector('#btn-update-task').disabled;" +
          "return { off: off, on: on, busyDisabled: busyHidden }; })()",
        sandbox
      );
      taskButtonRule = r.off.indexOf("hidden") >= 0 && r.on.indexOf("hidden") < 0 && r.busyDisabled === true;
      if (!taskButtonRule) loadErrors.push("改需求按钮规则：无权=" + r.off + "、有权=" + r.on + "、工作中 disabled=" + r.busyDisabled);
    } catch (e) { loadErrors.push("改需求按钮检查失败：" + e.message); }
  }
  // **裁决卡**：按后端给的消息与选项渲染（信封 / 标题 / 正文 / 详情 + 每个选项一个按钮），
  // 点一个选项就把它的 **id** 发回去——前端不认识业务含义，也不按 kind 猜按钮。
  let decisionCardRule = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          "const s = { sid: 'd', lines: [], live: [], sending: false, done: false, readonly: false, fold: {}, scroll: {}," +
          "  pending: { type: 'decision_card', gate: 'plan_review', id: 'd1'," +
          "    envelope: { role: 'core', name: '核心' }," +
          "    message: { title: '开工？', body: '方案已备好', detail: '建议先做 A' }," +
          "    options: [{ id: 'plan_start', label: '开工' }, { id: 'plan_say', label: '先说一句' }]," +
          "    waiting: [{ envelope: { role: 'member', name: '甲' }, title: '甲 在等你回话' }] } };" +
          "renderGate(s); const g = document.querySelector('#gate');" +
          "const card = g.children[0] || { children: [] };" +
          "const cls = card.children.map(function (c) { return c.className; });" +
          "const row = card.children.filter(function (c) { return c.className === 'btns'; })[0] || { children: [] };" +
          "const q = card.children.filter(function (c) { return c.className === 'queue'; })[0] || { textContent: '' };" +
          "return { hasInput: cls.indexOf('decision-input') >= 0, who: cls.indexOf('who') >= 0," +
          "  queue: q.textContent," +
          "  labels: Array.prototype.map.call(row.children, function (b) { return b.textContent; }) }; })()",
        sandbox
      );
      // 队列可见：队首之后还在等的那几张如实显示（"谁在等、前面还排着几条"）。
      const queueShown = /排着 1 张/.test(r.queue) && /甲/.test(r.queue);
      decisionCardRule =
        r.hasInput && r.who && queueShown &&
        r.labels.length === 2 && r.labels[0] === '开工' && r.labels[1] === '先说一句';
      if (!decisionCardRule) {
        loadErrors.push("裁决卡检查：输入框=" + r.hasInput + "、信封=" + r.who + "、队列=" + r.queue + "、选项=" + r.labels);
      }
    } catch (e) { loadErrors.push("裁决卡检查失败：" + e.message); }
  }
  // **只有正在传的那一块带光标**：一轮开始后，前一块不再像"还在流式"（否则看着像已落盘还在流）。
  let onlyLastStreams = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          "const s = { sid: 'lv', lines: [], live: [], sending: true, done: false, readonly: false, fold: {}, scroll: {} };" +
          "state.sessions.set('lv', s); state.activeSid = 'lv';" +
          "absorb(s, { type: 'delta', kind: 'start', speaker: 'a', text: '' });" +
          "absorb(s, { type: 'delta', kind: 'text', speaker: 'a', text: '第一轮' });" +
          "absorb(s, { type: 'delta', kind: 'start', speaker: 'a', text: '' });" +
          "absorb(s, { type: 'delta', kind: 'text', speaker: 'a', text: '第二轮' });" +
          "renderStream(true);" +
          "return { n: s.live.length, first: s.live[0]._node.className, last: s.live[s.live.length - 1]._node.className }; })()",
        sandbox
      );
      onlyLastStreams = r.n === 2 && r.first.indexOf("streaming") < 0 && r.last.indexOf("streaming") >= 0;
      if (!onlyLastStreams) loadErrors.push("流式光标检查：块数=" + r.n + "、首块=" + r.first + "、末块=" + r.last);
    } catch (e) { loadErrors.push("流式光标检查失败：" + e.message); }
  }
  // **流式 Markdown**：第二片到达时仍要走块级 Markdown 路径，不能退回 textContent。
  // 流式正文按块落到 .md 的子节点里（尾块就地重填），所以看首块的 innerHTML，而不是 .md 自身的 innerHTML。
  let liveMarkdown = false;
  if (!loadErrors.length) {
    try {
      sandbox.createBlockStream = () => ({ update: (t) => ({ blocks: [], tail: { tag: 'b', html: String(t) } }) });
      const r = vm.runInNewContext(
        "(function () {" +
          "const s = { sid: 'mdl', lines: [], live: [], sending: true, done: false, readonly: false, fold: {}, scroll: {} };" +
          "state.sessions.set('mdl', s); state.activeSid = 'mdl';" +
          "absorb(s, { type: 'delta', kind: 'start', speaker: 'a', text: '' });" +
          "absorb(s, { type: 'delta', kind: 'text', speaker: 'a', text: '**甲**' });" +
          "renderStream(true);" +
          "absorb(s, { type: 'delta', kind: 'text', speaker: 'a', text: '乙' });" +
          "renderStream();" +
          "const box = document.querySelector('#stream');" +
          "let md = null; (function walk(n) { for (const c of (n.children || [])) { if (String(c.className).indexOf('md') >= 0) md = md || c; walk(c); } })(box);" +
          "return { html: md && md.children[0] && md.children[0].innerHTML, text: md && md.textContent }; })()",
        sandbox
      );
      liveMarkdown = !!r && r.html === '**甲**乙' && r.text === '';
      if (!liveMarkdown) loadErrors.push("流式 Markdown 检查：" + JSON.stringify(r));
    } catch (e) { loadErrors.push("流式 Markdown 检查失败：" + e.message); }
    finally { delete sandbox.createBlockStream; }
  }
  // **运行态归一**：事件是唯一真相，/api/state 的 running 只是**对账副本**。
  //  ① 有实时知识的会话：快照说在跑也不能覆盖（收尾事件到了就是收尾）；
  //  ② 没有实时知识的会话：快照补齐（刚刷新页面照样显示"正在工作"），快照说没跑就清掉本地遗留；
  //  ③ 本页发出的命令在途 = 忙（本地事实，与服务端运行态是两回事）。
  let runningRules = false;
  if (!loadErrors.length) {
    try {
      stateStub.sessions = [
        { sid: 'rec', running: true },
        { sid: 'fresh', running: true },
        { sid: 'stale', running: false },
        { sid: 'par--kid', running: true },
        { sid: 'par--kid2', running: true },
      ];
      const r = await vm.runInNewContext(
        "(function () {" +
          " const rec = { sid: 'rec', lines: [], live: [], running: false, running_known: true, sending: false };" +
          " const fresh = { sid: 'fresh', lines: [], live: [], running: false, running_known: false, sending: false };" +
          " const stale = { sid: 'stale', lines: [], live: [], running: true, working: '甲', running_known: false, sending: false };" +
          " const mine = { sid: 'mine', lines: [], live: [], running: false, running_known: true, sending: true };" +
          // 主会话自己收尾了，但它有子会话在跑（成员回合 / 节点都跑在子会话里）：照样算忙。
          " const childLive = { sid: 'kid2', lines: [], live: [], running: false, running_known: true, sending: false };" +
          " const parent = { sid: 'par', lines: [], live: [], running: false, running_known: true, sending: false };" +
          " state.sessions.set('rec', rec); state.sessions.set('fresh', fresh);" +
          " state.sessions.set('stale', stale); state.sessions.set('mine', mine);" +
          " state.sessions.set('kid2', childLive); state.sessions.set('par', parent); state.activeSid = null;" +
          // 快照里有两条子会话记录：一条没开标签页（只有快照说得清）、一条开着（它的实时知识说"没跑"）。
          " state.sessions.get('kid2').sid = 'par--kid2';" +
          " return refreshState().then(function () {" +
          "   return { rec: { run: rec.running, busy: isBusy(rec) }, fresh: { run: fresh.running, busy: isBusy(fresh) }," +
          "            stale: { run: stale.running, who: stale.working, busy: isBusy(stale) }, mine: isBusy(mine)," +
          "            parent: isBusy(parent) };" +
          " }); })()",
        sandbox
      );
      runningRules = r.rec.run === false && r.rec.busy === false
        && r.fresh.run === true && r.fresh.busy === true
        && r.stale.run === false && r.stale.who === null && r.stale.busy === false
        && r.mine === true
        && r.parent === true;   // 子会话在跑 → 主会话也忙（停止按钮）
      if (!runningRules) loadErrors.push("运行态归一：有实时知识 rec=" + JSON.stringify(r.rec) + "、无知识 fresh=" + JSON.stringify(r.fresh) + "、遗留 stale=" + JSON.stringify(r.stale) + "、在途=" + r.mine + "、子会话在跑=" + r.parent);
    } catch (e) { loadErrors.push("运行态归一检查失败：" + e.message); }
    stateStub.sessions = [];
  }
  // **@ 菜单每次打开都重拉**：会外删掉的文件不该还列着（不跨打开缓存）。
  let atMenuRefetches = false;
  if (!loadErrors.length) {
    try {
      const r = await vm.runInNewContext(
        "(async function () {" +
          " const s = { sid: 'at-w', agent: 'single', lines: [], live: [], pending: null, sending: false," +
          "   running: false, running_known: true, done: false, readonly: false, fold: {}, scroll: {} };" +
          " state.sessions.set('at-w', s); state.activeSid = 'at-w';" +
          " const i = document.querySelector('#input');" +
          " i.value = '@'; await atOnInput(); const first = atState.items.length;" +
          " i.value = '@'; await atOnInput(); const second = atState.items.length;" +
          " return { first: first, second: second };" +
          "})()",
        sandbox
      );
      atMenuRefetches = (filesBySid.get('at-w') || 0) === 2 && r.first === 1 && r.second === 0;
      if (!atMenuRefetches) {
        loadErrors.push("@ 菜单重拉检查：" + JSON.stringify(r) + " hits=" + (filesBySid.get('at-w') || 0));
      }
    } catch (e) { loadErrors.push("@ 菜单重拉检查失败：" + e.message); }
  }
  // **输入框 `/` 命令菜单**：整段是 `/compact` 时弹出；选中项就是这条命令。
  let slashMenu = false;
  if (!loadErrors.length) {
    try {
      const r = await vm.runInNewContext(
        "(async function () {" +
          " const s = { sid: 'cmd-w', agent: 'single', lines: [], live: [], pending: null, sending: false," +
          "   running: false, running_known: true, done: false, readonly: false, fold: {}, scroll: {} };" +
          " state.sessions.set('cmd-w', s); state.activeSid = 'cmd-w';" +
          " const i = document.querySelector('#input'); i.value = '/compact'; i.selectionStart = 8;" +
          " const opened = cmdSync();" +
          " const out = { opened: opened, n: atState.items.length, insert: atState.items[0] && atState.items[0].insert };" +
          " atClose(); return out;" +
          "})()",
        sandbox
      );
      slashMenu = r.opened === true && r.n === 1 && r.insert === "/compact";
      if (!slashMenu) loadErrors.push("`/` 菜单检查：" + JSON.stringify(r));
    } catch (e) { loadErrors.push("`/` 菜单检查失败：" + e.message); }
  }
  // **向导的第三人形态**：形态选择里必须真有「代理」，且它的说明说清了"没有名单 + 全权 + 停止即全停"。
  let wizardProxy = false;
  let wizardGuest = false;
  let wizardBlocked = false;
  let wizardTierRefusal = false;
  let wizardHelp = false;
  if (!loadErrors.length) {
    try {
      await vm.runInNewContext("openWizard(state.workspaces[0])", sandbox);
      const root = els.get("#modal-root");
      const all = [];
      (function walk(n) { for (const c of (n.children || [])) { all.push(c); walk(c); } })(root);
      const texts = all.map((n) => String(n.textContent || "")).join("|");
      // 说明不再铺在字段下：普通说明只在标签前帮助图标里；多子项列出跨策略各自的说明。
      const fieldHelpBtn = (label) => {
        const lab = all.find((n) => String(n.className) === "wf-label"
          && (n.children || []).some((c) => String(c.className) === "wf-label-text" && String(c.textContent) === label));
        return lab && (lab.children || []).find((c) => String(c.className) === "help-btn");
      };
      const openHelpText = (btn) => {
        if (!btn || !btn._h || !btn._h.click) return "";
        btn._h.click[0]({ preventDefault() {}, stopPropagation() {} });
        let out = "";
        (function walk(n) { for (const c of (n.children || [])) { out += "|" + String(c.textContent || ""); walk(c); } })(els.get("#menu-root"));
        sandbox.ui.closePopover();
        return out;
      };
      const envHelp = openHelpText(fieldHelpBtn("执行环境"));
      const treeHelp = openHelpText(fieldHelpBtn("工作树"));
      wizardHelp = texts.indexOf("执行环境决定会话在哪里跑") < 0
        && texts.indexOf("这条会话是否使用独立工作树") < 0
        && texts.indexOf("标准工作 agent（默认）。") < 0
        && envHelp.indexOf("执行环境决定会话在哪里跑") >= 0
        && envHelp.indexOf("直接在本机跑最省事") >= 0
        && envHelp.indexOf("本机：直接在本机跑（不套客机）") >= 0
        && envHelp.indexOf("本机围栏的完整说明。") >= 0
        && envHelp.indexOf("客机：在虚拟机里跑（镜像与运行包按 guest 走）") >= 0
        && envHelp.indexOf("客机的完整说明。") >= 0
        && treeHelp.indexOf("这条会话是否使用独立工作树") >= 0
        && treeHelp.indexOf("独立工作树需要带文件围栏的执行环境") >= 0;
      if (!wizardHelp) loadErrors.push("向导字段帮助检查：说明应只在帮助图标里且列出逐项说明");
      const agentLabels = all.filter((n) => String(n.className) === "wf-label"
        && (n.children || []).some((c) => String(c.className) === "wf-label-text" && String(c.textContent) === "agent"));
      const legacyType = all.find((n) => (n.children || []).some((o) => o.value === "__inline__"));
      if (agentLabels.length !== 1 || legacyType) {
        loadErrors.push("向导 agent 选择区检查：只应有一份 agent 字段，不再有独立的类型下拉");
      }
      const isBtn = (n) => n.tag === "button" || n.tagName === "BUTTON";
      const collect = () => {
        const out = [];
        (function walk(n) { for (const c of (n.children || [])) { out.push(c); walk(c); } })(root);
        return out;
      };
      // 只有一个 agent 选择区：从登记处选择器里应能找到内置 proxy（人设来自预设，不写死在界面）。
      const regBtn = all.find((n) => isBtn(n) && n.textContent === "从登记处加入");
      if (regBtn) {
        regBtn.onclick();
        const pickerAll = collect();
        const pickerTexts = pickerAll.map((n) => String(n.textContent || "")).join("|");
        wizardProxy = pickerTexts.indexOf("proxy") >= 0 && pickerTexts.indexOf("核心代理") >= 0;
        const closePicker = pickerAll.find((n) => isBtn(n) && n.textContent === "关闭");
        if (closePicker) closePicker.onclick();
      }
      if (!wizardProxy) loadErrors.push("向导代理检查：登记处选择器里没有 proxy 或代理说明");
      // 没有登记任何模型：创建按钮必须禁用，并说清先去登记（后端也会拒绝）。
      const createBtn = all.find((n) => (n.tag === "button" || n.tagName === "BUTTON") && n.textContent === "创建并开始");
      wizardBlocked = !!createBtn && createBtn.disabled === true &&
        texts.indexOf("未登记任何模型") >= 0;
      if (!wizardBlocked) loadErrors.push("向导无模型检查：创建按钮没有禁用或缺少提示");
      // 换到第二个策略：它的参数（虚拟根）按后端给的取值域画下拉；选中值后按 guest 表如实说装机事实，
      // 并按所选模块预判"可能要缺什么"——全程不出现策略名判断。
      const now = [];
      (function walk(n) { for (const c of (n.children || [])) { now.push(c); walk(c); } })(root);
      const radios = now.filter((n) => n.type === "radio" && n.name === "wf-sandbox");
      const vmRadio = radios[1];
      if (!vmRadio) {
        loadErrors.push("向导执行环境检查：没有找到第二个策略的 radio");
      } else {
        vmRadio.checked = true;
        (vmRadio._h.change || []).forEach((f) => f());
        // 新的模块选择在 agent 弹层里：+ 新建临时 agent → + 添加模块 → 勾选 → 确定 → 加入本次。
        const find = (pred) => {
          const out = [];
          (function walk(n) { for (const c of (n.children || [])) { out.push(c); walk(c); } })(root);
          return out.find(pred);
        };
        const isBtn = (n) => n.tag === "button" || n.tagName === "BUTTON";
        const addAgent = find((n) => isBtn(n) && n.textContent === "+ 新建临时 agent");
        if (!addAgent) {
          loadErrors.push("向导虚拟根检查：没有找到「+ 新建临时 agent」");
        } else {
          addAgent.onclick();
          const addMod = find((n) => isBtn(n) && n.textContent === "+ 添加模块");
          if (!addMod) {
            loadErrors.push("向导虚拟根检查：没有找到「+ 添加模块」");
          } else {
            addMod.onclick();
            const idNode = find((n) => String(n.className) === "mod-tile-id" && String(n.textContent) === "research");
            let tile = idNode;
            while (tile && String(tile.className).split(" ").indexOf("mod-tile") < 0) tile = tile.parentNode;
            if (!tile) {
              loadErrors.push("向导虚拟根检查：模块选择器里没有 research 卡片");
            } else {
              tile.onclick();
              const ok = find((n) => isBtn(n) && n.textContent === "确定");
              if (!ok) loadErrors.push("向导虚拟根检查：模块选择器没有「确定」");
              else ok.onclick();
              const join = find((n) => isBtn(n) && n.textContent === "加入本次（临时）");
              if (!join) loadErrors.push("向导虚拟根检查：agent 弹层没有「加入本次（临时）」");
              else join.onclick();
            }
          }
          // 参数下拉的候选来自 tiers.guests 解析出的取值域（这里有 debian）。
          const guestSel = find((n) => n.tag === "select" && (n.children || []).some((o) => String(o.value) === "debian"));
          if (guestSel) {
            guestSel.value = "debian";
            (guestSel._h.change || []).forEach((f) => f());
          }
          const all2 = [];
          (function walk(n) { for (const c of (n.children || [])) { all2.push(c); walk(c); } })(root);
          const t2 = all2.map((n) => String(n.textContent || "")).join("|");
          const gapCard = all2.find((n) => String(n.className || "").indexOf("callout-warn") >= 0);
          wizardGuest = !!guestSel
            && t2.indexOf("已装齐") >= 0
            && t2.indexOf("自带运行能力：python") >= 0
            && t2.indexOf("可能缺少运行能力") >= 0
            && t2.indexOf("需要 ruby") >= 0
            && !!gapCard;
          if (!wizardGuest) loadErrors.push("向导执行环境检查：" + t2.slice(0, 900));
        }
      }
    } catch (e) { loadErrors.push("向导代理形态检查失败：" + e.message); }
  }
  // **被禁用的执行环境必须给出拒因**：availability=false 可以是外部根 / 独立工作树的冲突，不一定有条 unmet needs。
  // 这些后端 refusal 必须在向导里说清；切换独立工作树后，选项可用性与拒因也要立刻重画。
  if (!loadErrors.length) {
    try {
      tiersStub = (url) => {
        const wt = /[?&]worktree=1/.test(url);
        return {
          tiers: {
            policies: [
              { decl: { id: "host", name: "本机围栏", hint: "跑在本机", capabilities: ["fenced", "net_off", "net_public"], params: null },
                needs: [{ id: "fs", label: "文件系统围栏", detail: "本机可用", met: true, fix: { summary: "" } }],
                available: false, refusal: "共享区在外部目录，不能这样授", fixable: false },
              { decl: { id: "none", name: "无沙箱", hint: "不套围栏", capabilities: [], params: null },
                needs: [], available: !wt,
                refusal: wt ? "独立工作树需要带文件围栏的执行环境，请取消独立工作树" : "", fixable: false },
              { decl: { id: "vm", name: "客机", hint: "跑在虚拟机", capabilities: ["fenced", "net_off", "net_public", "vm_guest"],
                  params: { guest: { type: "string", required: true, desc: "虚拟根名", values: ["debian"] } } },
                needs: [], available: true, refusal: "", fixable: true },
            ],
            guests: [{ guest: "debian", label: "debian", os: "linux", arch: "amd64", ready: true, missing: [], runtimes: [] }],
            capabilities: {},
          },
        };
      };
      await vm.runInNewContext("ui.closeModal(); openWizard(state.workspaces[0])", sandbox);
      const collect = () => {
        const out = [];
        (function walk(n) { for (const c of (n.children || [])) { out.push(c); walk(c); } })(els.get("#modal-root"));
        return out;
      };
      const pickWt = (all) => {
        for (const n of all) {
          if (String(n.textContent) === "独立工作树" && String(n.className) === "chk-label") {
            let p = n.parentNode; while (p && String(p.className) !== "chk") p = p.parentNode;
            if (p) return p.children[0];
          }
        }
        return null;
      };
      let all = collect();
      let text = all.map((n) => String(n.textContent || "")).join("|");
      const refusalCard = all.some((n) => String(n.className || "").indexOf("callout-warn") >= 0);
      const first = refusalCard && text.indexOf("「本机围栏」现在不能选：共享区在外部目录") >= 0
        && text.indexOf("「无沙箱」现在不能选：独立工作树需要带文件围栏的执行环境，请取消独立工作树") >= 0
        && all.filter((n) => n.type === "radio" && n.name === "wf-sandbox").map((n) => n.disabled).join(",") === "true,true,false";
      let unlocked = false, relocked = false;
      let wtBox = pickWt(all);
      if (wtBox) {
        wtBox.checked = false; (wtBox._h.change || []).forEach((f) => f());
        await new Promise((r) => setTimeout(r, 20));
        all = collect(); text = all.map((n) => String(n.textContent || "")).join("|");
        const rs = all.filter((n) => n.type === "radio" && n.name === "wf-sandbox");
        unlocked = rs.length === 3 && rs[1].disabled === false
          && text.indexOf("不能选：独立工作树需要带文件围栏的执行环境") < 0
          && text.indexOf("「本机围栏」现在不能选：共享区在外部目录") >= 0;
        rs[1].checked = true; (rs[1]._h.change || []).forEach((f) => f());
        all = collect(); text = all.map((n) => String(n.textContent || "")).join("|");
        unlocked = unlocked && all.filter((n) => n.type === "radio" && n.name === "wf-sandbox")[1].checked === true;
        wtBox = pickWt(all);
        if (wtBox) {
          wtBox.checked = true; (wtBox._h.change || []).forEach((f) => f());
          await new Promise((r) => setTimeout(r, 20));
          all = collect(); text = all.map((n) => String(n.textContent || "")).join("|");
          const back = all.filter((n) => n.type === "radio" && n.name === "wf-sandbox");
          relocked = back.length === 3 && back[0].disabled && back[1].disabled && back[2].checked
            && text.indexOf("「无沙箱」现在不能选：独立工作树需要带文件围栏的执行环境，请取消独立工作树") >= 0;
        }
      }
      wizardTierRefusal = first && unlocked && relocked;
      if (!wizardTierRefusal) loadErrors.push("向导执行环境拒因检查：" + JSON.stringify({ first, unlocked, relocked, text: text.slice(0, 900) }));
    } catch (e) { loadErrors.push("向导执行环境拒因检查失败：" + e.message); }
    finally { tiersStub = null; try { await vm.runInNewContext("ui.closeModal()", sandbox); } catch (e) {} }
  }
  // **会话级说明**：代理身份与"已停止 / 已归档"都要说清（转录最上方一行，不冒充任何一方的发言）。
  let sessionNoteRule = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () { const b = sessionNote({ run: 'stopped' });" +
          " const c = sessionNote({ run: 'archived' });" +
          " const d = sessionNote({ run: 'active' });" +
          " return { bText: b && b.textContent, cText: c && c.textContent, d: d }; })()",
        sandbox
      );
      sessionNoteRule = String(r.bText).indexOf("已停止") >= 0 && String(r.cText).indexOf("已归档") >= 0
        && r.d === null;
      if (!sessionNoteRule) loadErrors.push("会话级说明检查：" + JSON.stringify(r));
    } catch (e) { loadErrors.push("会话级说明检查失败：" + e.message); }
  }
  // **侧栏的运行态**：停止 / 归档要一眼可辨（持久事实，不是"这一刻在不在跑"）；
  // 归档会话从主树收起，单独一段、按主会话名归类。
  let historyRunTag = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          " state.sessions.set('a', { sid: 'a', running: true, running_known: true });" +
          " state.history = [" +
          "   { name: 'p', agent: 'proxy', ts: 1, done: false, run: 'stopped', sandbox: { policy: 'host' }, parent: null }," +
          "   { name: 'c', agent: 'single', ts: 2, done: false, run: 'archived', sandbox: { policy: 'host' }, parent: 'p' }," +
          "   { name: 'a', agent: 'single', ts: 3, done: false, run: 'active', sandbox: { policy: 'host' }, parent: null }];" +
          " const collect = () => {" +
          "   const all = []; const walk = (n) => { for (const c of (n.children || [])) { all.push(c); walk(c); } };" +
          "   walk(document.querySelector('#workspace-list')); return all; };" +
          " const dots = () => collect().map(function (el) {" +
          "   return (el.children || []).map(function (x) { return String(x.className || ''); })" +
          "     .filter(function (c) { return c.indexOf('hdot') === 0; }).join(','); });" +
          " const tags = () => collect().map(function (el) {" +
          "   return (el.children || []).map(function (x) { return String(x.textContent); }).join('|'); });" +
          " state.treeOpen.add('p'); state.wsMode = 'active'; renderHistory();" +
          " const activeDots = dots(), activeTags = tags();" +
          " state.wsMode = 'archived'; renderHistory();" +
          " const archDots = dots(), archTags = tags();" +
          " const archAll = collect().map((n) => String(n.textContent));" +
          " return { activeDots, activeTags, archDots, archTags, archAll }; })()",
        sandbox
      );
      const act = JSON.stringify(r.activeDots);
      const arch = JSON.stringify(r.archDots);
      // 状态改由行首的灯表达：停止 / 在跑各一颗，文字里不再重复；归档档按主会话名归类。
      const tags = JSON.stringify(r.activeTags);
      const archText = JSON.stringify(r.archTags);
      const archAll = JSON.stringify(r.archAll);
      historyRunTag = act.indexOf("hdot stop") >= 0 && act.indexOf("hdot run") >= 0
        && act.indexOf("hdot archived") < 0 && tags.indexOf("进行中") < 0
        && arch.indexOf("hdot archived") >= 0 && archAll.indexOf("主会话：p") >= 0;
      if (!historyRunTag) loadErrors.push("侧栏运行态检查：" + act + " / " + arch + " / 归档档：" + archText + archAll);
    } catch (e) { loadErrors.push("侧栏运行态检查失败：" + e.message); }
  }
  // **工作区行就是折叠开关**：整行点一下就收起，重画不把用户刚收起的那行抢回展开态；
  // 行里只给工作区名字（不再夹策略名与"几棵树"这类统计）。
  let workspaceFold = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          " state.sessions = new Map(); state.views = new Map();" +
          " state.workspaces = [{ id: 'w1', name: '工作区甲', policy: 'plain', policy_label: '无版本控制', trees: ['p'] }];" +
          " state.history = [{ name: 'p', agent: 'single', ts: 1, done: false, run: 'active', sandbox: { policy: 'none' }, parent: null, workspace: 'w1' }];" +
          " state.activeSid = 'p'; state.wsMode = 'active'; state.wsClosed = new Set(); state.autoOpenWsFor = undefined;" +
          " renderHistory();" +
          " const box = document.querySelector('#workspace-list');" +
          " const row = box.children[0];" +
          " const name = (row.children || []).filter(function (c) { return String(c.className) === 'ws-name'; })[0];" +
          " const flat = (row.children || []).map(function (c) { return String(c.textContent); }).join('|');" +
          " const openKids = box.children.length;" +
          " row.onclick();" +                    // 点整行 = 收起
          " renderHistory();" +                    // 重画一次（活跃会话没变）
          " const afterFold = box.children.length;" +
          " const closedCls = String(box.children[0].className).indexOf('closed') >= 0;" +
          " box.children[0].onclick();" +          // 再点一次 = 展开
          " const afterOpen = box.children.length;" +
          " state.workspaces = []; state.history = []; state.activeSid = null; state.wsClosed = new Set();" +
          " return { name: name && name.textContent, flat, openKids, afterFold, closedCls, afterOpen }; })()",
        sandbox
      );
      workspaceFold = r.name === '工作区甲' && r.flat.indexOf('棵树') < 0
        && r.openKids === 2 && r.afterFold === 1 && r.closedCls && r.afterOpen === 2;
      if (!workspaceFold) loadErrors.push("工作区折叠检查：" + JSON.stringify(r));
    } catch (e) { loadErrors.push("工作区折叠检查失败：" + e.message); }
  }
  // 围栏横幅：本机缺文件系统 / 网络围栏时显示；都可用时隐藏。
  let fenceBanner = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          " const box = document.querySelector('#fence-banner');" +
          " const cardText = function (n) { let t = String(n.textContent || ''); for (const c of (n.children || [])) t += '|' + cardText(c); return t; };" +
          " state.fence = { fs: false, net: true, note: '未授权写目录 ACL' };" +
          " renderFenceBanner();" +
          " const card = box.children[0];" +
          " const missing = { cls: box.className, cardCls: card && card.className, text: card ? cardText(card) : '' };" +
          " state.fence = { fs: true, net: true };" +
          " renderFenceBanner();" +
          " const normal = { cls: box.className, count: box.children.length };" +
          " return { missing: missing, normal: normal }; })()",
        sandbox
      );
      fenceBanner =
        r.missing.cls.indexOf("hidden") < 0 &&
        r.missing.cardCls.indexOf("callout-warn") >= 0 &&
        r.missing.cardCls.indexOf("callout-banner") >= 0 &&
        r.missing.text.indexOf("文件系统围栏") >= 0 &&
        r.normal.cls.indexOf("hidden") >= 0 && r.normal.count === 0;
      if (!fenceBanner) loadErrors.push("围栏横幅检查：" + JSON.stringify(r));
    } catch (e) {
      loadErrors.push("围栏横幅检查失败：" + e.message);
    }
  }
  // **流程视图**：任务链节点一次列全、按状态上色、可展开收起；节点不再进转录。
  let flowView = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          " const s = { sid: 'fl', lines: [], live: [], fold: {}, scroll: {} };" +
          " state.sessions.set('fl', s); state.activeSid = 'fl';" +
          " absorb(s, { type: 'plan_review', plan: '方案', chain: { nodes: [" +
          "   { id: 'n1-1', title: '做 X', assignee: '甲', status: 'pending', sub_session: 'fl--a' }," +
          "   { id: 'n1-2', title: '做 Y', assignee: '乙', status: 'pending' } ] } });" +
          " absorb(s, { type: 'node_started', node: 'n1-1', sid: 'fl--a', assignee: '甲' });" +
          " absorb(s, { type: 'report', id: 'n1-1', rework: 0, text: '做完了' });" +
          " const box = document.querySelector('#flow');" +
          " const rows = function () {" +
          "   const out = []; (function walk(n) { for (const c of (n.children || [])) {" +
          "     if (String(c.className).split(' ')[0] === 'flow-node') out.push(c); walk(c); } })(box);" +
          "   return out;" +
          " };" +
          " renderFlow(s);" +
          " const first = rows();" +
          " const classes = first.map(function (x) { return String(x.className); });" +
          " const texts = first.map(function (x) { return x.children.map(function (c) { return String(c.textContent); }).join('|'); });" +
          " const lines = s.lines.length;" +
          " box.children[0].onclick();" +
          " const closed = { cls: String(box.className), rows: rows().length };" +
          " renderFlow({ sid: 'none' });" +
          " const empty = String(box.className);" +
          " return { rows: first.length, classes: classes, texts: texts, lines: lines, closed: closed, empty: empty };" +
          "})()",
        sandbox
      );
      flowView = r.rows === 2
        && r.classes[0].indexOf('done') >= 0 && r.classes[0].indexOf('link') >= 0
        && r.classes[1].indexOf('pending') >= 0 && r.classes[1].indexOf('link') < 0
        && r.texts[0].indexOf('做 X') >= 0 && r.texts[0].indexOf('完成') >= 0
        && r.lines === 0
        && r.closed.cls.indexOf('closed') >= 0 && r.closed.rows === 0
        && r.empty === 'flow hidden';
      if (!flowView) loadErrors.push('流程视图检查：' + JSON.stringify(r));
    } catch (e) { loadErrors.push('流程视图检查失败：' + e.message); }
  }
  // **切会话要重画流程视图**：flow 是整页的一部分，只换转录会把上一个会话的链留在状态栏上方。
  let flowSwitch = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          " const fa = { sid: 'fa', title: 'fa', lines: [], live: [], fold: {}, scroll: {} };" +
          " const fb = { sid: 'fb', title: 'fb', lines: [], live: [], fold: {}, scroll: {} };" +
          " state.sessions.set('fa', fa); state.sessions.set('fb', fb);" +
          " absorb(fa, { type: 'plan_review', plan: '方案', chain: { nodes: [" +
          "   { id: 'n1-1', title: '做 Z', assignee: '甲', status: 'pending' } ] } });" +
          " const box = document.querySelector('#flow');" +
          " const rows = function () { let n = 0; (function walk(x) { for (const c of (x.children || [])) {" +
          "   if (String(c.className).split(' ')[0] === 'flow-node') n++; walk(c); } })(box); return n; };" +
          " setActive('fa');" +
          " const onA = { cls: String(box.className), rows: rows() };" +
          " setActive('fb');" +
          " const onB = String(box.className);" +
          " setActive('fa');" +
          " const back = { cls: String(box.className), rows: rows() };" +
          " return { onA: onA, onB: onB, back: back };" +
          "})()",
        sandbox
      );
      flowSwitch = r.onA.cls.indexOf('hidden') < 0 && r.onA.rows === 1
        && r.onB === 'flow hidden'
        && r.back.cls.indexOf('hidden') < 0 && r.back.rows === 1;
      if (!flowSwitch) loadErrors.push('流程视图随会话切换：' + JSON.stringify(r));
    } catch (e) { loadErrors.push('流程视图切换检查失败：' + e.message); }
  }
  // **标签梯级**：根 / 子 / 子子三行，按活跃路径展开。
  let tabLadder = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          " state.history = [" +
          "  { name: 'r', parent: null, agent: 'collab', flows: true, run: 'active' }," +
          "  { name: 'r--a', parent: 'r', agent: 'single', run: 'active' }," +
          "  { name: 'r--a--n', parent: 'r--a', agent: 'single', run: 'active' }];" +
          " state.sessions.clear(); state.nodeBySid.clear();" +
          " state.sessions.set('r', { sid: 'r', title: 'r', parent: null, lines: [], live: [], fold: {}, scroll: {} });" +
          " state.sessions.set('r--a', { sid: 'r--a', title: 'r--a', parent: 'r', lines: [], live: [], fold: {}, scroll: {} });" +
          " state.sessions.set('r--a--n', { sid: 'r--a--n', title: 'r--a--n', parent: 'r--a', lines: [], live: [], fold: {}, scroll: {} });" +
          " state.activeSid = 'r--a--n'; renderTabs();" +
          " const rows = document.querySelector('#tabs').children;" +
          " const labels = []; for (const row of rows) for (const tab of row.children) labels.push(String(tab.children[0].textContent));" +
          " return { rows: rows.length, labels: labels };" +
          "})()",
        sandbox
      );
      tabLadder = r.rows === 3 && JSON.stringify(r.labels) === JSON.stringify(['r', 'a', 'n']);
      if (!tabLadder) loadErrors.push('标签梯级检查：' + JSON.stringify(r));
    } catch (e) { loadErrors.push('标签梯级检查失败：' + e.message); }
  }
  // 待确认标签：角标同时带读屏文字，避免只靠颜色与圆点表达。
  let tabPendingA11y = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          " state.history = [" +
          "  { name: 'r', parent: null, agent: 'collab', run: 'active' }," +
          "  { name: 'r--a', parent: 'r', agent: 'single', run: 'active' }];" +
          " state.sessions.clear(); state.nodeBySid.clear();" +
          " state.sessions.set('r', { sid: 'r', title: 'r', parent: null, lines: [], live: [], fold: {}, scroll: {}, pending: { id: 'p' } });" +
          " state.sessions.set('r--a', { sid: 'r--a', title: 'r--a', parent: 'r', lines: [], live: [], fold: {}, scroll: {} });" +
          " state.activeSid = 'r--a'; renderTabs();" +
          " const tab = document.querySelector('#tabs').children[0].children[0];" +
          " const sr = []; for (const c of tab.children) if (c.className === 'sr-only') sr.push(String(c.textContent));" +
          " return { badge: tab.dataset.badge, sr: sr };" +
          "})()",
        sandbox
      );
      tabPendingA11y = r.badge === '1' && r.sr.indexOf('待你确认') >= 0;
      if (!tabPendingA11y) loadErrors.push('待确认标签无障碍检查：' + JSON.stringify(r));
    } catch (e) { loadErrors.push('待确认标签无障碍检查失败：' + e.message); }
  }
  // **上下文卡片**：只留总量（累计输入/输出 + 缓存读与命中率），后三行压缩设置收成一行可点小字；
  // 窗口没登记时按 128K 兜底算占用（后端同一兜底）。
  let ctxCard = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          " const s = { sid: 'cx', context: { total_tokens: 11229, window: 0, prompt_tokens: 20000, completion_tokens: 1200, cache_read: 18000, cache_creation: 0, exact: true }," +
          "   usage_totals: { calls: 3, prompt: 20000, completion: 1200, cache_read: 18000, cache_creation: 0 }," +
          "   context_docs: ['CLAUDE.md', 'AGENTS.md'] };" +
          " openContextCard(s, {});" +
          " const root = document.querySelector('#menu-root');" +
          " const pop = root.children[root.children.length - 1];" +
          " const box = pop.children[0];" +
          " const text = []; const links = [];" +
          " (function walk(n) {" +
          "   if (String(n.className || '').indexOf('popover-link') >= 0) links.push(n);" +
          "   for (const c of (n.children || [])) walk(c);" +
          "   if (!(n.children || []).length && n.textContent) text.push(String(n.textContent));" +
          " })(box);" +
          " return { all: text.join(' | '), links: links.length," +
          "   linkIsFn: !!(links[0] && typeof links[0].onclick === 'function')," +
          "   linkTitle: links[0] ? String(links[0].dataset.tip) : '' };" +
          "})()",
        sandbox
      );
      ctxCard = /已用 \| 11\.2K tokens/.test(r.all) &&
        /窗口 \| 128K tokens（兜底）/.test(r.all) &&
        /占用 \| 8\.8%/.test(r.all) &&
        /累计输入 \/ 输出 \| 20K \/ 1\.2K/.test(r.all) &&
        /缓存（累计） \| 读 18K · 命中 90%/.test(r.all) &&
        /共 3 次模型调用/.test(r.all) &&
        // 跟踪中的约定文档：只读呈现名单（编辑在会话配置那边）。
        /约定文档 \| CLAUDE\.md · AGENTS\.md/.test(r.all) &&
        /压缩：70% 触发 · 至少保留 15% 窗口/.test(r.all) &&
        r.links === 1 && r.linkIsFn && r.linkTitle.indexOf('设置中心') >= 0;
      if (!ctxCard) loadErrors.push('上下文卡片检查：' + JSON.stringify(r));
    } catch (e) { loadErrors.push('上下文卡片检查失败：' + e.message); }
  }
  // **状态栏**：single / proxy 有上下文 chip，协作主会话没有；提交 chip 都在。
  let statusBarRules = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          " const box = document.querySelector('#session-status');" +
          " function allText(n) { let t = String(n.textContent || ''); for (const c of (n.children || [])) t += ' ' + allText(c); return t; }" +
          " function chips() { const out = []; (function walk(n) { for (const c of (n.children || [])) { if (String(c.className).split(' ')[0] === 'status-chip') out.push(allText(c)); walk(c); } })(box); return out; }" +
          " function run(sid, kind, ctx, head, shell, thinking) {" +
          "   state.sessions.clear(); state.activeSid = sid;" +
          "   const s = { sid: sid, agent: kind, lines: [], live: [], fold: {}, scroll: {}, context: ctx, shell: shell || null," +
          "     thinking: thinking || null," +
          "     work: { head: head, commits: head ? [head] : [], total: head ? 1 : 0, truncated: false }," +
          "     workAt: 1, workDirty: false, workError: '', running: false, sending: false, readonly: false };" +
          "   state.sessions.set(sid, s); box.children = []; s.statusPrint = ''; syncStatusbar(s); return chips(); }" +
          " const head = { id: '7', author: 'user', time: 1, message: '初始', changes: 1 };" +
          " const ctx = { prompt_tokens: 17000, completion_tokens: 1432, total_tokens: 18432, window: 128000, exact: true };" +
          " const single = run('s1', 'single', ctx, head);" +
          " const proxy = run('s2', 'proxy', { prompt_tokens: 900, completion_tokens: 100, total_tokens: 1000, window: 10000, exact: true }, null);" +
          " const collab = run('s3', 'collab', ctx, head);" +
          " const shellLive = { command: 'echo hi', cwd: '/x', started_at: Math.floor(Date.now()/1000) - 12, finished_at: Math.floor(Date.now()/1000), exit_code: 0, ok: true, status: 'exit', output: 'hi' };" +
          " const withShell = run('s4', 'single', ctx, head, shellLive);" +
          " const shellTimeout = { command: 'sleep 99', cwd: '/x', started_at: Math.floor(Date.now()/1000) - 30, finished_at: Math.floor(Date.now()/1000), elapsed_secs: 30, exit_code: null, ok: false, status: 'timeout', output: '' };" +
          " const withTimeout = run('s7', 'single', ctx, head, shellTimeout);" +
          " const shellStopped = { command: 'sleep 99', cwd: '/x', started_at: Math.floor(Date.now()/1000) - 5, finished_at: Math.floor(Date.now()/1000), elapsed_secs: 5, exit_code: null, ok: false, status: 'stopped', output: '' };" +
          " const withStopped = run('s8', 'single', ctx, head, shellStopped);" +
          " const shellSignal = { command: 'sleep 99', cwd: '/x', started_at: Math.floor(Date.now()/1000) - 5, finished_at: Math.floor(Date.now()/1000), elapsed_secs: 5, exit_code: null, ok: false, status: 'signal', output: '' };" +
          " const withSignal = run('s9', 'single', ctx, head, shellSignal);" +
          " const th = { level: null, default_level: 'high', label: 'high', options: [{ id: 'high', label: 'high' }], note: '' };" +
          " const withThinking = run('s5', 'single', ctx, head, null, th);" +
          " const shellHist = { command: 'echo hi', cwd: '/x', started_at: 0, finished_at: null, elapsed_secs: 2, exit_code: 1, ok: false, status: 'exit', output: 'x', historical: true };" +
          " const withHist = run('s6', 'single', ctx, head, shellHist);" +
          " const shellHistTimeout = { command: 'sleep 99', cwd: '/x', started_at: 0, finished_at: null, elapsed_secs: 2, exit_code: null, ok: false, status: 'timeout', output: '', historical: true };" +
          " const withHistTimeout = run('s10', 'single', ctx, head, shellHistTimeout);" +
          " const bar = box.children[0];" +
          " const kids = bar ? (bar.children || []) : [];" +
          " const has = function (c, cls) { return String(c.className).indexOf(cls) >= 0; };" +
          " const innerEl = kids.filter(function (c) { return has(c, 'session-status-inner'); })[0];" +
          " const btns = kids.filter(function (c) { return has(c, 'status-scroll-btn'); });" +
          " return { single: single, proxy: proxy, collab: collab, withShell: withShell, withTimeout: withTimeout, withStopped: withStopped, withSignal: withSignal, withThinking: withThinking, withHist: withHist, withHistTimeout: withHistTimeout," +
          "   bar: bar ? bar.className : '', btns: btns.length," +
          "   drag: (function () { if (!innerEl) return null;" +
          "     const down = { pointerType: 'mouse', button: 0, clientX: 0, pointerId: 1, preventDefault: function () {} };" +
          "     const move = { pointerType: 'mouse', button: 0, clientX: 12, pointerId: 1, preventDefault: function () {} };" +
          "     (innerEl._h.pointerdown || []).forEach(function (f) { f(down); }); const afterDown = innerEl.captured || 0;" +
          "     (innerEl._h.pointermove || []).forEach(function (f) { f(move); }); const afterMove = innerEl.captured || 0;" +
          "     (innerEl._h.pointerup || []).forEach(function (f) { f({ pointerId: 1 }); }); const afterUp = innerEl.released || 0;" +
          "     return { afterDown: afterDown, afterMove: afterMove, afterUp: afterUp, hasDown: !!(innerEl._h.pointerdown || []).length };" +
          "   })()," +
          "   innerLabel: innerEl && innerEl.attrs ? innerEl.attrs['aria-label'] : ''," +
          "   innerRole: innerEl && innerEl.attrs ? innerEl.attrs.role : '', innerTab: innerEl ? innerEl.tabIndex : -1 };" +
          "})()",
        sandbox
      );
      // 上下文 chip 用 K/M 短写（18.4K / 1K），百分比保留一位。
      const singleOk = r.single.length === 3 && /18\.4K tok/.test(r.single[0]) && /14\.4%/.test(r.single[0]) && /工具/.test(r.single[1]) && /#7/.test(r.single[2]);
      const proxyOk = r.proxy.length === 3 && /1K tok/.test(r.proxy[0]) && /10\.0%/.test(r.proxy[0]) && /工具/.test(r.proxy[1]);
      const collabOk = r.collab.length === 3 && /工具/.test(r.collab[1]) && /#7/.test(r.collab[2]);
      const shellOk = r.withShell.length === 4 && r.withShell.some((t) => /shell 退出码 0/.test(t));
      const timeoutOk = r.withTimeout.length === 4 && r.withTimeout.some((t) => /shell 超时 · 30 秒/.test(t));
      const stoppedOk = r.withStopped.length === 4 && r.withStopped.some((t) => /shell 停止 · 5 秒/.test(t));
      const signalOk = r.withSignal.length === 4 && r.withSignal.some((t) => /shell 中止（信号） · 5 秒/.test(t));
      const thinkingOk = r.withThinking.length === 4 && r.withThinking.some((t) => /思考 high/.test(t));
      const histOk = r.withHist.length === 4 && r.withHist.some((t) => /shell 退出码 1（历史）/.test(t));
      const histTimeoutOk = r.withHistTimeout.length === 4 && r.withHistTimeout.some((t) => /shell 超时（历史）/.test(t));
      // 横向滚动的容器与左右按钮：溢出时才显形，结构必须一直在（否则窄屏无法用键盘/按钮滚到底）。
      const scrollOk = r.bar === 'session-status-bar' && r.btns === 2
        && r.innerLabel === '会话状态，可横向滚动' && r.innerRole === 'group' && r.innerTab === 0;
      // 按下不能抢指针：抢了 click 就落到滚动容器，chip 自己点不开。只有拖动超过 4px 才捕获。
      const dragOk = !!r.drag && r.drag.hasDown && r.drag.afterDown === 0 && r.drag.afterMove === 1 && r.drag.afterUp === 1;
      statusBarRules = singleOk && proxyOk && collabOk && shellOk && timeoutOk && stoppedOk && signalOk && thinkingOk && histOk && histTimeoutOk && scrollOk && dragOk;
      if (!statusBarRules) loadErrors.push("状态栏检查：" + JSON.stringify(r));
    } catch (e) { loadErrors.push("状态栏检查失败：" + e.message); }
  }
  // **状态栏原地更新 / 切会话**：同 sid 刷新复用节点、保留 scrollLeft、不整栏重建；A→B→A 必须重建并显示当前会话。
  let statusBarLive = false;
  if (!loadErrors.length) {
    try {
      const lr = vm.runInNewContext(
        "(function () {" +
          " const box = document.querySelector('#session-status');" +
          " function txt(n) { let t = String(n.textContent || ''); for (const c of (n.children || [])) t += ' ' + txt(c); return t; }" +
          " const chip = function (n, sub) { return String(n.className).indexOf('status-chip') === 0 && txt(n).indexOf(sub) >= 0; };" +
          " state.sessions.clear();" +
          " const now = Math.floor(Date.now() / 1000);" +
          " const mk = function (sid, total, head) { return { sid: sid, agent: 'single', flows: false, readonly: false, running: false, sending: false," +
          "   permission_label: '联网', permission_profile: 'online', permission_narrowed: false, permission_parent: null," +
          "   sandbox_capabilities: ['net_off', 'net_public']," +
          "   thinking: { level: null, default_level: 'high', label: 'high', options: [{ id: 'high', label: 'high' }], note: '' }," +
          "   shell: null, context: { prompt_tokens: total, completion_tokens: 0, total_tokens: total, window: 128000, exact: true }," +
          "   usage_totals: { calls: 1, prompt: total, completion: 0, cache_read: 0, cache_creation: 0 }," +
          "   context_docs: [], work: { head: { id: head, author: 'a', time: now, message: 'm' }, commits: [], total: 1 }, workAt: 1, workError: '', workDirty: false, workLoading: false }; };" +
          " const sa = mk('sa', 1000, 1); state.sessions.set(sa.sid, sa); state.activeSid = sa.sid; syncStatusbar(sa);" +
          " const bar1 = box.children[0]; const inner1 = bar1.children[1]; const chips1 = inner1.children.slice(); inner1.scrollLeft = 55;" +
          " const ctx1 = chips1.filter(function (c) { return chip(c, 'tok'); })[0];" +
          " sa.context = { prompt_tokens: 2048, completion_tokens: 0, total_tokens: 2048, window: 128000, exact: true }; sa.usage_totals = { calls: 2, prompt: 2048, completion: 0, cache_read: 0, cache_creation: 0 };" +
          " syncStatusbar(sa);" +
          " const bar2 = box.children[0]; const inner2 = bar2.children[1];" +
          " const sameNodes = bar2 === bar1 && inner2 === inner1 && inner2.children.length === chips1.length && chips1.every(function (c, i) { return inner2.children[i] === c; });" +
          " const ctx2 = inner2.children.filter(function (c) { return chip(c, 'tok'); })[0];" +
          " const liveOk = sameNodes && inner2.scrollLeft === 55 && ctx2 === ctx1 && txt(ctx2).indexOf('2K tok') >= 0;" +
          " const sb = mk('sb', 4000, 2); state.sessions.set(sb.sid, sb); state.activeSid = sb.sid; syncStatusbar(sb);" +
          " const inner3 = box.children[0].children[1];" +
          " const switchedDetail = inner3 !== inner1 && txt(inner3).indexOf('4K tok') >= 0 && txt(inner3).indexOf('#2 work') >= 0;" +
          " state.activeSid = sa.sid; syncStatusbar(sa);" +
          " const inner4 = box.children[0].children[1];" +
          " const backOk = txt(inner4).indexOf('2K tok') >= 0 && txt(inner4).indexOf('#1 work') >= 0 && txt(inner4).indexOf('4K tok') < 0;" +
          " return { liveOk: liveOk, switchedDetail: switchedDetail, backOk: backOk, scroll: inner2.scrollLeft, ctx: ctx2 ? txt(ctx2) : '', back: txt(inner4) };" +
          "})()",
        sandbox
      );
      statusBarLive = lr.liveOk && lr.switchedDetail && lr.backOk;
      statusBarRules = statusBarRules && statusBarLive;
      if (!statusBarLive) loadErrors.push("状态栏原地更新检查：" + JSON.stringify(lr));
    } catch (e) { loadErrors.push("状态栏原地更新检查失败：" + e.message); }
  }
  // **思考菜单**：有共同默认档时直接勾默认档、不出现「随模型默认」；没有统一默认时才出现「跟随默认」。
  let thinkingMenuRules = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(`
        (function () {
          const chip = document.createElement('button');
          const root = document.querySelector('#menu-root');
          const mine = (th) => {
            root.children.length = 0;
            openThinkingMenu(chip, { sid: 's', running: false, thinking: th });
            return root.children[root.children.length - 1];
          };
          const labels = (m) => {
            const out = [];
            for (const b of (m.children || [])) {
              let t = '';
              (function w(n) { t += String(n.textContent || ''); for (const c of (n.children || [])) w(c); })(b);
              out.push(t);
            }
            return out;
          };
          const a = mine({
            level: null, default_level: 'high', label: 'high',
            options: [{ id: 'low', label: 'low' }, { id: 'high', label: 'high' }], note: '',
          });
          const b = mine({
            level: null, default_level: null, label: '未设置',
            options: [{ id: 'high', label: 'high' }], note: '',
          });
          return { a: labels(a), b: labels(b) };
        })()
      `, sandbox);
      const hasDefaultOk = r.a.length === 2 &&
        r.a.some((t) => t.indexOf('high（当前）') >= 0) &&
        r.a.some((t) => t.indexOf('low') >= 0) &&
        !r.a.some((t) => t.indexOf('跟随默认') >= 0 || t.indexOf('随模型默认') >= 0);
      const noDefaultOk = r.b.length === 2 &&
        r.b.some((t) => t.indexOf('跟随默认（当前）') >= 0) &&
        r.b.some((t) => t.indexOf('high') >= 0);
      thinkingMenuRules = hasDefaultOk && noDefaultOk;
      if (!thinkingMenuRules) loadErrors.push("思考菜单检查：" + JSON.stringify(r));
    } catch (e) { loadErrors.push("思考菜单检查失败：" + e.message); }
  }
  // **shell 卡片**：打开时按当前快照画；状态变了重画（不需要用户重开）；关闭后句柄清掉。
  let shellCardRules = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(
        "(function () {" +
          " state.sessions.clear();" +
          " const s = { sid: 'sh', agent: 'single', lines: [], live: [], fold: {}, scroll: {}, context: null," +
          "   shell: { command: 'echo hi', cwd: '/w', started_at: Math.floor(Date.now()/1000) - 3," +
          "     finished_at: null, elapsed_secs: null, exit_code: null, status: null, ok: null, output: '', historical: false }," +
          "   work: null, workAt: 1, workDirty: false, workError: '', running: true, sending: false, readonly: false };" +
          " state.sessions.set('sh', s); state.activeSid = 'sh';" +
          " const chip = document.createElement('button');" +
          " openShellCard(s, chip);" +
          " function text(n) { let t = String(n.textContent || ''); for (const c of (n.children || [])) t += ' ' + text(c); return t; }" +
          " const before = text(shellCardOpen.body);" +
          " s.shell.finished_at = Math.floor(Date.now()/1000); s.shell.elapsed_secs = 3; s.shell.exit_code = 0; s.shell.status = 'exit'; s.shell.ok = true; s.shell.output = 'hi';" +
          " paintShellCard();" +
          " const after = text(shellCardOpen.body);" +
          " s.shell.status = 'timeout'; s.shell.exit_code = null; s.shell.ok = false; s.shell.output = '';" +
          " paintShellCard();" +
          " const afterTimeout = text(shellCardOpen.body);" +
          " const opened = !!shellCardOpen;" +
          " ui.closePopover();" +
          " return { before: before, after: after, afterTimeout: afterTimeout, opened: opened, closed: shellCardOpen === null };" +
          "})()",
        sandbox
      );
      const beforeOk = r.opened && /运行中/.test(r.before) && /耗时 3 秒/.test(r.before);
      const afterOk = /成功/.test(r.after) && /退出码 0/.test(r.after) && /hi/.test(r.after);
      const timeoutOk = /超时/.test(r.afterTimeout) && !/成功/.test(r.afterTimeout) && /退出码 —/.test(r.afterTimeout);
      shellCardRules = beforeOk && afterOk && timeoutOk && r.closed;
      if (!shellCardRules) loadErrors.push("shell 卡片检查：" + JSON.stringify(r));
    } catch (e) { loadErrors.push("shell 卡片检查失败：" + e.message); }
  }
  // 状态栏刷新契约：网络档位切换只改后端，快照刷新必须立刻把当前会话 chip 重绘成新档。
  let statusbarRefresh = false;
  if (!loadErrors.length) {
    try {
      const originalFetch = sandbox.fetch;
      let perm = "offline";
      const baseResp = await originalFetch("/api/state");
      const baseSnap = await baseResp.json();
      sandbox.fetch = async (url, init) => {
        const u = String(url);
        if (u.indexOf("/api/commands/set_permission_profile") === 0) {
          const body = JSON.parse((init && init.body) || "{}");
          perm = body.profile || "offline";
          return { ok: true, json: async () => ({ ok: true }) };
        }
        if (u.indexOf("/api/session-state") === 0) {
          const view = {
            sid: "sb", agent: "single", flows: false, running: false, run: "active",
            permission_profile: perm, permission_label: perm === "online" ? "联网" : "离线",
            permission_narrowed: false, permission_parent: null,
            sandbox_capabilities: ["net_off", "net_public"], sandbox: "host",
            workspace_id: "ws-v", workspace_name: "ws-v", worktree: true, capabilities: [],
          };
          return { ok: true, json: async () => ({
            history_version: 0,
            history: [{ name: "sb", agent: "single", done: false, run: "active", sandbox: { policy: "host" }, parent: null, workspace: "ws-v" }],
            history_damaged: [],
            sid: "sb", found: true, known: true,
            sessions: [view],
          }) };
        }
        if (u.indexOf("/api/state") === 0) {
          const snap = JSON.parse(JSON.stringify(baseSnap));
          snap.sessions = [{
            sid: "sb", agent: "single", flows: false, running: false, run: "active",
            permission_profile: perm, permission_label: perm === "online" ? "联网" : "离线",
            permission_narrowed: false, permission_parent: null,
            sandbox_capabilities: ["net_off", "net_public"], sandbox: "host",
            workspace_id: "ws-v", workspace_name: "ws-v", worktree: true, capabilities: [],
          }];
          snap.history = [{ name: "sb", agent: "single", done: false, run: "active", sandbox: { policy: "host" }, parent: null, workspace: "ws-v" }];
          return { ok: true, json: async () => snap };
        }
        return originalFetch(url, init);
      };
      try {
        const r = await vm.runInNewContext(`(async function () {
          state.sessions.clear();
          state.activeSid = "sb";
          const s = { sid: "sb", agent: "single", flows: false, readonly: false, running: false, sending: false,
            permission_profile: "offline", permission_label: "离线", permission_narrowed: false, permission_parent: null,
            sandbox_capabilities: ["net_off", "net_public"], shell: null, context: null, thinking: null, work: null,
            workAt: Date.now(), workDirty: false, workError: "", lines: [], live: [], fold: {}, scroll: {}, hydrated: true, running_known: false };
          state.sessions.set("sb", s);
          syncStatusbar(s);
          const chipTexts = function () {
            const box = document.querySelector("#session-status"); const out = [];
            (function walk(n) { for (const c of (n.children || [])) { if (String(c.className).split(" ")[0] === "status-chip") out.push(String(c.children.filter(function (x) { return String(x.className) === "status-chip-text"; })[0]?.textContent || "")); walk(c); } })(box);
            return out;
          };
          const before = chipTexts();
          await switchPermission("sb", "online");
          const cur = state.sessions.get("sb");
          return { before: before, after: chipTexts(), profile: cur.permission_profile, label: cur.permission_label };
        })()`, sandbox);
        const beforeOffline = r.before.some((t) => t.indexOf("离线") >= 0);
        const afterOnline = r.after.some((t) => t.indexOf("联网") >= 0) && !r.after.some((t) => t.indexOf("离线") >= 0);
        statusbarRefresh = beforeOffline && afterOnline && r.profile === "online" && r.label === "联网";
        if (!statusbarRefresh) loadErrors.push("状态栏档位刷新检查：" + JSON.stringify(r));
      } finally {
        sandbox.fetch = originalFetch;
      }
    } catch (e) { loadErrors.push("状态栏档位刷新检查失败：" + e.message); }
  }
  // 连接三态 UI 与代次复位：右上角文案 / 灯色跟随监督器状态，旧进程的实时视图被清空。
  let connUiRules = false;
  let reconnectReset = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(`(function () {
        setConn('reconnecting', { reason: '后端未启动', waitMs: 3000 });
        const a = { text: document.querySelector('#conn-text').textContent, dot: document.querySelector('#conn-state .dot').className, cls: document.querySelector('#conn-state').className };
        setConn('disconnected', { reason: '后端未启动', offline: false });
        const b = { text: document.querySelector('#conn-text').textContent, dot: document.querySelector('#conn-state .dot').className, cls: document.querySelector('#conn-state').className };
        setConn('connected', {});
        const c = { text: document.querySelector('#conn-text').textContent, dot: document.querySelector('#conn-state .dot').className, cls: document.querySelector('#conn-state').className };
        const s = { lines: [{ text: 'old' }], live: [{ kind: 'msg' }], hydrated: true, running_known: true, running: true, sending: true, floor: 9, liveSeq: 2 };
        state.sessions.set('reconnect-check', s);
        resetForReconnect();
        const resetOk = s.lines.length === 0 && s.live.length === 0 && !s.hydrated && !s.running_known && !s.running && !s.sending && s.floor === undefined && progress.seq === 0;
        state.sessions.delete('reconnect-check');
        return { a: a, b: b, c: c, resetOk: resetOk };
      })()`, sandbox);
      connUiRules = r.a.text === '重连中…' && r.a.dot.includes('dot-warn') && r.a.cls.includes('conn-reconnecting')
        && r.b.text === '已断连' && r.b.dot.includes('dot-bad') && r.b.cls.includes('conn-disconnected')
        && r.c.text === '已连接' && r.c.dot.includes('dot-ok') && r.c.cls.includes('conn-connected');
      reconnectReset = r.resetOk;
      if (!connUiRules) loadErrors.push("连接三态 UI 检查：" + JSON.stringify(r));
      if (!reconnectReset) loadErrors.push("重连复位检查：" + JSON.stringify(r));
    } catch (e) { loadErrors.push("连接状态检查失败：" + e.message); }
  }
  // 思维链限高滚动与滚动位置恢复：展开后可聚焦滚动，重建后回到原位置。
  let cotScrollRules = false;
  if (!loadErrors.length) {
    try {
      const r = vm.runInNewContext(`(function () {
        const sess = { fold: {}, scroll: {} };
        const d1 = reasoningBlock('长思维链', sess, 'cot-check');
        const b1 = d1.children[1];
        b1.scrollTop = 87;
        (b1._h.scroll || []).forEach(function (f) { f(); });
        const saved = sess.scroll['cot-check:body:scroll'];
        flushScroll(sess);
        const d2 = reasoningBlock('长思维链重建', sess, 'cot-check');
        const b2 = d2.children[1];
        b2.scrollTop = 0;
        const before = b2.scrollTop;
        flushScroll(sess);
        return { cls: d1.className, tab: b1.tabIndex, label: b1.attrs['aria-label'], role: b1.attrs.role, saved: saved, before: before, after: b2.scrollTop };
      })()`, sandbox);
      cotScrollRules = r.cls === 'cot' && r.tab === 0 && r.label === '思维链内容，可滚动' && r.role === 'group'
        && r.saved === 87 && r.before === 0 && r.after === 87;
      if (!cotScrollRules) loadErrors.push("思维链滚动检查：" + JSON.stringify(r));
    } catch (e) { loadErrors.push("思维链滚动检查失败：" + e.message); }
  }
  // MCP 连接 UX：待确认徽标/提示/确认入口、保存后自动启动并弹确认（绝不自动批准）、未启用/失败提示、agent 配置告警。
  let mcpUxRules = false;
  if (!loadErrors.length) {
    const originalFetch = sandbox.fetch;
    const posted = [];
    const detailFor = {};
    sandbox.fetch = async (url, init) => {
      const u = String(url);
      if (u.indexOf('/api/mcp-connections/') === 0) {
        const id = decodeURIComponent(u.slice('/api/mcp-connections/'.length));
        const d = detailFor[id];
        if (!d) return { ok: false, status: 404, json: async () => ({ error: '无此连接' }) };
        return { ok: true, json: async () => ({ connection: d }) };
      }
      if (u.indexOf('/api/residents/') === 0) {
        return { ok: true, json: async () => ({ service: { state: '运行中', approval: '待确认', approval_code: 'pending', changes: [], approved: [], discovered: [], declared: [], rejected: [] } }) };
      }
      if (u.indexOf('/api/commands/upsert_mcp_connection') === 0 || u.indexOf('/api/commands/control_mcp_connection') === 0) {
        posted.push({ url: u, body: JSON.parse((init && init.body) || '{}') });
        return { ok: true, json: async () => ({ ok: true }) };
      }
      if (u.indexOf('/api/commands/control_resident') === 0) {
        posted.push({ url: u, body: JSON.parse((init && init.body) || '{}') });
        vm.runInNewContext('state.residentsVersion = (state.residentsVersion || 0) + 1;', sandbox);
        return { ok: true, json: async () => ({ ok: true }) };
      }
      return originalFetch(url, init);
    };
    sandbox.__mcpDetailFor = detailFor;
    sandbox.__mcpPosted = posted;
    try {
      const r = await vm.runInNewContext(`(async function () {
        const detailFor = __mcpDetailFor;
        const posted = __mcpPosted;
        function text(n) { let t = String(n.textContent || ''); for (const ch of (n.children || [])) t += ' ' + text(ch); return t; }
        function nodes(n, out) { out = out || []; out.push(n); for (const ch of (n.children || [])) nodes(ch, out); return out; }
        function buttons(n) { return nodes(n).filter(function (x) { return typeof x.onclick === 'function' && String(x.textContent || '').length > 0; }); }
        function byText(n, label) { return buttons(n).find(function (b) { return String(b.textContent).trim() === label; }) || null; }
        function wait(ms) { return new Promise(function (res) { setTimeout(res, ms); }); }
        function detailOf(id, code, extra) {
          const base = { id: id, transport: 'http', target: 'https://' + id + '.example/rpc', enabled: true, key_configured: true, auth: 'none', header: '', timeout_secs: 60, state: '运行中', reason: '', approval: code === 'confirmed' ? '已确认' : code === 'pending' ? '待确认（发现变更）' : '待确认（未建立基线）', approval_code: code, pending: code === 'unconfirmed' || code === 'pending', refresh_problem: null, approved: code === 'confirmed' ? [{ name: 'echo', description: '回显', parameters: null }] : [], discovered: [{ name: 'echo', description: '回显', parameters: null }], changes: [], candidate_digest: 'x', rejected: [] };
          if (code === 'unconfirmed' || code === 'pending') base.changes = [{ name: 'echo', kind: '新增', kind_code: 'added', description_changed: false, parameters_changed: false }];
          return Object.assign(base, extra || {});
        }
        const pendingConn = { id: 'pending-one', transport: 'http', target: 'https://pending-one.example/rpc', enabled: true, timeout_secs: 60, key_configured: true, state: '运行中', approval: '待确认（未建立基线）', approval_code: 'unconfirmed', pending: true, refresh_problem: null, operations: [] };
        const readyConn = { id: 'ready-one', transport: 'http', target: 'https://ready-one.example/rpc', enabled: true, timeout_secs: 60, key_configured: true, state: '运行中', approval: '已确认', approval_code: 'confirmed', pending: false, refresh_problem: null, operations: ['echo'] };
        const msgs = [];
        const cActions = [];
        const ctx = { body: document.createElement('div'), setMsg: function (t, err) { msgs.push({ t: t, err: !!err }); }, onRegistryChange: function () { return function () {}; }, mutate: async function (action, body) { cActions.push({ action: action, body: body }); return { ok: true }; } };
        detailFor['pending-one'] = detailOf('pending-one', 'unconfirmed');
        detailFor['ready-one'] = detailOf('ready-one', 'confirmed');
        state.mcp_connections = [pendingConn, readyConn];
        mcpPage(ctx);
        const listText = text(ctx.body);
        const listOk = listText.indexOf('未确认：工具定义待确认') >= 0 && listText.indexOf('模型看不到') >= 0 && !!byText(ctx.body, '确认工具定义') && !!byText(ctx.body, '确认 pending-one');
        ui.closeModal();
        const confirmBtn = byText(ctx.body, '确认工具定义');
        if (confirmBtn) confirmBtn.onclick();
        await wait(50);
        const modal = document.querySelector('#modal-root');
        const modalText = text(modal);
        const detailOk = modalText.indexOf('工具定义尚未确认') >= 0 && modalText.indexOf('确认当前定义') >= 0 && modalText.indexOf('稍后确认') >= 0 && modalText.indexOf('模型看不到') >= 0;
        const approveBtn = byText(modal, '确认当前定义');
        const laterBtn = byText(modal, '稍后确认');
        const noAutoApprove = !posted.some(function (p) { return p.body && p.body.action === 'approve'; });
        if (laterBtn) laterBtn.onclick();
        await wait(20);
        const closeMsgOk = msgs.some(function (m) { return m.t.indexOf('仍待确认') >= 0; });
        const confirmAgain = byText(ctx.body, '确认工具定义');
        if (confirmAgain) confirmAgain.onclick();
        await wait(50);
        const approveNow = byText(modal, '确认当前定义');
        if (approveNow) approveNow.onclick();
        await wait(60);
        const approved = posted.some(function (p) { return p.url.indexOf('control_mcp_connection') >= 0 && p.body && p.body.action === 'approve'; });
        const approveMsgOk = msgs.some(function (m) { return m.t.indexOf('已确认 MCP 连接 pending-one') >= 0 && m.t.indexOf('已建立的会话') >= 0 && m.t.indexOf('新建 / 重建会话') >= 0; });
        const inlineOk = listOk && detailOk && noAutoApprove && closeMsgOk && approved && approveMsgOk;

        // 新建启用连接：保存后自动 start，读取详情并弹出确认（仍不自动 approve）。
        detailFor['auto-one'] = detailOf('auto-one', 'unconfirmed');
        state.mcp_connections = [];
        msgs.length = 0; cActions.length = 0; posted.length = 0;
        const ctx2 = { body: document.createElement('div'), setMsg: function (t, err) { msgs.push({ t: t, err: !!err }); }, onRegistryChange: function () { return function () {}; }, mutate: async function (action, body) { cActions.push({ action: action, body: body }); return { ok: true }; } };
        mcpPage(ctx2);
        const addBtn = byText(ctx2.body, '+ 新建 MCP 连接');
        if (addBtn) addBtn.onclick();
        await wait(20);
        const modal2 = document.querySelector('#modal-root');
        const fields = nodes(modal2).filter(function (n) { return String(n.className).split(' ').indexOf('field-input') >= 0; });
        if (fields[0]) fields[0].value = 'auto-one';
        if (fields[1]) fields[1].value = 'http';
        if (fields[2]) fields[2].value = 'https://auto.example/rpc';
        if (fields[4]) fields[4].value = 'none';
        if (fields[6]) fields[6].value = 'sk-test';
        if (fields[7]) fields[7].value = '60';
        const saveBtn = byText(modal2, '登记连接');
        if (saveBtn) await saveBtn.onclick();
        await wait(20);
        const autoStart = cActions.some(function (a) { return a.action === 'control_mcp_connection' && a.body && a.body.action === 'start' && a.body.id === 'auto-one'; });
        const upserted = posted.some(function (p) { return p.url.indexOf('upsert_mcp_connection') >= 0 && p.body && p.body.id === 'auto-one'; });
        const autoModalText = text(modal2);
        const autoModalOk = autoModalText.indexOf('确认当前定义') >= 0 && autoModalText.indexOf('当前发现') >= 0 && autoModalText.indexOf('已批准基线') >= 0 && autoModalText.indexOf('差异') >= 0;
        const autoNoApprove = !posted.some(function (p) { return p.body && p.body.action === 'approve'; });
        const autoMsgOk = msgs.some(function (m) { return m.t.indexOf('自动启动') < 0 && (m.t.indexOf('显式确认') >= 0 || m.t.indexOf('正在启动') >= 0); });
        const autoOk = autoStart && upserted && autoModalOk && autoNoApprove && autoMsgOk;
        ui.closeModal();

        // 新建未启用连接：不自动 start，明确提示未启用 / 待确认，不弹确认。
        detailFor['disabled-one'] = detailOf('disabled-one', 'unconfirmed');
        state.mcp_connections = [];
        msgs.length = 0; cActions.length = 0; posted.length = 0;
        const ctx3 = { body: document.createElement('div'), setMsg: function (t, err) { msgs.push({ t: t, err: !!err }); }, onRegistryChange: function () { return function () {}; }, mutate: async function (action, body) { cActions.push({ action: action, body: body }); return { ok: true }; } };
        mcpPage(ctx3);
        const addBtn3 = byText(ctx3.body, '+ 新建 MCP 连接');
        if (addBtn3) addBtn3.onclick();
        await wait(20);
        const modal3 = document.querySelector('#modal-root');
        const fields3 = nodes(modal3).filter(function (n) { return String(n.className).split(' ').indexOf('field-input') >= 0; });
        if (fields3[0]) fields3[0].value = 'disabled-one';
        if (fields3[1]) fields3[1].value = 'http';
        if (fields3[2]) fields3[2].value = 'https://disabled.example/rpc';
        const chk = nodes(modal3).find(function (n) { return n.type === 'checkbox'; });
        if (chk) chk.checked = false;
        const saveBtn3 = byText(modal3, '登记连接');
        if (saveBtn3) await saveBtn3.onclick();
        await wait(20);
        const noStart = !cActions.some(function (a) { return a.body && a.body.action === 'start'; });
        const disabledMsg = msgs.some(function (m) { return m.t.indexOf('未启用') >= 0 && m.t.indexOf('未启动') >= 0 && m.t.indexOf('待确认') >= 0; });
        const disabledNoModal = !text(modal3).includes('确认当前定义');
        const disabledOk = noStart && disabledMsg && disabledNoModal;
        ui.closeModal();

        // 自动启动失败：保存仍算成功，但明确原因与待确认，不静默。
        detailFor['fail-one'] = detailOf('fail-one', 'unconfirmed');
        state.mcp_connections = [];
        msgs.length = 0; cActions.length = 0; posted.length = 0;
        const ctx4 = { body: document.createElement('div'), setMsg: function (t, err) { msgs.push({ t: t, err: !!err }); }, onRegistryChange: function () { return function () {}; }, mutate: async function (action, body) { if (action === 'control_mcp_connection' && body && body.id === 'fail-one') throw new Error('连接被拒绝'); cActions.push({ action: action, body: body }); return { ok: true }; } };
        mcpPage(ctx4);
        const addBtn4 = byText(ctx4.body, '+ 新建 MCP 连接');
        if (addBtn4) addBtn4.onclick();
        await wait(20);
        const modal4 = document.querySelector('#modal-root');
        const fields4 = nodes(modal4).filter(function (n) { return String(n.className).split(' ').indexOf('field-input') >= 0; });
        if (fields4[0]) fields4[0].value = 'fail-one';
        if (fields4[1]) fields4[1].value = 'http';
        if (fields4[2]) fields4[2].value = 'https://fail.example/rpc';
        const saveBtn4 = byText(modal4, '登记连接');
        if (saveBtn4) await saveBtn4.onclick();
        await wait(20);
        const failMsg = msgs.some(function (m) { return m.t.indexOf('自动启动 / 发现失败') >= 0 && m.t.indexOf('连接被拒绝') >= 0 && m.t.indexOf('待确认') >= 0; });
        const failNoModal = !text(modal4).includes('确认当前定义');
        const failOk = failMsg && failNoModal && posted.some(function (p) { return p.url.indexOf('upsert_mcp_connection') >= 0; });
        ui.closeModal();

        // 编辑已确认连接：重启发现后无待确认变更，不强制弹确认。
        detailFor['ready-one'] = detailOf('ready-one', 'confirmed');
        state.mcp_connections = [readyConn];
        msgs.length = 0; cActions.length = 0; posted.length = 0;
        const ctx5 = { body: document.createElement('div'), setMsg: function (t, err) { msgs.push({ t: t, err: !!err }); }, onRegistryChange: function () { return function () {}; }, mutate: async function (action, body) { cActions.push({ action: action, body: body }); return { ok: true }; } };
        mcpPage(ctx5);
        const editBtn = byText(ctx5.body, '编辑');
        if (editBtn) editBtn.onclick();
        await wait(20);
        const modal5 = document.querySelector('#modal-root');
        const saveBtn5 = byText(modal5, '保存修改');
        if (saveBtn5) await saveBtn5.onclick();
        await wait(20);
        const editStart = cActions.some(function (a) { return a.body && a.body.action === 'start' && a.body.id === 'ready-one'; });
        const editConfirmedMsg = msgs.some(function (m) { return m.t.indexOf('工具定义已确认') >= 0; });
        const editNoModal = !text(modal5).includes('确认当前定义');
        const editOk = editStart && editConfirmedMsg && editNoModal;
        ui.closeModal();

        // agent 配置：chips / 选择弹层标待确认，所选含未确认项给汇总与直达确认，卡片也给提示。
        state.mcp_connections = [pendingConn];
        const draft = { name: 'a', modules: [], connections: ['pending-one'], tools: [], model: '', chara: '', note: '' };
        const form = agentForm({ draft: draft, showConnections: true, ctx: { setMsg: function () {}, mutate: async function () { return { ok: true }; } } });
        const formText = text(form.node);
        const formOk = formText.indexOf('1 个 MCP 连接工具定义待确认') >= 0 && formText.indexOf('模型看不到') >= 0 && formText.indexOf('未确认') >= 0 && !!byText(form.node, '确认 pending-one');
        const card = agentCard({ name: 'a', modules: [], connections: ['pending-one'], tools: [] }, {});
        const cardText = text(card);
        const cardOk = cardText.indexOf('待确认') >= 0 && cardText.indexOf('模型看不到其工具') >= 0;
        const addConn = byText(form.node, '+ 添加 MCP 连接');
        if (addConn) addConn.onclick();
        await wait(20);
        const picker = document.querySelector('#modal-root');
        const pickerText = text(picker);
        const pickerOk = pickerText.indexOf('待确认') >= 0 && pickerText.indexOf('模型看不到') >= 0 && pickerText.indexOf('确认 pending-one') >= 0;
        ui.closeModal();

        // 模块操作定义弹层：确认 / 保留经弹层 ctx.mutate 带打开时 residents 基线，不裸 POST。
        state.residentsVersion = 21; state.residentsError = null;
        posted.length = 0; msgs.length = 0;
        const mctx = { body: document.createElement('div'), setMsg: function () {}, onModulesChange: function () { return function () {}; }, residentsBase: { version: 21, error: null }, syncResidentsBaseline: function () { return this.residentsBase; }, mutate: async function () { throw new Error('module page ctx must not be used'); } };
        renderModulesPanel(mctx,
          [{ id: 'demo', version: '1', brief: '模块', enabled: true, permissions: null, services: [{ name: 'svc', enabled: true }] }],
          [{ module: 'demo', name: 'svc', adapter: 'fake', state: '运行中', approval: '待确认', approval_code: 'pending' }],
          async function () {}, [], null, 1);
        const defBtn = byText(mctx.body, '操作定义');
        if (defBtn) defBtn.onclick();
        await wait(40);
        const modModal = document.querySelector('#modal-root');
        const approveDef = byText(modModal, '确认新定义');
        if (approveDef) await approveDef.onclick();
        await wait(30);
        const keepDef = byText(modModal, '保留旧清单');
        if (keepDef) await keepDef.onclick();
        await wait(30);
        const residentPosts = posted.filter(function (p) { return p.url.indexOf('/api/commands/control_resident') >= 0; });
        const moduleDetailOk = residentPosts.length >= 2 &&
          residentPosts[0].body.action === 'approve' && residentPosts[0].body.expected_version === 21 &&
          residentPosts[1].body.action === 'keep_old' && residentPosts[1].body.expected_version === 22;
        ui.closeModal();

        // 连续两次 MCP 动作成功：每次成功后同步 residentsBase，第二次必须带新版本。
        state.mcp_connections = [readyConn]; state.residentsVersion = 31; state.residentsError = null;
        const seqCalls = [];
        const ctxSeq = {
          body: document.createElement('div'),
          setMsg: function (t, err) { msgs.push({ t: t, err: !!err }); },
          onRegistryChange: function () { return function () {}; },
          onModulesChange: function () { return function () {}; },
          registerConflictReload: function () {},
          residentsBase: { version: 31, error: null },
          syncResidentsBaseline: function () { this.residentsBase = { version: state.residentsVersion, error: state.residentsError }; return this.residentsBase; },
          mutate: async function (action, body) {
            seqCalls.push({ action: action, base: this.residentsBase && this.residentsBase.version, body: body });
            state.residentsVersion = (state.residentsVersion || 0) + 1;
            return { ok: true };
          },
        };
        mcpPage(ctxSeq);
        const toggleSeq = byText(ctxSeq.body, '禁用');
        if (toggleSeq) await toggleSeq.onclick();
        const stopSeq = byText(ctxSeq.body, '停止');
        if (stopSeq) await stopSeq.onclick();
        const consecutiveOk = seqCalls.length === 2 &&
          seqCalls[0].action === 'control_mcp_connection' && seqCalls[1].action === 'control_mcp_connection' &&
          seqCalls[0].base === 31 && seqCalls[1].base === 32;
        ui.closeModal();
        return { inlineOk: inlineOk, autoOk: autoOk, disabledOk: disabledOk, failOk: failOk, editOk: editOk, formOk: formOk, cardOk: cardOk, pickerOk: pickerOk, moduleDetailOk: moduleDetailOk, consecutiveOk: consecutiveOk };
      })()`, sandbox);
      mcpUxRules = !!(r.inlineOk && r.autoOk && r.disabledOk && r.failOk && r.editOk && r.formOk && r.cardOk && r.pickerOk && r.moduleDetailOk && r.consecutiveOk);
      if (!mcpUxRules) loadErrors.push('MCP 连接 UX 检查：' + JSON.stringify(r));
    } catch (e) { loadErrors.push('MCP 连接 UX 检查失败：' + e.message); }
    finally {
      sandbox.fetch = originalFetch;
      delete sandbox.__mcpDetailFor;
      delete sandbox.__mcpPosted;
    }
  }
  // 主区四态（三）（四）：首次快照失败 → 错误态可见、输入区隐藏；点重试再发 /api/state；成功后打开会话 → 输入区可见。
  let mainErrorRetry = false;
  let mainSessionShown = false;
  if (!loadErrors.length) {
    try {
      const originalFetch = sandbox.fetch;
      let stateCalls = 0;
      // 前面的用例改写过 stateStub.sessions；重试成功的快照要带回一条在跑的会话，供「打开会话」一态使用。
      stateStub.sessions = [{ sid: "smoke-w", running: true }];
      // 只读条用例把 #composer 的 classList 换成只记调用的桩；四态要读真实显隐，先恢复成改 className 的桩。
      for (const id of ['#composer', '#composer-splitter']) {
        const node = els.get(id);
        if (!node) continue;
        node.classList = {
          add(c) { if (!node.className.split(/\s+/).includes(c)) node.className = (node.className + ' ' + c).trim(); },
          remove(c) { node.className = node.className.split(/\s+/).filter((x) => x && x !== c).join(' '); },
          contains(c) { return node.className.split(/\s+/).includes(c); },
        };
      }
      sandbox.fetch = async (url, init) => {
        if (String(url).indexOf('/api/state') === 0) {
          stateCalls += 1;
          if (stateCalls === 1) return { ok: false, status: 503, json: async () => ({ error: '状态服务暂不可用' }) };
        }
        return originalFetch(url, init);
      };
      try {
        const r = await vm.runInNewContext(`(async function () {
          state.sessions.clear();
          state.activeSid = null;
          state.loaded = false;
          state.loadError = null;
          renderMain();
          let failed = false;
          try { await refreshState(); } catch (e) { failed = true; }
          const streamBox = document.querySelector('#stream');
          const callout = (streamBox.children || []).find(function (n) { return String(n.className || '').indexOf('callout-error') >= 0; });
          const findRetry = function (n) {
            if (n.tag === 'button' && String(n.textContent) === '重试') return n;
            for (const c of (n.children || [])) { const b = findRetry(c); if (b) return b; }
            return null;
          };
          const retry = callout ? findRetry(callout) : null;
          const hasHidden = function (sel) {
            return String(document.querySelector(sel).className || '').split(/\\s+/).indexOf('hidden') >= 0;
          };
          const hiddenAll = ['#composer', '#composer-splitter', '#readonly-bar', '#session-status'].every(hasHidden);
          const errShown = !!(callout && retry && hiddenAll && state.loadError === '状态服务暂不可用');
          if (retry) retry.onclick();
          await new Promise(function (resolve) {
            const t0 = Date.now();
            (function wait() {
              if (state.loaded || Date.now() - t0 > 300) resolve();
              else setTimeout(wait, 5);
            })();
          });
          const loaded = state.loaded === true && state.loadError === null;
          const emptyAfterRetry = String(document.querySelector('#stream').innerHTML || '').indexOf('class="empty"') >= 0;
          state.activeSid = 'smoke-w';
          renderAll();
          const sessionShown = !hasHidden('#composer') && !hasHidden('#composer-splitter');
          return { failed: failed, errShown: errShown, loaded: loaded, emptyAfterRetry: emptyAfterRetry, sessionShown: sessionShown };
        })()`, sandbox);
        mainErrorRetry = r.failed && r.errShown && stateCalls === 2 && r.loaded && r.emptyAfterRetry;
        mainSessionShown = r.sessionShown;
        if (!mainErrorRetry) loadErrors.push('错误态与重试检查：' + JSON.stringify(r) + ' stateCalls=' + stateCalls);
        if (!mainSessionShown) loadErrors.push('会话主区检查：' + JSON.stringify(r));
      } finally {
        sandbox.fetch = originalFetch;
      }
    } catch (e) { loadErrors.push('错误态与重试检查失败：' + e.message); }
  }
  const ok = alerts.length === 0 && loadErrors.length === 0 && rendered && tierWarned && identityKept && mcpUxRules
    && mainBootLoading && mainEmptyRule && mainErrorRetry && mainSessionShown
    && pollConn === "已连接" && pollApplied && hydratedHistory && liveReplaced && liveClearedOnIdle && toolReasoningRendered
    && snapshotApplies && readonlyRule && continueBarRules
    && taskButtonRule && decisionCardRule && onlyLastStreams && liveMarkdown && lineRule && toolOnlyReasoning && incrementalAppend && loopFoldDom && nestedScroll && nestedRestore && pendingReplaced && noticeRow && modalDismiss && runningRules && atMenuRefetches && slashMenu
    && wizardProxy && wizardBlocked && sessionNoteRule && historyRunTag && fenceBanner && flowView && flowSwitch && tabLadder
    && statusBarRules && thinkingMenuRules && shellCardRules && statusbarRefresh && connUiRules && reconnectReset && cotScrollRules && consoleErrors.length === 0;
  if (!ok) {
    console.log("alerts（原生弹窗被调用的次数，应为 0）:", JSON.stringify(alerts));
    console.log("notice 渲染:", rendered, "| 虚拟机档不可用提示:", tierWarned, "| 身份标题保留:", identityKept);
    console.log("轮询状态点:", JSON.stringify(pollConn), "| 事件已应用:", pollApplied, "| 盘上转录已补:", hydratedHistory, "| 流式被替换:", liveReplaced, "| 空闲清理:", liveClearedOnIdle, "| 思维链:", toolReasoningRendered);
    console.log("重置快照重置:", snapshotApplies, "| 只读会话:", readonlyRule, "| 只读条恢复入口:", continueBarRules, "| notice 行:", noticeRow, "| 弹层判据:", modalDismiss, "| tool-only 思维链:", toolOnlyReasoning, "| 增量追加:", incrementalAppend, "| 回合折叠:", loopFoldDom, "| 双滚动:", nestedScroll, "| 双滚动重建恢复:", nestedRestore, "| 乐观替换:", pendingReplaced);
    console.log("流式 Markdown:", liveMarkdown, "| 运行态归一（事件为准 / 快照只对账）:", runningRules, "| @ 菜单每次重拉:", atMenuRefetches, "| / 命令菜单:", slashMenu);
    console.log("向导代理形态:", wizardProxy, "| 字段帮助:", wizardHelp, "| 会话级说明:", sessionNoteRule, "| 侧栏运行态:", historyRunTag, "| 围栏横幅:", fenceBanner, "| 流程视图:", flowView, "| 流程随会话切换:", flowSwitch, "| 标签梯级:", tabLadder, "| 状态栏:", statusBarRules, "| 档位刷新:", statusbarRefresh, "| 连接三态:", connUiRules, "| 重连复位:", reconnectReset, "| 思维链滚动:", cotScrollRules);
    console.log("应用侧 console.error:", JSON.stringify(consoleErrors.slice(0, 3)));
    console.log("主区四态：首屏加载=" + mainBootLoading + " 空态=" + mainEmptyRule + " 错误重试=" + mainErrorRetry + " 会话输入区=" + mainSessionShown);
    console.log("loadErrors:", JSON.stringify(loadErrors));
  }
  console.log(ok ? "FRONTEND-INIT-OK" : "FRONTEND-INIT-FAIL");
  process.exit(ok ? 0 : 1);
}, 300);
