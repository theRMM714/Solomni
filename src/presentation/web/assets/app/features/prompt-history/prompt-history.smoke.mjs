/* 请求记录详情冒烟：桩 DOM + 桩 api + 桩 ui，直接 import prompt-history.js。
 * 用法：node src/presentation/web/assets/app/features/prompt-history/prompt-history.smoke.mjs
 *   输出 PROMPT-HISTORY-SMOKE-OK / FAIL。
 * 盯的契约：详情页按后端 parts 的数组序逐块渲染（互换顺序后 UI 跟着变，不自己排）；
 *   未知 kind 不丢，按通用 JSON 折叠块显示；顶部消息数 / 工具数也从同一份 parts 计。 */
import { mount } from "./prompt-history.js";

class N {
  constructor(tag) {
    this.tagName = String(tag).toUpperCase();
    this.children = [];
    this.className = "";
    this.hidden = false;
    this.onclick = null;
    this.type = "";
    this._text = "";
  }
  appendChild(c) { c.parentNode = this; this.children.push(c); return c; }
  get textContent() {
    let s = this._text;
    for (const c of this.children) s += c.textContent;
    return s;
  }
  set textContent(v) {
    this._text = v == null ? "" : String(v);
    this.children = [];
  }
}

function walk(n, out = []) { out.push(n); for (const c of n.children || []) walk(c, out); return out; }
function byClass(root, cls) { return walk(root).filter((n) => String(n.className).split(" ").includes(cls)); }
const textOf = (n) => n.textContent;

const checks = [];
function check(ok, name, detail) {
  checks.push(!!ok);
  console.log((ok ? "PASS " : "FAIL ") + name + (ok || detail === undefined ? "" : " :: " + detail));
}

const doc = { createElement: (tag) => new N(tag) };
let modalBody = null;
const ui = {
  openModalLayer(title, fill) {
    modalBody = new N("div");
    fill({ body: modalBody });
  },
  detail(text) { const n = new N("div"); n.textContent = text; return n; },
};
const app = {
  commandUrl: (...a) => "/api/" + a.join("/"),
  timeAgo: () => "刚刚",
};

const recordA = {
  seq: 7, at: 1700000000, source: "member", module: "harvest", model: "m", truncated: false,
  parts: [
    { kind: "tools", tools: [{ name: "read", description: "读文件", parameters: { type: "object" } }] },
    { kind: "message", message: { role: "system", content: "身份" } },
    { kind: "message", message: { role: "history", content: "{{session_history}}" } },
    { kind: "future_block", hello: "world" },
  ],
};
const recordB = {
  seq: 8, at: 1700000001, source: "core", model: "m", truncated: false,
  parts: [
    { kind: "message", message: { role: "user", content: "只有消息" } },
    { kind: "tools", tools: [{ name: "write", description: "写文件", parameters: { type: "object" } }] },
  ],
};
const api = async (method, url, body) => {
  if (!body || body.seq == null) {
    return {
      limit: 5,
      requests: [
        { seq: 7, at: 1700000000, source: "member", module: "harvest", model: "m", truncated: false },
        { seq: 8, at: 1700000001, source: "core", module: "", model: "m", truncated: false },
      ],
    };
  }
  return body.seq === 7 ? recordA : recordB;
};

const flush = () => new Promise((resolve) => setTimeout(resolve, 0));
async function waitFor(ok) {
  for (let i = 0; i < 50; i += 1) {
    if (ok()) return true;
    await flush();
  }
  return false;
}

const root = {};
mount(root, { doc, api, ui, app });
root.openPromptHistory();
const gotList = await waitFor(() => byClass(modalBody, "prompt-row").length === 2);
check(gotList, "打开后列出 2 条请求");
const box = byClass(modalBody, "prompt-history")[0];
const rows = byClass(modalBody, "prompt-row");
rows[0].onclick();
const gotDetailA = await waitFor(() => byClass(box, "prompt-meta").length === 1);
check(gotDetailA, "点第一条后进入详情");

const blocksA = box.children.slice(1);
check(blocksA.length === 4, "详情按 parts 顺序渲染 4 块", blocksA.map((n) => n.className).join(","));
check(blocksA[0].className.includes("prompt-tools"), "第一位是 tools 块（数组首位是 tools）");
check(blocksA[1].className.includes("prompt-msg") && textOf(blocksA[1]).includes("身份"), "随后是 message 块");
check(textOf(blocksA[2]).includes("{{session_history}}"), "历史占位仍是 message 块");
check(blocksA[3].className.includes("prompt-part-unknown"), "未知 kind 走通用块");
check(textOf(blocksA[3]).includes("future_block") && textOf(blocksA[3]).includes("\"hello\": \"world\""), "未知块带原 kind 与 JSON 正文");
const metaA = textOf(byClass(box, "prompt-meta")[0]);
check(metaA.includes("消息数") && metaA.includes("2") && metaA.includes("工具声明") && metaA.includes("1 条"), "摘要计数来自同一份 parts", metaA);

const back = walk(modalBody).find((n) => n.tagName === "BUTTON" && textOf(n).includes("返回列表"));
check(!!back, "有返回列表按钮");
back.onclick();
const gotListAgain = await waitFor(() => byClass(modalBody, "prompt-row").length === 2);
check(gotListAgain, "返回后重新列出请求");
byClass(modalBody, "prompt-row")[1].onclick();
const gotDetailB = await waitFor(() => byClass(box, "prompt-meta").length === 1 && textOf(box).includes("只有消息"));
check(gotDetailB, "点第二条后进入详情");
const blocksB = box.children.slice(1);
check(blocksB.length === 2, "后端互换顺序后仍渲染 2 块", blocksB.map((n) => n.className).join(","));
check(blocksB[0].className.includes("prompt-msg"), "数组首位是 message 时就先画 message");
check(blocksB[1].className.includes("prompt-tools"), "tools 在后时 UI 跟着放到后");

if (checks.every(Boolean)) {
  console.log("PROMPT-HISTORY-SMOKE-OK");
} else {
  console.log("PROMPT-HISTORY-SMOKE-FAIL");
  process.exitCode = 1;
}
