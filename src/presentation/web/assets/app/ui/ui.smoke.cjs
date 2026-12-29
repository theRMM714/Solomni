/* 组件库冒烟：图标 / 按钮 / 表单 / 名单 chips / 折叠 / toast / 菜单 / 弹层关闭判据 / 小卡片 / 统一悬停。
 * 用法：node src/presentation/web/assets/app/ui/ui.smoke.cjs   （输出 UI-SMOKE-OK / FAIL）
 * 为什么需要：组件不经构建直接进浏览器，结构错了只有真机才看得出来；这里用最小桩 DOM 钉住形状。
 */
const { createUi } = require("./index.js");
const failures = [];
function check(name, cond, extra) {
  if (!cond) failures.push(name + (extra === undefined ? "" : " :: " + extra));
}

function el(tag) {
  const node = {
    tagName: (tag || "div").toUpperCase(),
    type: "", className: "", textContent: "", title: "", ariaLabel: "",
    disabled: false, open: false, dataset: {}, style: {}, attrs: {}, children: [], parentNode: null, _h: {},
    classes: new Set(),
    classList: { add(c) { node.classes.add(c); }, remove(c) { node.classes.delete(c); } },
    appendChild(c) { if (!c) throw new Error("appendChild 收到空值"); c.parentNode = node; node.children.push(c); return c; },
    removeChild(c) { const i = node.children.indexOf(c); if (i >= 0) node.children.splice(i, 1); c.parentNode = null; return c; },
    remove() { if (node.parentNode) node.parentNode.removeChild(node); },
    setAttribute(k, v) { node.attrs[k] = String(v); if (k === "aria-label") node.ariaLabel = String(v); },
    addEventListener(t, f) { (node._h[t] = node._h[t] || []).push(f); },
    removeEventListener() {},
    contains(n) { let c = n; while (c) { if (c === node) return true; c = c.parentNode; } return false; },
    getBoundingClientRect() { return { left: 10, top: 0, right: 120, bottom: 24 }; },
  };
  // 与真实 DOM 一致：innerHTML = '' 清空子节点（下拉换选项靠它）。
  let html = "";
  Object.defineProperty(node, "innerHTML", { get: () => html, set: (v) => { html = v; if (v === "") node.children = []; } });
  return node;
}

const toastRoot = el("div");
const menuRoot = el("div");
const body = el("body");
const docHandlers = {};
const doc = {
  createElement: (t) => el(t),
  querySelector: (s) => (s === "#toast-root" ? toastRoot : s === "#menu-root" ? menuRoot : null),
  body,
  addEventListener(t, f) { (docHandlers[t] = docHandlers[t] || []).push(f); },
  removeEventListener(t, f) { const a = docHandlers[t] || []; const i = a.indexOf(f); if (i >= 0) a.splice(i, 1); },
};
const sandbox = {
  document: doc, setTimeout, clearTimeout, console, JSON, Object, Array, String, Number, Boolean, Math, Error, Map, Set,
};
sandbox.window = sandbox;
sandbox.globalThis = sandbox;
const ui = createUi(sandbox);

check("ui 命名空间存在", ui && typeof ui.icon === "function");

const ico = ui.icon("undo");
check("图标是 .ui-icon", ico.className === "ui-icon", ico.className);
check("图标内联 SVG", String(ico.innerHTML).indexOf("<svg") === 0, String(ico.innerHTML).slice(0, 40));
check("图标对读屏隐藏", ico.attrs["aria-hidden"] === "true");

let clicked = 0;
const btn = ui.iconButton({ icon: "pencil", label: "会话操作", tip: "打开菜单", onClick: () => { clicked += 1; } });
check("图标按钮是 button", btn.tagName === "BUTTON");
check("图标按钮类名", btn.className.indexOf("icon-btn") === 0, btn.className);
check("图标按钮 aria-label", btn.attrs["aria-label"] === "会话操作", btn.attrs["aria-label"]);
check("图标按钮 data-tip", btn.dataset.tip === "打开菜单", btn.dataset.tip);
check("图标按钮带图标", (btn.children[0] || {}).className === "ui-icon");
btn.onclick();
check("图标按钮接线", clicked === 1);

