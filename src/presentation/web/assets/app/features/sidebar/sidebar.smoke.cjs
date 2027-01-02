/* 侧栏冒烟：抽屉能开能合（aria-expanded 跟着状态走），renderHistory 的损坏组与有树无记录提示。
 * 用法：node src/presentation/web/assets/app/features/sidebar/sidebar.smoke.cjs （输出 SIDEBAR-SMOKE-OK / FAIL）
 * 为什么需要：窄屏下按钮只开会不合，是真实发生过的回归；桩 DOM 足以钉住这条判据。
 */
const path = require("path");
const { pathToFileURL } = require("url");

const failures = [];
function check(name, cond, extra) {
  if (!cond) failures.push(name + (extra === undefined ? "" : " :: " + extra));
}

function allText(n) {
  let s = n && n.textContent !== undefined && n.textContent !== null ? String(n.textContent) : "";
  for (const c of (n && n.children) || []) s += allText(c);
  return s;
}

function byClass(rootNode, cls) {
  const out = [];
  const walk = (n) => {
    if (String(n.className || "").split(/\s+/).includes(cls)) out.push(n);
    for (const c of n.children || []) walk(c);
  };
  for (const c of (rootNode && rootNode.children) || []) walk(c);
  return out;
}

function node() {
  const n = {
    attrs: {},
    classes: new Set(),
    classList: {
      add(c) { n.classes.add(c); },
      remove(c) { n.classes.delete(c); },
      contains(c) { return n.classes.has(c); },
      toggle(c, on) {
        if (on === undefined) on = !n.classes.has(c);
        if (on) n.classes.add(c); else n.classes.delete(c);
        return on;
      },
    },
    setAttribute(k, v) { n.attrs[k] = String(v); },
    set innerHTML(v) { if (v === "") { n.children.length = 0; n.textContent = ""; } },
    get innerHTML() { return ""; },
    dataset: {},
    children: [],
    appendChild(c) { n.children.push(c); return c; },
  };
  return n;
}

