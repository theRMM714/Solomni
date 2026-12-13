/* 模块配置表单冒烟：桩 DOM + 桩 ui + 桩 api，直接 import config.js。
 * 覆盖：声明渲染（分组/枚举/秘密字段）、show_if 显隐、保存体分流（values / secrets）、重置二次确认。
 * 用法：node src/presentation/web/assets/app/features/modules/config.smoke.mjs
 */
import { moduleConfig } from "./config.js";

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

function stubUi() {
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
    checkbox: (label, checked) => { const box = new N("input"); box.type = "checkbox"; box.checked = !!checked; const wrap = new N("label"); wrap.appendChild(box); wrap.appendChild(new N("span")); return { wrap, box }; },
    chipList: (opts) => { const node = new N("div"); let values = (opts.values || []).slice(); return { node, get: () => values.slice(), set: (v) => { values = v.slice(); } }; },
  };
}

const calls = [];
const helpCalls = [];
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
const app = { actionUrl: (id) => "/api/actions/" + id };
const section = moduleConfig({ id: "demo" }, { doc, api, ui: stubUi(), app });

const open = byText(section, "展开");
check(!!open, "有展开按钮");
open.onclick();
await new Promise((r) => setTimeout(r, 0));
check(calls.some((c) => c.method === "GET" && c.url === "/api/modules/demo/config"), "GET 配置视图");

const text = walk(section).map((x) => String(x.textContent || "")).join("\n");
check(text.includes("常规") && text.includes("服务商") && text.includes("令牌"), "渲染分组与字段");
check(!text.includes("分组说明") && !text.includes("服务商说明"), "desc 不常显");
check(helpCalls.some((h) => h.detail === "分组说明"), "分组 desc 进帮助图标");
check(helpCalls.some((h) => h.detail === "服务商说明"), "字段 desc 进帮助图标");
check(helpCalls.some((h) => h.detail === "正文说明"), "布尔 desc 进帮助图标");
check(!text.includes("正文说明"), "布尔 desc 不常显");

const baseField = find(section, (x) => String(x.className).split(" ").includes("wf-field") && walk(x).some((y) => y.textContent === "地址"));
check(!!baseField && baseField.classList.contains("hidden"), "show_if 初始隐藏");
const select = find(section, (x) => x.tag === "select");
select.value = "brave";
select.fire("change");
check(!!baseField && !baseField.classList.contains("hidden"), "选 brave 后显示地址");

const tokenInput = find(section, (x) => x.tag === "input" && x.type === "password");
tokenInput.value = "new-token";
const save = byText(section, "保存");
save.onclick();
await new Promise((r) => setTimeout(r, 0));
const saved = calls.find((c) => c.method === "POST" && c.url === "/api/actions/set_module_config");
check(!!saved, "保存走 set_module_config");
check(saved && saved.body.values.provider === "brave", "非秘密值进 values", JSON.stringify(saved && saved.body));
check(saved && saved.body.secrets.token === "new-token", "秘密值进 secrets");
check(saved && saved.body.values.token === undefined, "秘密值不进 values");

const reset = byText(section, "重置");
check(!!reset, "有重置按钮");
reset.onclick();
check(reset.textContent.includes("确认重置"), "重置第一次只要求确认");
reset.onclick();
await new Promise((r) => setTimeout(r, 0));
check(calls.some((c) => c.method === "POST" && c.url === "/api/actions/reset_module_config"), "重置二次点击才发请求");

const failed = checks.filter((c) => !c.cond).length;
console.log(failed ? "MODULE-CONFIG-SMOKE-FAIL" : "MODULE-CONFIG-SMOKE-OK");
process.exit(failed ? 1 : 0);