const fold = ui.fold({ label: "思维链", count: 12, body: el("div") });
check("折叠是 details", fold.tagName === "DETAILS");
check("折叠有 summary", (fold.children[0] || {}).tagName === "SUMMARY");
const sum = fold.children[0] || { children: [] };
const sumParts = sum.children || [];
check("折叠图标", sumParts.some((c) => c.className === "ui-icon"));
check("折叠标签", String((sumParts.find((c) => c.className === "fold-label") || {}).textContent) === "思维链");
check("折叠计数", String((sumParts.find((c) => c.className === "fold-count") || {}).textContent) === "12");
check("折叠体在 .fold-body", (fold.children[1] || {}).className === "fold-body");

const det = ui.detail({ lead: "第一层", detail: "第二层", safety: "不可逆" });
check("分层说明：首层 + 安全文案", det.children.length === 2, String(det.children.length));
const detLine = det.children[0] || { children: [] };
const helpBtn = detLine.children[0] || {};
check("说明按钮是圆框感叹号", helpBtn.className === "help-btn" && helpBtn.ariaLabel === "说明", helpBtn.className);
check("分层说明：说明按钮在最前、首层文字在后", (detLine.children[1] || {}).textContent === "第一层");
helpBtn._h.click[0]({ preventDefault() {}, stopPropagation() {} });
const helpPop = menuRoot.children[0] || { children: [] };
check("点说明开小卡片", String(helpPop.className).indexOf("popover") === 0);
const helpBody = helpPop.children[0] || { children: [] };
check("小卡片装完整说明", helpBody.children.some((c) => c.textContent === "第二层"));
check("帮助弹层不重复常显的首层文案", !helpBody.children.some((c) => c.textContent === "第一层"));
check("分层说明：安全文案不折叠", det.children[1].className === "detail-safety" && det.children[1].textContent === "不可逆");
ui.closePopover();

const overlay = el("div");
const panel = el("div");
check("按在遮罩、松在遮罩才关", ui.dismisses(overlay, overlay, overlay) === true);
check("面板内按下不关", ui.dismisses(overlay, panel, overlay) === false);
check("松在面板内不关", ui.dismisses(overlay, overlay, panel) === false);
check("面板内按下 + 面板内松开不关", ui.dismisses(overlay, panel, panel) === false);

let closed = 0;
ui.bindDismiss(overlay, panel, () => { closed += 1; });
overlay._h.pointerdown[0]({ target: panel });
overlay._h.click[0]({ target: overlay });
check("拖选跨出弹层不关", closed === 0, String(closed));
overlay._h.pointerdown[0]({ target: overlay });
overlay._h.click[0]({ target: overlay });
check("点遮罩才关", closed === 1, String(closed));

const t1 = ui.toast("ok", "已保存");
check("toast 进根节点", toastRoot.children.length === 1 && t1.parentNode === toastRoot);
check("toast 带状态类", t1.className.indexOf("toast") === 0 && t1.className.indexOf("ok") > 0, t1.className);
ui.toast("warn", "注意");
ui.toast("err", "失败");
ui.toast("ok", "再来一条");
check("toast 最多三条", toastRoot.children.length === 3, String(toastRoot.children.length));

const anchor = el("button");
let opened = 0;
const m = ui.menu(anchor, [
  { label: "打开", icon: "folder", onClick: () => { opened += 1; } },
  { sep: true },
  { label: "删除", danger: true },
]);
check("菜单挂到 #menu-root", menuRoot.children.length === 1 && m.parentNode === menuRoot);
check("菜单项 + 分隔线", m.children.length === 3, String(m.children.length));
check("危险项带 danger", String(m.children[2].className).indexOf("danger") > 0);
m.children[0].onclick();
check("菜单项接线并收起", opened === 1 && menuRoot.children.length === 0);