(async () => {
  const sidebar = node();
  const mask = node();
  const drawerBtn = node();
  const wsBox = node();
  const wsFilter = node();
  const nodes = new Map([
    ["#sidebar", sidebar], ["#drawer-mask", mask], ["#btn-drawer", drawerBtn],
    ["#workspace-list", wsBox], ["#ws-filter", wsFilter],
  ]);
  const state = {
    wsClosed: new Set(), wsMode: "active", activeSid: null,
    history: [], workspaces: [], sessions: new Map(), views: new Map(), running: new Set(),
    treeOpen: new Set(), historyDamaged: [],
  };
  const notices = [];
  const ui = {
    iconButton: (o) => { const n = node(); n.iconLabel = o.label; return n; },
    icon: () => node(),
    menu: () => {},
    notice: (title, text, kind) => { notices.push({ title, text, kind }); },
  };
  const app = { typeLabel: (a) => a || "" };
  const sessions = await import(pathToFileURL(path.join(__dirname, "../../stores/sessions.js")).href);
  sessions.mount({}, { state, stores: { snapshotRunning: () => false } });

  const mod = await import(pathToFileURL(path.join(__dirname, "sidebar.js")).href);
  const root = {};
  mod.mount(root, {
    g: { matchMedia: () => ({ matches: true }), addEventListener() {} },
    doc: { querySelector: (s) => nodes.get(s) || node(), createElement: () => node(), addEventListener() {} },
    state, api: {},
    ui, app,
  });

  // 工作区行与菜单：悬停说清根 / 策略 / 创建时间，失联标徽标，菜单给在文件夹显示。
  const wsExt = { id: "proj", name: "proj", root: "D:/x/proj", policy_label: "隔离", created_at: 1760000000, root_missing: false, trees: [] };
  const rowExt = mod.workspaceRow(wsExt);
  check("工作区悬停含根路径与创建时间", rowExt.dataset.tip.includes("D:/x/proj") && rowExt.dataset.tip.includes("创建于"), rowExt.dataset.tip);
  const labelsExt = mod.workspaceMenu(wsExt).filter((i) => i.label).map((i) => i.label);
  check("外部根菜单含在文件夹显示与更改根目录", labelsExt.includes("在文件夹显示") && labelsExt.includes("更改根目录"), labelsExt.join("/"));
  const rebuildExt = mod.workspaceMenu(wsExt).find((i) => i.label === "重建历史…");
  check("工作区菜单有重建历史", !!rebuildExt, labelsExt.join("/"));
  check("空工作区没有树时重建历史禁用", rebuildExt && rebuildExt.disabled === true, rebuildExt && rebuildExt.reason);
  const withTree = { ...wsExt, trees: ["w"] };
  const rebuildTree = mod.workspaceMenu(withTree).find((i) => i.label === "重建历史…");
  check("有会话树时重建历史可点", rebuildTree && rebuildTree.disabled === false, rebuildTree && rebuildTree.reason);
  const rowBad = mod.workspaceRow({ ...wsExt, root_missing: true });
  check("失联工作区行标 bad", String(rowBad.className).split(/\s+/).includes("bad"), rowBad.className);
  check("失联行有失联徽标", rowBad.children.some((c) => c.textContent === "失联"));
  check("失联悬停提示可接回", rowBad.dataset.tip.includes("失联") && rowBad.dataset.tip.includes("更改根目录"), rowBad.dataset.tip);
  const wsInner = { id: "p2", name: "p2", root: null, created_at: 0, root_missing: false, trees: [] };
  const labelsInner = mod.workspaceMenu(wsInner).filter((i) => i.label).map((i) => i.label);
  check("产品内菜单不给更改根目录但给在文件夹显示", !labelsInner.includes("更改根目录") && labelsInner.includes("在文件夹显示"), labelsInner.join("/"));
  check("产品内悬停说共享区在产品内", mod.workspaceRow(wsInner).dataset.tip.includes("共享区在产品内"));

  // 状态灯：颜色判据是纯函数，不必搭完整的会话树 DOM。
  const lamp = mod.lampOf;
  check("归档会话的灯", lamp({ name: "a", run: "archived" }) === "archived");
  check("已停止会话的灯", lamp({ name: "b", run: "stopped" }) === "stop");
  check("等裁决会话的灯", lamp({ name: "c", run: "open" }, { pending: { kind: "plan" } }) === "wait");
  check("进行中会话的灯", lamp({ name: "d", run: "open" }, { running: true }) === "run");
  check("跑完的会话回到闲置", lamp({ name: "e", run: "open", done: true }, { running: true }) === "idle");
  check("会话表说在跑也算进行中", lamp({ name: "f", run: "open" }, null, new Set(["f"])) === "run");
  check("没有会话视图时按闲置", lamp({ name: "g", run: "open" }) === "idle");

  // ---- renderHistory：记录损坏组与「有树无记录」提示 ----
  const kidsOf = (box) => box.children.find((c) => String(c.className).split(/\s+/).includes("ws-kids")) || null;
  function resetState(extra) {
    state.wsClosed = new Set();
    state.wsMode = "active";
    state.activeSid = null;
    state.autoOpenWsFor = undefined;
    state.autoOpenedFor = undefined;
    state.history = [];
    state.workspaces = [];
    state.sessions = new Map();
    state.views = new Map();
    state.running = new Set();
    state.treeOpen = new Set();
    state.historyDamaged = [];
    Object.assign(state, extra || {});
    wsBox.children.length = 0;
    wsBox.textContent = "";
    notices.length = 0;
  }

  // (a) 记录正常：工作区展开，ws-kids 下恰有一条 t1 行。
  resetState({
    workspaces: [{ id: "test", name: "test", trees: ["t1"] }],
    history: [{ name: "t1", parent: null, workspace: "test", run: "active" }],
  });
  root.renderHistory();
  const wsRowA = wsBox.children.find((c) => String(c.className).split(/\s+/).includes("ws-item"));
  const kidsA = kidsOf(wsBox);
  const itemsA = kidsA ? byClass(kidsA, "history-item") : [];
  check("renderHistory(a): 工作区展开", wsRowA && wsRowA.attrs["aria-expanded"] === "true", wsRowA && wsRowA.attrs["aria-expanded"]);
  check("renderHistory(a): ws-kids 下恰有一条含 t1 的会话行",
    itemsA.length === 1 && allText(itemsA[0]).includes("t1"),
    "items=" + itemsA.length + " text=" + itemsA.map(allText).join("|"));
  check("renderHistory(a): 有记录时不给未载入提示",
    kidsA && !allText(kidsA).includes("未载入") && !allText(kidsA).includes("待载入"), kidsA && allText(kidsA));
  check("renderHistory(a): 无损坏条目不画记录损坏组", !allText(wsBox).includes("记录损坏（"), allText(wsBox));

  // (b) 有树无记录：ws-kids 给出中性提示（记录待载入）。
  resetState({
    workspaces: [{ id: "test", name: "test", trees: ["t1"] }],
    history: [],
  });
  root.renderHistory();
  const kidsB = kidsOf(wsBox);
  const hintB = kidsB ? byClass(kidsB, "ws-trees-unloaded") : [];
  check("renderHistory(b): 有树无记录时 ws-kids 给出提示",
    hintB.length === 1 && allText(hintB[0]).includes("1 棵会话树") && allText(hintB[0]).includes("记录待载入"),
    hintB.map(allText).join("|"));
  check("renderHistory(b): 无记录时 ws-kids 无会话行", !!kidsB && byClass(kidsB, "history-item").length === 0);
  check("renderHistory(b): 无损坏条目不画记录损坏组", !allText(wsBox).includes("记录损坏（"), allText(wsBox));

  // (c) 记录损坏：出现「记录损坏（1）」组与一行，点击 / Enter / 空格触发 warn notice。
  resetState({
    workspaces: [{ id: "test", name: "test", trees: ["t1"] }],
    history: [],
    historyDamaged: [{ name: "t1", path: "t1/meta.yaml", error: "unknown field `delegate`" }],
  });
  root.renderHistory();
  const kidsC = kidsOf(wsBox);
  const hintC = kidsC ? byClass(kidsC, "ws-trees-unloaded") : [];
  check("renderHistory(c): 有损坏条目时提示指向记录损坏组",
    hintC.length === 1 && allText(hintC[0]).includes("记录未载入") && allText(hintC[0]).includes("记录损坏（1）"),
    hintC.map(allText).join("|"));
  const headC = byClass(wsBox, "history-archived-group").find((g) => allText(g).includes("记录损坏（1）"));
  const rowsC = byClass(wsBox, "history-item").filter((r) => allText(r).includes("t1"));
  check("renderHistory(c): 出现「记录损坏（1）」组与一行", !!headC && rowsC.length === 1, "head=" + !!headC + " rows=" + rowsC.length);
  const rowC = rowsC[0];
  check("renderHistory(c): 损坏行有 role=button 与规定 data-tip",
    !!rowC && rowC.attrs.role === "button" &&
      rowC.dataset.tip === "t1\n记录损坏：unknown field `delegate`\nt1/meta.yaml",
    rowC && rowC.dataset.tip);
  check("renderHistory(c): 损坏行标「记录损坏」且无铅笔",
    !!rowC && allText(rowC).includes("记录损坏") && byClass(rowC, "hpen").length === 0,
    rowC && allText(rowC));
  if (rowC) rowC.onclick();
  const nClick = notices[notices.length - 1];
  check("renderHistory(c): 点击触发 warn notice，含错误与相对路径",
    notices.length === 1 && nClick && nClick.kind === "warn" &&
      String(nClick.text).includes("unknown field `delegate`") && String(nClick.text).includes("t1/meta.yaml"),
    JSON.stringify(nClick));
  if (rowC) rowC.onkeydown({ key: "Enter", preventDefault() {} });
  if (rowC) rowC.onkeydown({ key: " ", preventDefault() {} });
  check("renderHistory(c): Enter / 空格同样触发 notice", notices.length === 3, "notices=" + notices.length);

  // (d) 归档档同样出现记录损坏组；工作区仍保留归档档的空提示。
  resetState({
    wsMode: "archived",
    workspaces: [{ id: "test", name: "test", trees: ["t1"] }],
    history: [],
    historyDamaged: [{ name: "t1", path: "t1/meta.yaml", error: "unknown field `delegate`" }],
  });
  root.renderHistory();
  const headD = byClass(wsBox, "history-archived-group").find((g) => allText(g).includes("记录损坏（1）"));
  const rowsD = byClass(wsBox, "history-item").filter((r) => allText(r).includes("t1"));
  check("renderHistory(d): 归档档同样出现记录损坏组与一行", !!headD && rowsD.length === 1, allText(wsBox));
  const kidsD = kidsOf(wsBox);
  check("renderHistory(d): 归档档仍给空提示且不重复未载入提示",
    !!kidsD && allText(kidsD).includes("这个工作区没有归档会话") && !allText(kidsD).includes("记录未载入"),
    kidsD && allText(kidsD));
  if (rowsD[0]) rowsD[0].onclick();
  check("renderHistory(d): 归档档点击损坏行同样触发 notice",
    notices.length === 1 && notices[0].kind === "warn" && String(notices[0].text).includes("t1/meta.yaml"),
    JSON.stringify(notices[0]));

  root.toggleSidebar();
  check("第一次点开抽屉", sidebar.classList.contains("open") && mask.classList.contains("show"));
  check("点开后 aria-expanded=true", drawerBtn.attrs["aria-expanded"] === "true", drawerBtn.attrs["aria-expanded"]);

  root.toggleSidebar();
  check("再点一次收起抽屉", !sidebar.classList.contains("open") && !mask.classList.contains("show"));
  check("收起后 aria-expanded=false", drawerBtn.attrs["aria-expanded"] === "false", drawerBtn.attrs["aria-expanded"]);

  root.openDrawer();
  check("遮罩/外部入口打开时也同步 aria", drawerBtn.attrs["aria-expanded"] === "true");
  root.closeDrawer();
  check("关闭入口清掉展开态", drawerBtn.attrs["aria-expanded"] === "false" && !sidebar.classList.contains("open"));

  if (failures.length) {
    console.error("侧栏抽屉冒烟失败：");
    for (const f of failures) console.error(" - " + f);
    console.error("SIDEBAR-SMOKE-FAIL");
    process.exit(1);
  }
  console.log("侧栏抽屉：开 / 合 / aria-expanded 均已验证");
  console.log("SIDEBAR-SMOKE-OK");
})();
