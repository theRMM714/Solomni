/* 前端判据：弹窗真的建得起来 + 行解析/按序应用这两条纯逻辑。
 * 用法：node src/presentation/web/assets/modals.smoke.cjs   （输出 FRONTEND-MODALS-OK / FAIL）
 * 为什么需要：连续几个 bug 都在前端渲染层，而 Rust 侧与 HTTP 入站面碰不到 DOM——只能靠肉眼发现。
 * 这里的桩 DOM **会拒绝非节点**（真实 DOM 的 appendChild 就会抛）：
 * numberInput 返回的是 {input, wrap}，误把它当元素传给 field() 会让整个表单建不起来——
 * 真机上就是"点编辑下面无法展开修改"。桩 DOM 若不校验，这类误用就永远照不出来。
 */
const fs = require("fs");
const path = require("path");
const vm = require("vm");
const loadErrors = [];

function el(tag) {
  const node = {
    tagName: (tag || "div").toUpperCase(),
    textContent: "", value: "", className: "", dataset: {}, style: {},
    type: "", checked: false, disabled: false, title: "", placeholder: "",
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
    addEventListener(t, f) { (node._h[t] = node._h[t] || []).push(f); },
    setAttribute() {},
    querySelector: () => el(),
    appendChild(c) {
      // 真实 DOM 会抛：appendChild 只接受节点。桩必须一样严，否则误用照不出来。
      if (!c || typeof c.appendChild !== "function") {
        throw new Error("appendChild 收到非节点（真实 DOM 会抛）：" + JSON.stringify(c === null ? null : Object.keys(c)));
      }
      c.parentNode = node;
      node.children.push(c);
      return c;
    },
    removeChild(c) {
      const i = node.children.indexOf(c);
      if (i >= 0) node.children.splice(i, 1);
      if (c) c.parentNode = null;
      return c;
    },
    onclick: null,
  };
  // 真实 DOM：innerHTML = '' 会清空子节点。桩不模拟这一条，第二次打开弹窗时旧内容还在，
  // 判据就会读到上一个弹窗（测试自己发现过这个不忠实）。
  let html = "";
  Object.defineProperty(node, "innerHTML", {
    get: () => html,
    set: (v) => {
      html = v;
      if (v === "") node.children = [];
    },
  });
  return node;
}

const roots = new Map();
const sandbox = {
  document: {
    querySelector: (s) => {
      if (!roots.has(s)) roots.set(s, el());
      return roots.get(s);
    },
    createElement: (t) => el(t),
    addEventListener() {},
  },
  alert: () => { throw new Error("原生 alert 是红线"); },
  confirm: () => { throw new Error("原生 confirm 是红线"); },
  console, JSON, Promise, Map, Set, Error, Object, Array, String, Number, Boolean, Math, Date, RegExp,
  setTimeout, clearTimeout,
  fetch: async (url) => {
    if (String(url).indexOf("/api/processes") === 0) {
      return {
        ok: true,
        json: async () => ({
          procs: [
            { pid: 4242, alive: true, purpose: "guest", owner: "w-1", since: 1 },
            { pid: 4343, alive: false, purpose: "share:virtiofs", owner: "/work", since: 2 },
          ],
        }),
      };
    }
    if (String(url).indexOf("/api/state") === 0) {
      return {
        ok: true,
        json: async () => ({
          modules: [{ id: "render", brief: "出报告" }],
          providers: [{ id: "p1", base_url: "http://x" }],
          models: [{ id: "m1", name: "M", api_model: "m", provider: "p1", note: "", tools: "standard", context: 32000, is_core: true }],
          agents: [],
          agent_tools: [{ id: 'shell', group: 'shell', brief: '执行命令' }],
          settings: { streaming: true, show_reasoning: true, llm_timeout_secs: 300, compact_at_percent: 70, compact_keep_percent: 15, compact_model: '', max_guests: 2, sandbox: { machine: { windows: { write_acl: false } } } },
          history: [],
          workspace_version: 1, registry_version: 3, registry_error: null, modules_version: 4, modules_error: null, workspaces: [],
        }),
      };
    }
    return { ok: true, json: async () => ({}) };
  },
};
sandbox.window = sandbox;
sandbox.globalThis = sandbox;

function load(file) {
  try {
    vm.runInNewContext(fs.readFileSync(path.join(__dirname, file), "utf8"), sandbox, { filename: file });
  } catch (e) { loadErrors.push(file + " 载入失败：" + e.message); }
}
load("md.js");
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
} catch (e) { loadErrors.push("boot error: " + e.message); }

// 递归收集树里的节点（判"表单真的建出来了"）。
function walk(node, out) {
  out.push(node);
  for (const c of node.children || []) walk(c, out);
  return out;
}
const inputsIn = (node) => walk(node, []).filter((n) => n.tagName === "INPUT");
const hubBody = () => walk(roots.get("#modal-root"), []).find((n) => String(n.className) === "settings-hub");
const openPage = (id) => {
  const hub = hubBody();
  const nav = walk(hub, []).find((n) => String(n.className) === "settings-nav");
  const btn = walk(nav, []).find((n) => n.tagName === "BUTTON" && n.dataset && n.dataset.id === id);
  if (btn) btn.onclick();
  return walk(hub, []).find((n) => String(n.className).indexOf("settings-page") === 0 && n.dataset && n.dataset.id === id);
};
const optionValues = (page) => walk(page, []).filter((n) => n.tagName === "OPTION").map((n) => n.value);
// 每个同步用例从同一份登记处起步（前一个用例可能改过全局 state）。
function seedRegistry() {
  vm.runInNewContext(`
    state.providers = [{ id: "p1", base_url: "http://x" }];
    state.models = [{ id: "m1", name: "M", api_model: "m", provider: "p1", note: "", tools: "standard", context: 0, is_core: true }];
    state.core = "m1";
    state.agents = [];
    state.registryVersion = 3; state.registryError = null; state.modulesVersion = 4; state.modulesError = null;
    registry.notify();
  `, sandbox);
}