const chip = ui.statusChip({ icon: "chart", text: "18,432 tok · 14.4%", label: "上下文用量", cls: "warn", onClick: () => { opened += 1; } });
check("状态 chip 是 button", chip.tagName === "BUTTON");
check("状态 chip 类名", chip.className.indexOf("status-chip") === 0, chip.className);
check("状态 chip 带图标与文字", (chip.children[0] || {}).className === "ui-icon" && String((chip.children[1] || {}).textContent).indexOf("18,432") === 0);
chip.onclick();
check("状态 chip 接线", opened === 2, String(opened));

const floating = el("div");
const pop = ui.popover(anchor, floating, { label: "上下文用量" });
check("小卡片挂到 #menu-root", menuRoot.children.length === 1 && pop.node.parentNode === menuRoot);
check("小卡片 role=dialog", pop.node.attrs.role === "dialog");
check("锚点 aria-expanded", anchor.attrs["aria-expanded"] === "true");
pop.close();
check("关闭后移除小卡片", menuRoot.children.length === 0 && anchor.attrs["aria-expanded"] === "false");

// 关闭回调：主动关与"被下一张顶掉"都要响，调用方才能清掉自己的计时器。
let closedCount = 0;
const pop2 = ui.popover(anchor, el("div"), { label: "关闭回调", onClose: () => { closedCount += 1; } });
pop2.close();
check("关闭回调响一次", closedCount === 1, String(closedCount));
let replaced = 0;
ui.popover(anchor, el("div"), { onClose: () => { replaced += 1; } });
const third = ui.popover(anchor, el("div"), {});
check("换一张卡片会关掉旧的（旧回调要响）", replaced === 1, String(replaced));
third.close();

// 小卡片夹在视口内：锚点贴底 + 卡片比"锚点下方"高时，底边不得越出视口；锚点被重建后沿用上次位置。
sandbox.innerHeight = 300;
const lowAnchor = el("button");
lowAnchor.getBoundingClientRect = () => ({ left: 10, top: 260, right: 120, bottom: 290 });
const clamped = ui.popover(lowAnchor, el("div"), { label: "夹住底部" });
clamped.node.getBoundingClientRect = () => ({ width: 400, height: 250 });
clamped.place();
const clampedTop = parseInt(clamped.node.style.top, 10);
check("小卡片底边不越出视口", clampedTop >= 8 && clampedTop + 250 <= 292, clamped.node.style.top);
lowAnchor.getBoundingClientRect = () => ({ left: 0, top: 0, right: 0, bottom: 0 });
clamped.place();
check("锚点被重建后沿用上次位置", parseInt(clamped.node.style.top, 10) === clampedTop, clamped.node.style.top);
clamped.close();
delete sandbox.innerHeight;

// 视口滚动监听：卡片自己滚（长回执）不能关，页面滚才关。
const winHandlers = {};
sandbox.addEventListener = (t, f) => { (winHandlers[t] = winHandlers[t] || []).push(f); };
sandbox.removeEventListener = (t, f) => {
  const list = winHandlers[t] || [];
  const i = list.indexOf(f);
  if (i >= 0) list.splice(i, 1);
};
const scrollAnchor = el("button");
const scrollCard = ui.popover(scrollAnchor, el("div"), { label: "滚动" });
const fireScroll = (target) => (winHandlers.scroll || []).slice().forEach((f) => f({ target }));
fireScroll(scrollCard.node);
check("卡片内部滚动不关闭卡片", scrollCard.node.parentNode === menuRoot, String(scrollCard.node.parentNode && scrollCard.node.parentNode.tagName));
fireScroll(el("div"));
check("页面滚动关闭卡片", menuRoot.children.length === 0);

