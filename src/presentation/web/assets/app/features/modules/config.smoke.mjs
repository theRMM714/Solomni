/* 模块配置弹层冒烟：桩 DOM + 桩 ui + 桩 api，直接 import config.js。
 * 覆盖：打开弹层才拉配置、声明渲染（分组/枚举/秘密字段）、show_if 显隐、
 *       保存体分流（values / secrets）后重拉、重置二次确认、取消不发请求。
 * 用法：node src/presentation/web/assets/app/features/modules/config.smoke.mjs
 */
import { openModuleConfig } from "./config.js";

const checks = [];
function check(cond, label, detail) {
  checks.push({ cond, label, detail });
  if (!cond) console.log("FAIL " + label + (detail ? " :: " + detail : ""));
  else console.log("PASS " + label);
}

class N {
  constructor(tag) {
    this.tag = tag; this.children = []; this.textContent = ""; this.className = "";
    this.value = ""; this.checked = false; this._h = {}; this.dataset = {}; this.style = {};
    this.placeholder = ""; this.type = "";
  }
  appendChild(c) { if (c) c.parentNode = this; this.children.push(c); return c; }
  setAttribute() {}
  addEventListener(t, f) { (this._h[t] = this._h[t] || []).push(f); }
  fire(t) { for (const f of this._h[t] || []) f({ preventDefault() {} }); }
  set innerHTML(v) { this.children = []; }
  get classList() {
    const self = this;
    return {
      contains: (c) => String(self.className).split(" ").includes(c),
      toggle: (c, force) => {
        const has = String(self.className).split(" ").includes(c);
        const want = force === undefined ? !has : !!force;
        self.className = String(self.className).split(" ").filter((x) => x && x !== c).join(" ");
        if (want) self.className = (self.className + " " + c).trim();
      },
    };
  }
}
const doc = { createElement: (t) => new N(t) };
function walk(n, out = []) { out.push(n); for (const c of n.children || []) walk(c, out); return out; }
function find(n, pred) { return walk(n).find(pred); }
function byText(n, text) { return find(n, (x) => x.textContent === text); }

const helpCalls = [];
function stubUi(modal) {
  const div = (cls, text) => { const d = new N("div"); d.className = cls; if (text != null) d.textContent = text; return d; };
  const help = (o) => {
    helpCalls.push(o || {});
    const b = new N("button");
    b.className = "help-btn";
    return b;
  };
  const field = (label, input, copy) => {
    const w = div("wf-field");
    const l = div("wf-label", label);
    if (copy && copy.detail) l.appendChild(help(copy));
    w.appendChild(l);
    w.appendChild(input);
    if (copy && copy.lead) w.appendChild(div("cfg-hint", copy.lead));
    return w;
  };
  const textInput = (ph, type) => { const i = new N("input"); i.placeholder = ph || ""; i.type = type || "text"; return i; };
  return {
    btn: (label) => { const b = new N("button"); b.textContent = label; return b; },
    div,
    field,
    help,
    hint: (t, k) => div("cfg-hint" + (k ? " " + k : ""), t),
    emptyHint: (t) => div("reg-empty", t),
    textInput,
    numberInput: (label, value, min, max) => { const input = textInput("", "number"); input.value = String(value); return { input, wrap: field(label, input) }; },
    selectInput: (opts, value) => { const s = new N("select"); s.options = opts; s.value = value; return s; },
    checkbox: (label, checked, note, helpCopy) => {
      const box = new N("input"); box.type = "checkbox"; box.checked = !!checked;
      const wrap = new N("label");
      if (helpCopy && helpCopy.detail) wrap.appendChild(help(helpCopy));
      wrap.appendChild(box); wrap.appendChild(new N("span"));
      return { wrap, box };
    },
    checkRow: (label, checked, helpCopy) => {
      const box = new N("input"); box.type = "checkbox"; box.checked = !!checked;
      return { wrap: field(label, box, helpCopy), box };
    },
    chipList: (opts) => { const node = new N("div"); let values = (opts.values || []).slice(); return { node, get: () => values.slice(), set: (v) => { values = v.slice(); } }; },
    openModalLayer: (title, build) => {
      modal.title = title;
      const ctx = {
        body: new N("div"),
        foot: new N("div"),
        closed: false,
        setMsg: (t) => { modal.msg = t; },
        close: () => { ctx.closed = true; modal.closed = true; },
      };
      modal.ctx = ctx;
      build(ctx);
      return ctx;
    },
  };
}

