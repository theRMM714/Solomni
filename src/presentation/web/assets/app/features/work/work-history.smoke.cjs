/* 提交历史分页冒烟：真实 commits.js + 最小 DOM/弹层桩，钉住页码、总数、跳转和每页条数。
 * 用法：node src/presentation/web/assets/app/features/work/work-history.smoke.cjs
 *   输出 WORK-HISTORY-SMOKE-OK / FAIL。 */
const path = require("path");
const { pathToFileURL } = require("url");

const failures = [];
function check(name, cond, extra) { if (!cond) failures.push(name + (extra === undefined ? "" : " :: " + JSON.stringify(extra))); }

function makeEl(tag) {
  const node = {
    tagName: String(tag || "div").toUpperCase(), className: "", textContent: "", value: "", type: "",
    min: "", max: "", placeholder: "", disabled: false, selected: false, dataset: {}, attrs: {},
    children: [], parentNode: null, onclick: null, onkeydown: null, onchange: null,
    appendChild(c) { if (!c) return c; if (c.parentNode) c.parentNode.removeChild(c); c.parentNode = node; node.children.push(c); return c; },
    removeChild(c) { const i = node.children.indexOf(c); if (i >= 0) { node.children.splice(i, 1); c.parentNode = null; } return c; },
    remove() { if (node.parentNode) node.parentNode.removeChild(node); },
    setAttribute(k, v) { node.attrs[k] = String(v); },
    getAttribute(k) { return Object.prototype.hasOwnProperty.call(node.attrs, k) ? node.attrs[k] : null; },
  };
  Object.defineProperty(node, "innerHTML", {
    get() { return ""; },
    set(v) { if (v === "") { for (const c of node.children) c.parentNode = null; node.children = []; } },
  });
  return node;
}
function walk(n, fn) { fn(n); for (const c of n.children) walk(c, fn); }
function all(root, pred) { const out = []; walk(root, (n) => { if (pred(n)) out.push(n); }); return out; }
function hasClass(n, cls) { return String(n.className || "").split(/\s+/).includes(cls); }
function text(n) { let s = String(n.textContent || ""); for (const c of n.children) s += text(c); return s; }
function byText(root, label) { return all(root, (n) => n.textContent === label && !!n.onclick); }
function tick() { return new Promise((resolve) => setTimeout(resolve, 0)); }
async function settle() { for (let i = 0; i < 8; i++) await tick(); }

(async () => {
  const mod = await import(pathToFileURL(path.join(__dirname, "commits.js")).href);
  const body = makeEl("div");
  const calls = [];
  const msgs = [];
  const TOTAL = 888 * 20;
  let viewSeq = 0;
  let activeSize = 20;
  let activeView = "";
  let activeTotal = TOTAL;
  const pageRows = (p, size) => Array.from({ length: Math.max(0, Math.min(size, activeTotal - (p - 1) * size)) }, (_, k) => {
    const n = (p - 1) * size + k + 1;
    return { id: String(n), parent: n > 1 ? String(n - 1) : null, author: "a", time: n, message: "m" + n, changes: 1, on_head: n === activeTotal, pushed: false };
  });
  const api = async (method, url, req) => {
    if (String(url).includes("work_history_page")) {
      calls.push({ ...req });
      if (!req.view) { viewSeq += 1; activeView = "v" + viewSeq; activeSize = req.page_size; activeTotal = TOTAL; }
      else if (req.view !== activeView) throw new Error("stale view");
      const size = req.page_size;
      return { history: { head: { id: String(activeTotal), author: "a", time: 999, message: "head" }, commits: pageRows(req.page, size), page: req.page, page_size: size, total_items: activeTotal, total_pages: Math.ceil(activeTotal / size), view: activeView } };
    }
    if (String(url).includes("work_show")) return { commit: { id: String(req.commit), parent: null, author: "a", time: 1, message: "detail " + req.commit, changes: [], changes_truncated: false } };
    throw new Error("unexpected api " + url);
  };
  const ui = {
    btn(label, cls) { const b = makeEl("button"); b.textContent = label; b.className = cls || ""; return b; },
    openModal(title, build) { build({ body, setMsg: (m) => msgs.push(m) }); },
  };
  const app = {
    commandUrl: (n) => "/api/command/" + n,
    loadWork: () => Promise.resolve(),
    popoverNote: (s) => { const n = makeEl("div"); n.textContent = s; return n; },
    popoverRow: (k, v) => { const n = makeEl("div"); n.textContent = k + ": " + v; return n; },
    fmtDateTime: () => "时间", timeAgo: () => "刚刚",
  };
  const root = {};
  mod.mount(root, { doc: { createElement: makeEl }, api, ui, app });
  root.openWorkHistory({ sid: "s1", work: { head: { id: String(TOTAL) } } }, null);
  await settle();
  check("首屏请求第 1 页", calls[0] && calls[0].page === 1 && !("view" in calls[0]) && calls[0].page_size === 20, calls[0]);
  const rowSel = ".work-row";
  check("首屏只渲染一页 20 条", all(body, (n) => hasClass(n, "work-row")).length === 20,
    all(body, (n) => hasClass(n, "work-row")).length);
  check("不显示加载更早", !text(body).includes("加载更早"));
  check("分页写清总页数与总数", text(body).includes("1 / 888 页") && text(body).includes("共 17760 条"), text(body).slice(0, 240));
  const four = byText(body, "4").find((n) => hasClass(n, "work-page-num"));
  check("能看到开头页码 4 与末页 888", !!four && byText(body, "888").some((n) => hasClass(n, "work-page-num")));
  four.onclick(); await settle();
  check("点页码 4 带同一 view 查第 4 页", calls[calls.length - 1].page === 4 && calls[calls.length - 1].view === activeView,
    calls[calls.length - 1]);
  check("第 4 页替换列表而不是追加", all(body, (n) => hasClass(n, "work-row")).length === 20 && text(body).includes("#61"));
  const jump = all(body, (n) => hasClass(n, "work-jump-input"))[0];
  jump.value = "888";
  byText(body, "跳转")[0].onclick(); await settle();
  check("页脚印号 888 跳转查第 888 页", calls[calls.length - 1].page === 888 && calls[calls.length - 1].view === activeView,
    calls[calls.length - 1]);
  check("跳页仍只有一页 DOM", all(body, (n) => hasClass(n, "work-row")).length === 20);
  const next = byText(body, "下一页")[0];
  check("末页下一页禁用", next && next.disabled === true);
  const count = calls.length;
  jump.value = "999"; byText(body, "跳转")[0].onclick(); await settle();
  check("越界页码不发请求并给出提示", calls.length === count && msgs.some((m) => m.includes("1 到 888")), msgs);
  const size = all(body, (n) => hasClass(n, "work-page-size"))[0];
  size.value = "50"; size.onchange(); await settle();
  const lastCall = calls[calls.length - 1];
  check("切每页 50 条重开第 1 页", lastCall.page === 1 && lastCall.page_size === 50 && !("view" in lastCall), lastCall);
  check("每页条数变化后重新计数总页数并渲染 50 条", text(body).includes("1 / 356 页") && all(body, (n) => hasClass(n, "work-row")).length === 50,
    all(body, (n) => hasClass(n, "work-row")).length);
  if (failures.length) {
    console.error("WORK-HISTORY-SMOKE-FAIL（" + failures.length + " 条）");
    for (const f of failures) console.error(" - " + f);
    process.exit(1);
  }
  console.log("WORK-HISTORY-SMOKE-OK");
})().catch((e) => { console.error(e && e.stack || e); console.error("WORK-HISTORY-SMOKE-FAIL"); process.exit(2); });