// 按钮与表单：形状、类名与返回值（numberInput 返回 {input, wrap}，wrap 才挂进表单）。
const b = ui.btn("保存", "btn btn-primary");
check("文字按钮", b.tagName === "BUTTON" && b.type === "button" && b.className === "btn btn-primary" && b.textContent === "保存");
check("文字按钮默认类", ui.btn("x").className === "btn");
const reset = ui.busyButton(b, "保存中…");
check("忙态：禁用 + 转圈 + 换文案", b.disabled === true && b.classes.has("busy") && b.textContent === "保存中…");
reset();
check("忙态复位", b.disabled === false && !b.classes.has("busy") && b.textContent === "保存");
const ti = ui.textInput("名字", "password");
check("文本输入", ti.tagName === "INPUT" && ti.className === "field-input" && ti.placeholder === "名字" && ti.type === "password" && ti.autocomplete === "off");
const fd = ui.field("名字", ti);
const fdLabelText = (fd.children[0] || { children: [] }).children[0] || {};
check("字段 = 标签 + 输入", fd.className === "wf-field" && fd.children[0].className === "wf-label" && fdLabelText.className === "wf-label-text" && fdLabelText.textContent === "名字" && fd.children[1] === ti);
const fdHelp = ui.field("超时", ti, { detail: "说明文字" });
const fdLabel = fdHelp.children[0] || { children: [] };
check("帮助图标在标签文字之前", (fdLabel.children[0] || {}).className === "help-btn" && (fdLabel.children[1] || {}).textContent === "超时");
const fdLead = ui.field("保留比例", ti, { lead: "字段说明", detail: "完整说明" });
check("字段说明 lead 不再在控件下常显", fdLead.children.length === 2 && !fdLead.children.some((c) => c.className === "wf-lead"));
const fdLeadLabel = fdLead.children[0] || { children: [] };
const fdLeadHelp = fdLeadLabel.children[0] || {};
fdLeadHelp._h.click[0]({ preventDefault() {}, stopPropagation() {} });
const fdLeadPop = menuRoot.children[0] || { children: [] };
const fdLeadBody = fdLeadPop.children[0] || { children: [] };
check("lead 与 detail 一起进字段帮助", fdLeadBody.children.some((c) => c.textContent === "字段说明\n\n完整说明"));
ui.closePopover();
const fdLeadOnly = ui.field("仅说明", ti, { lead: "只有 lead 也进帮助" });
check("只有 lead 的字段也画帮助图标", ((fdLeadOnly.children[0] || { children: [] }).children[0] || {}).className === "help-btn");
const st = ui.sectionTitle("并发准入", { detail: "分组说明" });
check("分组标题：居中容器 + 帮助在前 + 文字", st.className === "form-sec-title" &&
  (st.children[0] || {}).className === "help-btn" &&
  (st.children[1] || {}).className === "form-sec-title-text" && (st.children[1] || {}).textContent === "并发准入");