const results = [];
function check(name, fn) {
  try {
    const ok = fn();
    results.push([name, !!ok, ""]);
  } catch (e) {
    results.push([name, false, e.message]);
  }
}

if (!loadErrors.length) {
  // ① 模型登记弹窗：建得起来，且有"上下文窗口"数字输入（此前误用对象让整个表单炸掉）。
  check("模型登记弹窗建得起来且含窗口输入", () => {
    vm.runInNewContext("openSettingsHub('models')", sandbox);
    const body = roots.get("#modal-root").children[0].children[0].children[1];
    const nums = inputsIn(body).filter((i) => i.type === "number");
    const text = walk(body, []).map((n) => String(n.textContent || "")).join(" ");
    return nums.length >= 1 && text.indexOf("思考默认档") >= 0 &&
      text.indexOf("思考档位映射") >= 0 && text.indexOf("+ 添加映射") >= 0;
  });
  // ①之一 工具调用选择：默认原生；信封是显式选项。
  check("模型表单：三模式默认 standard 且保留 shell-only / envelope", () => {
    vm.runInNewContext("openSettingsHub('models')", sandbox);
    const body = roots.get("#modal-root").children[0].children[0].children[1];
    const picks = walk(body, []).filter((n) => n.tagName === "SELECT");
    const toolSel = picks.find(
      (s) => (s.children || []).some((o) => o.value === "standard") &&
        (s.children || []).some((o) => o.value === "shell-only") &&
        (s.children || []).some((o) => o.value === "envelope")
    );
    return !!toolSel && toolSel.value === "standard";
  });
  // ①之二 思考映射：逐行配对；已映射档位在其它行不可再选；默认档只列已映射的档。
  check("模型页：思考映射行去重、可增删、默认档只列已映射", () => {
    seedRegistry();
    vm.runInNewContext("openSettingsHub('generate')", sandbox);
    const page = openPage("models");
    const find = (pred) => walk(page, []).find(pred);
    const add = find((n) => n.tagName === "BUTTON" && n.textContent === "+ 添加映射");
    if (!add) return false;
    add.onclick();
    let rows = walk(page, []).filter((n) => String(n.className) === "think-row");
    if (rows.length !== 1) return false;
    let sels = rows.map((r) => walk(r, []).find((n) => n.tagName === "SELECT"));
    const values = (s) => (s.children || []).map((o) => o.value);
    if (values(sels[0]).filter(Boolean).length !== 4) return false;
    add.onclick();
    rows = walk(page, []).filter((n) => String(n.className) === "think-row");
    if (rows.length !== 2) return false;
    sels = rows.map((r) => walk(r, []).find((n) => n.tagName === "SELECT"));
    if (values(sels[1]).indexOf("off") >= 0) return false;
    if (values(sels[0]).indexOf("off") < 0) return false;
    const defSel = find((n) => n.tagName === "SELECT" && (n.children || []).some((o) => String(o.textContent).indexOf("随供应商默认") >= 0));
    if (!defSel || values(defSel).indexOf("off") < 0) return false;
    if (values(defSel).indexOf("high") >= 0) return false;
    const del = rows[0].children.find((c) => c.tagName === "BUTTON" && String(c.className).indexOf("link-btn") >= 0);
    if (!del) return false;
    del.onclick();
    rows = walk(page, []).filter((n) => String(n.className) === "think-row");
    return rows.length === 1 && values(rows[0].children.find((c) => c.tagName === "SELECT")).indexOf("off") >= 0;
  });
  // ①之三 编辑已有模型：映射值按字符串 / JSON 原样回填，默认档回到它自己。
  check("模型页：编辑回填思考映射与默认档", () => {
    vm.runInNewContext(`
      state.providers = [{ id: "p1", base_url: "http://x" }];
      state.models = [{ id: "m1", name: "M", api_model: "m", provider: "p1", note: "", tools: "standard", context: 0, is_core: true, thinking: { default: "high", levels: { off: { thinking: { type: "disabled" } }, high: "high" } } }];
      state.core = "m1"; state.agents = []; registry.notify();
    `, sandbox);
    vm.runInNewContext("openSettingsHub('generate')", sandbox);
    const page = openPage("models");
    const row = walk(page, []).find((n) => String(n.className) === "reg-item");
    const edit = row && walk(row, []).find((n) => n.tagName === "BUTTON" && n.textContent === "编辑");
    if (!edit) return false;
    edit.onclick();
    const rows = walk(page, []).filter((n) => String(n.className) === "think-row");
    if (rows.length !== 2) return false;
    const inputValues = rows.map((r) => String(walk(r, []).find((n) => n.tagName === "INPUT").value));
    const defSel = walk(page, []).find((n) => n.tagName === "SELECT" && (n.children || []).some((o) => String(o.textContent).indexOf("随供应商默认") >= 0));
    return inputValues.indexOf('{"thinking":{"type":"disabled"}}') >= 0 &&
      inputValues.indexOf("high") >= 0 && !!defSel && defSel.value === "high";
  });
  // ①之四 映射值为空：保存前就拒绝，不把空串发给后端。
  check("模型页：思考映射空值拒绝保存", () => {
    seedRegistry();
    vm.runInNewContext("openSettingsHub('generate')", sandbox);
    const page = openPage("models");
    const row = walk(page, []).find((n) => String(n.className) === "reg-item");
    const edit = row && walk(row, []).find((n) => n.tagName === "BUTTON" && n.textContent === "编辑");
    if (!edit) return false;
    edit.onclick();
    const add = walk(page, []).find((n) => n.tagName === "BUTTON" && n.textContent === "+ 添加映射");
    if (!add) return false;
    add.onclick();
    const save = walk(page, []).find((n) => n.tagName === "BUTTON" && n.textContent === "登记 / 更新");
    if (!save) return false;
    save.onclick();
    const msg = walk(roots.get("#modal-root"), []).find((n) => String(n.className).indexOf("modal-msg") === 0);
    return !!msg && String(msg.textContent).indexOf("不能为空") >= 0;
  });
  // ② 设置中心：分页后生成页只有三项数字（超时 / 提醒 / 压缩），同时上台数在资源页。
  check("设置中心：生成页含超时、提醒、压缩、保留与总结模型", () => {
    vm.runInNewContext("openSettingsHub('generate')", sandbox);
    const page = openPage("generate");
    const nums = inputsIn(page).filter((i) => i.type === "number");
    const text = walk(page, []).map((n) => String(n.textContent || "")).join(" ");
    return nums.length >= 4 && text.indexOf("压缩用模型") >= 0 && text.indexOf("压缩保留比例") >= 0;
  });
  // ②之二 思考等级目录在生成页：默认四档是标签（后端 settings.thinking 是权威）。
  check("设置中心：生成页含思考等级标签", () => {
    vm.runInNewContext("openSettingsHub('generate')", sandbox);
    const page = openPage("generate");
    const nodes = walk(page, []);
    const text = nodes.map((n) => String(n.textContent || "")).join(" ");
    const labels = nodes.filter((n) => String(n.className) === "mod-chip-label").map((n) => String(n.textContent));
    const input = nodes.find((n) => n.tagName === "INPUT" && String(n.placeholder).indexOf("新档位") >= 0);
    const add = nodes.find((n) => n.tagName === "BUTTON" && n.textContent === "+ 添加档位");
    return text.indexOf("思考等级") >= 0 && ["off", "low", "high", "max"].every((id) => labels.indexOf(id) >= 0) && !!input && !!add;
  });
  // ②之三 标签录入：空值 / 重复当场拒绝，新档位可加可删。
  check("设置中心：思考等级标签可加、拒重复与空值、可删", () => {
    vm.runInNewContext("openSettingsHub('generate')", sandbox);
    const page = openPage("generate");
    const find = (pred) => walk(page, []).find(pred);
    const input = find((n) => n.tagName === "INPUT" && String(n.placeholder).indexOf("新档位") >= 0);
    const add = find((n) => n.tagName === "BUTTON" && n.textContent === "+ 添加档位");
    if (!input || !add) return false;
    const labels = () => walk(page, []).filter((n) => String(n.className) === "mod-chip-label").map((n) => String(n.textContent));
    input.value = "  "; add.onclick();
    if (labels().length !== 4) return false;
    const err = walk(page, []).find((n) => String(n.className).indexOf("callout-text") === 0 && String(n.textContent).indexOf("不能为空") >= 0);
    const errCard = walk(page, []).find((n) => String(n.className).split(" ").includes("callout-error"));
    if (!err || !errCard) return false;
    input.value = "off"; add.onclick();
    if (labels().filter((x) => x === "off").length !== 1) return false;
    input.value = "xhigh"; add.onclick();
    if (labels().filter((x) => x === "xhigh").length !== 1) return false;
    input.value = "高"; add.onclick();
    if (labels().filter((x) => x === "高").length !== 1) return false;
    const chip = walk(page, []).find((n) => String(n.className) === "mod-chip" && (n.children || []).some((c) => String(c.textContent) === "xhigh"));
    const x = chip && chip.children.find((c) => String(c.className).indexOf("mod-chip-x") === 0);
    if (!x) return false;
    x.onclick();
    return labels().filter((x) => x === "xhigh").length === 0;
  });
  // ②之四 保存时只提交标签 id（不再带显示名）。
  check("设置中心：保存提交思考标签", () => {
    const original = sandbox.fetch;
    let captured = null;
    sandbox.fetch = async (url, opts) => {
      if (String(url).indexOf("/api/commands/set_settings") >= 0) {
        captured = JSON.parse(opts.body);
        return { ok: true, json: async () => ({}) };
      }
      return original(url, opts);
    };
    try {
      vm.runInNewContext("state.registryVersion = 3; state.registryError = null; state.modulesVersion = 4; state.modulesError = null; openSettingsHub('generate')", sandbox);
      const page = openPage("generate");
      const find = (pred) => walk(page, []).find(pred);
      const input = find((n) => n.tagName === "INPUT" && String(n.placeholder).indexOf("新档位") >= 0);
      const add = find((n) => n.tagName === "BUTTON" && n.textContent === "+ 添加档位");
      const save = walk(hubBody(), []).find((n) => n.tagName === "BUTTON" && n.textContent === "保存");
      if (!input || !add || !save) return false;
      input.value = "xhigh"; add.onclick();
      save.onclick();
      if (!captured) return false;
      const levels = (captured.thinking && captured.thinking.levels) || [];
      const ids = levels.map((l) => l.id);
      const off = levels.find((l) => l.id === "off");
      return ids.indexOf("xhigh") >= 0 && !!off && !("label" in off) && captured.expected_version === 3;
    } finally {
      sandbox.fetch = original;
    }
  });
  // ⑥ 同时上台数、并发准入五项与"现在在跑什么"同页；数字都要随保存提交。
  check("设置中心：资源页含同时上台数、并发准入与进程区块", () => {
    vm.runInNewContext("openSettingsHub('generate')", sandbox);
    const page = openPage("resources");
    const nums = inputsIn(page).filter((i) => i.type === "number");
    const nodes = walk(page, []);
    const title = nodes.find((n) => n.className === "form-sec-title" &&
      (n.children || []).some((c) => String(c.textContent) === "进程运行中"));
    const admit = nodes.find((n) => n.className === "form-sec-title" &&
      (n.children || []).some((c) => String(c.textContent) === "并发准入"));
    const logs = nodes.filter((n) => n.className === "cfg-log");
    return nums.length >= 6 && !!title && !!admit && logs.length >= 1;
  });

  // ⑥之三 准入诊断不再冻结：admission 更新后重绘已打开资源页。
  check("设置中心：资源页准入诊断随 admission 重绘", () => {
    const a1 = {
      outbound: { resource: "outbound", active: 1, queued: 0, peak: 1, refused: 0 },
      processes: { resource: "processes", active: 2, queued: 0, peak: 2, refused: 0 },
      loopback: { resource: "loopback", active: 0, queued: 0, peak: 0, refused: 0 },
      recent: [],
    };
    const a2 = {
      outbound: { resource: "outbound", active: 7, queued: 3, peak: 9, refused: 2 },
      processes: { resource: "processes", active: 1, queued: 0, peak: 1, refused: 0 },
      loopback: { resource: "loopback", active: 0, queued: 0, peak: 0, refused: 0 },
      recent: [{ resource: "outbound", owner: "w", reason: "queue-full" }],
    };
    sandbox.state.admission = a1;
    vm.runInNewContext("openSettingsHub('generate')", sandbox);
    const page = openPage("resources");
    let text = walk(page, []).map((n) => String(n.textContent || "")).join(" ");
    if (text.indexOf("进行中 1") < 0) return false;
    sandbox.state.admission = a2;
    vm.runInNewContext("refreshAdmission()", sandbox);
    text = walk(page, []).map((n) => String(n.textContent || "")).join(" ");
    return text.indexOf("进行中 7") >= 0 && text.indexOf("排队 3") >= 0 &&
      text.indexOf("峰值 9") >= 0 && text.indexOf("拒绝 2") >= 0 && text.indexOf("最近拒绝") >= 0;
  });

  // ⑥之一 并发准入五项随保存提交：默认 8/2、8/4、16 原样进 payload。
  check("设置中心：资源页保存提交并发准入五项", () => {
    const original = sandbox.fetch;
    let captured = null;
    sandbox.fetch = async (url, opts) => {
      if (String(url).indexOf("/api/commands/set_settings") >= 0) {
        captured = JSON.parse(opts.body);
        return { ok: true, json: async () => ({}) };
      }
      return original(url, opts);
    };
    try {
      vm.runInNewContext("openSettingsHub('generate')", sandbox);
      const page = openPage("resources");
      const nums = inputsIn(page).filter((i) => i.type === "number");
      if (nums.length < 6) return false;
      const values = ["8", "2", "8", "4", "16"];
      nums.slice(1, 6).forEach((n, i) => { n.value = values[i]; });
      const save = walk(hubBody(), []).find((n) => n.tagName === "BUTTON" && n.textContent === "保存");
      if (!save) return false;
      save.onclick();
      const l = captured && captured.limits;
      return !!l && l.outbound === 8 && l.outbound_background === 2 &&
        l.processes === 8 && l.processes_per_owner === 4 && l.loopback === 16;
    } finally {
      sandbox.fetch = original;
    }
  });
  // ⑥之二 外部工具的登记值与现状同页：三个登记值随保存提交，现状行由后端算（这里读不到也要如实说）。
  check("设置中心：外部工具登记值与现状", () => {
    const original = sandbox.fetch;
    let captured = null;
    sandbox.fetch = async (url, opts) => {
      if (String(url).indexOf("/api/commands/set_settings") >= 0) {
        captured = JSON.parse(opts.body);
        return { ok: true, json: async () => ({}) };
      }
      return original(url, opts);
    };
    try {
      vm.runInNewContext("openSettingsHub('generate')", sandbox);
      const page = openPage("resources");
      const nodes = walk(page, []);
      const box = nodes.find((n) => String(n.className).indexOf("tool-status") >= 0);
      const inputs = inputsIn(page).filter((i) => String(i.placeholder || "").indexOf("项目内补齐") >= 0);
      if (!box || inputs.length !== 3) return false;
      inputs[0].value = " C:/tools/qemu.exe ";
      const save = walk(hubBody(), []).find((n) => n.tagName === "BUTTON" && n.textContent === "保存");
      if (!save) return false;
      save.onclick();
      if (!captured) return false;
      return captured.qemu_path === "C:/tools/qemu.exe"
        && captured.virtiofsd_path === "" && captured.smbd_path === "";
    } finally {
      sandbox.fetch = original;
    }
  });
  check("设置中心：存储页含预算、回收与还原入口", () => {
    vm.runInNewContext("openSettingsHub('generate')", sandbox);
    const page = openPage("storage");
    const nodes = walk(page, []);
    const text = nodes.map((n) => String(n.textContent || "")).join(" ");
    const nums = inputsIn(page).filter((i) => i.type === "number");
    const report = nodes.find((n) => String(n.className) === "storage-report");
    const log = nodes.find((n) => String(n.className) === "cfg-log");
    return nums.length >= 5 && !!report && !log && text.indexOf("可回收缓存") >= 0 && text.indexOf("还原虚拟根") >= 0;
  });
  check("设置中心：底栏保存接线", () => {
    vm.runInNewContext("openSettingsHub('generate')", sandbox);
    openPage("generate");
    const hub = hubBody();
    const save = walk(hub, []).find((n) => n.tagName === "BUTTON" && n.textContent === "保存");
    return !!save && typeof save.onclick === "function";
  });
  check("设置中心：沙箱页只剩机器授权（策略在创建会话时选）", () => {
    vm.runInNewContext("openSettingsHub('generate')", sandbox);
    const page = openPage("sandbox");
    const nodes = walk(page, []);
    const text = nodes.map((n) => String(n.textContent || "")).join(" ");
    const ids = vm.runInNewContext("SETTINGS_PAGES.map((p) => p.id)", sandbox);
    // 策略说明收进标题前的帮助图标；页面上只剩机器授权这一项。
    const helpOnTitle = nodes.some((n) => n.className === "form-sec-title" &&
      (n.children || []).some((c) => String(c.className) === "help-btn"));
    const hit = helpOnTitle && text.indexOf("允许 Windows 写本机目录 ACL") >= 0
      && text.indexOf("网络围栏") < 0 && ids.indexOf("permissions") < 0;
    return hit;
  });
  // 登记处同步：页面已建好并缓存后，新登记的东西必须立刻出现在它的列表 / 下拉里。
  check("模型页先建好，登记供应商后下拉与发现区即时更新", () => {
    seedRegistry();
    vm.runInNewContext("openSettingsHub('generate')", sandbox);
    const page = openPage("models");
    vm.runInNewContext(
      'state.providers = state.providers.concat([{ id: "p2", base_url: "http://y" }]); registry.notify();',
      sandbox
    );
    const text = walk(page, []).map((n) => String(n.textContent || "")).join(" ");
    return optionValues(page).indexOf("p2") >= 0 && text.indexOf("p2") >= 0;
  });
  check("模型页先建好，登记模型后列表与核心下拉即时更新", () => {
    seedRegistry();
    vm.runInNewContext("openSettingsHub('generate')", sandbox);
    const page = openPage("models");
    vm.runInNewContext(
      'state.models = state.models.concat([{ id: "m2", name: "M2", api_model: "m2", provider: "p1", note: "", tools: "envelope", context: 0, is_core: false }]); registry.notify();',
      sandbox
    );
    const text = walk(page, []).map((n) => String(n.textContent || "")).join(" ");
    return optionValues(page).indexOf("m2") >= 0 && text.indexOf("M2") >= 0;
  });
  check("设为核心后模型行的「核心」徽标即时移动", () => {
    seedRegistry();
    vm.runInNewContext("openSettingsHub('generate')", sandbox);
    const page = openPage("models");
    vm.runInNewContext(
      'state.models = state.models.concat([{ id: "m2", name: "M2", api_model: "m2", provider: "p1", note: "", tools: "envelope", context: 0, is_core: false }]); state.core = "m2"; state.models = state.models.map((m) => ({ ...m, is_core: m.id === "m2" })); registry.notify();',
      sandbox
    );
    const idNode = walk(page, []).find((n) => n.className === "reg-id" && String(n.textContent) === "m2");
    return !!idNode && (idNode.children || []).some((c) => c.className === "reg-core");
  });
  check("登记处同步不重建表单（正在填的输入不丢）", () => {
    seedRegistry();
    vm.runInNewContext("openSettingsHub('generate')", sandbox);
    const page = openPage("models");
    const idInput = walk(page, []).find((n) => n.tagName === "INPUT" && n.placeholder === "id");
    idInput.value = "正在填的 id";
    vm.runInNewContext(
      'state.providers = state.providers.concat([{ id: "p3", base_url: "http://z" }]); registry.notify();',
      sandbox
    );
    return idInput.value === "正在填的 id";
  });
  check("agent 页新建弹层：登记模型后默认模型下拉即时更新", () => {
    seedRegistry();
    vm.runInNewContext("openSettingsHub('generate')", sandbox);
    const page = openPage("agents");
    const add = walk(page, []).find((n) => n.tagName === "BUTTON" && n.textContent === "+ 新建 agent");
    if (!add) return false;
    add.onclick();
    vm.runInNewContext(
      'state.models = state.models.concat([{ id: "m3", name: "M3", api_model: "m3", provider: "p1", note: "", tools: "envelope", context: 0, is_core: false }]); registry.notify();',
      sandbox
    );
    return optionValues(roots.get("#modal-root")).indexOf("m3") >= 0;
  });
  check("模型表单：上下文窗口用 tokens 后缀、说明进帮助图标", () => {
    vm.runInNewContext("openSettingsHub('models')", sandbox);
    const body = roots.get("#modal-root").children[0].children[0].children[1];
    const nodes = walk(body, []);
    const label = nodes.find((n) => n.className === "wf-label-text" && n.textContent === "上下文窗口");
    const unit = nodes.find((n) => n.className === "wf-unit-suffix" && n.textContent === "tokens");
    return !!label && !!unit && nodes.some((n) => n.className === "help-btn");
  });
  const fireNode = (node, type) => { for (const f of (node._h && node._h[type]) || []) f({ target: node }); };
  const captureCommand = async (action, src) => {
    const original = sandbox.fetch; let captured = null;
    sandbox.fetch = async (url, opts) => {
      if (String(url).indexOf('/api/commands/' + action) >= 0) {
        captured = JSON.parse(opts.body);
        return { ok: true, json: async () => ({}) };
      }
      return original(url, opts);
    };
    try { return src(() => captured); } finally { sandbox.fetch = original; }
  };
  check("设置表单：无改动时外部更新完整重填并绑定新版本", () => {
    seedRegistry();
    return captureCommand('set_settings', (captured) => {
      vm.runInNewContext("state.settings = { ...state.settings, streaming: true }; openSettingsHub('generate')", sandbox);
      const page = openPage('generate');
      const box = inputsIn(page).find((i) => i.type === 'checkbox');
      if (!box) return false;
      vm.runInNewContext("state.settings = { ...state.settings, streaming: false }; state.registryVersion = 7; registry.notify();", sandbox);
      if (box.checked !== false) return false;
      const save = walk(hubBody(), []).find((n) => n.tagName === 'BUTTON' && n.textContent === '保存');
      if (!save) return false;
      save.onclick();
      const body = captured();
      return !!body && body.expected_version === 7 && body.streaming === false;
    });
  });
  check("设置表单：有未保存输入时保留旧基线，旧控件保存按风险带旧版本", () => {
    seedRegistry();
    return captureCommand('set_settings', (captured) => {
      vm.runInNewContext("state.settings = { ...state.settings, streaming: true }; openSettingsHub('generate')", sandbox);
      const page = openPage('generate');
      const box = inputsIn(page).find((i) => i.type === 'checkbox');
      if (!box) return false;
      box.checked = false; fireNode(box, 'change');
      vm.runInNewContext("state.settings = { ...state.settings, streaming: true }; state.registryVersion = 7; registry.notify();", sandbox);
      if (box.checked !== false) return false;
      const save = walk(hubBody(), []).find((n) => n.tagName === 'BUTTON' && n.textContent === '保存');
      if (!save) return false;
      save.onclick();
      const body = captured();
      return !!body && body.expected_version === 3;
    });
  });
  check("供应商表单：外部登记变化后旧输入不丢且保存不带新版本", () => {
    seedRegistry();
    return captureCommand('upsert_provider', (captured) => {
      vm.runInNewContext("state.registryVersion = 3; openSettingsHub('generate')", sandbox);
      const page = openPage('providers');
      const inputs = inputsIn(page);
      const idIn = inputs.find((i) => i.placeholder === 'id');
      const urlIn = inputs.find((i) => i.placeholder === 'base_url');
      const keyIn = inputs.find((i) => String(i.placeholder).indexOf('api_key') >= 0);
      if (!idIn || !urlIn || !keyIn) return false;
      idIn.value = 'p9'; urlIn.value = 'http://p9'; keyIn.value = 'k9';
      fireNode(idIn, 'input');
      vm.runInNewContext("state.providers = state.providers.concat([{ id: 'p2', base_url: 'http://p2' }]); state.registryVersion = 7; registry.notify();", sandbox);
      if (idIn.value !== 'p9' || urlIn.value !== 'http://p9') return false;
      const save = walk(page, []).find((n) => n.tagName === 'BUTTON' && n.textContent === '登记 / 更新');
      if (!save) return false;
      save.onclick();
      const body = captured();
      return !!body && body.expected_version === 3 && body.id === 'p9';
    });
  });
  check("模型表单：外部登记变化后旧输入不丢且保存不带新版本", () => {
    seedRegistry();
    return captureCommand('upsert_model', (captured) => {
      vm.runInNewContext("state.registryVersion = 3; openSettingsHub('generate')", sandbox);
      const page = openPage('models');
      const inputs = inputsIn(page);
      const idIn = inputs.find((i) => i.placeholder === 'id');
      const nameIn = inputs.find((i) => i.placeholder === '展示名');
      const apiIn = inputs.find((i) => String(i.placeholder).indexOf('真正发给供应商') === 0);
      const sel = walk(page, []).find((n) => n.tagName === 'SELECT' && (n.children || []).some((o) => o.value === 'p1'));
      if (!idIn || !nameIn || !apiIn || !sel) return false;
      idIn.value = 'm9'; nameIn.value = 'M9'; apiIn.value = 'm9'; sel.value = 'p1';
      fireNode(idIn, 'input'); fireNode(sel, 'change');
      vm.runInNewContext("state.models = state.models.concat([{ id: 'm2', name: 'M2', api_model: 'm2', provider: 'p1', note: '', tools: 'standard', context: 0, is_core: false }]); state.registryVersion = 7; registry.notify();", sandbox);
      if (idIn.value !== 'm9' || apiIn.value !== 'm9') return false;
      const save = walk(page, []).find((n) => n.tagName === 'BUTTON' && n.textContent === '登记 / 更新');
      if (!save) return false;
      save.onclick();
      const body = captured();
      return !!body && body.expected_version === 3 && body.id === 'm9';
    });
  });
  check("预填 agent 表单：外部更新后未保存控件仍用打开时基线", () => {
    seedRegistry();
    vm.runInNewContext("state.agents = [{ name: '甲', modules: [], connections: [], tools: [], model: '', note: '', chara: '', builtin: false }];", sandbox);
    return captureCommand('upsert_agent', (captured) => {
      vm.runInNewContext("state.registryVersion = 3; openSettingsHub('generate')", sandbox);
      openPage('agents');
      const hub = hubBody();
      const edit = walk(hub, []).find((n) => n.tagName === 'BUTTON' && n.textContent === '编辑');
      if (!edit) return false;
      edit.onclick();
      vm.runInNewContext("state.models = state.models.concat([{ id: 'm2', name: 'M2', api_model: 'm2', provider: 'p1', note: '', tools: 'standard', context: 0, is_core: false }]); state.registryVersion = 7; registry.notify();", sandbox);
      const save = walk(roots.get('#modal-root'), []).find((n) => n.tagName === 'BUTTON' && n.textContent === '保存 agent');
      if (!save) return false;
      save.onclick();
      const body = captured();
      return !!body && body.expected_version === 3 && body.name === '甲';
    });
  });
  // ③ 回合分隔行要可见：解析成系统分隔行，而不是 who=标签、text 为空的空行。
  check("回合分隔行解析成系统行", () => {
    const out = vm.runInNewContext(
      "lineParts({ kind: 'system', line: '[回合 t2｜第 0 轮]' })",
      sandbox
    );
    return out.length === 1 && out[0].cls === "sys system" && out[0].text.indexOf("回合") >= 0;
  });
  // ④ 轮次分隔行同样（两种标签都要认），但它是流程行、不是系统注入行。
  check("轮次分隔行解析成流程行", () => {
    const out = vm.runInNewContext(
      "lineParts({ kind: 'round', speaker: '轮次', line: '2' })",
      sandbox
    );
    return out.length === 1 && out[0].cls === "sys round" && out[0].text === "轮次 2" && out[0].who === "";
  });
  // ⑤ 批次按 seq 应用，游标**单调前进**（事实只有一条来路：事件台）。
  check("批次按 seq 应用，游标只前进", () => {
    const got = vm.runInNewContext(`
      (() => {
        state.sessions.set("s1", { sid: "s1", lines: [], live: [], pending: null, sending: false, done: false, fold: {}, scroll: {} });
        progress.seq = 0;
        applyBatch(1, "s1", [{ type: "notice", text: "第一" }]);
        applyBatch(2, "s1", [{ type: "notice", text: "第二" }]);
        const lines = state.sessions.get("s1").lines.map((l) => l.text);
        return { lines, applied: progress.seq };
      })()
    `, sandbox);
    return got.applied === 2 && got.lines.length === 2 &&
      got.lines[0].indexOf("第一") >= 0 && got.lines[1].indexOf("第二") >= 0;
  });
  // ⑥ 节点进度只进流程视图，不在转录里占行（不回退成系统文本行、也不再是节点卡）。
  check("节点回报进流程视图而不是转录行", () => {
    const snippet = [
      "(() => {",
      '  state.sessions.set("s2", { sid: "s2", lines: [], live: [], pending: null, sending: false, done: false, fold: {}, scroll: {} });',
      '  const s = state.sessions.get("s2");',
      '  absorb(s, { type: "plan_review", plan: "P", chain: { nodes: [{ id: "n1", title: "抽语料", assignee: "甲", status: "pending", sub_session: "w--a" }] } });',
      '  absorb(s, { type: "node_started", node: "n1", sid: "w--a", assignee: "甲" });',
      '  absorb(s, { type: "report", id: "n1", rework: 2, text: "语料抽好了\\n第二行也留着" });',
      '  const n = s.flow.nodes[0] || {};',
      '  return { lines: s.lines.length, status: n.status, sid: n.sid, rework: n.rework, report: n.report };',
      "})()",
    ].join("\n");
    const got = vm.runInNewContext(snippet, sandbox);
    return got.lines === 0 && got.status === "done" && got.sid === "w--a" &&
      got.rework === 2 && String(got.report).indexOf("语料抽好了") === 0;
  });
  // ⑦ 动作与工具测试页已删除；模块页本身不提供调用入口。
  check("模块页不含调用入口", () => {
    const mods = vm.runInNewContext(`
      (() => {
        const ctx = openModal('测试', () => {});
        renderModulesPanel(ctx,
          [{ id: 'research', version: '0.1.0', brief: '调研', enabled: true,
             permissions: { run: 'full' }, permissions_text: '宿主权限（run: full，不经围栏）',
             services: [{ name: 'fs', enabled: false }] },
           { id: 'fencedmod', version: '0.1.0', brief: '围栏服务', enabled: true,
             permissions: null, services: [{ name: 'svc', enabled: true }] },
           { id: 'lonely', brief: '只有 system', enabled: false, permissions: null, services: [] }],
          [{ module: 'research', name: 'fs', adapter: 'mcp', state: '未启动', sandbox: 'none' },
           { module: 'fencedmod', name: 'svc', adapter: 'mcp', state: '运行中', sandbox: 'fenced' }],
          async () => {});
        const walk = (n, out) => { out.push(n); for (const c of (n.children || [])) walk(c, out); return out; };
        const nodes = walk($('#modal-root'), []);
        const texts = nodes.map((n) => n.textContent || '');
        const labels = nodes.filter((n) => n.tagName === 'BUTTON').map((n) => n.textContent);
        return {
          version: texts.some((t) => t.indexOf('research 0.1.0') >= 0),
          service: texts.some((t) => t.indexOf('fs · mcp · 未启动') >= 0),
          fullNote: texts.some((t) => t.indexOf('常驻服务以宿主权限运行（run: full') >= 0),
          fencedNote: texts.some((t) => t.indexOf('常驻服务在围栏中运行') >= 0),
          fencedRow: texts.some((t) => t.indexOf('svc · mcp · 运行中 · 围栏运行（fenced）') >= 0),
          noInvoke: labels.indexOf('运行') < 0 && labels.indexOf('使用') < 0,
        };
      })()
    `, sandbox);
    return mods.version && mods.service && mods.fullNote && mods.fencedNote && mods.fencedRow && mods.noInvoke;
  });
  // ⑧ 核心默认块：设置模型页顶部有下拉与保存，容器须给二者留间距（保存按钮紧贴下拉的回归）。
  check("核心默认块：下拉与保存按钮在设置模型页且有间距", () => {
    seedRegistry();
    vm.runInNewContext("openSettingsHub('generate')", sandbox);
    const page = openPage("models");
    const core = walk(page, []).find((n) => String(n.className) === "settings-core");
    const save = core && walk(core, []).find((n) => n.tagName === "BUTTON" && n.textContent === "保存");
    const label = core && walk(core, []).find((n) => n.className === "wf-label-text" && n.textContent === "核心 AI 默认模型");
    const css = fs.readFileSync(path.join(__dirname, "style.css"), "utf8");
    const rule = (css.match(/\.settings-core\s*\{[^}]*\}/) || [""])[0];
    const spaced = /display:\s*flex/.test(rule) && /flex-direction:\s*column/.test(rule) &&
      /gap:\s*(12px|var\(--sp-3\))/.test(rule);
    return !!(core && save && label && spaced);
  });
  // 弹层栈：关上层保留下层；关全部才清空（向导里开 agent / 模块选择器不丢状态的基础）。
  check("弹层叠层：关上层保留下层，关全部才清空", () => {
    const got = vm.runInNewContext(`
      (() => {
        closeModal();
        const root = document.querySelector('#modal-root');
        openModal('下层', (c) => { c.body.appendChild(ui.el('div', 'lower', 'LOWER')); });
        const top = openModalLayer('上层', (c) => { c.body.appendChild(ui.el('div', 'upper', 'UPPER')); });
        const walk = (n, out) => { out.push(n); for (const c of (n.children || [])) walk(c, out); return out; };
        const lowerBefore = walk(root, []).some((n) => n.className === 'lower');
        const upperBefore = walk(root, []).some((n) => n.className === 'upper');
        top.close();
        const lowerAfter = walk(root, []).some((n) => n.className === 'lower');
        const upperAfter = walk(root, []).some((n) => n.className === 'upper');
        closeModal();
        const cleared = root.children.length === 0;
        return { lowerBefore, upperBefore, lowerAfter, upperAfter, cleared };
      })()
    `, sandbox);
    return got.lowerBefore && got.upperBefore && got.lowerAfter && !got.upperAfter && got.cleared;
  });
  // 模块搜索只认名字（id）与简介（brief），不串 runtimes 等字段。
  check("模块搜索只匹配名字与简介", () => {
    const got = vm.runInNewContext(`
      (() => {
        state.modules = [
          { id: 'research', brief: '调研', runtimes: ['python'] },
          { id: 'db', brief: '数据库', runtimes: ['ruby'] }
        ];
        return {
          byId: moduleMatches(state.modules[0], 'res'),
          byBrief: moduleMatches(state.modules[1], '数据'),
          notRuntime: moduleMatches(state.modules[0], 'python'),
          multi: moduleMatches(state.modules[0], 'res 调研'),
          blank: moduleMatches(state.modules[0], '')
        };
      })()
    `, sandbox);
    return got.byId && got.byBrief && !got.notRuntime && got.multi && got.blank;
  });
  // 模块选择器：已加入置顶、不参与搜索；可选列表排除已加入；点卡片可来回切换。
  check("模块选择器：已加入置顶且可选列表排除已加入", () => {
    const got = vm.runInNewContext(`
      (() => {
        state.modules = [
          { id: 'research', brief: '调研' },
          { id: 'db', brief: '数据库' }
        ];
        closeModal();
        openModulePicker({ selected: ['research'], onDone: () => {} });
        const root = document.querySelector('#modal-root');
        const walk = (n, out) => { out.push(n); for (const c of (n.children || [])) walk(c, out); return out; };
        const tileOf = (id) => {
          const idNode = walk(root, []).find((n) => String(n.className) === 'mod-tile-id' && String(n.textContent) === id);
          let t = idNode;
          while (t && String(t.className).split(' ').indexOf('mod-tile') < 0) t = t.parentNode;
          return t;
        };
        const isAdded = (t) => !!t && String(t.className).split(' ').indexOf('is-added') >= 0;
        const before = {
          added: isAdded(tileOf('research')),
          availableHasDb: !!tileOf('db'),
          availableHasResearch: !isAdded(tileOf('research')) && !!tileOf('research')
        };
        const search = walk(root, []).find((n) => n.tagName === 'INPUT');
        search.value = 'research';
        (search._h.input || []).forEach((f) => f());
        const afterSearch = {
          addedStill: isAdded(tileOf('research')),
          dbHidden: !tileOf('db')
        };
        tileOf('research').onclick();
        const afterRemove = {
          addedGone: !isAdded(tileOf('research')),
          backToAvailable: !!tileOf('research') && !isAdded(tileOf('research'))
        };
        closeModal();
        return { before, afterSearch, afterRemove };
      })()
    `, sandbox);
    return got.before.added && got.before.availableHasDb && !got.before.availableHasResearch
      && got.afterSearch.addedStill && got.afterSearch.dbHidden
      && got.afterRemove.addedGone && got.afterRemove.backToAvailable;
  });
  // 临时 agent 弹层必须有：人设输入、模块加号、加入按钮。
  check("新建临时 agent 弹层含人设 / 模块加号", () => {
    const got = vm.runInNewContext(`
      (() => {
        closeModal();
        openTempAgentSheet({ onAdd: () => {} });
        const root = document.querySelector('#modal-root');
        const walk = (n, out) => { out.push(n); for (const c of (n.children || [])) walk(c, out); return out; };
        const nodes = walk(root, []);
        return {
          add: nodes.some((n) => n.tagName === 'BUTTON' && n.textContent === '加入本次（临时）'),
          modAdd: nodes.some((n) => n.tagName === 'BUTTON' && n.textContent === '+ 添加模块'),
          chara: nodes.some((n) => n.tagName === 'TEXTAREA' && String(n.placeholder).indexOf('人设') >= 0)
        };
      })()
    `, sandbox);
    vm.runInNewContext("closeModal()", sandbox);
    return got.add && got.modAdd && got.chara;
  });
}

const failed = results.filter((r) => !r[1]);
for (const [name, ok, why] of results) {
  console.log((ok ? "PASS " : "FAIL ") + name + (ok ? "" : " :: " + why));
}
if (loadErrors.length) console.log("loadErrors:", JSON.stringify(loadErrors));
const ok = failed.length === 0 && loadErrors.length === 0;
console.log(ok ? "FRONTEND-MODALS-OK" : "FRONTEND-MODALS-FAIL");
process.exit(ok ? 0 : 1);
