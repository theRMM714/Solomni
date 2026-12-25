/* 提交历史冒烟：先选当前会话树的工作树（主线 / 各 agent work），再只对该 work 分页。
 * 用法：node src/presentation/web/assets/app/features/work/work-history.smoke.cjs
 *   输出 WORK-HISTORY-SMOKE-OK / FAIL。 */
const path = require("path");
const { pathToFileURL } = require("url");

const failures = [];
function check(name, cond, extra) { if (!cond) failures.push(name + (extra === undefined ? "" : " :: " + JSON.stringify(extra))); }

function makeEl(tag) {
  const node = {
    tagName: String(tag || "div").toUpperCase(), className: "", textContent: "", value: "", type: "",
    min: "", max: "", placeholder: "", disabled: false, selected: false, hidden: false, dataset: {}, attrs: {},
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
  const pageCalls = [];
  let targetCalls = 0;
  const msgs = [];
  const TARGETS = [
    { id: "main", label: "主线", is_main: true, head: { id: "9000", author: "user", time: 900, message: "重建共享区历史" } },
    { id: "work:a", label: "a", is_main: false, head: { id: "17760", author: "a", time: 999, message: "head" } },
    { id: "work:b", label: "b", is_main: false, head: null },
  ];
  const TOTAL = 888 * 20;
  let viewSeq = 0;
  let activeSize = 20;
  let activeView = "";
  let activeTotal = TOTAL;
  let activeWorktree = "";
  const pageRows = (p, size) => Array.from({ length: Math.max(0, Math.min(size, activeTotal - (p - 1) * size)) }, (_, k) => {
    const n = (p - 1) * size + k + 1;
    return { id: String(n), parent: n > 1 ? String(n - 1) : null, author: "a", time: n, message: activeWorktree === "main" ? "重建共享区历史" : "m" + n, changes: 1, on_head: n === activeTotal, pushed: false };
  });
  const api = async (method, url, req) => {
    if (String(url).includes("work_history_targets")) {
      targetCalls += 1;
      return { targets: TARGETS };
    }
    if (String(url).includes("work_history_page")) {
      pageCalls.push({ ...req });
      if (!req.view) {
        viewSeq += 1; activeView = "v" + viewSeq; activeSize = req.page_size; activeWorktree = req.worktree;
        activeTotal = req.worktree === "main" ? 1 : TOTAL;
      } else if (req.view !== activeView || req.worktree !== activeWorktree || req.page_size !== activeSize) {
        throw new Error("stale or cross-worktree view");
      }
      const size = req.page_size;
      const head = activeWorktree === "main" ? TARGETS[0].head : TARGETS[1].head;
      return { history: { head, commits: pageRows(req.page, size), page: req.page, page_size: size, total_items: activeTotal, total_pages: Math.ceil(activeTotal / size), view: activeView } };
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
  root.openWorkHistory({ sid: "s1", work: { head: { id: "9000" } } }, null);
  await settle();
  check("打开时只请求工作树清单，不自动请求提交", targetCalls === 1 && pageCalls.length === 0, { targetCalls, pageCalls });
  let targetRows = all(body, (n) => hasClass(n, "work-target-row"));
  check("清单列主线 + 当前会话树下所有 agent work", targetRows.length === 3 && targetRows.some((n) => n.dataset.worktree === "main") && targetRows.some((n) => n.dataset.worktree === "work:a") && targetRows.some((n) => n.dataset.worktree === "work:b"), targetRows.map((n) => n.dataset.worktree));
  check("清单显示空 work 的 head 状态", text(body).includes("还没有提交") && text(body).includes("当前 head #9000"), text(body).slice(0, 240));
  check("选择前不显示提交列表和提交详情", all(body, (n) => hasClass(n, "work-row")).length === 0 && all(body, (n) => hasClass(n, "work-detail"))[0].hidden === true);

  targetRows.find((n) => n.dataset.worktree === "work:a").onclick();
  await settle();
  check("点会话 a 的 worktree 才请求它的第 1 页", pageCalls.length === 1 && pageCalls[0].worktree === "work:a" && pageCalls[0].page === 1 && !("view" in pageCalls[0]) && pageCalls[0].page_size === 20, pageCalls[0]);
  check("进入该 work 的历史后显示切换入口", text(body).includes("切换工作树") && all(body, (n) => hasClass(n, "work-history-chooser"))[0].hidden === true && all(body, (n) => hasClass(n, "work-history-pane"))[0].hidden === false);
  check("首屏只渲染选中的 work 一页 20 条", all(body, (n) => hasClass(n, "work-row")).length === 20, all(body, (n) => hasClass(n, "work-row")).length);
  check("列表都标着同一个会话 work", text(body).includes("第 1 / 888 页") && text(body).includes("共 17760 条") && !text(body).includes("加载更早"));
  const four = byText(body, "4").find((n) => hasClass(n, "work-page-num"));
  check("能看到开头页码 4 与末页 888", !!four && byText(body, "888").some((n) => hasClass(n, "work-page-num")));
  four.onclick(); await settle();
  check("点页码 4 带同一 work 的 view 查第 4 页", pageCalls[pageCalls.length - 1].page === 4 && pageCalls[pageCalls.length - 1].worktree === "work:a" && pageCalls[pageCalls.length - 1].view === activeView, pageCalls[pageCalls.length - 1]);
  check("第 4 页替换列表而不是追加", all(body, (n) => hasClass(n, "work-row")).length === 20 && text(body).includes("#61"));
  const jump = all(body, (n) => hasClass(n, "work-jump-input"))[0];
  jump.value = "888";
  byText(body, "跳转")[0].onclick(); await settle();
  check("页脚印号 888 跳转查第 888 页", pageCalls[pageCalls.length - 1].page === 888 && pageCalls[pageCalls.length - 1].view === activeView, pageCalls[pageCalls.length - 1]);
  check("跳页仍只有一页 DOM", all(body, (n) => hasClass(n, "work-row")).length === 20);
  check("末页下一页禁用", byText(body, "下一页")[0].disabled === true);
  const count = pageCalls.length;
  jump.value = "999"; byText(body, "跳转")[0].onclick(); await settle();
  check("越界页码不发请求并给出提示", pageCalls.length === count && msgs.some((m) => m.includes("1 到 888")), msgs);
  const size = all(body, (n) => hasClass(n, "work-page-size"))[0];
  size.value = "50"; size.onchange(); await settle();
  const lastCall = pageCalls[pageCalls.length - 1];
  check("切每页 50 条重开该 work 第 1 页", lastCall.page === 1 && lastCall.page_size === 50 && lastCall.worktree === "work:a" && !("view" in lastCall), lastCall);
  check("每页条数变化后重新计数总页数并渲染 50 条", text(body).includes("1 / 356 页") && all(body, (n) => hasClass(n, "work-row")).length === 50, all(body, (n) => hasClass(n, "work-row")).length);

  byText(body, "← 切换工作树")[0].onclick(); await settle();
  targetRows = all(body, (n) => hasClass(n, "work-target-row"));
  check("返回选择层后提交列表清空，工作树清单重新可见", targetRows.length === 3 && all(body, (n) => hasClass(n, "work-row")).length === 0 && all(body, (n) => hasClass(n, "work-history-chooser"))[0].hidden === false);
  targetRows.find((n) => n.dataset.worktree === "main").onclick(); await settle();
  const mainCall = pageCalls[pageCalls.length - 1];
  check("切到主线会新建主线视图，不复用会话 view", mainCall.worktree === "main" && mainCall.page === 1 && mainCall.page_size === 50 && !("view" in mainCall), mainCall);
  const paneText = text(all(body, (n) => hasClass(n, "work-history-pane"))[0]);
  check("主线只显示重建后的一条", all(body, (n) => hasClass(n, "work-row")).length === 1 && paneText.includes("第 1 / 1 页") && paneText.includes("共 1 条") && paneText.includes("重建共享区历史") && !paneText.includes("#17760"), paneText.slice(0, 300));
  if (failures.length) {
    console.error("WORK-HISTORY-SMOKE-FAIL（" + failures.length + " 条）");
    for (const f of failures) console.error(" - " + f);
    process.exit(1);
  }
  console.log("WORK-HISTORY-SMOKE-OK");
})().catch((e) => { console.error(e && e.stack || e); console.error("WORK-HISTORY-SMOKE-FAIL"); process.exit(2); });