const num = ui.numberInput("超时（秒）", 300, 10, 3600);
check("数字输入返回 {input, wrap}", num.input.type === "number" && num.input.min === "10" && num.input.max === "3600" && num.input.value === "300" && num.wrap.className === "wf-field");
const numUnit = ui.numberInput("预算", 20, 0, 99, { unit: "GiB" });
const unitBox = numUnit.wrap.children[1] || { children: [] };
check("数字输入带单位后缀", unitBox.className === "wf-unit" && unitBox.children[0] === numUnit.input && (unitBox.children[1] || {}).textContent === "GiB");
check("数字输入空值", ui.numberInput("x", null, 0, 1).input.value === "");
const ta = ui.areaInput("需求");
check("多行输入", ta.tagName === "TEXTAREA" && ta.rows === 3 && ta.placeholder === "需求");
const sel = ui.selectInput([{ value: "a", label: "甲" }, { value: "b", label: "乙" }], "b");
check("下拉", sel.tagName === "SELECT" && sel.children.length === 2 && sel.children[1].textContent === "乙" && sel.value === "b");
check("下拉换选项保留选中", ui.syncSelect(sel, [{ value: "c", label: "丙" }, { value: "b", label: "乙" }]) === "b" && sel.children.length === 2);
check("下拉选中值消失退回第一个", ui.syncSelect(sel, [{ value: "d", label: "丁" }], "zz") === "d");
check("下拉空选项", ui.syncSelect(sel, [], "x") === "");
const cb = ui.checkbox("流式", true);
const cbBox = cb.wrap.children[1] || {};
const cbText = cb.wrap.children[2] || { children: [] };
const cbLine = cbText.children[0] || { children: [] };
const cbLabel = (cbLine.children || []).find((c) => c.className === "chk-label") || {};
check("勾选框保留原生 input", cb.wrap.tagName === "LABEL" && cb.wrap.className === "chk" && cb.box.type === "checkbox" && cb.box.checked === true);
check("勾选框自绘装饰层", cbBox.className === "chk-box" && cbBox.attrs["aria-hidden"] === "true" && cbLabel.textContent === "流式");
const cbHelp = ui.checkbox("流式", true, "", { detail: "勾选说明" });
const cbHelpLine = ((cbHelp.wrap.children[2] || { children: [] }).children[0] || { children: [] });
check("勾选帮助图标在文字之前", (cbHelpLine.children[0] || {}).className === "help-btn");
const cr = ui.checkRow("流式", true, { detail: "开关说明" });
check("开关行：左标签 + 右勾选", cr.wrap.className === "wf-field" && cr.box.type === "checkbox" &&
  (cr.wrap.children[1] || {}).className === "chk chk-only" &&
  ((cr.wrap.children[1] || {}).children[1] || {}).className === "chk-box" &&
  ((cr.wrap.children[0] || { children: [] }).children[0] || {}).className === "help-btn");
const rd = ui.radio("虚拟机档", false, "tier", true);
check("单选", rd.box.type === "radio" && rd.box.name === "tier" && rd.box.checked === false && rd.box.disabled === true &&
  (rd.wrap.children[1] || {}).className === "chk-box");
const eh = ui.emptyHint("还没有模型");
check("空态提示", eh.className === "reg-empty" && eh.textContent === "还没有模型");
const dv = ui.div("cfg-sec-title", "服务");
check("说明块", dv.className === "cfg-sec-title" && dv.textContent === "服务" && dv.children.length === 0);
const nt = ui.hint("读了后端字段", "warn");
check("旁注带状态类", nt.className === "cfg-hint warn" && nt.textContent === "读了后端字段");
check("旁注无状态类", ui.hint("纯说明").className === "cfg-hint");
/* 只读枚举 chip 组：标签、上限、保留头尾、中间省略、悬停与读屏都能拿到未显示项。 */
const cg = ui.chipGroup(["a", "b", "c", "d", "e", "f", "g"], { label: "系统工具" });
const cgChips = cg.children.filter((c) => String(c.className).indexOf("chip ") === 0);
const cgMore = cgChips.find((c) => String(c.className).indexOf("chip-more") >= 0) || {};
check("chip 组标签与上限", cg.className === "chip-group" && (cg.children[0] || {}).textContent === "系统工具" && cgChips.length === 6, String(cgChips.length));
check("chip 组保留头尾", cgChips[0].textContent === "a" && cgChips[1].textContent === "b" && cgChips[2].textContent === "c" && cgChips[4].textContent === "f" && cgChips[5].textContent === "g");
check("chip 组中间省略可查", cgMore.textContent === "…" && cgMore.dataset.tip === "还有 2 项：d、e" && (cgMore.children[0] || {}).className === "sr-only" && (cgMore.children[0] || {}).textContent === "还有 2 项");
const cgSmall = ui.chipGroup([{ label: "shell", tip: "执行命令" }, "multi_node"], { label: "工具" });
check("chip 组不超限时全显示", cgSmall.children.length === 3 && cgSmall.children[1].dataset.tip === "执行命令" && cgSmall.children[2].textContent === "multi_node");
const cgEmpty = ui.chipGroup([], { label: "模块", emptyText: "（无模块）" });
check("chip 组空态", (cgEmpty.children[1] || {}).className === "chip-group-empty" && (cgEmpty.children[1] || {}).textContent === "（无模块）");

