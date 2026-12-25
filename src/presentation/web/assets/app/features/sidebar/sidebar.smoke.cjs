/* 侧栏抽屉冒烟：移动端左上角按钮必须能开也能合，aria-expanded 跟着状态走。
 * 用法：node src/presentation/web/assets/app/features/sidebar/sidebar.smoke.cjs （输出 SIDEBAR-SMOKE-OK / FAIL）
 * 为什么需要：窄屏下按钮只开会不合，是真实发生过的回归；桩 DOM 足以钉住这条判据。
 */
const path = require("path");
const { pathToFileURL } = require("url");

const failures = [];
function check(name, cond, extra) {
  if (!cond) failures.push(name + (extra === undefined ? "" : " :: " + extra));
}

function node() {
  const n = {
    attrs: {},
    classes: new Set(),
    classList: {
      add(c) { n.classes.add(c); },
      remove(c) { n.classes.delete(c); },
      contains(c) { return n.classes.has(c); },
    },
    setAttribute(k, v) { n.attrs[k] = String(v); },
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
  const nodes = new Map([["#sidebar", sidebar], ["#drawer-mask", mask], ["#btn-drawer", drawerBtn]]);

  const mod = await import(pathToFileURL(path.join(__dirname, "sidebar.js")).href);
  const root = {};
  mod.mount(root, {
    g: { matchMedia: () => ({ matches: true }), addEventListener() {} },
    doc: { querySelector: (s) => nodes.get(s) || node(), createElement: () => node(), addEventListener() {} },
    state: { wsClosed: new Set() }, api: {},
    ui: { iconButton: (o) => { const n = node(); n.iconLabel = o.label; return n; }, menu: () => {} },
    app: {},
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
