/* 冒烟：流式区的增量路径——正文按块落位（只重算最后一块、已闭合块节点不动）、
 *   长路径缩写正则按根列表缓存、跟随态增量帧不读布局、折叠态同步只在流式容器形状变化时发生。
 * 用法：node src/presentation/web/assets/app/features/transcript/stream.smoke.cjs
 *   输出 STREAM-SMOKE-OK / FAIL。
 * 盯的契约：流式期间已闭合块的 DOM 不被替换，尾块就地重填；按块拼出的 .md 与 mdNode 整段渲染同形（含路径胶囊）；
 *   「有没有新内容」按数据侧判定——没有新内容的帧一次 scrollHeight 都不读，有新内容的跟随帧只读贴底那一次。 */
const fs = require("fs");
const path = require("path");
const vm = require("vm");
const dom = require("./dom.js");
const stream = require("./stream.js");
const partsMod = require("./parts.js");
const format = require("../../core/format.js");

async function main() {
const fails = [];
const check = (ok, name) => { if (!ok) fails.push(name); };

/* ---------- 桩 DOM：有子节点与 classList；innerHTML 只存字符串（'' 清空子节点），不解析 HTML ---------- */
function el(tag) {
  const node = { tag: tag || "", className: "", textContent: "", children: [], dataset: {}, attrs: {}, _h: {}, parentNode: null };
  node.classList = {
    add(c) { if (!node.classList.contains(c)) node.className = (node.className + ' ' + c).trim(); },
    remove(c) { node.className = node.className.split(/\s+/).filter((x) => x && x !== c).join(' '); },
    contains(c) { return node.className.split(/\s+/).indexOf(c) >= 0; },
  };
  node.addEventListener = (t, f) => { (node._h[t] = node._h[t] || []).push(f); };
  node.setAttribute = (k, v) => { node.attrs[k] = String(v); node.setAttributeCalls = (node.setAttributeCalls || 0) + 1; };
  node.appendChild = (c) => { node.children.push(c); if (c) c.parentNode = node; return c; };
  node.removeChild = (c) => { const i = node.children.indexOf(c); if (i >= 0) node.children.splice(i, 1); if (c) c.parentNode = null; return c; };
  node.insertBefore = (c, ref) => { const i = node.children.indexOf(ref); node.children.splice(i < 0 ? node.children.length : i, 0, c); if (c) c.parentNode = node; return c; };
  let html = '';
  Object.defineProperty(node, 'innerHTML', { get: () => html, set: (v) => { html = String(v); if (html === '') node.children = []; } });
  return node;
}
const outer = (n) => n.tag === 'hr' ? '<hr>' : '<' + n.tag + (n.className ? ' class="' + n.className + '"' : '')
  + (n.attrs.start ? ' start="' + n.attrs.start + '"' : '') + '>' + n.innerHTML + '</' + n.tag + '>';

// #stream：scrollHeight 每读一次记一次（真实浏览器里这一读会强制同步布局）。
let layoutReads = 0;
const streamBox = el('div');
Object.defineProperty(streamBox, 'scrollHeight', { get: () => { layoutReads += 1; return 1000; } });
streamBox.clientHeight = 400;
streamBox.scrollTop = 0;
const els = new Map([['#stream', streamBox]]);
const doc = { querySelector: (s) => (els.get(s) || null), createElement: (t) => el(t) };

// md.js 以真实脚本方式装载（它的契约挂在全局对象上）。
const g = {};
g.globalThis = g;
vm.runInNewContext(fs.readFileSync(path.join(__dirname, '..', '..', '..', 'md.js'), 'utf8'), g);
check(typeof g.createBlockStream === 'function' && typeof g.markdownToHtml === 'function', "md.js 暴露块级游标与整段渲染");

const state = { settings: { show_reasoning: true }, pathRoots: null };
const ui = { icon: () => el('svg') };
const s = { sid: 's1', lines: [], live: [], fold: {}, scroll: {}, working: null, workDirty: false };
const app = {
  isBusy: () => false, syncSendButton() {}, syncStatusbar() {}, loadWork() {},
  escapeRe: format.escapeRe, escHtml: format.escHtml, activeSession: () => s,
};
const deps = { g, doc, state, ui, app };
const root = {};
stream.mount(root, deps);
const partsRoot = {};
partsMod.mount(partsRoot, deps);
root.buildStreamBoxes('s1');
check(dom.boxes.live && dom.boxes.owner === 's1', "建立流式容器");

const liveMsg = { kind: 'msg', key: 'V0', segments: [{ kind: 'text', text: '' }] };
s.live.push(liveMsg);
const setText = (t) => { liveMsg.segments[0].text = t; };
const FENCE = '\u0060\u0060\u0060';
const mdOf = () => {
  const turn = dom.boxes.live.children[0];
  const wrap = turn.children[1].children[turn.children[1].children.length - 1];   // turn-body 的末个节点：有思维链时它在正文之前
  return wrap.children[0];
};
const bodyOf = (turn) => turn.children[1];
const tick = () => root.renderLiveTick(s);
// 长路径根在开流前就位（真实启动时由向导写入）；流式期间按块缩写，闭合块不回头重算。
state.pathRoots = partsMod.buildRootList({ work: 'D:/w', agents: [{ name: '甲', root: 'D:/w/甲' }] });

/* ---------- (a) 块级增量：多次 delta 只重算最后一块，已闭合块节点不被替换 ---------- */
setText('第一段\n\n第二段**开**');
tick();
let md = mdOf();
const first = md.children[0];
const tail = md.children[1];
check(md.className === 'md' && md.children.length === 2, "首帧：两个段落块");
check(first.tag === 'p' && first.innerHTML === '第一段' && tail.innerHTML === '第二段<strong>开</strong>', "首帧块内容按 Markdown 渲染");

setText('第一段\n\n第二段**开**始写');
tick();
check(mdOf() === md && md.children[0] === first && md.children[1] === tail, "尾块增长：两个块节点都未被替换");
check(tail.innerHTML === '第二段<strong>开</strong>始写' && first.innerHTML === '第一段', "只有尾块内容变化");

const LISTS = '第一段\n\n第二段**开**始写\n\n- 项一\n- 项二\n\n---\n\n3. 三\n4. 四';
setText(LISTS);
tick();
check(md.children.length === 5 && md.children[0] === first && md.children[1] === tail, "新块只追加，旧块节点不动");
check(md.children[2].tag === 'ul' && md.children[3].tag === 'hr' && md.children[4].tag === 'ol' && md.children[4].attrs.start === '3',
  "列表 / 分隔线 / 带 start 的有序列表按块落位");

setText(LISTS + '\n\n' + FENCE + 'js\nlet a = 1');
tick();
check(md.children.length === 6 && md.children[5].tag === 'pre' && md.children[5].className === 'md-pre', "未闭合代码块作为尾块");
const pre = md.children[5];
setText(LISTS + '\n\n' + FENCE + 'js\nlet a = 1\nconsole.log(a)\n' + FENCE + '\n尾段含 D:/w/README.md 与 D:/w/甲/x.py');
tick();
check(md.children[5] === pre && pre.innerHTML.indexOf('console.log(a)') >= 0, "代码块闭合：仍是同一节点");
check(md.children.length === 7 && md.children[6].tag === 'p', "代码块之后的新段落");

// 块型切换：段落行后补上表格分隔行，尾块从 p 变成 table，换节点但前面的块不动。
const tblMsg = { kind: 'msg', key: 'V1', segments: [{ kind: 'text', text: 'a | b' }] };
s.live.push(tblMsg);
tick();
tblMsg.segments[0].text = 'a | b\n|---|---|\n| 1 | 2 |';
tick();
const mdV1 = bodyOf(dom.boxes.live.children[1]).children[0].children[0];
check(mdV1.children.length === 1 && mdV1.children[0].tag === 'table' && mdV1.children[0].className === 'md-table', "尾块由段落变表格：换节点，块型正确");
check(mdOf() === md && md.children[0] === first, "其它块的容器与节点不受影响");

// 与 mdNode 整段渲染一致（含路径胶囊）：按块拼出的 HTML === mdNode(全文).innerHTML。
const full = liveMsg.segments[0].text;
tick();
const joined = mdOf().children.map(outer).join('');
const whole = partsRoot.mdNode(full).innerHTML;
check(joined === whole, "按块拼出的 .md 与 mdNode 整段渲染逐字节一致");
check(whole.indexOf('<span class="ref-pill" title="D:/w/README.md">work/README.md</span>') >= 0
  && whole.indexOf('沙箱 甲/x.py') >= 0, "路径胶囊在流式与定稿里同形");

// 思维链：展开时随帧增长，不重复写未变的文本。
s.settings = state.settings;
liveMsg.segments.unshift({ kind: 'reasoning', text: '想一想' });
tick();
const cotBody = bodyOf(dom.boxes.live.children[0]).children[0];
check(cotBody.className === 'cot' && cotBody.children[1].textContent === '想一想', "思维链块随帧建立");
let cotWrites = 0;
const cotText = Object.getOwnPropertyDescriptor(el('x'), 'textContent');
Object.defineProperty(cotBody.children[1], 'textContent', { get: () => '想一想', set: () => { cotWrites += 1; } });
tick();
check(cotWrites === 0, "思维链文本未变就不重复写");
liveMsg.segments[0].text = '想一想，再想想';
tick();
check(cotWrites === 1, "思维链文本变化才写一次");

/* ---------- (b) shortPath：roots 不变时复用同一个正则 ---------- */
const RealRegExp = globalThis.RegExp;
let built = 0;
globalThis.RegExp = function (p, f) { built += 1; return new RealRegExp(p, f); };
try {
  state.pathRoots = partsMod.buildRootList({ work: 'D:/w' });
  partsMod.shortPath('<p>D:/w/a.md</p>');
  partsMod.shortPath('<p>D:/w/b.md</p>');
  partsMod.shortPath('<p>D:/w/c.md</p>');
  check(built === 1, "roots 不变：三次缩写只构造一次正则（构造了 " + built + " 次）");
  state.pathRoots = partsMod.buildRootList({ work: 'D:/other' });
  const out = partsMod.shortPath('<p>D:/other/x.md D:/w/a.md</p>');
  check(built === 2 && out.indexOf('work/x.md') >= 0 && out.indexOf('D:/w/a.md') >= 0, "roots 换了一份才重建，并按新根缩写");
  partsMod.shortPath('<p>D:/other/y.md</p>');
  check(built === 2, "同一份 roots 继续复用");
  state.pathRoots = null;
  check(partsMod.shortPath('<p>D:/other/y.md</p>') === '<p>D:/other/y.md</p>' && built === 2, "没有 roots 原样显示且不构造正则");
} finally { globalThis.RegExp = RealRegExp; }

/* ---------- (c) 跟随态增量帧：没有新内容不读布局；有新内容只读贴底那一次 ---------- */
dom.boxes.follow = true;
streamBox.scrollTop = 0;
layoutReads = 0;
tick();
check(layoutReads === 0 && streamBox.scrollTop === 0, "没有新内容的帧：零次 scrollHeight 读取");
liveMsg.segments[1].text += '，再补一句';
tick();
check(layoutReads === 1 && streamBox.scrollTop === 1000, "跟随且有新内容：只读一次（贴底），并写到底（读了 " + layoutReads + " 次，scrollTop=" + streamBox.scrollTop + "）");
liveMsg.segments[1].text += '。';
tick();
check(layoutReads === 2 && streamBox.scrollTop === 1000, "每个有新内容的跟随帧各只读一次");
dom.boxes.follow = false;
const jump = dom.boxes.jump;
liveMsg.segments[1].text += '！';
tick();
check(layoutReads === 2 && jump.className.indexOf('hidden') < 0 && jump.className.indexOf('fresh') >= 0, "不跟随时：不读布局、不滚动，点亮浮标");

/* ---------- 折叠态同步：只在流式容器形状变化（新建块 / 空块显隐翻转）时发生 ---------- */
const toggle = el('button');
const loop = { key: 'L0', node: el('section'), toggle: toggle, body: el('div'), open: false, tail: null };
dom.boxes.loops.push(loop);
const calls = () => toggle.setAttributeCalls || 0;
const c0 = calls();
tick();
check(calls() === c0, "无形状变化的帧不重算折叠态");
// 同一回复里的工具调用并入当前临时轮（不新建节点，不算形状变化）；新的流式消息块才新建节点。
const turnsBefore = dom.boxes.live.children.length;
s.live.push({ kind: 'tool', key: 'LT0', tool: { speaker: '甲', name: 'read', ok: true, args: '{}', output: 'ok' } });
tick();
check(calls() === c0 && dom.boxes.live.children.length === turnsBefore, "并入当前轮的工具调用不新建节点、不重算折叠态");
s.live.push({ kind: 'msg', key: 'V2', segments: [{ kind: 'text', text: '新的一轮' }] });
tick();
check(calls() === c0 + 1 && dom.boxes.live.children.length === turnsBefore + 1, "新增流式块后同步一次折叠态");
tick();
check(calls() === c0 + 1, "之后的帧不再重复同步");

  if (fails.length) {
    for (const f of fails) console.log("FAIL " + f);
    console.log("STREAM-SMOKE-FAIL");
    process.exit(1);
  }
  console.log("STREAM-SMOKE-OK");
}

main().catch((e) => {
  console.log("FAIL 异常：" + (e && e.stack || e));
  console.log("STREAM-SMOKE-FAIL");
  process.exit(1);
});