/* 统一提示卡：四态形状、居中类、列表、操作接线与 banner 密度。 */
let calloutClicks = 0;
const co = ui.callout({
  tone: "warn", title: "可能缺少运行能力", text: "当前执行环境没有声明自带能力：",
  items: [{ label: "harvest", detail: "需要 python" }, "纯文本条目"],
  note: "可以换一个虚拟根。",
  actions: [{ label: "去处理", onClick: () => { calloutClicks += 1; } }],
});
check("提示卡类名与四态", co.className === "callout callout-warn", co.className);
check("提示卡使用 status 角色（非阻断）", co.attrs.role === "status", co.attrs.role);
check("提示卡首列是图标", (co.children[0] || {}).className === "callout-mark" && ((co.children[0] || {}).children[0] || {}).className === "ui-icon");
const coMain = co.children[1] || { children: [] };
const coText = (cls) => (coMain.children || []).find((c) => c.className === cls);
check("提示卡标题/正文/说明", (coText("callout-title") || {}).textContent === "可能缺少运行能力" && (coText("callout-text") || {}).textContent.indexOf("没有声明") >= 0 && (coText("callout-note") || {}).textContent === "可以换一个虚拟根。");
const coList = coText("callout-list") || { children: [] };
check("提示卡条目：结构化 + 纯文本", coList.children.length === 2 && coList.children[0].children[0].className === "callout-item-label" && coList.children[0].children[1].className === "callout-item-detail" && coList.children[1].children[0].textContent === "纯文本条目");
const coAction = ((coText("callout-actions") || { children: [] }).children[0]) || {};
check("提示卡操作是按钮", coAction.tagName === "BUTTON" && coAction.textContent === "去处理");
coAction.onclick();
check("提示卡操作接线", calloutClicks === 1, String(calloutClicks));
const coErr = ui.callout({ tone: "error", title: "读取失败" });
check("错误态用 alert 角色", coErr.className === "callout callout-error" && coErr.attrs.role === "alert", coErr.className + "/" + coErr.attrs.role);
check("缺省态是 info", ui.callout({ text: "说明" }).className === "callout callout-info");
check("banner 密度类", ui.callout({ tone: "info", density: "banner", text: "更新" }).className === "callout callout-info callout-banner");

// 统一悬停：data-tip 悬停 / 聚焦开锚定小卡片，离开 / 失焦收起（顶替原生 title 与旧 CSS 气泡）。
ui.closeMenu(); ui.closePopover();
const tipBase = menuRoot.children.length;
const tipTarget = el("div");
tipTarget.dataset.tip = "Solomni\nD:/x/proj\n创建于 2026/10/25 15:08";
tipTarget.closest = (sel) => (sel === "[data-tip]" ? tipTarget : null);
const fire = (t, e) => (docHandlers[t] || []).slice().forEach((f) => f(e));
fire("pointerover", { target: tipTarget });
const tipCard = menuRoot.children[menuRoot.children.length - 1];
check("悬停开锚定小卡片", menuRoot.children.length === tipBase + 1 && !!tipCard && tipCard.className.indexOf("tip") >= 0, tipCard && tipCard.className);
check("小卡片装多行原文", !!tipCard && tipCard.children[0].textContent === tipTarget.dataset.tip);
fire("pointerover", { target: tipTarget });
check("同锚点重复悬停不叠卡片", menuRoot.children.length === tipBase + 1);
fire("pointerout", { target: tipTarget, relatedTarget: body });
check("离开悬停收起", menuRoot.children.length === tipBase, menuRoot.children.length);
fire("focusin", { target: tipTarget });
check("聚焦也开小卡片", menuRoot.children.length === tipBase + 1);
fire("focusout", { target: tipTarget });
check("失焦收起", menuRoot.children.length === tipBase);