const calls = [];
const data = {
  module: "demo",
  version: 1,
  groups: [{
    key: "g", label: "常规", desc: "分组说明", fields: [
      { key: "provider", label: "服务商", type: "enum", values: ["deepseek", "brave"], default: "deepseek", desc: "服务商说明" },
      { key: "base_url", label: "地址", type: "string", desc: "地址说明", show_if: { field: "provider", equals: "brave" } },
      { key: "content", label: "正文", type: "boolean", default: false, desc: "正文说明" },
      { key: "token", label: "令牌", type: "string", secret: true, env: "TOKEN", desc: "令牌说明" },
    ],
  }],
  values: { provider: "deepseek" },
  secrets: { token: { configured: true, label: "令牌" } },
};

const api = async (method, url, body) => {
  calls.push({ method, url, body });
  if (method === "GET") return JSON.parse(JSON.stringify(data));
  return { ok: true };
};
const app = { commandUrl: (id) => "/api/commands/" + id };
const modal = {};
const ui = stubUi(modal);
const tick = () => new Promise((r) => setTimeout(r, 0));

check(calls.length === 0, "打开弹层前不发请求");
openModuleConfig({ id: "demo" }, { doc, api, ui, app });
check(modal.title === "配置 · demo", "弹层标题带模块 id", modal.title);
check(calls.some((c) => c.method === "GET" && c.url === "/api/modules/demo/config"), "打开弹层才 GET 配置视图");
await tick();
const body = modal.ctx.body;
const text = walk(body).map((x) => String(x.textContent || "")).join("\n");
check(text.includes("常规") && text.includes("服务商") && text.includes("令牌"), "渲染分组与字段");
check(!text.includes("分组说明") && !text.includes("服务商说明"), "desc 不常显");
check(helpCalls.some((h) => h.detail === "分组说明"), "分组 desc 进帮助图标");
check(helpCalls.some((h) => h.detail === "服务商说明"), "字段 desc 进帮助图标");
check(helpCalls.some((h) => h.detail === "正文说明"), "布尔 desc 进帮助图标");
check(!text.includes("正文说明"), "布尔 desc 不常显");
const tokenInput = find(body, (x) => x.tag === "input" && x.type === "password");
check(!!tokenInput && tokenInput.placeholder.includes("已配置"), "秘密字段按已配置渲染掩码输入", tokenInput && tokenInput.placeholder);

const baseField = find(body, (x) => String(x.className).split(" ").includes("wf-field") && walk(x).some((y) => y.textContent === "地址"));
check(!!baseField && baseField.classList.contains("hidden"), "show_if 初始隐藏");
const select = find(body, (x) => x.tag === "select");
select.value = "brave";
select.fire("change");
check(!!baseField && !baseField.classList.contains("hidden"), "选 brave 后显示地址");

const foot = modal.ctx.foot;
const save = byText(foot, "保存");
const reset = byText(foot, "重置");
const cancel = byText(foot, "取消");
check(!!save && !!reset && !!cancel, "保存 / 重置 / 取消在弹层操作区");

tokenInput.value = "new-token";
const getsBefore = calls.filter((c) => c.method === "GET").length;
save.onclick();
await tick();
const saved = calls.find((c) => c.method === "POST" && c.url === "/api/commands/set_module_config");
check(!!saved, "保存走 set_module_config");
check(saved && saved.body.values.provider === "brave", "非秘密值进 values", JSON.stringify(saved && saved.body));
check(saved && saved.body.secrets.token === "new-token", "秘密值进 secrets");
check(saved && saved.body.values.token === undefined, "秘密值不进 values");
const getsAfter = calls.filter((c) => c.method === "GET").length;
check(getsAfter === getsBefore + 1, "保存成功后重拉配置", getsBefore + " → " + getsAfter);
check(byText(foot, "已保存") !== undefined, "保存成功在弹层内提示");

reset.onclick();
check(reset.textContent.includes("确认重置"), "重置第一次只要求确认");
check(!calls.some((c) => c.method === "POST" && c.url === "/api/commands/reset_module_config"), "重置第一次不发请求");
reset.onclick();
await tick();
check(calls.some((c) => c.method === "POST" && c.url === "/api/commands/reset_module_config"), "重置二次点击才发请求");
check(byText(foot, "已重置") !== undefined, "重置成功在弹层内提示");

const callsBeforeClose = calls.length;
cancel.onclick();
check(modal.ctx.closed === true, "取消关闭弹层");
check(calls.length === callsBeforeClose, "取消不发请求");

const failed = checks.filter((c) => !c.cond).length;
console.log(failed ? "MODULE-CONFIG-SMOKE-FAIL" : "MODULE-CONFIG-SMOKE-OK");
process.exit(failed ? 1 : 0);