// tip / pinned 分层：点击打开的 pinned 卡片不会被悬停 tip 顶掉；pinned 期间不弹 tip；
// 空 data-tip 忽略；卡片内部 data-tip 不触发 tip；菜单先收 tip 且不并存；Esc / 点外面 / aria-expanded 不回归。
ui.closeMenu(); ui.closePopover();
const layerBase = menuRoot.children.length;
const pinAnchor = el("button");
const pinTip = el("div");
pinTip.dataset.tip = "pinned 锚点的悬停说明";
pinTip.closest = (sel) => (sel === "[data-tip]" ? pinTip : null);
const pinBody = el("div");
const insideTip = el("span");
insideTip.dataset.tip = "卡片内的说明";
insideTip.closest = (sel) => (sel === "[data-tip]" ? insideTip : null);
pinBody.appendChild(insideTip);
const pin = ui.popover(pinAnchor, pinBody, { label: "钉住的卡片" });
check("pinned 打开写 aria-expanded=true", pinAnchor.attrs["aria-expanded"] === "true", pinAnchor.attrs["aria-expanded"]);
fire("pointerover", { target: pinTip });
check("pinned 打开期间 hover 其它 data-tip：不弹 tip、pinned 不动", menuRoot.children.length === layerBase + 1 && menuRoot.children[menuRoot.children.length - 1] === pin.node, menuRoot.children.length);
fire("focusin", { target: pinTip });
check("pinned 打开期间 focusin 其它 data-tip：不弹 tip", menuRoot.children.length === layerBase + 1);
fire("pointerover", { target: insideTip });
check("pinned 卡片内部的 data-tip 不触发 tip", menuRoot.children.length === layerBase + 1 && menuRoot.children.indexOf(pin.node) >= 0, menuRoot.children.length);
fire("pointerout", { target: pinTip, relatedTarget: body });
fire("focusout", { target: pinTip });
check("pointerout / focusout 只收 tip：pinned 不受影响", pin.node.parentNode === menuRoot && menuRoot.children.length === layerBase + 1);
pin.close();
check("关闭 pinned：移除卡片并恢复 aria-expanded=false", menuRoot.children.length === layerBase && pinAnchor.attrs["aria-expanded"] === "false");

// 空 data-tip 不弹 tip（composer 的 data-tip="" 等）。
const emptyTip = el("span");
emptyTip.dataset.tip = "";
emptyTip.closest = (sel) => (sel === "[data-tip]" ? emptyTip : null);
fire("pointerover", { target: emptyTip });
check("空 data-tip 不弹 tip", menuRoot.children.length === layerBase, menuRoot.children.length);

// tip → 显式 popover 的替换：tip 先收、pinned 打开；之后 pointerout 不会误关 pinned。
const tip2 = el("div");
tip2.dataset.tip = "普通悬停提示";
tip2.closest = (sel) => (sel === "[data-tip]" ? tip2 : null);
fire("pointerover", { target: tip2 });
check("可悬停的 data-tip 正常开 tip", menuRoot.children.length === layerBase + 1 && String(menuRoot.children[menuRoot.children.length - 1].className).indexOf("tip") >= 0);
const pin2 = ui.popover(pinAnchor, el("div"), {});
check("ui.popover 先收 tip 再开 pinned（不叠两张）", menuRoot.children.length === layerBase + 1 && menuRoot.children[menuRoot.children.length - 1] === pin2.node, menuRoot.children.length);
fire("pointerout", { target: tip2, relatedTarget: body });
check("tip 已被替换后 pointerout 不会关掉 pinned", pin2.node.parentNode === menuRoot);
fire("pointerover", { target: tip2 });
check("pinned 期间悬停不叠 tip", menuRoot.children.length === layerBase + 1 && menuRoot.children[menuRoot.children.length - 1] === pin2.node);
fire("pointerdown", { target: pinAnchor });
check("按在 pinned 锚点上不关", pin2.node.parentNode === menuRoot);
fire("keydown", { key: "Escape" });
check("Esc 关闭 pinned", pin2.node.parentNode === null && menuRoot.children.length === layerBase && pinAnchor.attrs["aria-expanded"] === "false");
const pin3 = ui.popover(pinAnchor, el("div"), {});
fire("pointerdown", { target: body });
check("点 pinned 外面关闭", pin3.node.parentNode === null && menuRoot.children.length === layerBase);

// 菜单：打开先收 tip；菜单期间 hover 不弹 tip；关菜单后恢复。
fire("pointerover", { target: tip2 });
check("菜单前 tip 存在", menuRoot.children.length === layerBase + 1);
const menuAnchor = el("button");
const menuNode = ui.menu(menuAnchor, [{ label: "项" }]);
check("打开菜单先收 tip：不与 tip 并存", menuRoot.children.length === layerBase + 1 && menuRoot.children[menuRoot.children.length - 1] === menuNode && !menuRoot.children.some((n) => String(n.className).indexOf("tip") >= 0), menuRoot.children.length);
fire("pointerover", { target: tip2 });
check("菜单打开期间 hover 不弹 tip", menuRoot.children.length === layerBase + 1 && menuRoot.children[menuRoot.children.length - 1] === menuNode);
ui.closeMenu();
fire("pointerover", { target: tip2 });
check("菜单关掉后 hover 恢复 tip", menuRoot.children.length === layerBase + 1 && String(menuRoot.children[menuRoot.children.length - 1].className).indexOf("tip") >= 0);
fire("pointerout", { target: tip2, relatedTarget: body });
check("tip 离开后清空", menuRoot.children.length === layerBase);

/* ---- 名单 chips（约定文档那类自由条目）：增删去重与空态 ---- */
const seen = [];
const chips = ui.chipList({ values: ["CLAUDE.md"], onChange: (v) => seen.push(v.slice()) });
const findBy = (cls) => {
  const out = [];
  (function walk(n) { for (const c of (n.children || [])) { if (c.className === cls) out.push(c); walk(c); } })(chips.node);
  return out;
};
check("名单：已选画成 chips", findBy("chip").length === 1 && findBy("chip")[0].children[0].textContent === "CLAUDE.md", findBy("chip").length);
check("名单：带输入框与添加钮", findBy("chip-add-input").length === 1 && findBy("chip-add").length === 1);
const chipInput = findBy("chip-add-input")[0];
const chipAdd = findBy("chip-add")[0];
chipInput.value = "  docs/STYLE.md  ";
chipAdd.onclick();
check("名单：去首尾空白后整份回调", JSON.stringify(seen.pop()) === JSON.stringify(["CLAUDE.md", "docs/STYLE.md"]), chips.get().join(","));
chipInput.value = "CLAUDE.md";
const beforeAdds = seen.length;
chipAdd.onclick();
check("名单：重复条目既不追加也不回调", seen.length === beforeAdds && chips.get().length === 2, chips.get().join(","));
findBy("chip-x")[0].onclick();
check("名单：移除后回调剩下的那一份", JSON.stringify(seen.pop()) === JSON.stringify(["docs/STYLE.md"]));
chips.set([]);
check("名单：空名单出空态而不是空壳", findBy("chip").length === 0
  && chips.node.children.some((c) => c.className === "chip-list-empty"));

if (failures.length) {
  console.log(failures.join("\n"));
  console.log("UI-SMOKE-FAIL（" + failures.length + " 条）");
  process.exit(1);
}
console.log("UI-SMOKE-OK");
process.exit(0);
